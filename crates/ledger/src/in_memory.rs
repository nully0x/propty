use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use propty_core::{
    AppError, LedgerScopeType, MilestoneId, Money, ScopeId, TransactionId, TransactionStatus,
    WorkspaceId,
};

use crate::domain::*;
use crate::ports::*;

#[derive(Clone, Default)]
pub struct Data {
    pub transactions: Vec<Transaction>,
    pub events: Vec<TransactionEvent>,
}

#[derive(Clone, Default)]
pub struct InMemory(pub Arc<Mutex<Data>>);

impl InMemory {
    pub fn edit(&self, change: impl FnOnce(&mut Data)) {
        change(&mut self.0.lock().unwrap());
    }

    pub fn snapshot(&self) -> Data {
        self.0.lock().unwrap().clone()
    }
}

struct Tx {
    shared: Arc<Mutex<Data>>,
    data: Data,
}

#[async_trait]
impl Transactor for InMemory {
    async fn begin(&self) -> Result<Box<dyn TransactionContext>, AppError> {
        Ok(Box::new(Tx {
            shared: self.0.clone(),
            data: self.snapshot(),
        }))
    }
}

#[async_trait]
impl TransactionRepository for Tx {
    async fn create_transaction(
        &mut self,
        transaction: &Transaction,
        event: &TransactionEvent,
    ) -> Result<(), AppError> {
        self.data.transactions.push(transaction.clone());
        self.data.events.push(event.clone());
        Ok(())
    }

    async fn find_transaction(
        &mut self,
        id: TransactionId,
    ) -> Result<Option<Transaction>, AppError> {
        Ok(self
            .data
            .transactions
            .iter()
            .find(|transaction| transaction.id == id)
            .cloned())
    }

    async fn update_transaction(
        &mut self,
        transaction: &Transaction,
        expected_status: TransactionStatus,
        event: &TransactionEvent,
    ) -> Result<(), AppError> {
        let current = self
            .data
            .transactions
            .iter_mut()
            .find(|current| current.id == transaction.id)
            .ok_or_else(|| AppError::NotFound("transaction".into()))?;
        if current.status != expected_status {
            return Err(AppError::Conflict("transaction changed; reload it".into()));
        }
        *current = transaction.clone();
        self.data.events.push(event.clone());
        Ok(())
    }

    async fn list_transactions(
        &mut self,
        query: &TransactionQuery,
    ) -> Result<Vec<Transaction>, AppError> {
        let mut rows: Vec<Transaction> = self
            .data
            .transactions
            .iter()
            .filter(|transaction| transaction.workspace_id == query.workspace_id)
            .filter(|transaction| transaction.scope_type == query.scope_type)
            .filter(|transaction| transaction.scope_id == query.scope_id)
            .filter(|transaction| {
                query
                    .status
                    .is_none_or(|status| transaction.status == status)
            })
            .filter(|transaction| {
                query
                    .milestone_id
                    .is_none_or(|milestone| transaction.milestone_id == Some(milestone))
            })
            .filter(|transaction| {
                query
                    .direction
                    .is_none_or(|direction| transaction.direction == direction)
            })
            .filter(|transaction| match query.before {
                Some((at, id)) => (transaction.created_at, transaction.id.0) < (at, id.0),
                None => true,
            })
            .cloned()
            .collect();
        rows.sort_by_key(|transaction| {
            std::cmp::Reverse((transaction.created_at, transaction.id.0))
        });
        rows.truncate(query.limit);
        Ok(rows)
    }

    async fn list_events(
        &mut self,
        transaction: TransactionId,
    ) -> Result<Vec<TransactionEvent>, AppError> {
        let mut events: Vec<TransactionEvent> = self
            .data
            .events
            .iter()
            .filter(|event| event.transaction_id == transaction)
            .cloned()
            .collect();
        events.sort_by_key(|event| (event.created_at, event.id.0));
        Ok(events)
    }

    async fn aggregate_scope(
        &mut self,
        workspace_id: WorkspaceId,
        scope_type: LedgerScopeType,
        scope_id: ScopeId,
    ) -> Result<Vec<LedgerBucket>, AppError> {
        let mut buckets: HashMap<
            (
                Option<MilestoneId>,
                TransactionStatus,
                propty_core::Currency,
            ),
            (i64, i64),
        > = HashMap::new();
        for transaction in self
            .data
            .transactions
            .iter()
            .filter(|transaction| transaction.workspace_id == workspace_id)
            .filter(|transaction| transaction.scope_type == scope_type)
            .filter(|transaction| transaction.scope_id == scope_id)
        {
            let entry = buckets
                .entry((
                    transaction.milestone_id,
                    transaction.status,
                    transaction.amount.currency.clone(),
                ))
                .or_insert((0, 0));
            entry.0 = entry
                .0
                .checked_add(transaction.amount.minor_units)
                .ok_or_else(|| AppError::Internal(anyhow::anyhow!("ledger total overflow")))?;
            entry.1 += 1;
        }
        Ok(buckets
            .into_iter()
            .map(
                |((milestone_id, status, currency), (total, count))| LedgerBucket {
                    milestone_id,
                    status,
                    total: Money::new(total, currency),
                    count,
                },
            )
            .collect())
    }

    async fn events_for_transactions(
        &mut self,
        transactions: &[TransactionId],
    ) -> Result<Vec<TransactionEvent>, AppError> {
        let mut events: Vec<TransactionEvent> = self
            .data
            .events
            .iter()
            .filter(|event| transactions.contains(&event.transaction_id))
            .cloned()
            .collect();
        events.sort_by_key(|event| (event.transaction_id.0, event.created_at, event.id.0));
        Ok(events)
    }
}

#[async_trait]
impl TransactionContext for Tx {
    async fn commit(self: Box<Self>) -> Result<(), AppError> {
        *self.shared.lock().unwrap() = self.data;
        Ok(())
    }
}

/// Files in a map, behind the same port as the disk and S3 adapters.
#[derive(Clone, Default)]
pub struct MemoryStorage(pub Arc<Mutex<HashMap<String, Vec<u8>>>>);

#[async_trait]
impl StoragePort for MemoryStorage {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), AppError> {
        self.0
            .lock()
            .unwrap()
            .insert(key.to_owned(), bytes.to_vec());
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, AppError> {
        Ok(self.0.lock().unwrap().get(key).cloned())
    }

    async fn delete(&self, key: &str) -> Result<(), AppError> {
        self.0.lock().unwrap().remove(key);
        Ok(())
    }
}

/// Fails every write, so a failed storage write can be shown to leave no row.
#[derive(Clone, Default)]
pub struct BrokenStorage;

#[async_trait]
impl StoragePort for BrokenStorage {
    async fn put(&self, key: &str, _bytes: &[u8]) -> Result<(), AppError> {
        Err(AppError::Internal(anyhow::anyhow!(
            "the storage is broken for {key}"
        )))
    }

    async fn get(&self, _key: &str) -> Result<Option<Vec<u8>>, AppError> {
        Ok(None)
    }

    async fn delete(&self, _key: &str) -> Result<(), AppError> {
        Ok(())
    }
}

/// Refuses to delete: the object stays and the caller is not blocked.
#[derive(Clone, Default)]
pub struct IndestructibleStorage(pub MemoryStorage);

#[async_trait]
impl StoragePort for IndestructibleStorage {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), AppError> {
        self.0.put(key, bytes).await
    }

    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, AppError> {
        self.0.get(key).await
    }

    async fn delete(&self, key: &str) -> Result<(), AppError> {
        Err(AppError::Internal(anyhow::anyhow!(
            "the storage kept {key}"
        )))
    }
}
