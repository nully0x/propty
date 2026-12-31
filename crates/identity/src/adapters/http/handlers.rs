use std::sync::Arc;

use axum::Extension;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use propty_core::{AppError, InvitationId, Role, WorkspaceId};

use crate::domain::Scope;

use crate::adapters::http::CookieOptions;
use crate::adapters::http::dto::*;
use crate::adapters::http::extractors::{
    CurrentUser, Json, Path, Rejection, cleared_cookie, scope_type, session_cookie,
};
use crate::ports::inbound::{Accept, IdentityUseCases, Invite, Login, Register, SignedIn};

type Identity = Arc<dyn IdentityUseCases>;

fn parse_role(text: &str, field: &str) -> Result<Role, AppError> {
    text.parse().map_err(|_| {
        AppError::validation(
            field,
            "one of workspace_admin, developer, client, property_manager, tenant",
        )
    })
}

fn signed_in(status: StatusCode, signed: SignedIn, cookies: &CookieOptions) -> Response {
    let max_age = (signed.expires_at - chrono::Utc::now())
        .num_seconds()
        .max(0);
    let cookie = session_cookie(&signed.token, max_age, cookies);
    (
        status,
        [(header::SET_COOKIE, cookie)],
        Json(SessionResponse::from(signed)),
    )
        .into_response()
}

pub async fn register(
    State(identity): State<Identity>,
    Extension(cookies): Extension<CookieOptions>,
    Json(request): Json<RegisterRequest>,
) -> Result<Response, Rejection> {
    let starting_role = parse_role(&request.starting_role, "starting_role")?;
    let signed = identity
        .register(Register {
            email: request.email,
            password: request.password,
            full_name: request.full_name,
            workspace_name: request.workspace_name,
            starting_role,
        })
        .await?;
    Ok(signed_in(StatusCode::CREATED, signed, &cookies))
}

pub async fn login(
    State(identity): State<Identity>,
    Extension(cookies): Extension<CookieOptions>,
    Json(request): Json<LoginRequest>,
) -> Result<Response, Rejection> {
    let signed = identity
        .login(Login {
            email: request.email,
            password: request.password,
        })
        .await?;
    Ok(signed_in(StatusCode::OK, signed, &cookies))
}

pub async fn logout(
    current: CurrentUser,
    State(identity): State<Identity>,
    Extension(cookies): Extension<CookieOptions>,
) -> Result<Response, Rejection> {
    identity.logout(current.session_id).await?;
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, cleared_cookie(&cookies))],
    )
        .into_response())
}

pub async fn me(
    current: CurrentUser,
    State(identity): State<Identity>,
) -> Result<Json<ContextResponse>, Rejection> {
    let context = identity.current_context(current.user.id).await?;
    Ok(Json(context.into()))
}

pub async fn create_invitation(
    current: CurrentUser,
    State(identity): State<Identity>,
    Path(workspace): Path<uuid::Uuid>,
    Json(request): Json<CreateInvitationRequest>,
) -> Result<(StatusCode, Json<CreatedInvitationResponse>), Rejection> {
    let role = parse_role(&request.role, "role")?;
    let scope = Scope {
        scope_type: scope_type(&request.scope_type)?,
        scope_id: request.scope_id.map(propty_core::ScopeId),
    };
    let created = identity
        .create_invitation(
            current.user.id,
            WorkspaceId(workspace),
            Invite {
                email: request.email,
                role,
                scope,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(created.into())))
}

pub async fn list_invitations(
    current: CurrentUser,
    State(identity): State<Identity>,
    Path(workspace): Path<uuid::Uuid>,
) -> Result<Json<Vec<InvitationResponse>>, Rejection> {
    let invitations = identity
        .list_invitations(current.user.id, WorkspaceId(workspace))
        .await?;
    Ok(Json(invitations.into_iter().map(Into::into).collect()))
}

pub async fn revoke_invitation(
    current: CurrentUser,
    State(identity): State<Identity>,
    Path((workspace, invitation)): Path<(uuid::Uuid, uuid::Uuid)>,
) -> Result<StatusCode, Rejection> {
    identity
        .revoke_invitation(
            current.user.id,
            WorkspaceId(workspace),
            InvitationId(invitation),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn accept_invitation(
    State(identity): State<Identity>,
    Extension(cookies): Extension<CookieOptions>,
    current: Result<CurrentUser, Rejection>,
    Json(request): Json<AcceptRequest>,
) -> Result<Response, Rejection> {
    // An existing account may only accept through its own session; a new
    // email needs none.
    let caller = match current {
        Ok(current) => Some(current.user.id),
        Err(Rejection(AppError::Unauthorized)) => None,
        Err(other) => return Err(other),
    };
    let signed = identity
        .accept_invitation(
            caller,
            Accept {
                token: request.token,
                password: request.password,
                full_name: request.full_name,
            },
        )
        .await?;
    Ok(signed_in(StatusCode::OK, signed, &cookies))
}
