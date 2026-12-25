use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use propty_core::{AppError, Role, ScopeType};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::{Invitation, UserProfile};
use crate::ports::inbound::{Context, CreatedInvitation, MembershipView, SignedIn};

#[derive(Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    pub full_name: String,
    pub workspace_name: String,
    pub starting_role: String,
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Deserialize)]
pub struct AcceptRequest {
    pub token: String,
    pub password: Option<String>,
    pub full_name: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateInvitationRequest {
    pub email: String,
    pub role: String,
    pub scope_type: String,
    pub scope_id: Option<Uuid>,
}

#[derive(Serialize)]
pub struct UserProfileResponse {
    pub id: Uuid,
    pub email: String,
    pub full_name: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct MembershipResponse {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub workspace_name: String,
    pub workspace_slug: String,
    pub role: Role,
    pub scope_type: ScopeType,
    pub scope_id: Option<Uuid>,
}

#[derive(Serialize)]
pub struct SessionResponse {
    pub token: String,
    pub expires_at: DateTime<Utc>,
    pub user: UserProfileResponse,
    pub memberships: Vec<MembershipResponse>,
}

#[derive(Serialize)]
pub struct ContextResponse {
    pub user: UserProfileResponse,
    pub memberships: Vec<MembershipResponse>,
}

#[derive(Serialize)]
pub struct InvitationResponse {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub email: String,
    pub role: Role,
    pub scope_type: ScopeType,
    pub scope_id: Option<Uuid>,
    pub status: String,
    pub expires_at: DateTime<Utc>,
    pub invited_by: Uuid,
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct CreatedInvitationResponse {
    #[serde(flatten)]
    pub invitation: InvitationResponse,
    pub token: String,
}

#[derive(Serialize)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Serialize)]
pub struct ErrorDetail {
    pub code: &'static str,
    pub message: String,
}

impl From<UserProfile> for UserProfileResponse {
    fn from(user: UserProfile) -> Self {
        UserProfileResponse {
            id: user.id.0,
            email: user.email,
            full_name: user.full_name,
            created_at: user.created_at,
        }
    }
}

impl From<MembershipView> for MembershipResponse {
    fn from(view: MembershipView) -> Self {
        MembershipResponse {
            id: view.membership_id.0,
            workspace_id: view.workspace.id.0,
            workspace_name: view.workspace.name,
            workspace_slug: view.workspace.slug,
            role: view.role,
            scope_type: view.scope.scope_type,
            scope_id: view.scope.scope_id.map(|id| id.0),
        }
    }
}

impl From<SignedIn> for SessionResponse {
    fn from(signed: SignedIn) -> Self {
        SessionResponse {
            token: signed.token,
            expires_at: signed.expires_at,
            user: signed.user.into(),
            memberships: signed.memberships.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Context> for ContextResponse {
    fn from(context: Context) -> Self {
        ContextResponse {
            user: context.user.into(),
            memberships: context.memberships.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Invitation> for InvitationResponse {
    fn from(invitation: Invitation) -> Self {
        InvitationResponse {
            id: invitation.id.0,
            workspace_id: invitation.workspace_id.0,
            email: invitation.email,
            role: invitation.role,
            scope_type: invitation.scope.scope_type,
            scope_id: invitation.scope.scope_id.map(|id| id.0),
            status: match invitation.status {
                crate::domain::InvitationStatus::Pending => "pending",
                crate::domain::InvitationStatus::Accepted => "accepted",
                crate::domain::InvitationStatus::Revoked => "revoked",
            }
            .to_owned(),
            expires_at: invitation.expires_at,
            invited_by: invitation.invited_by.0,
            created_at: invitation.created_at,
        }
    }
}

impl From<CreatedInvitation> for CreatedInvitationResponse {
    fn from(created: CreatedInvitation) -> Self {
        CreatedInvitationResponse {
            invitation: created.invitation.into(),
            token: created.token,
        }
    }
}

/// An error in the wire contract. A 500 never carries its cause; that goes
/// to the log.
pub fn error_response(error: AppError) -> Response {
    let (status, code, message) = error.parts();
    if status == StatusCode::INTERNAL_SERVER_ERROR.as_u16() {
        tracing::error!(error = ?error, "request failed");
    }
    let status = StatusCode::from_u16(status).expect("the error table holds valid status codes");
    (
        status,
        Json(ErrorBody {
            error: ErrorDetail { code, message },
        }),
    )
        .into_response()
}
