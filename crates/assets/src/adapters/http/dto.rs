use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{
    AssetSourceType, AssetStatus, AssetType, DocumentCategory, ImportBatchStatus, ImportFormat,
};
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use crate::domain::{Asset, AssetDocument, ImportBatch, expiry_warning};
use crate::ports::inbound::ImportReport;

#[derive(Default, Deserialize)]
pub struct HandoverRequest {
    pub asset_type: Option<String>,
    #[serde(alias = "address")]
    pub location: Option<String>,
    pub size: Option<f64>,
    pub bedrooms: Option<i32>,
    pub bathrooms: Option<i32>,
}

#[derive(Deserialize)]
pub struct CreateExternalRequest {
    pub name: String,
    pub asset_type: String,
    #[serde(alias = "address")]
    pub location: Option<String>,
    pub size: Option<f64>,
    pub bedrooms: Option<i32>,
    pub bathrooms: Option<i32>,
    pub status: Option<String>,
}

#[derive(Deserialize)]
pub struct UpdateAssetRequest {
    pub name: Option<String>,
    pub asset_type: Option<String>,
    #[serde(default, deserialize_with = "present")]
    #[serde(alias = "address")]
    pub location: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub size: Option<Option<f64>>,
    #[serde(default, deserialize_with = "present")]
    pub bedrooms: Option<Option<i32>>,
    #[serde(default, deserialize_with = "present")]
    pub bathrooms: Option<Option<i32>>,
    pub status: Option<String>,
}

#[derive(Deserialize)]
pub struct ListDocumentsQuery {
    pub category: Option<String>,
}

#[derive(Deserialize)]
pub struct UploadDocumentRequest {
    pub title: String,
    pub category: String,
    pub expires_at: Option<NaiveDate>,
    #[serde(default)]
    pub visible_to_tenant: bool,
}

fn present<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

#[derive(Serialize)]
pub struct AssetResponse {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub source_type: AssetSourceType,
    pub source_project_id: Option<Uuid>,
    pub name: String,
    pub asset_type: AssetType,
    pub location: Option<String>,
    pub size: Option<f64>,
    pub bedrooms: Option<i32>,
    pub bathrooms: Option<i32>,
    pub status: AssetStatus,
    pub import_batch_id: Option<Uuid>,
    pub created_by_user_id: Uuid,
    pub handed_over_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<Asset> for AssetResponse {
    fn from(asset: Asset) -> Self {
        AssetResponse {
            id: asset.id.0,
            workspace_id: asset.workspace_id.0,
            source_type: asset.source_type,
            source_project_id: asset.source_project_id.map(|id| id.0),
            name: asset.name,
            asset_type: asset.asset_type,
            location: asset.location,
            size: asset.size,
            bedrooms: asset.bedrooms,
            bathrooms: asset.bathrooms,
            status: asset.status,
            import_batch_id: asset.import_batch_id.map(|id| id.0),
            created_by_user_id: asset.created_by_user_id.0,
            handed_over_at: asset.handed_over_at,
            created_at: asset.created_at,
            updated_at: asset.updated_at,
        }
    }
}

#[derive(Serialize)]
pub struct AssetDocumentResponse {
    pub id: Uuid,
    pub asset_id: Uuid,
    pub title: String,
    pub category: DocumentCategory,
    pub expires_at: Option<NaiveDate>,
    pub expiry_warning: bool,
    pub visible_to_tenant: bool,
    pub file_name: String,
    pub content_type: String,
    pub file_size_bytes: i64,
    pub download_url: String,
    pub uploaded_by_user_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<AssetDocument> for AssetDocumentResponse {
    fn from(document: AssetDocument) -> Self {
        let download_url = format!("/api/v1/assets/documents/{}/download", document.id.0);
        AssetDocumentResponse {
            id: document.id.0,
            asset_id: document.asset_id.0,
            title: document.title,
            category: document.category,
            expires_at: document.expires_at,
            expiry_warning: expiry_warning(document.expires_at, Utc::now().date_naive()),
            visible_to_tenant: document.visible_to_tenant,
            file_name: document.file_name,
            content_type: document.content_type,
            file_size_bytes: document.file_size_bytes,
            download_url,
            uploaded_by_user_id: document.uploaded_by_user_id.0,
            created_at: document.created_at,
            updated_at: document.updated_at,
        }
    }
}

#[derive(Serialize)]
pub struct ProjectAssetResponse {
    pub asset_id: Option<Uuid>,
}

#[derive(Serialize)]
pub struct ImportErrorResponse {
    pub row: usize,
    pub message: String,
}

#[derive(Serialize)]
pub struct ImportBatchResponse {
    pub id: Uuid,
    pub batch_id: Uuid,
    pub workspace_id: Uuid,
    pub uploaded_by_user_id: Uuid,
    pub format: ImportFormat,
    pub original_file_name: String,
    pub file_size_bytes: i64,
    pub total_rows: usize,
    pub valid_count: usize,
    pub failed_count: usize,
    pub status: ImportBatchStatus,
    pub created_at: DateTime<Utc>,
    pub committed_at: Option<DateTime<Utc>>,
    pub download_url: String,
}

impl From<ImportBatch> for ImportBatchResponse {
    fn from(batch: ImportBatch) -> Self {
        ImportBatchResponse {
            id: batch.id.0,
            batch_id: batch.id.0,
            workspace_id: batch.workspace_id.0,
            uploaded_by_user_id: batch.uploaded_by_user_id.0,
            format: batch.format,
            original_file_name: batch.original_file_name,
            file_size_bytes: batch.file_size_bytes,
            total_rows: batch.total_rows,
            valid_count: batch.valid_count,
            failed_count: batch.failed_count,
            status: batch.status,
            created_at: batch.created_at,
            committed_at: batch.committed_at,
            download_url: format!("/api/v1/assets/imports/{}/download", batch.id.0),
        }
    }
}

#[derive(Serialize)]
pub struct ImportReportResponse {
    #[serde(flatten)]
    pub batch: ImportBatchResponse,
    pub errors: Vec<ImportErrorResponse>,
}

impl From<ImportReport> for ImportReportResponse {
    fn from(report: ImportReport) -> Self {
        ImportReportResponse {
            batch: report.batch.into(),
            errors: report
                .errors
                .into_iter()
                .map(|error| ImportErrorResponse {
                    row: error.row,
                    message: error.message,
                })
                .collect(),
        }
    }
}

#[derive(Deserialize)]
pub struct CommitImportQuery {
    #[serde(default)]
    pub skip_invalid: bool,
}
