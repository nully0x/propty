use std::sync::Arc;

use axum::Router;
use axum::routing::{get, post};

use crate::adapters::http::{CookieOptions, handlers};
use crate::ports::inbound::IdentityUseCases;

/// The routing table for `/api/v1/identity`. Wiring only.
pub fn router(identity: Arc<dyn IdentityUseCases>, cookies: CookieOptions) -> Router {
    Router::new()
        .route("/register", post(handlers::register))
        .route("/login", post(handlers::login))
        .route("/invitations/accept", post(handlers::accept_invitation))
        .route("/logout", post(handlers::logout))
        .route("/me", get(handlers::me))
        .route(
            "/workspaces/{workspace_id}/invitations",
            get(handlers::list_invitations).post(handlers::create_invitation),
        )
        .route(
            "/workspaces/{workspace_id}/invitations/{invitation_id}/revoke",
            post(handlers::revoke_invitation),
        )
        .layer(cookies.layer())
        .with_state(identity)
}
