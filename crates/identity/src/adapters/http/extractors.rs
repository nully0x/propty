use std::sync::Arc;

use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::HeaderValue;
use axum::http::header;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use axum_extra::extract::CookieJar;
use propty_core::{AppError, ScopeType, SessionId};
use serde::{Serialize, de::DeserializeOwned};

use crate::adapters::http::CookieOptions;
use crate::domain::UserProfile;
use crate::ports::inbound::IdentityUseCases;

pub const SESSION_COOKIE: &str = "propty_session";

/// `axum::Json` for requests and responses. A body that does not parse is a
/// 400 in the error contract.
/// The HTTP form of a rejection that `WithRejection` needs; it keeps the error
/// contract and unwraps back into `AppError` for handlers.
pub struct Rejection(pub AppError);

impl From<axum::extract::rejection::JsonRejection> for Rejection {
    fn from(rejection: axum::extract::rejection::JsonRejection) -> Self {
        Rejection(AppError::Validation(rejection.body_text()))
    }
}

impl From<axum::extract::rejection::PathRejection> for Rejection {
    fn from(_: axum::extract::rejection::PathRejection) -> Self {
        Rejection(AppError::NotFound("route".into()))
    }
}

impl From<Rejection> for AppError {
    fn from(rejection: Rejection) -> Self {
        rejection.0
    }
}

impl From<AppError> for Rejection {
    fn from(error: AppError) -> Self {
        Rejection(error)
    }
}

impl IntoResponse for Rejection {
    fn into_response(self) -> Response {
        crate::adapters::http::dto::error_response(self.0)
    }
}

pub struct Json<T>(pub T);

impl<S, T> FromRequest<S> for Json<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = Rejection;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let inner = axum_extra::extract::WithRejection::<axum::Json<T>, Rejection>::from_request(
            req, state,
        )
        .await?
        .0;
        Ok(Json(inner.0))
    }
}

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}

/// `axum::extract::Path`. A path argument that does not parse is a 404 in
/// the error contract.
pub struct Path<T>(pub T);

impl<S, T> FromRequestParts<S> for Path<T>
where
    S: Send + Sync,
    T: DeserializeOwned + Send,
{
    type Rejection = Rejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let inner = axum_extra::extract::WithRejection::<axum::extract::Path<T>, Rejection>::from_request_parts(parts, state)
            .await?
            .0;
        Ok(Path(inner.0))
    }
}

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

fn token_from(parts: &Parts) -> Option<String> {
    let bearer = parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_owned);
    bearer.or_else(|| {
        CookieJar::from_headers(&parts.headers)
            .get(SESSION_COOKIE)
            .map(|c| c.value().to_owned())
    })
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
        .map_err(|_| AppError::validation("scope_type", "workspace or property"))
}
