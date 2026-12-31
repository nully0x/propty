use std::sync::Arc;

use axum::extract::FromRequest;
use axum::extract::Request;
use axum::extract::multipart::Field;
use axum::extract::{Multipart, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use propty_core::{
    AppError, Currency, MediaAttachmentId, MilestoneId, MilestoneStatus, Money, ProgressUpdateId,
    ProjectId, ProjectStatus,
};
use propty_http::{Json, Path, Query, Rejection};
use tokio_stream::StreamExt;
use uuid::Uuid;

use crate::adapters::http::dto::*;
use crate::adapters::http::extractors::CurrentUser;
use crate::domain::{MAX_FILE_SIZE_BYTES, MAX_FILES_PER_UPDATE, check_currency, check_file_count};
use crate::ports::inbound::ProjectsUseCases;
use crate::ports::inbound::{
    CreateMilestone, CreateProgressUpdate, CreateProject, MediaUpload, UpdateMilestone,
    UpdateProject,
};

type Projects = Arc<dyn ProjectsUseCases>;

// The multipart framing around one file of the largest allowed size.
pub(crate) const UPLOAD_BODY_LIMIT: usize = MAX_FILE_SIZE_BYTES + 64 * 1024;
// The create route in its multipart form: the files, the JSON part, and the framing.
pub(crate) const CREATE_UPDATE_BODY_LIMIT: usize =
    MAX_FILES_PER_UPDATE * MAX_FILE_SIZE_BYTES + 64 * 1024;
// A JSON body on the create route is never larger than its fields allow.
const JSON_BODY_LIMIT: usize = 1024 * 1024;
const UPDATE_PART_LIMIT: usize = 64 * 1024;
const STATUSES: [&str; 5] = [
    "planning",
    "in_progress",
    "on_hold",
    "completed",
    "archived",
];
const MILESTONE_STATUSES: [&str; 3] = ["not_started", "in_progress", "completed"];

fn money(text: &str, field: &str) -> Result<i64, AppError> {
    Money::parse_minor_units(text).map_err(|error| match error {
        propty_core::MoneyError::OutOfRange => {
            AppError::validation(field, "at most 9999999999999.99")
        }
        _ => AppError::validation(field, "a decimal amount with at most two fraction digits"),
    })
}

fn currency(text: &str) -> Result<Currency, AppError> {
    let parsed = text
        .parse()
        .map_err(|_| AppError::validation("currency", "three uppercase ISO 4217 letters"))?;
    check_currency(&parsed)?;
    Ok(parsed)
}

fn project_status(text: &str) -> Result<ProjectStatus, AppError> {
    text.parse()
        .map_err(|_| AppError::Validation(format!("status must be one of {}", STATUSES.join(", "))))
}

fn milestone_status(text: &str) -> Result<MilestoneStatus, AppError> {
    text.parse().map_err(|_| {
        AppError::Validation(format!(
            "status must be one of {}",
            MILESTONE_STATUSES.join(", ")
        ))
    })
}

pub async fn create_project(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path(workspace): Path<Uuid>,
    Json(request): Json<CreateProjectRequest>,
) -> Result<(StatusCode, Json<ProjectResponse>), Rejection> {
    let currency = currency(&request.currency)?;
    let planned_budget = money(&request.planned_budget, "planned_budget")?;
    let project = projects
        .create_project(
            current.user_id,
            propty_core::WorkspaceId(workspace),
            CreateProject {
                name: request.name,
                description: request.description,
                location: request.location,
                planned_budget: Money::new(planned_budget, currency),
                start_date: request.start_date,
                target_completion_date: request.target_completion_date,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(project.into())))
}

pub async fn list_projects(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path(workspace): Path<Uuid>,
) -> Result<Json<Vec<ProjectResponse>>, Rejection> {
    let summaries = projects
        .list_projects(current.user_id, propty_core::WorkspaceId(workspace))
        .await?;
    Ok(Json(summaries.into_iter().map(Into::into).collect()))
}

pub async fn get_project(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path(project): Path<Uuid>,
) -> Result<Json<ProjectResponse>, Rejection> {
    let summary = projects
        .get_project(current.user_id, ProjectId(project))
        .await?;
    Ok(Json(summary.into()))
}

pub async fn update_project(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path(project): Path<Uuid>,
    Json(request): Json<UpdateProjectRequest>,
) -> Result<Json<ProjectResponse>, Rejection> {
    let planned_budget = match &request.planned_budget {
        Some(text) => Some(money(text, "planned_budget")?),
        None => None,
    };
    let currency = match &request.currency {
        Some(text) => Some(currency(text)?),
        None => None,
    };
    let status = match &request.status {
        Some(text) => Some(project_status(text)?),
        None => None,
    };
    let project = projects
        .update_project(
            current.user_id,
            ProjectId(project),
            UpdateProject {
                name: request.name,
                description: request.description,
                location: request.location,
                planned_budget,
                currency,
                start_date: request.start_date,
                target_completion_date: request.target_completion_date,
                status,
            },
        )
        .await?;
    Ok(Json(project.into()))
}

pub async fn create_milestone(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path(project): Path<Uuid>,
    Json(request): Json<CreateMilestoneRequest>,
) -> Result<(StatusCode, Json<MilestoneResponse>), Rejection> {
    let allocated_budget = match &request.allocated_budget {
        Some(text) => Some(money(text, "allocated_budget")?),
        None => None,
    };
    let milestone = projects
        .create_milestone(
            current.user_id,
            ProjectId(project),
            CreateMilestone {
                title: request.title,
                description: request.description,
                sequence_order: request.sequence_order,
                allocated_budget,
                target_date: request.target_date,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(milestone.into())))
}

pub async fn list_milestones(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path(project): Path<Uuid>,
) -> Result<Json<Vec<MilestoneResponse>>, Rejection> {
    let milestones = projects
        .list_milestones(current.user_id, ProjectId(project))
        .await?;
    Ok(Json(milestones.into_iter().map(Into::into).collect()))
}

pub async fn update_milestone(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path((project, milestone)): Path<(Uuid, Uuid)>,
    Json(request): Json<UpdateMilestoneRequest>,
) -> Result<Json<MilestoneResponse>, Rejection> {
    let allocated_budget = match request.allocated_budget {
        Some(text) => Some(match text {
            Some(text) => Some(money(&text, "allocated_budget")?),
            None => None,
        }),
        None => None,
    };
    let status = match &request.status {
        Some(text) => Some(milestone_status(text)?),
        None => None,
    };
    let milestone = projects
        .update_milestone(
            current.user_id,
            ProjectId(project),
            MilestoneId(milestone),
            UpdateMilestone {
                title: request.title,
                description: request.description,
                sequence_order: request.sequence_order,
                allocated_budget,
                target_date: request.target_date,
                status,
            },
        )
        .await?;
    Ok(Json(milestone.into()))
}

fn is_multipart(request: &Request) -> bool {
    request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("multipart/form-data"))
}

/// The multipart form of the create route: one part named `update` with the
/// JSON body, then any number of parts named `file`.
async fn read_update_parts(
    request: Request,
) -> Result<(CreateProgressUpdateRequest, Vec<MediaUpload>), Rejection> {
    let wrong_shape =
        || AppError::Validation("update must have one update part and file parts".to_owned());
    let mut multipart = Multipart::from_request(request, &())
        .await
        .map_err(|rejection| Rejection(AppError::Validation(rejection.body_text())))?;
    let mut update: Option<CreateProgressUpdateRequest> = None;
    let mut files = Vec::new();
    while let Some(field) = multipart.next_field().await.map_err(multipart_error)? {
        match field.name() {
            Some("update") if update.is_none() => {
                let bytes = read_up_to(
                    field,
                    UPDATE_PART_LIMIT,
                    AppError::validation("update", "at most 64 KiB of JSON"),
                )
                .await?;
                let text = std::str::from_utf8(&bytes)
                    .map_err(|_| Rejection(AppError::validation("update", "UTF-8 JSON")))?;
                let parsed = serde_json::from_str(text).map_err(|error| {
                    Rejection(AppError::validation("update", &format!("JSON: {error}")))
                })?;
                update = Some(parsed);
            }
            Some("file") => {
                let (Some(file_name), Some(content_type)) =
                    (field.file_name(), field.content_type())
                else {
                    return Err(AppError::validation("file", "a file part").into());
                };
                let (file_name, content_type) = (file_name.to_owned(), content_type.to_owned());
                let bytes = read_up_to(
                    field,
                    MAX_FILE_SIZE_BYTES,
                    AppError::PayloadTooLarge("file is above 10 MiB".into()),
                )
                .await?;
                files.push(MediaUpload {
                    file_name,
                    content_type,
                    bytes,
                });
                check_file_count(files.len())?;
            }
            _ => return Err(wrong_shape().into()),
        }
    }
    let update = update.ok_or_else(wrong_shape)?;
    Ok((update, files))
}

/// Reads the JSON body of the create route up to `JSON_BODY_LIMIT`. The
/// route's own body limit is sized for files, so the JSON form is bounded
/// here, by what is read and not by what the request announces.
async fn read_json_body(request: Request) -> Result<CreateProgressUpdateRequest, Rejection> {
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

/// The create route takes JSON alone or the update and its files as multipart.
pub async fn create_progress_update(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path(project): Path<Uuid>,
    request: Request,
) -> Result<(StatusCode, Json<ProgressUpdateResponse>), Rejection> {
    let (request, files) = if is_multipart(&request) {
        read_update_parts(request).await?
    } else {
        (read_json_body(request).await?, Vec::new())
    };
    let item = projects
        .create_progress_update(
            current.user_id,
            ProjectId(project),
            CreateProgressUpdate {
                title: request.title,
                body: request.body,
                milestone_id: request.milestone_id.map(MilestoneId),
                recorded_at: request.recorded_at,
                files,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(item.into())))
}

pub async fn reorder_milestones(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path(project): Path<Uuid>,
    Json(request): Json<ReorderMilestonesRequest>,
) -> Result<Json<Vec<MilestoneResponse>>, Rejection> {
    let milestones = projects
        .reorder_milestones(
            current.user_id,
            ProjectId(project),
            request.milestone_ids.into_iter().map(MilestoneId).collect(),
        )
        .await?;
    Ok(Json(milestones.into_iter().map(Into::into).collect()))
}

pub async fn list_progress_updates(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path(project): Path<Uuid>,
    Query(query): Query<ListUpdatesQuery>,
) -> Result<Json<UpdatePageResponse>, Rejection> {
    let page = projects
        .list_progress_updates(
            current.user_id,
            ProjectId(project),
            query.milestone_id.map(MilestoneId),
            query.limit,
            query.cursor,
        )
        .await?;
    Ok(Json(page.into()))
}

/// A multipart failure keeps axum's own verdict: too large stays 413, a
/// malformed body is a 400 in the error contract, the rest is internal.
fn multipart_error(error: axum::extract::multipart::MultipartError) -> AppError {
    match error.status() {
        StatusCode::PAYLOAD_TOO_LARGE => AppError::PayloadTooLarge("file is above 10 MiB".into()),
        StatusCode::BAD_REQUEST => {
            tracing::warn!(reason = %error.body_text(), "a malformed multipart body");
            AppError::validation("file", "a file part")
        }
        _ => AppError::Internal(anyhow::Error::new(error)),
    }
}

/// Reads one part up to `cap` bytes and answers `over` beyond it, without
/// holding more than that in memory.
async fn read_up_to(field: Field<'_>, cap: usize, over: AppError) -> Result<Vec<u8>, Rejection> {
    let mut bytes = Vec::new();
    {
        // The field holds the parser until it is dropped, so it ends here,
        // before the request is asked for another part.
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

pub async fn attach_media(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path((project, update)): Path<(Uuid, Uuid)>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<MediaResponse>), Rejection> {
    let field = multipart
        .next_field()
        .await
        .map_err(multipart_error)?
        .ok_or_else(|| AppError::validation("file", "a file part"))?;
    let (Some(file_name), Some(content_type)) = (field.file_name(), field.content_type()) else {
        return Err(AppError::validation("file", "a file part").into());
    };
    let (file_name, content_type) = (file_name.to_owned(), content_type.to_owned());
    let bytes = read_up_to(
        field,
        MAX_FILE_SIZE_BYTES,
        AppError::PayloadTooLarge("file is above 10 MiB".into()),
    )
    .await?;
    if multipart
        .next_field()
        .await
        .map_err(multipart_error)?
        .is_some()
    {
        return Err(AppError::validation("file", "the only part of the request").into());
    }

    let media = projects
        .attach_media(
            current.user_id,
            ProjectId(project),
            ProgressUpdateId(update),
            MediaUpload {
                file_name,
                content_type,
                bytes,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(media.into())))
}

pub async fn delete_media(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path(media): Path<Uuid>,
) -> Result<StatusCode, Rejection> {
    projects
        .delete_media(current.user_id, MediaAttachmentId(media))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A header carries visible ASCII only; the stored name keeps the rest.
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

pub async fn download_media(
    current: CurrentUser,
    State(projects): State<Projects>,
    Path(media): Path<Uuid>,
) -> Result<Response, Rejection> {
    let download = projects
        .download_media(current.user_id, MediaAttachmentId(media))
        .await?;
    let attachment = download.attachment;
    let disposition = if attachment.content_type.starts_with("image/") {
        "inline"
    } else {
        "attachment"
    };
    let content_type = HeaderValue::from_str(&attachment.content_type)
        .expect("the stored types are valid header values");
    let disposition = HeaderValue::from_str(&format!(
        "{disposition}; filename=\"{}\"",
        header_file_name(&attachment.file_name)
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
