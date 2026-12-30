use std::sync::Arc;

use axum::extract::multipart::Field;
use axum::extract::{FromRequest, Multipart, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use propty_core::{
    AppError, Currency, LedgerScopeType, MilestoneId, Money, ScopeId, TransactionDirection,
    TransactionId, TransactionStatus,
};
use propty_http::Rejection;
use serde::de::DeserializeOwned;
use tokio_stream::StreamExt;
use uuid::Uuid;

use crate::adapters::http::dto::*;
use crate::adapters::http::extractors::{CurrentUser, Json, Path, Query};
use crate::domain::MAX_FILE_SIZE_BYTES;
use crate::ports::inbound::{
    ExportAuditPack, LedgerUseCases, ListTransactions, LogTransaction, ProofUpload,
    ResubmitTransaction,
};
use crate::ports::outbound::AuditFormat;

type Ledger = Arc<dyn LedgerUseCases>;

const JSON_BODY_LIMIT: usize = 1024 * 1024;
const JSON_PART_LIMIT: usize = 64 * 1024;
pub(crate) const PROOF_BODY_LIMIT: usize = MAX_FILE_SIZE_BYTES + 128 * 1024;

fn parse_amount(text: &str) -> Result<i64, AppError> {
    Money::parse_minor_units(text).map_err(|error| match error {
        propty_core::MoneyError::OutOfRange => {
            AppError::validation("amount", "at most 9999999999999.99")
        }
        _ => AppError::validation(
            "amount",
            "a decimal amount with at most two fraction digits",
        ),
    })
}

fn parse_currency(text: &str) -> Result<Currency, AppError> {
    text.parse()
        .map_err(|_| AppError::validation("currency", "three uppercase ISO 4217 letters"))
}

const DIRECTIONS: [&str; 3] = ["payment_in", "expense_out", "rent_payment"];
const STATUSES: [&str; 4] = ["pending", "verified", "disputed", "voided"];

fn parse_direction(text: &str) -> Result<TransactionDirection, AppError> {
    text.parse().map_err(|_| {
        AppError::Validation(format!(
            "direction must be one of {}",
            DIRECTIONS.join(", ")
        ))
    })
}

fn parse_status(text: &str) -> Result<TransactionStatus, AppError> {
    text.parse()
        .map_err(|_| AppError::Validation(format!("status must be one of {}", STATUSES.join(", "))))
}

fn is_multipart(request: &Request) -> bool {
    request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("multipart/form-data"))
}

fn multipart_error(error: axum::extract::multipart::MultipartError) -> AppError {
    match error.status() {
        StatusCode::PAYLOAD_TOO_LARGE => AppError::PayloadTooLarge("proof is above 10 MiB".into()),
        StatusCode::BAD_REQUEST => {
            tracing::warn!(reason = %error.body_text(), "a malformed multipart body");
            AppError::validation("request", "a valid multipart body")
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

async fn read_json_body<T: DeserializeOwned>(request: Request) -> Result<T, Rejection> {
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
    serde_json::from_slice(&bytes)
        .map_err(|error| Rejection(AppError::Validation(error.to_string())))
}

async fn read_update_parts<T: DeserializeOwned>(
    request: Request,
    part_name: &str,
) -> Result<(T, Option<ProofUpload>), Rejection> {
    let wrong_shape = || {
        AppError::Validation(format!(
            "request must have one {part_name} part and an optional proof part"
        ))
    };
    let mut multipart = Multipart::from_request(request, &())
        .await
        .map_err(|rejection| Rejection(AppError::Validation(rejection.body_text())))?;
    let mut fields: Option<T> = None;
    let mut proof: Option<ProofUpload> = None;
    while let Some(field) = multipart.next_field().await.map_err(multipart_error)? {
        match field.name() {
            Some(name) if name == part_name && fields.is_none() => {
                let bytes = read_up_to(
                    field,
                    JSON_PART_LIMIT,
                    AppError::validation(part_name, "at most 64 KiB of JSON"),
                )
                .await?;
                let text = std::str::from_utf8(&bytes)
                    .map_err(|_| Rejection(AppError::validation(part_name, "UTF-8 JSON")))?;
                let parsed = serde_json::from_str(text).map_err(|error| {
                    Rejection(AppError::Validation(format!("{part_name}: {error}")))
                })?;
                fields = Some(parsed);
            }
            Some("proof") if proof.is_none() => {
                let (Some(file_name), Some(content_type)) =
                    (field.file_name(), field.content_type())
                else {
                    return Err(AppError::validation("proof", "a file part").into());
                };
                let (file_name, content_type) = (file_name.to_owned(), content_type.to_owned());
                let bytes = read_up_to(
                    field,
                    MAX_FILE_SIZE_BYTES,
                    AppError::PayloadTooLarge("proof is above 10 MiB".into()),
                )
                .await?;
                proof = Some(ProofUpload {
                    file_name,
                    content_type,
                    bytes,
                });
            }
            _ => return Err(wrong_shape().into()),
        }
    }
    let fields = fields.ok_or_else(wrong_shape)?;
    Ok((fields, proof))
}

pub async fn log_transaction(
    current: CurrentUser,
    State(ledger): State<Ledger>,
    Path(project): Path<Uuid>,
    request: Request,
) -> Result<(StatusCode, Json<TransactionResponse>), Rejection> {
    let (dto, proof) = if is_multipart(&request) {
        read_update_parts::<LogTransactionRequest>(request, "transaction").await?
    } else {
        (
            read_json_body::<LogTransactionRequest>(request).await?,
            None,
        )
    };
    let currency = parse_currency(&dto.currency)?;
    let amount = parse_amount(&dto.amount)?;
    let direction = parse_direction(&dto.direction)?;
    let transaction = ledger
        .log_transaction(
            current.user_id,
            LogTransaction {
                scope_type: LedgerScopeType::Project,
                scope_id: ScopeId(project),
                milestone_id: dto.milestone_id.map(MilestoneId),
                amount: Money::new(amount, currency),
                direction,
                payment_reference: dto.payment_reference,
                description: dto.description,
                paid_at: dto.paid_at,
                proof,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(transaction.into())))
}

pub async fn list_transactions(
    current: CurrentUser,
    State(ledger): State<Ledger>,
    Path(project): Path<Uuid>,
    Query(query): Query<ListTransactionsQuery>,
) -> Result<Json<TransactionPageResponse>, Rejection> {
    let status = query.status.as_deref().map(parse_status).transpose()?;
    let direction = query
        .direction
        .as_deref()
        .map(parse_direction)
        .transpose()?;
    let page = ledger
        .list_scope_transactions(
            current.user_id,
            ListTransactions {
                scope_type: LedgerScopeType::Project,
                scope_id: ScopeId(project),
                status,
                milestone_id: query.milestone_id.map(MilestoneId),
                direction,
                limit: query.limit,
                cursor: query.cursor,
            },
        )
        .await?;
    Ok(Json(page.into()))
}

pub async fn get_transaction(
    current: CurrentUser,
    State(ledger): State<Ledger>,
    Path(transaction): Path<Uuid>,
) -> Result<Json<TransactionDetailResponse>, Rejection> {
    let detail = ledger
        .get_transaction(current.user_id, TransactionId(transaction))
        .await?;
    Ok(Json(detail.into()))
}

pub async fn verify_transaction(
    current: CurrentUser,
    State(ledger): State<Ledger>,
    Path(transaction): Path<Uuid>,
) -> Result<Json<TransactionResponse>, Rejection> {
    let verified = ledger
        .verify_transaction(current.user_id, TransactionId(transaction))
        .await?;
    Ok(Json(verified.into()))
}

pub async fn dispute_transaction(
    current: CurrentUser,
    State(ledger): State<Ledger>,
    Path(transaction): Path<Uuid>,
    Json(request): Json<DisputeRequest>,
) -> Result<Json<TransactionResponse>, Rejection> {
    let disputed = ledger
        .dispute_transaction(current.user_id, TransactionId(transaction), request.reason)
        .await?;
    Ok(Json(disputed.into()))
}

pub async fn resubmit_transaction(
    current: CurrentUser,
    State(ledger): State<Ledger>,
    Path(transaction): Path<Uuid>,
    request: Request,
) -> Result<Json<TransactionResponse>, Rejection> {
    let (dto, proof) = if is_multipart(&request) {
        read_update_parts::<ResubmitRequest>(request, "resubmit").await?
    } else {
        (read_json_body::<ResubmitRequest>(request).await?, None)
    };
    let amount = dto.amount.as_deref().map(parse_amount).transpose()?;
    let resubmitted = ledger
        .resubmit_transaction(
            current.user_id,
            TransactionId(transaction),
            ResubmitTransaction {
                amount,
                payment_reference: dto.payment_reference,
                description: dto.description,
                paid_at: dto.paid_at,
                proof,
            },
        )
        .await?;
    Ok(Json(resubmitted.into()))
}

pub async fn void_transaction(
    current: CurrentUser,
    State(ledger): State<Ledger>,
    Path(transaction): Path<Uuid>,
) -> Result<Json<TransactionResponse>, Rejection> {
    let voided = ledger
        .void_transaction(current.user_id, TransactionId(transaction))
        .await?;
    Ok(Json(voided.into()))
}

async fn download_proof(
    current: CurrentUser,
    State(ledger): State<Ledger>,
    Path(transaction): Path<Uuid>,
) -> Result<Response, Rejection> {
    let download = ledger
        .download_proof(current.user_id, TransactionId(transaction))
        .await?;
    let proof = download.proof;
    let disposition = if proof.content_type.starts_with("image/") {
        "inline"
    } else {
        "attachment"
    };
    let content_type = HeaderValue::from_str(&proof.content_type)
        .expect("the stored types are valid header values");
    let disposition = HeaderValue::from_str(&format!(
        "{disposition}; filename=\"{}\"",
        header_file_name(&proof.file_name)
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

pub async fn proof(
    current: CurrentUser,
    State(ledger): State<Ledger>,
    Path(transaction): Path<Uuid>,
) -> Result<Response, Rejection> {
    download_proof(current, State(ledger), Path(transaction)).await
}

pub async fn get_budget_summary(
    current: CurrentUser,
    State(ledger): State<Ledger>,
    Path(project): Path<Uuid>,
) -> Result<Json<BudgetSummaryResponse>, Rejection> {
    let budget = ledger
        .get_project_budget_summary(current.user_id, propty_core::ProjectId(project))
        .await?;
    Ok(Json(budget.into()))
}

pub async fn export_audit_pack(
    current: CurrentUser,
    State(ledger): State<Ledger>,
    Path(project): Path<Uuid>,
    Query(query): Query<AuditExportQuery>,
) -> Result<Response, Rejection> {
    let format = match query.format.as_str() {
        "csv" => AuditFormat::Csv,
        "pdf" => AuditFormat::Pdf,
        _ => return Err(AppError::validation("format", "csv or pdf").into()),
    };
    let status = query.status.as_deref().map(parse_status).transpose()?;
    let exported = ledger
        .export_project_audit_pack(
            current.user_id,
            ExportAuditPack {
                project: propty_core::ProjectId(project),
                format,
                include_voided: query.include_voided,
                status,
            },
        )
        .await?;
    let content_type = HeaderValue::from_str(&exported.content_type)
        .expect("the exporter content types are valid header values");
    let disposition =
        HeaderValue::from_str(&format!("attachment; filename=\"{}\"", exported.filename))
            .expect("the exporter file names are ASCII");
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
        exported.bytes,
    )
        .into_response())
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
