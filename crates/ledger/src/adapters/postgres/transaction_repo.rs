use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{
    AppError, LedgerScopeType, MilestoneId, Money, ScopeId, TransactionEventId, TransactionId,
    TransactionStatus, UserId, WorkspaceId,
};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{
    PgTx, db_error, event_type, money, role, scope_type, transaction_direction, transaction_status,
};
use crate::domain::{ProofAttachment, Transaction, TransactionEvent};
use crate::ports::outbound::{LedgerBucket, TransactionQuery, TransactionRepository};

#[derive(FromRow)]
struct TransactionRow {
    id: Uuid,
    workspace_id: Uuid,
    scope_type: String,
    scope_id: Uuid,
    milestone_id: Option<Uuid>,
    amount: String,
    currency: String,
    direction: String,
    payment_reference: String,
    description: String,
    paid_at: NaiveDate,
    proof_storage_key: Option<String>,
    proof_file_name: Option<String>,
    proof_content_type: Option<String>,
    proof_file_size_bytes: Option<i64>,
    status: String,
    created_by_user_id: Uuid,
    created_by_role: String,
    acknowledged_by_user_id: Option<Uuid>,
    acknowledged_by_role: Option<String>,
    acknowledged_at: Option<DateTime<Utc>>,
    dispute_reason: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<TransactionRow> for Transaction {
    type Error = AppError;

    fn try_from(row: TransactionRow) -> Result<Self, Self::Error> {
        let proof = match row.proof_storage_key {
            Some(storage_key) => {
                let file_name = row.proof_file_name.ok_or_else(|| {
                    AppError::Internal(anyhow::anyhow!("a proof has no file name"))
                })?;
                let content_type = row.proof_content_type.ok_or_else(|| {
                    AppError::Internal(anyhow::anyhow!("a proof has no content type"))
                })?;
                let file_size_bytes = row
                    .proof_file_size_bytes
                    .ok_or_else(|| AppError::Internal(anyhow::anyhow!("a proof has no size")))?;
                Some(ProofAttachment {
                    storage_key,
                    file_name,
                    content_type,
                    file_size_bytes,
                })
            }
            None => None,
        };
        Ok(Transaction {
            id: TransactionId(row.id),
            workspace_id: WorkspaceId(row.workspace_id),
            scope_type: scope_type(&row.scope_type)?,
            scope_id: ScopeId(row.scope_id),
            milestone_id: row.milestone_id.map(MilestoneId),
            amount: money(&row.amount, &row.currency)?,
            direction: transaction_direction(&row.direction)?,
            payment_reference: row.payment_reference,
            description: row.description,
            paid_at: row.paid_at,
            proof,
            status: transaction_status(&row.status)?,
            created_by_user_id: UserId(row.created_by_user_id),
            created_by_role: role(&row.created_by_role)?,
            acknowledged_by_user_id: row.acknowledged_by_user_id.map(UserId),
            acknowledged_by_role: row.acknowledged_by_role.as_deref().map(role).transpose()?,
            acknowledged_at: row.acknowledged_at,
            dispute_reason: row.dispute_reason,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[derive(FromRow)]
struct EventRow {
    id: Uuid,
    transaction_id: Uuid,
    event_type: String,
    actor_user_id: Uuid,
    actor_role: String,
    note: Option<String>,
    created_at: DateTime<Utc>,
}

impl TryFrom<EventRow> for TransactionEvent {
    type Error = AppError;

    fn try_from(row: EventRow) -> Result<Self, Self::Error> {
        Ok(TransactionEvent {
            id: TransactionEventId(row.id),
            transaction_id: TransactionId(row.transaction_id),
            event_type: event_type(&row.event_type)?,
            actor_user_id: UserId(row.actor_user_id),
            actor_role: role(&row.actor_role)?,
            note: row.note,
            created_at: row.created_at,
        })
    }
}

fn proof_texts(
    proof: &Option<ProofAttachment>,
) -> (Option<&str>, Option<&str>, Option<&str>, Option<i64>) {
    match proof {
        Some(proof) => (
            Some(proof.storage_key.as_str()),
            Some(proof.file_name.as_str()),
            Some(proof.content_type.as_str()),
            Some(proof.file_size_bytes),
        ),
        None => (None, None, None, None),
    }
}

async fn insert_event(tx: &mut PgTx, event: &TransactionEvent) -> Result<(), AppError> {
    sqlx::query(
        "insert into transaction_events (id, transaction_id, event_type, actor_user_id, actor_role, note, created_at)
         values ($1, $2, $3::transaction_event_type, $4, $5::membership_role, $6, $7)",
    )
    .bind(event.id.0)
    .bind(event.transaction_id.0)
    .bind(event.event_type.as_str())
    .bind(event.actor_user_id.0)
    .bind(event.actor_role.as_str())
    .bind(event.note.as_deref())
    .bind(event.created_at)
    .execute(&mut *tx.tx)
    .await
    .map_err(db_error)?;
    Ok(())
}

#[async_trait]
impl TransactionRepository for PgTx {
    async fn create_transaction(
        &mut self,
        transaction: &Transaction,
        event: &TransactionEvent,
    ) -> Result<(), AppError> {
        let (storage_key, file_name, content_type, file_size) = proof_texts(&transaction.proof);
        sqlx::query(
            "insert into transactions (id, workspace_id, scope_type, scope_id, milestone_id,
                amount, currency, direction, payment_reference, description, paid_at,
                proof_storage_key, proof_file_name, proof_content_type, proof_file_size_bytes,
                status, created_by_user_id, created_by_role, acknowledged_by_user_id,
                acknowledged_by_role, acknowledged_at, dispute_reason, created_at, updated_at)
             values ($1, $2, $3::ledger_scope_type, $4, $5, $6::numeric(15,2), $7,
                $8::transaction_direction, $9, $10, $11, $12, $13, $14, $15,
                $16::transaction_status, $17, $18::membership_role, $19,
                $20::membership_role, $21, $22, $23, $24)",
        )
        .bind(transaction.id.0)
        .bind(transaction.workspace_id.0)
        .bind(transaction.scope_type.as_str())
        .bind(transaction.scope_id.0)
        .bind(transaction.milestone_id.map(|id| id.0))
        .bind(Money::format_minor_units(transaction.amount.minor_units))
        .bind(transaction.amount.currency.as_str())
        .bind(transaction.direction.as_str())
        .bind(&transaction.payment_reference)
        .bind(&transaction.description)
        .bind(transaction.paid_at)
        .bind(storage_key)
        .bind(file_name)
        .bind(content_type)
        .bind(file_size)
        .bind(transaction.status.as_str())
        .bind(transaction.created_by_user_id.0)
        .bind(transaction.created_by_role.as_str())
        .bind(transaction.acknowledged_by_user_id.map(|id| id.0))
        .bind(transaction.acknowledged_by_role.map(|role| role.as_str()))
        .bind(transaction.acknowledged_at)
        .bind(transaction.dispute_reason.as_deref())
        .bind(transaction.created_at)
        .bind(transaction.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        insert_event(self, event).await
    }

    async fn find_transaction(
        &mut self,
        id: TransactionId,
    ) -> Result<Option<Transaction>, AppError> {
        sqlx::query_as::<_, TransactionRow>(
            "select id, workspace_id, scope_type::text, scope_id, milestone_id, amount::text, currency, direction::text, payment_reference, description, paid_at, proof_storage_key, proof_file_name, proof_content_type, proof_file_size_bytes, status::text, created_by_user_id, created_by_role::text, acknowledged_by_user_id, acknowledged_by_role::text, acknowledged_at, dispute_reason, created_at, updated_at from transactions where id = $1",
        )
            .bind(id.0)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_error)?
            .map(TryInto::try_into)
            .transpose()
    }

    async fn update_transaction(
        &mut self,
        transaction: &Transaction,
        expected_status: TransactionStatus,
        event: &TransactionEvent,
    ) -> Result<(), AppError> {
        let (storage_key, file_name, content_type, file_size) = proof_texts(&transaction.proof);
        let result = sqlx::query(
            "update transactions set amount = $2::numeric(15,2), currency = $3,
                payment_reference = $4, description = $5, paid_at = $6,
                proof_storage_key = $7, proof_file_name = $8, proof_content_type = $9,
                proof_file_size_bytes = $10, status = $11::transaction_status,
                acknowledged_by_user_id = $12, acknowledged_by_role = $13::membership_role,
                acknowledged_at = $14, dispute_reason = $15
             where id = $1 and status = $16::transaction_status",
        )
        .bind(transaction.id.0)
        .bind(Money::format_minor_units(transaction.amount.minor_units))
        .bind(transaction.amount.currency.as_str())
        .bind(&transaction.payment_reference)
        .bind(&transaction.description)
        .bind(transaction.paid_at)
        .bind(storage_key)
        .bind(file_name)
        .bind(content_type)
        .bind(file_size)
        .bind(transaction.status.as_str())
        .bind(transaction.acknowledged_by_user_id.map(|id| id.0))
        .bind(transaction.acknowledged_by_role.map(|role| role.as_str()))
        .bind(transaction.acknowledged_at)
        .bind(transaction.dispute_reason.as_deref())
        .bind(expected_status.as_str())
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if result.rows_affected() == 0 {
            return Err(AppError::Conflict("transaction changed; reload it".into()));
        }
        insert_event(self, event).await
    }

    async fn list_transactions(
        &mut self,
        query: &TransactionQuery,
    ) -> Result<Vec<Transaction>, AppError> {
        let rows: Vec<TransactionRow> = sqlx::query_as(
            "select id, workspace_id, scope_type::text, scope_id, milestone_id, amount::text, currency, direction::text, payment_reference, description, paid_at, proof_storage_key, proof_file_name, proof_content_type, proof_file_size_bytes, status::text, created_by_user_id, created_by_role::text, acknowledged_by_user_id, acknowledged_by_role::text, acknowledged_at, dispute_reason, created_at, updated_at from transactions
             where workspace_id = $1 and scope_type = $2::ledger_scope_type and scope_id = $3
               and ($4::text is null or status = $4::transaction_status)
               and ($5::uuid is null or milestone_id = $5)
               and ($6::text is null or direction = $6::transaction_direction)
               and ($7::timestamptz is null or (created_at, id) < ($7::timestamptz, $8::uuid))
             order by created_at desc, id desc
             limit $9",
        )
            .bind(query.workspace_id.0)
            .bind(query.scope_type.as_str())
            .bind(query.scope_id.0)
            .bind(query.status.map(|status| status.as_str()))
            .bind(query.milestone_id.map(|id| id.0))
            .bind(query.direction.map(|direction| direction.as_str()))
            .bind(query.before.map(|(at, _)| at))
            .bind(query.before.map(|(_, id)| id.0))
            .bind(query.limit as i64)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(db_error)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn list_events(
        &mut self,
        transaction: TransactionId,
    ) -> Result<Vec<TransactionEvent>, AppError> {
        let rows: Vec<EventRow> = sqlx::query_as(
            "select id, transaction_id, event_type::text, actor_user_id, actor_role::text, note, created_at
             from transaction_events where transaction_id = $1
             order by created_at asc, id asc",
        )
        .bind(transaction.0)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn aggregate_scope(
        &mut self,
        workspace_id: WorkspaceId,
        scope_type: LedgerScopeType,
        scope_id: ScopeId,
    ) -> Result<Vec<LedgerBucket>, AppError> {
        #[derive(FromRow)]
        struct BucketRow {
            milestone_id: Option<Uuid>,
            status: String,
            currency: String,
            total: String,
            count: i64,
        }
        let rows: Vec<BucketRow> = sqlx::query_as(
            "select milestone_id, status::text as status, currency,
                    sum(amount)::text as total, count(*)::bigint as count
             from transactions
             where workspace_id = $1 and scope_type = $2::ledger_scope_type and scope_id = $3
             group by milestone_id, status, currency",
        )
        .bind(workspace_id.0)
        .bind(scope_type.as_str())
        .bind(scope_id.0)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.into_iter()
            .map(|row| {
                Ok(LedgerBucket {
                    milestone_id: row.milestone_id.map(MilestoneId),
                    status: transaction_status(&row.status)?,
                    total: money(&row.total, &row.currency)?,
                    count: row.count,
                })
            })
            .collect()
    }

    async fn events_for_transactions(
        &mut self,
        transactions: &[TransactionId],
    ) -> Result<Vec<TransactionEvent>, AppError> {
        if transactions.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<Uuid> = transactions.iter().map(|id| id.0).collect();
        let rows: Vec<EventRow> = sqlx::query_as(
            "select id, transaction_id, event_type::text, actor_user_id, actor_role::text, note, created_at
             from transaction_events where transaction_id = any($1)
             order by transaction_id, created_at asc, id asc",
        )
        .bind(&ids)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }
}
