use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{
    AppError, AssetDocumentId, AssetId, DocumentCategory, ImportBatchId, ProjectId, ProjectStatus,
    Role, UserId, WorkspaceId,
};
pub use propty_storage::StoragePort;

use crate::domain::{Asset, AssetDocument, ImportBatch};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceAccess {
    Admin,
    Scoped {
        roles: Vec<Role>,
        asset_ids: Vec<AssetId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectAccess {
    pub admin: bool,
    pub roles: Vec<Role>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetAccess {
    pub admin: bool,
    pub roles: Vec<Role>,
}

/// How the caller reaches a workspace, project, or asset. The composition
/// root fills this from identity's scoped memberships.
#[async_trait]
pub trait SessionResolver: Send + Sync {
    async fn resolve(&self, token: &str) -> Result<Option<UserId>, AppError>;
}

#[async_trait]
pub trait WorkspaceAccessPort: Send + Sync {
    async fn workspace_access(
        &self,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Option<WorkspaceAccess>, AppError>;
    async fn project_access(
        &self,
        workspace: WorkspaceId,
        project: ProjectId,
        user: UserId,
    ) -> Result<Option<ProjectAccess>, AppError>;
    async fn asset_access(
        &self,
        workspace: WorkspaceId,
        asset: AssetId,
        user: UserId,
    ) -> Result<Option<AssetAccess>, AppError>;
}

#[derive(Debug, Clone)]
pub struct ProjectHandoverData {
    pub workspace_id: WorkspaceId,
    pub name: String,
    pub location: Option<String>,
    pub status: ProjectStatus,
    pub client_user_ids: Vec<UserId>,
}

#[async_trait]
pub trait ProjectHandoverPort: Send + Sync {
    async fn project_for_handover(
        &self,
        project: ProjectId,
    ) -> Result<Option<ProjectHandoverData>, AppError>;
}

#[async_trait]
pub trait MembershipGrantPort: Send + Sync {
    async fn grant_asset_client(
        &self,
        workspace: WorkspaceId,
        asset: AssetId,
        user: UserId,
    ) -> Result<(), AppError>;
}

#[async_trait]
pub trait AssetRepository: Send + Sync {
    async fn create_asset(&mut self, asset: &Asset) -> Result<(), AppError>;
    async fn find_asset(&mut self, id: AssetId) -> Result<Option<Asset>, AppError>;
    async fn find_asset_by_source_project(
        &mut self,
        project: ProjectId,
    ) -> Result<Option<Asset>, AppError>;
    async fn list_workspace_assets(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<Asset>, AppError>;
    async fn list_assets_by_ids(
        &mut self,
        workspace: WorkspaceId,
        ids: &[AssetId],
    ) -> Result<Vec<Asset>, AppError>;
    async fn update_asset(&mut self, asset: &Asset) -> Result<(), AppError>;
}

#[async_trait]
pub trait DocumentRepository: Send + Sync {
    async fn create_document(&mut self, document: &AssetDocument) -> Result<(), AppError>;
    async fn find_document(
        &mut self,
        id: AssetDocumentId,
    ) -> Result<Option<AssetDocument>, AppError>;
    async fn list_asset_documents(
        &mut self,
        asset: AssetId,
        category: Option<DocumentCategory>,
    ) -> Result<Vec<AssetDocument>, AppError>;
    async fn delete_document(&mut self, id: AssetDocumentId) -> Result<(), AppError>;
}

#[async_trait]
pub trait ImportBatchRepository: Send + Sync {
    async fn create_import_batch(&mut self, batch: &ImportBatch) -> Result<(), AppError>;
    async fn find_import_batch(
        &mut self,
        id: ImportBatchId,
    ) -> Result<Option<ImportBatch>, AppError>;
    async fn list_import_batches(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<ImportBatch>, AppError>;
    async fn mark_import_committed(
        &mut self,
        id: ImportBatchId,
        at: DateTime<Utc>,
    ) -> Result<(), AppError>;
    async fn mark_import_failed(&mut self, id: ImportBatchId) -> Result<(), AppError>;
}

#[async_trait]
pub trait Transactor: Send + Sync {
    async fn begin(&self) -> Result<Box<dyn Transaction>, AppError>;
}

#[async_trait]
pub trait Transaction: AssetRepository + DocumentRepository + ImportBatchRepository + Send {
    async fn commit(self: Box<Self>) -> Result<(), AppError>;
}
