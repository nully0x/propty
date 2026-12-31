use async_trait::async_trait;
use chrono::NaiveDate;
use propty_core::{
    AppError, AssetDocumentId, AssetId, AssetStatus, AssetType, DocumentCategory, ImportBatchId,
    ProjectId, UserId, WorkspaceId,
};

use crate::domain::{Asset, AssetDocument, ImportBatch, ImportRowError};

pub struct HandoverProject {
    pub project: ProjectId,
    pub asset_type: AssetType,
    pub location: Option<String>,
    pub size: Option<f64>,
    pub bedrooms: Option<i32>,
    pub bathrooms: Option<i32>,
}

pub struct CreateExternalAsset {
    pub workspace: WorkspaceId,
    pub name: String,
    pub asset_type: AssetType,
    pub location: Option<String>,
    pub size: Option<f64>,
    pub bedrooms: Option<i32>,
    pub bathrooms: Option<i32>,
    pub status: Option<AssetStatus>,
}

/// Every field is a change; `None` leaves the field as it is. A nullable
/// field is `Some(None)` to clear it.
pub struct UpdateAsset {
    pub name: Option<String>,
    pub asset_type: Option<AssetType>,
    pub location: Option<Option<String>>,
    pub size: Option<Option<f64>>,
    pub bedrooms: Option<Option<i32>>,
    pub bathrooms: Option<Option<i32>>,
    pub status: Option<AssetStatus>,
}

pub struct DocumentUpload {
    pub file_name: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

pub struct UploadDocument {
    pub asset: AssetId,
    pub title: String,
    pub category: DocumentCategory,
    pub expires_at: Option<NaiveDate>,
    pub visible_to_tenant: bool,
    pub file: DocumentUpload,
}

#[derive(Debug)]
pub struct DocumentDownload {
    pub document: AssetDocument,
    pub bytes: Vec<u8>,
}

pub struct DryRunImport {
    pub workspace: WorkspaceId,
    pub file_name: String,
    pub content_type: Option<String>,
    pub bytes: Vec<u8>,
}

pub struct CommitImport {
    pub workspace: WorkspaceId,
    pub batch: ImportBatchId,
    pub skip_invalid: bool,
}

#[derive(Debug)]
pub struct ImportReport {
    pub batch: ImportBatch,
    pub errors: Vec<ImportRowError>,
}

#[derive(Debug)]
pub struct ImportBatchDownload {
    pub batch: ImportBatch,
    pub bytes: Vec<u8>,
}

/// Narrow lookup for identity's scope directory; no caller check.
#[async_trait]
pub trait AssetDirectory: Send + Sync {
    async fn asset_workspace(&self, asset: AssetId) -> Result<Option<WorkspaceId>, AppError>;
}

#[async_trait]
pub trait AssetsUseCases: Send + Sync {
    async fn handover_project(
        &self,
        caller: UserId,
        request: HandoverProject,
    ) -> Result<Asset, AppError>;
    async fn create_external_asset(
        &self,
        caller: UserId,
        request: CreateExternalAsset,
    ) -> Result<Asset, AppError>;
    async fn get_asset(&self, caller: UserId, asset: AssetId) -> Result<Asset, AppError>;
    async fn list_accessible_assets(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
    ) -> Result<Vec<Asset>, AppError>;
    async fn update_asset(
        &self,
        caller: UserId,
        asset: AssetId,
        request: UpdateAsset,
    ) -> Result<Asset, AppError>;
    async fn upload_document(
        &self,
        caller: UserId,
        request: UploadDocument,
    ) -> Result<AssetDocument, AppError>;
    async fn list_asset_documents(
        &self,
        caller: UserId,
        asset: AssetId,
        category: Option<DocumentCategory>,
    ) -> Result<Vec<AssetDocument>, AppError>;
    async fn delete_document(
        &self,
        caller: UserId,
        document: AssetDocumentId,
    ) -> Result<(), AppError>;
    async fn download_document(
        &self,
        caller: UserId,
        document: AssetDocumentId,
    ) -> Result<DocumentDownload, AppError>;
    /// The asset created from a project, for the project page's handover link.
    async fn project_asset_id(
        &self,
        caller: UserId,
        project: ProjectId,
    ) -> Result<Option<AssetId>, AppError>;
    async fn dry_run_import(
        &self,
        caller: UserId,
        request: DryRunImport,
    ) -> Result<ImportReport, AppError>;
    async fn commit_import(
        &self,
        caller: UserId,
        request: CommitImport,
    ) -> Result<ImportReport, AppError>;
    async fn list_imports(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
    ) -> Result<Vec<ImportBatch>, AppError>;
    async fn download_import(
        &self,
        caller: UserId,
        batch: ImportBatchId,
    ) -> Result<ImportBatchDownload, AppError>;
}
