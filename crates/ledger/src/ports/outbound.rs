use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{
    AppError, LedgerScopeType, MilestoneId, Money, ProjectId, ProjectStatus, Role, ScopeId,
    TransactionDirection, TransactionId, TransactionStatus, UserId, WorkspaceId,
};
pub use propty_storage::StoragePort;

use crate::domain::{Transaction, TransactionEvent};

#[derive(Debug, Clone)]
pub struct ProjectHeader {
    pub name: String,
    pub location: Option<String>,
    pub status: ProjectStatus,
    pub planned_budget: Money,
}

#[derive(Debug, Clone)]
pub struct ProjectMilestone {
    pub id: MilestoneId,
    pub title: String,
    pub sequence_order: i32,
    pub allocated_budget: Option<Money>,
}

#[derive(Debug, Clone)]
pub struct LedgerBucket {
    pub milestone_id: Option<MilestoneId>,
    pub status: TransactionStatus,
    pub total: Money,
    pub count: i64,
}

#[derive(Debug, Clone)]
pub struct ProjectAccess {
    pub admin: bool,
    pub roles: Vec<Role>,
}

#[async_trait]
pub trait WorkspaceAccessPort: Send + Sync {
    /// None when the caller has no membership in the workspace; Some holds
    /// the roles covering this project (a workspace owner carries their
    /// operating role).
    async fn project_access(
        &self,
        workspace: WorkspaceId,
        project: ProjectId,
        user: UserId,
    ) -> Result<Option<ProjectAccess>, AppError>;
    /// A readable name for a user, when the access bridge knows one.
    async fn name_of(&self, _user: UserId) -> Result<Option<String>, AppError> {
        Ok(None)
    }
}

#[async_trait]
pub trait SessionResolver: Send + Sync {
    async fn resolve(&self, token: &str) -> Result<Option<UserId>, AppError>;
}

#[async_trait]
pub trait ProjectLookupPort: Send + Sync {
    async fn project_workspace(&self, project: ProjectId) -> Result<Option<WorkspaceId>, AppError>;
    async fn milestone_in_project(
        &self,
        project: ProjectId,
        milestone: MilestoneId,
    ) -> Result<bool, AppError>;
    async fn project_header(&self, project: ProjectId) -> Result<Option<ProjectHeader>, AppError>;
    async fn project_milestones(
        &self,
        project: ProjectId,
    ) -> Result<Vec<ProjectMilestone>, AppError>;
}

pub struct TransactionQuery {
    pub workspace_id: WorkspaceId,
    pub scope_type: LedgerScopeType,
    pub scope_id: ScopeId,
    pub status: Option<TransactionStatus>,
    pub milestone_id: Option<MilestoneId>,
    pub direction: Option<TransactionDirection>,
    pub before: Option<(DateTime<Utc>, TransactionId)>,
    pub limit: usize,
}

#[async_trait]
pub trait TransactionRepository: Send + Sync {
    async fn create_transaction(
        &mut self,
        transaction: &Transaction,
        event: &TransactionEvent,
    ) -> Result<(), AppError>;
    async fn find_transaction(
        &mut self,
        id: TransactionId,
    ) -> Result<Option<Transaction>, AppError>;
    async fn update_transaction(
        &mut self,
        transaction: &Transaction,
        expected_status: TransactionStatus,
        event: &TransactionEvent,
    ) -> Result<(), AppError>;
    async fn list_transactions(
        &mut self,
        query: &TransactionQuery,
    ) -> Result<Vec<Transaction>, AppError>;
    async fn list_events(
        &mut self,
        transaction: TransactionId,
    ) -> Result<Vec<TransactionEvent>, AppError>;
    /// One grouped query: sums and counts by milestone and status.
    async fn aggregate_scope(
        &mut self,
        workspace_id: WorkspaceId,
        scope_type: LedgerScopeType,
        scope_id: ScopeId,
    ) -> Result<Vec<LedgerBucket>, AppError>;
    async fn events_for_transactions(
        &mut self,
        transactions: &[TransactionId],
    ) -> Result<Vec<TransactionEvent>, AppError>;
}

#[async_trait]
pub trait NotificationPort: Send + Sync {
    async fn notify(&self, event: &TransactionEvent) -> Result<(), AppError>;
}

#[async_trait]
pub trait Transactor: Send + Sync {
    async fn begin(&self) -> Result<Box<dyn TransactionContext>, AppError>;
}

#[async_trait]
pub trait TransactionContext: TransactionRepository + Send {
    async fn commit(self: Box<Self>) -> Result<(), AppError>;
}
