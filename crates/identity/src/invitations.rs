use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use chrono::{DateTime, Duration, Utc};
use propty_core::extract::{Json, Path};
use propty_core::{AppError, AppState};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::{CurrentUser, new_token, token_hash, validate_email};
use crate::workspaces::{Role, require_developer};

const INVITATION_TTL: Duration = Duration::days(7);

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Serialize)]
#[sqlx(type_name = "invitation_status", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum InvitationStatus {
    Pending,
    Accepted,
    Revoked,
}

#[derive(sqlx::FromRow, Serialize)]
pub struct Invitation {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub email: String,
    pub role: Role,
    pub status: InvitationStatus,
    pub expires_at: DateTime<Utc>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub accepted_at: Option<DateTime<Utc>>,
    pub accepted_by: Option<Uuid>,
}

#[derive(Deserialize)]
pub struct CreateInvitationRequest {
    pub email: String,
    pub role: Role,
}

#[derive(Serialize)]
pub struct InvitationWithToken {
    #[serde(flatten)]
    pub invitation: Invitation,
    pub token: String,
}

#[derive(Deserialize)]
pub struct AcceptRequest {
    pub token: String,
}

#[derive(Serialize)]
pub struct Accepted {
    pub workspace_id: Uuid,
    pub role: Role,
}

pub async fn create(
    current: CurrentUser,
    State(state): State<AppState>,
    Path(workspace): Path<Uuid>,
    Json(request): Json<CreateInvitationRequest>,
) -> Result<(StatusCode, Json<InvitationWithToken>), AppError> {
    let email = validate_email(&request.email)?;
    require_developer(&state.db, workspace, current.user.id).await?;

    let member: Option<Uuid> = sqlx::query_scalar(
        "select m.user_id from memberships m join users u on u.id = m.user_id
         where m.workspace_id = $1 and u.email = $2",
    )
    .bind(workspace)
    .bind(&email)
    .fetch_optional(&state.db)
    .await?;
    if member.is_some() {
        return Err(AppError::Conflict("already a member".into()));
    }
    let pending: bool = sqlx::query_scalar(
        "select exists (select 1 from invitations where workspace_id = $1 and email = $2 and status = 'pending')",
    )
    .bind(workspace)
    .bind(&email)
    .fetch_one(&state.db)
    .await?;
    if pending {
        return Err(AppError::Conflict("invitation already pending".into()));
    }

    let token = new_token();
    let invitation = Invitation {
        id: Uuid::new_v4(),
        workspace_id: workspace,
        email,
        role: request.role,
        status: InvitationStatus::Pending,
        expires_at: Utc::now() + INVITATION_TTL,
        created_by: current.user.id,
        created_at: Utc::now(),
        accepted_at: None,
        accepted_by: None,
    };
    sqlx::query(
        "insert into invitations (id, workspace_id, email, role, token_hash, status, expires_at, created_by, created_at)
         values ($1, $2, $3, $4, $5, 'pending', $6, $7, $8)",
    )
    .bind(invitation.id)
    .bind(invitation.workspace_id)
    .bind(&invitation.email)
    .bind(invitation.role)
    .bind(token_hash(&token))
    .bind(invitation.expires_at)
    .bind(invitation.created_by)
    .bind(invitation.created_at)
    .execute(&state.db)
    .await?;

    Ok((
        StatusCode::CREATED,
        Json(InvitationWithToken { invitation, token }),
    ))
}

pub async fn list(
    current: CurrentUser,
    State(state): State<AppState>,
    Path(workspace): Path<Uuid>,
) -> Result<Json<Vec<Invitation>>, AppError> {
    require_developer(&state.db, workspace, current.user.id).await?;
    let rows = sqlx::query_as::<_, Invitation>(
        "select id, workspace_id, email, role, status, expires_at, created_by, created_at, accepted_at, accepted_by
         from invitations where workspace_id = $1 and status = 'pending'
         order by created_at, email",
    )
        .bind(workspace)
        .fetch_all(&state.db)
        .await?;
    Ok(Json(rows))
}

pub async fn accept(
    current: CurrentUser,
    State(state): State<AppState>,
    Json(request): Json<AcceptRequest>,
) -> Result<Json<Accepted>, AppError> {
    let mut tx = state.db.begin().await?;
    let invitation = sqlx::query_as::<_, Invitation>(
        "select id, workspace_id, email, role, status, expires_at, created_by, created_at, accepted_at, accepted_by
         from invitations
         where token_hash = $1 and status = 'pending' and expires_at > now()
         for update",
    )
        .bind(token_hash(&request.token))
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| AppError::NotFound("invitation".into()))?;

    if invitation.email != current.user.email {
        return Err(AppError::Forbidden);
    }
    let member: bool = sqlx::query_scalar(
        "select exists (select 1 from memberships where workspace_id = $1 and user_id = $2)",
    )
    .bind(invitation.workspace_id)
    .bind(current.user.id)
    .fetch_one(&mut *tx)
    .await?;
    if member {
        return Err(AppError::Conflict("already a member".into()));
    }

    let accepted = sqlx::query(
        "update invitations set status = 'accepted', accepted_at = now(), accepted_by = $2
         where id = $1 and status = 'pending'",
    )
    .bind(invitation.id)
    .bind(current.user.id)
    .execute(&mut *tx)
    .await?;
    if accepted.rows_affected() != 1 {
        return Err(AppError::NotFound("invitation".into()));
    }
    sqlx::query("insert into memberships (workspace_id, user_id, role) values ($1, $2, $3)")
        .bind(invitation.workspace_id)
        .bind(current.user.id)
        .bind(invitation.role)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(Json(Accepted {
        workspace_id: invitation.workspace_id,
        role: invitation.role,
    }))
}

pub async fn revoke(
    current: CurrentUser,
    State(state): State<AppState>,
    Path(invitation): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    let workspace: Uuid = sqlx::query_scalar("select workspace_id from invitations where id = $1")
        .bind(invitation)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("invitation".into()))?;
    require_developer(&state.db, workspace, current.user.id).await?;

    let revoked = sqlx::query(
        "update invitations set status = 'revoked' where id = $1 and status = 'pending'",
    )
    .bind(invitation)
    .execute(&state.db)
    .await?;
    if revoked.rows_affected() != 1 {
        return Err(AppError::NotFound("invitation".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/workspaces/{id}/invitations", get(list).post(create))
        .route("/invitations/accept", post(accept))
        .route("/invitations/{id}", delete(revoke))
}
