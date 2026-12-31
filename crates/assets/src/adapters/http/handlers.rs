use std::sync::Arc;

use axum::extract::multipart::Field;
use axum::extract::{Multipart, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::NaiveDate;
use propty_core::{
    AppError, AssetDocumentId, AssetId, AssetStatus, AssetType, DocumentCategory, ImportBatchId,
    ProjectId, WorkspaceId,
};
use propty_http::Rejection;
use serde::de::DeserializeOwned;
use tokio_stream::StreamExt;
use uuid::Uuid;

use crate::adapters::http::dto::*;
use crate::adapters::http::extractors::{CurrentUser, Json, Path, Query};
use crate::domain::{MAX_FILE_SIZE_BYTES, check_document_file};
use crate::ports::inbound::{
    AssetsUseCases, CommitImport, CreateExternalAsset, DocumentUpload, DryRunImport,
    HandoverProject, UpdateAsset, UploadDocument,
};

type Assets = Arc<dyn AssetsUseCases>;

const JSON_BODY_LIMIT: usize = 1024 * 1024;
const JSON_PART_LIMIT: usize = 64 * 1024;
const FIELD_LIMIT: usize = 4096;
pub(crate) const DOCUMENT_BODY_LIMIT: usize = MAX_FILE_SIZE_BYTES + 128 * 1024;
const MAX_IMPORT_FILE_BYTES: usize = 10 * 1024 * 1024;
pub(crate) const IMPORT_BODY_LIMIT: usize = MAX_IMPORT_FILE_BYTES + 128 * 1024;

fn parse_asset_type(text: &str) -> Result<AssetType, AppError> {
    text.parse().map_err(|_| {
        AppError::Validation(format!(
            "asset_type must be one of {}",
            AssetType::ALL
                .iter()
                .map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })
}

fn parse_asset_status(text: &str) -> Result<AssetStatus, AppError> {
    text.parse().map_err(|_| {
        AppError::Validation(format!(
            "status must be one of {}",
            AssetStatus::ALL
                .iter()
                .map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })
}

fn parse_category(text: &str) -> Result<DocumentCategory, AppError> {
    text.parse().map_err(|_| {
        AppError::Validation(format!(
            "category must be one of {}",
            DocumentCategory::ALL
                .iter()
                .map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })
}

async fn read_json_body<T: DeserializeOwned + Default>(request: Request) -> Result<T, Rejection> {
    let mut stream = request.into_body().into_data_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk =
            chunk.map_err(|error| Rejection(AppError::Internal(anyhow::Error::new(error))))?;
        if bytes.len() + chunk.len() > JSON_BODY_LIMIT {
            return Err(AppError::PayloadTooLarge("the request body is above 1 MiB".into()).into());
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.iter().all(|byte| byte.is_ascii_whitespace()) {
        return Ok(T::default());
    }
    serde_json::from_slice(&bytes)
        .map_err(|error| Rejection(AppError::Validation(error.to_string())))
}

pub async fn handover_project(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(project): Path<Uuid>,
    request: Request,
) -> Result<(StatusCode, Json<AssetResponse>), Rejection> {
    let request: HandoverRequest = read_json_body(request).await?;
    let asset_type = match request.asset_type.as_deref() {
        Some(text) => parse_asset_type(text)?,
        None => AssetType::Residential,
    };
    let asset = assets
        .handover_project(
            current.user_id,
            HandoverProject {
                project: ProjectId(project),
                asset_type,
                location: request.location,
                size: request.size,
                bedrooms: request.bedrooms,
                bathrooms: request.bathrooms,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(asset.into())))
}

pub async fn create_external_asset(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(workspace): Path<Uuid>,
    Json(request): Json<CreateExternalRequest>,
) -> Result<(StatusCode, Json<AssetResponse>), Rejection> {
    let asset_type = parse_asset_type(&request.asset_type)?;
    let status = match request.status.as_deref() {
        Some(text) => Some(parse_asset_status(text)?),
        None => None,
    };
    let asset = assets
        .create_external_asset(
            current.user_id,
            CreateExternalAsset {
                workspace: WorkspaceId(workspace),
                name: request.name,
                asset_type,
                location: request.location,
                size: request.size,
                bedrooms: request.bedrooms,
                bathrooms: request.bathrooms,
                status,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(asset.into())))
}

pub async fn list_assets(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(workspace): Path<Uuid>,
) -> Result<Json<Vec<AssetResponse>>, Rejection> {
    let list = assets
        .list_accessible_assets(current.user_id, WorkspaceId(workspace))
        .await?;
    Ok(Json(list.into_iter().map(Into::into).collect()))
}

pub async fn get_project_asset(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(project): Path<Uuid>,
) -> Result<Json<ProjectAssetResponse>, Rejection> {
    let asset_id = assets
        .project_asset_id(current.user_id, ProjectId(project))
        .await?;
    Ok(Json(ProjectAssetResponse {
        asset_id: asset_id.map(|id| id.0),
    }))
}

pub async fn get_asset(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(asset): Path<Uuid>,
) -> Result<Json<AssetResponse>, Rejection> {
    let asset = assets.get_asset(current.user_id, AssetId(asset)).await?;
    Ok(Json(asset.into()))
}

pub async fn update_asset(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(asset): Path<Uuid>,
    Json(request): Json<UpdateAssetRequest>,
) -> Result<Json<AssetResponse>, Rejection> {
    let asset_type = request
        .asset_type
        .as_deref()
        .map(parse_asset_type)
        .transpose()?;
    let status = request
        .status
        .as_deref()
        .map(parse_asset_status)
        .transpose()?;
    let asset = assets
        .update_asset(
            current.user_id,
            AssetId(asset),
            UpdateAsset {
                name: request.name,
                asset_type,
                location: request.location,
                size: request.size,
                bedrooms: request.bedrooms,
                bathrooms: request.bathrooms,
                status,
            },
        )
        .await?;
    Ok(Json(asset.into()))
}

pub async fn list_documents(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(asset): Path<Uuid>,
    Query(query): Query<ListDocumentsQuery>,
) -> Result<Json<Vec<AssetDocumentResponse>>, Rejection> {
    let category = query.category.as_deref().map(parse_category).transpose()?;
    let documents = assets
        .list_asset_documents(current.user_id, AssetId(asset), category)
        .await?;
    Ok(Json(documents.into_iter().map(Into::into).collect()))
}

fn multipart_error(error: axum::extract::multipart::MultipartError) -> AppError {
    match error.status() {
        StatusCode::PAYLOAD_TOO_LARGE => AppError::PayloadTooLarge("file is above 25 MiB".into()),
        StatusCode::BAD_REQUEST => {
            tracing::warn!(reason = %error.body_text(), "a malformed multipart body");
            AppError::validation("file", "a file part")
        }
        _ => AppError::Internal(anyhow::Error::new(error)),
    }
}

async fn read_up_to(field: Field<'_>, cap: usize, over: AppError) -> Result<Vec<u8>, Rejection> {
    let mut bytes = Vec::new();
    {
        let mut field = std::pin::pin!(field);
        while let Some(chunk) = field.next().await {
            let chunk = chunk.map_err(multipart_error)?;
            if bytes.len() + chunk.len() > cap {
                return Err(over.into());
            }
            bytes.extend_from_slice(&chunk);
        }
    }
    Ok(bytes)
}

fn parse_bool(text: &str, field: &str) -> Result<bool, AppError> {
    match text {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(AppError::validation(field, "true or false")),
    }
}

pub async fn upload_document(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(asset): Path<Uuid>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<AssetDocumentResponse>), Rejection> {
    let wrong_shape = || {
        AppError::Validation(
            "document must have a document part or fields, and one file part".into(),
        )
    };
    let mut document: Option<UploadDocumentRequest> = None;
    let mut title: Option<String> = None;
    let mut category: Option<String> = None;
    let mut expires_at: Option<String> = None;
    let mut visible: Option<String> = None;
    let mut file: Option<DocumentUpload> = None;

    while let Some(field) = multipart.next_field().await.map_err(multipart_error)? {
        let part = field.name().map(str::to_owned);
        match part.as_deref() {
            Some("document") => {
                if document.is_some() {
                    return Err(wrong_shape().into());
                }
                let bytes = read_up_to(
                    field,
                    JSON_PART_LIMIT,
                    AppError::validation("document", "at most 64 KiB of JSON"),
                )
                .await?;
                let parsed = serde_json::from_slice(&bytes)
                    .map_err(|error| AppError::validation("document", &format!("JSON: {error}")))?;
                document = Some(parsed);
            }
            Some("file") => {
                if file.is_some() {
                    return Err(wrong_shape().into());
                }
                let (Some(file_name), Some(content_type)) =
                    (field.file_name(), field.content_type())
                else {
                    return Err(AppError::validation("file", "a file part").into());
                };
                let (file_name, content_type) = (file_name.to_owned(), content_type.to_owned());
                let bytes = read_up_to(
                    field,
                    MAX_FILE_SIZE_BYTES,
                    AppError::PayloadTooLarge("file is above 25 MiB".into()),
                )
                .await?;
                check_document_file(&content_type, &bytes).map_err(Rejection)?;
                file = Some(DocumentUpload {
                    file_name,
                    content_type,
                    bytes,
                });
            }
            Some(name @ ("title" | "category" | "expires_at" | "visible_to_tenant")) => {
                let bytes = read_up_to(
                    field,
                    FIELD_LIMIT,
                    AppError::validation(name, "at most 4 KiB"),
                )
                .await?;
                let text = String::from_utf8(bytes)
                    .map_err(|_| AppError::validation(name, "UTF-8 text"))?;
                match name {
                    "title" => title = Some(text),
                    "category" => category = Some(text),
                    "expires_at" => expires_at = Some(text),
                    _ => visible = Some(text),
                }
            }
            _ => return Err(wrong_shape().into()),
        }
    }

    let meta = match document {
        Some(meta) => meta,
        None => UploadDocumentRequest {
            title: title.ok_or_else(|| AppError::validation("title", "required"))?,
            category: category.ok_or_else(|| AppError::validation("category", "required"))?,
            expires_at: match expires_at.as_deref() {
                Some("") | None => None,
                Some(text) => Some(
                    text.parse::<NaiveDate>()
                        .map_err(|_| AppError::validation("expires_at", "YYYY-MM-DD"))?,
                ),
            },
            visible_to_tenant: match visible.as_deref() {
                None | Some("") => false,
                Some(text) => parse_bool(text, "visible_to_tenant")?,
            },
        },
    };
    let file = file.ok_or_else(|| AppError::validation("file", "a file part"))?;
    let category = parse_category(&meta.category)?;
    let document = assets
        .upload_document(
            current.user_id,
            UploadDocument {
                asset: AssetId(asset),
                title: meta.title,
                category,
                expires_at: meta.expires_at,
                visible_to_tenant: meta.visible_to_tenant,
                file,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(document.into())))
}

pub async fn delete_document(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(document): Path<Uuid>,
) -> Result<StatusCode, Rejection> {
    assets
        .delete_document(current.user_id, AssetDocumentId(document))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn header_file_name(name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| match c {
            '!'..='~' if c != '"' && c != '\\' => c,
            _ => '_',
        })
        .collect();
    if ascii.is_empty() {
        "download".to_owned()
    } else {
        ascii
    }
}

pub async fn download_document(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(document): Path<Uuid>,
) -> Result<Response, Rejection> {
    let download = assets
        .download_document(current.user_id, AssetDocumentId(document))
        .await?;
    let document = download.document;
    let disposition = if document.content_type.starts_with("image/") {
        "inline"
    } else {
        "attachment"
    };
    let content_type = HeaderValue::from_str(&document.content_type)
        .expect("the stored types are valid header values");
    let disposition = HeaderValue::from_str(&format!(
        "{disposition}; filename=\"{}\"",
        header_file_name(&document.file_name)
    ))
    .expect("an ASCII name in quotes is a valid header value");
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CONTENT_DISPOSITION, disposition),
            (
                header::HeaderName::from_static("x-content-type-options"),
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::HeaderName::from_static("content-security-policy"),
                HeaderValue::from_static("default-src 'none'; sandbox"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-store"),
            ),
        ],
        download.bytes,
    )
        .into_response())
}

fn import_multipart_error(error: axum::extract::multipart::MultipartError) -> AppError {
    match error.status() {
        StatusCode::PAYLOAD_TOO_LARGE => AppError::PayloadTooLarge("file is above 10 MiB".into()),
        StatusCode::BAD_REQUEST => {
            tracing::warn!(reason = %error.body_text(), "a malformed multipart body");
            AppError::validation("file", "a file part")
        }
        _ => AppError::Internal(anyhow::Error::new(error)),
    }
}

async fn read_import_file(field: Field<'_>) -> Result<Vec<u8>, Rejection> {
    let mut bytes = Vec::new();
    {
        let mut field = std::pin::pin!(field);
        while let Some(chunk) = field.next().await {
            let chunk = chunk.map_err(import_multipart_error)?;
            if bytes.len() + chunk.len() > MAX_IMPORT_FILE_BYTES {
                return Err(AppError::PayloadTooLarge("file is above 10 MiB".into()).into());
            }
            bytes.extend_from_slice(&chunk);
        }
    }
    Ok(bytes)
}

pub async fn import_assets(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(workspace): Path<Uuid>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<ImportReportResponse>), Rejection> {
    let field = multipart
        .next_field()
        .await
        .map_err(import_multipart_error)?
        .ok_or_else(|| AppError::validation("file", "a file part"))?;
    if field.name() != Some("file") {
        return Err(AppError::validation("file", "a file part named file").into());
    }
    let Some(file_name) = field.file_name().map(str::to_owned) else {
        return Err(AppError::validation("file", "a file part").into());
    };
    let content_type = field.content_type().map(str::to_owned);
    let bytes = read_import_file(field).await?;
    if multipart
        .next_field()
        .await
        .map_err(import_multipart_error)?
        .is_some()
    {
        return Err(AppError::validation("file", "the only part of the request").into());
    }
    let report = assets
        .dry_run_import(
            current.user_id,
            DryRunImport {
                workspace: WorkspaceId(workspace),
                file_name,
                content_type,
                bytes,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(report.into())))
}

pub async fn commit_import(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path((workspace, batch)): Path<(Uuid, Uuid)>,
    Query(query): Query<CommitImportQuery>,
) -> Result<Json<ImportReportResponse>, Rejection> {
    let report = assets
        .commit_import(
            current.user_id,
            CommitImport {
                workspace: WorkspaceId(workspace),
                batch: ImportBatchId(batch),
                skip_invalid: query.skip_invalid,
            },
        )
        .await?;
    Ok(Json(report.into()))
}

pub async fn list_imports(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(workspace): Path<Uuid>,
) -> Result<Json<Vec<ImportBatchResponse>>, Rejection> {
    let batches = assets
        .list_imports(current.user_id, WorkspaceId(workspace))
        .await?;
    Ok(Json(batches.into_iter().map(Into::into).collect()))
}

pub async fn download_import(
    current: CurrentUser,
    State(assets): State<Assets>,
    Path(batch): Path<Uuid>,
) -> Result<Response, Rejection> {
    let download = assets
        .download_import(current.user_id, ImportBatchId(batch))
        .await?;
    let content_type = if download.batch.format == propty_core::ImportFormat::Csv {
        "text/csv"
    } else {
        "application/json"
    };
    let content_type = HeaderValue::from_static(content_type);
    let disposition = HeaderValue::from_str(&format!(
        "attachment; filename=\"{}\"",
        header_file_name(&download.batch.original_file_name)
    ))
    .expect("an ASCII name in quotes is a valid header value");
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CONTENT_DISPOSITION, disposition),
            (
                header::HeaderName::from_static("x-content-type-options"),
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-store"),
            ),
        ],
        download.bytes,
    )
        .into_response())
}
