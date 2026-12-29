use std::sync::Arc;

use anyhow::anyhow;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use propty_core::{AppError, UserId};
use propty_http::token_from;

use crate::ports::outbound::SessionResolver;

use propty_http::Rejection;

/// The user behind a request, resolved through the session port that the
/// composition root put in the request extensions.
pub struct CurrentUser {
    pub user_id: UserId,
}

impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = Rejection;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let sessions = parts
            .extensions
            .get::<Arc<dyn SessionResolver>>()
            .cloned()
            .ok_or_else(|| {
                Rejection(AppError::Internal(anyhow!(
                    "the router carries no session resolver"
                )))
            })?;
        let token = token_from(parts).ok_or(Rejection(AppError::Unauthorized))?;
        let user_id = sessions
            .resolve(&token)
            .await?
            .ok_or(Rejection(AppError::Unauthorized))?;
        Ok(CurrentUser { user_id })
    }
}
