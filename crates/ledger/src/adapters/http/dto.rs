use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{LedgerScopeType, Money, Role, TransactionDirection, TransactionStatus};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::{Transaction, TransactionEvent};
use crate::ports::inbound::{TransactionDetail, TransactionPage};

#[derive(Clone, Deserialize)]
pub struct LogTransactionRequest {
    pub amount: String,
    pub currency: String,
    pub direction: String,
    pub payment_reference: String,
    #[serde(default)]
    pub description: String,
    pub paid_at: NaiveDate,
    pub milestone_id: Option<Uuid>,
}

#[derive(Clone, Default, Deserialize)]
pub struct ResubmitRequest {
    pub amount: Option<String>,
    pub payment_reference: Option<String>,
    pub description: Option<String>,
    pub paid_at: Option<NaiveDate>,
}

#[derive(Deserialize)]
pub struct DisputeRequest {
    #[serde(alias = "dispute_reason")]
    pub reason: String,
}

#[derive(Deserialize)]
pub struct ListTransactionsQuery {
    pub status: Option<String>,
    pub milestone_id: Option<Uuid>,
    pub direction: Option<String>,
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

#[derive(Serialize)]
pub struct ProofResponse {
    pub file_name: String,
    pub content_type: String,
    pub file_size_bytes: i64,
    pub download_url: String,
}

#[derive(Serialize)]
pub struct TransactionResponse {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub scope_type: LedgerScopeType,
    pub scope_id: Uuid,
    pub milestone_id: Option<Uuid>,
    pub amount: String,
    pub currency: String,
    pub direction: TransactionDirection,
    pub payment_reference: String,
    pub description: String,
    pub paid_at: NaiveDate,
    pub proof: Option<ProofResponse>,
    pub status: TransactionStatus,
    pub created_by_user_id: Uuid,
    pub created_by_role: Role,
    pub acknowledged_by_user_id: Option<Uuid>,
    pub acknowledged_by_role: Option<Role>,
    pub acknowledged_at: Option<DateTime<Utc>>,
    pub dispute_reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct TransactionEventResponse {
    pub id: Uuid,
    pub transaction_id: Uuid,
    pub event_type: String,
    pub actor_user_id: Uuid,
    pub actor_role: Role,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct TransactionDetailResponse {
    #[serde(flatten)]
    pub transaction: TransactionResponse,
    pub events: Vec<TransactionEventResponse>,
}

#[derive(Serialize)]
pub struct TransactionPageResponse {
    pub items: Vec<TransactionResponse>,
    pub next_cursor: Option<String>,
}

impl From<Transaction> for TransactionResponse {
    fn from(transaction: Transaction) -> Self {
        let download_url = format!("/api/v1/ledger/transactions/{}/proof", transaction.id.0);
        TransactionResponse {
            id: transaction.id.0,
            workspace_id: transaction.workspace_id.0,
            scope_type: transaction.scope_type,
            scope_id: transaction.scope_id.0,
            milestone_id: transaction.milestone_id.map(|id| id.0),
            amount: Money::format_minor_units(transaction.amount.minor_units),
            currency: transaction.amount.currency.as_str().to_owned(),
            direction: transaction.direction,
            payment_reference: transaction.payment_reference,
            description: transaction.description,
            paid_at: transaction.paid_at,
            proof: transaction.proof.map(|proof| ProofResponse {
                file_name: proof.file_name,
                content_type: proof.content_type,
                file_size_bytes: proof.file_size_bytes,
                download_url: download_url.clone(),
            }),
            status: transaction.status,
            created_by_user_id: transaction.created_by_user_id.0,
            created_by_role: transaction.created_by_role,
            acknowledged_by_user_id: transaction.acknowledged_by_user_id.map(|id| id.0),
            acknowledged_by_role: transaction.acknowledged_by_role,
            acknowledged_at: transaction.acknowledged_at,
            dispute_reason: transaction.dispute_reason,
            created_at: transaction.created_at,
            updated_at: transaction.updated_at,
        }
    }
}

impl From<TransactionEvent> for TransactionEventResponse {
    fn from(event: TransactionEvent) -> Self {
        TransactionEventResponse {
            id: event.id.0,
            transaction_id: event.transaction_id.0,
            event_type: event.event_type.as_str().to_owned(),
            actor_user_id: event.actor_user_id.0,
            actor_role: event.actor_role,
            note: event.note,
            created_at: event.created_at,
        }
    }
}

impl From<TransactionDetail> for TransactionDetailResponse {
    fn from(detail: TransactionDetail) -> Self {
        TransactionDetailResponse {
            transaction: detail.transaction.into(),
            events: detail.events.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<TransactionPage> for TransactionPageResponse {
    fn from(page: TransactionPage) -> Self {
        TransactionPageResponse {
            items: page.items.into_iter().map(Into::into).collect(),
            next_cursor: page.next_cursor,
        }
    }
}
