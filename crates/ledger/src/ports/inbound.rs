use async_trait::async_trait;
use chrono::NaiveDate;
use propty_core::{
    AppError, LedgerScopeType, MilestoneId, Money, ProjectId, ScopeId, TransactionDirection,
    TransactionId, TransactionStatus, UserId,
};

use crate::domain::{ProjectBudget, ProofAttachment};
use crate::domain::{Transaction, TransactionEvent};
use crate::ports::outbound::{AuditFormat, ExportedAudit};

#[derive(Clone)]
pub struct ProofUpload {
    pub file_name: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone)]
pub struct LogTransaction {
    pub scope_type: LedgerScopeType,
    pub scope_id: ScopeId,
    pub milestone_id: Option<MilestoneId>,
    pub amount: Money,
    pub direction: TransactionDirection,
    pub payment_reference: String,
    pub description: String,
    pub paid_at: NaiveDate,
    pub proof: Option<ProofUpload>,
}

#[derive(Clone)]
pub struct ResubmitTransaction {
    /// In minor units of the transaction's currency.
    pub amount: Option<i64>,
    pub payment_reference: Option<String>,
    pub description: Option<String>,
    pub paid_at: Option<NaiveDate>,
    pub proof: Option<ProofUpload>,
}

pub struct ListTransactions {
    pub scope_type: LedgerScopeType,
    pub scope_id: ScopeId,
    pub status: Option<TransactionStatus>,
    pub milestone_id: Option<MilestoneId>,
    pub direction: Option<TransactionDirection>,
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

#[derive(Debug)]
pub struct TransactionPage {
    pub items: Vec<Transaction>,
    pub next_cursor: Option<String>,
}

#[derive(Debug)]
pub struct TransactionDetail {
    pub transaction: Transaction,
    pub events: Vec<TransactionEvent>,
}

#[derive(Clone)]
pub struct ExportAuditPack {
    pub project: ProjectId,
    pub format: AuditFormat,
    pub include_voided: bool,
    pub status: Option<TransactionStatus>,
}

#[derive(Debug)]
pub struct ProofDownload {
    pub proof: ProofAttachment,
    pub bytes: Vec<u8>,
}

#[async_trait]
pub trait LedgerUseCases: Send + Sync {
    async fn log_transaction(
        &self,
        caller: UserId,
        request: LogTransaction,
    ) -> Result<Transaction, AppError>;
    async fn verify_transaction(
        &self,
        caller: UserId,
        transaction: TransactionId,
    ) -> Result<Transaction, AppError>;
    async fn dispute_transaction(
        &self,
        caller: UserId,
        transaction: TransactionId,
        reason: String,
    ) -> Result<Transaction, AppError>;
    async fn resubmit_transaction(
        &self,
        caller: UserId,
        transaction: TransactionId,
        request: ResubmitTransaction,
    ) -> Result<Transaction, AppError>;
    async fn void_transaction(
        &self,
        caller: UserId,
        transaction: TransactionId,
    ) -> Result<Transaction, AppError>;
    async fn get_transaction(
        &self,
        caller: UserId,
        transaction: TransactionId,
    ) -> Result<TransactionDetail, AppError>;
    async fn list_scope_transactions(
        &self,
        caller: UserId,
        request: ListTransactions,
    ) -> Result<TransactionPage, AppError>;
    async fn download_proof(
        &self,
        caller: UserId,
        transaction: TransactionId,
    ) -> Result<ProofDownload, AppError>;
    async fn get_project_budget_summary(
        &self,
        caller: UserId,
        project: ProjectId,
    ) -> Result<ProjectBudget, AppError>;
    async fn export_project_audit_pack(
        &self,
        caller: UserId,
        request: ExportAuditPack,
    ) -> Result<ExportedAudit, AppError>;
}
