use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{
    LedgerScopeType, Money, ProjectStatus, Role, TransactionDirection, TransactionStatus,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::{
    AuditPack, AuditTransaction, BudgetSummary, MilestoneBudgetBreakdown, ProjectBudget,
    Transaction, TransactionEvent,
};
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
pub struct AuditPackQuery {
    #[serde(default)]
    pub include_voided: bool,
    pub status: Option<String>,
}

#[derive(Serialize)]
pub struct MilestoneBudgetBreakdownResponse {
    pub milestone_id: Uuid,
    pub title: String,
    pub sequence_order: i32,
    pub allocated_budget: Option<String>,
    pub verified_paid: String,
    pub pending_amount: String,
    pub disputed_amount: String,
    pub remaining_budget: Option<String>,
}

#[derive(Serialize)]
pub struct BudgetSummaryResponse {
    pub currency: String,
    pub planned_budget: String,
    pub verified_paid: String,
    pub pending_amount: String,
    pub disputed_amount: String,
    pub remaining_budget: String,
    pub percent_funded: f64,
    pub verified_count: usize,
    pub pending_count: usize,
    pub disputed_count: usize,
    pub voided_count: usize,
    pub milestones: Vec<MilestoneBudgetBreakdownResponse>,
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

fn money_text(money: &Money) -> String {
    Money::format_minor_units(money.minor_units)
}

impl From<MilestoneBudgetBreakdown> for MilestoneBudgetBreakdownResponse {
    fn from(milestone: MilestoneBudgetBreakdown) -> Self {
        MilestoneBudgetBreakdownResponse {
            milestone_id: milestone.milestone_id.0,
            title: milestone.title,
            sequence_order: milestone.sequence_order,
            allocated_budget: milestone.allocated_budget.map(|money| money_text(&money)),
            verified_paid: money_text(&milestone.verified_paid),
            pending_amount: money_text(&milestone.pending_amount),
            disputed_amount: money_text(&milestone.disputed_amount),
            remaining_budget: milestone.remaining_budget.map(|money| money_text(&money)),
        }
    }
}

impl From<BudgetSummary> for BudgetSummaryResponse {
    fn from(summary: BudgetSummary) -> Self {
        BudgetSummaryResponse {
            currency: summary.currency.as_str().to_owned(),
            planned_budget: money_text(&summary.planned_budget),
            verified_paid: money_text(&summary.verified_paid),
            pending_amount: money_text(&summary.pending_amount),
            disputed_amount: money_text(&summary.disputed_amount),
            remaining_budget: money_text(&summary.remaining_budget),
            percent_funded: summary.percent_funded,
            verified_count: summary.verified_count,
            pending_count: summary.pending_count,
            disputed_count: summary.disputed_count,
            voided_count: summary.voided_count,
            milestones: Vec::new(),
        }
    }
}

impl From<ProjectBudget> for BudgetSummaryResponse {
    fn from(budget: ProjectBudget) -> Self {
        let mut response = BudgetSummaryResponse::from(budget.summary);
        response.milestones = budget.milestones.into_iter().map(Into::into).collect();
        response
    }
}

#[derive(Serialize)]
pub struct AuditTransactionResponse {
    pub transaction: TransactionResponse,
    pub events: Vec<TransactionEventResponse>,
    pub created_by_name: String,
    pub acknowledged_by_name: Option<String>,
}

#[derive(Serialize)]
pub struct AuditPackResponse {
    pub project_name: String,
    pub project_location: Option<String>,
    pub project_status: ProjectStatus,
    pub generated_at: DateTime<Utc>,
    pub requested_by: String,
    pub summary: BudgetSummaryResponse,
    pub transactions: Vec<AuditTransactionResponse>,
}

impl From<AuditTransaction> for AuditTransactionResponse {
    fn from(item: AuditTransaction) -> Self {
        AuditTransactionResponse {
            transaction: item.transaction.into(),
            events: item.events.into_iter().map(Into::into).collect(),
            created_by_name: item.created_by_name,
            acknowledged_by_name: item.acknowledged_by_name,
        }
    }
}

impl From<AuditPack> for AuditPackResponse {
    fn from(pack: AuditPack) -> Self {
        let mut summary = BudgetSummaryResponse::from(pack.summary);
        summary.milestones = pack.milestones.into_iter().map(Into::into).collect();
        AuditPackResponse {
            project_name: pack.project_name,
            project_location: pack.project_location,
            project_status: pack.project_status,
            generated_at: pack.generated_at,
            requested_by: pack.requested_by,
            summary,
            transactions: pack.transactions.into_iter().map(Into::into).collect(),
        }
    }
}
