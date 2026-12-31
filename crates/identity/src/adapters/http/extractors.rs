use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::HeaderValue;
use axum::http::request::Parts;
use propty_core::{AppError, ScopeType, SessionId};
use propty_http::SESSION_COOKIE;
use propty_http::token_from;

use crate::adapters::http::CookieOptions;
use crate::domain::UserProfile;
use crate::ports::inbound::IdentityUseCases;

pub use propty_http::{Json, Path, Rejection};

/// The signed-in user behind a request, resolved through the inbound port.
pub struct CurrentUser {
    pub session_id: SessionId,
    pub user: UserProfile,
}

impl FromRequestParts<Arc<dyn IdentityUseCases>> for CurrentUser {
    type Rejection = Rejection;

    async fn from_request_parts(
        parts: &mut Parts,
        identity: &Arc<dyn IdentityUseCases>,
    ) -> Result<Self, Self::Rejection> {
        let token = token_from(parts).ok_or(Rejection(AppError::Unauthorized))?;
        let authenticated = identity
            .resolve_session(&token)
            .await?
            .ok_or(Rejection(AppError::Unauthorized))?;
        Ok(CurrentUser {
            session_id: authenticated.session_id,
            user: authenticated.user,
        })
    }
}

pub fn session_cookie(token: &str, max_age_secs: i64, options: &CookieOptions) -> HeaderValue {
    let secure = if options.secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={token}; HttpOnly; Path=/; SameSite=Lax; Max-Age={max_age_secs}{secure}"
    ))
    .expect("a session cookie is a valid header value")
}

pub fn cleared_cookie(options: &CookieOptions) -> HeaderValue {
    session_cookie("", 0, options)
}

pub fn scope_type(text: &str) -> Result<ScopeType, AppError> {
    text.parse()
        .map_err(|_| AppError::validation("scope_type", "workspace, project, or asset"))
}
