mod auth;
mod invitations;
mod workspaces;

pub use auth::token_hash;

use axum::Router;
use propty_core::AppState;

// Mounted at /api/v1/identity.
pub fn router() -> Router<AppState> {
    Router::new()
        .merge(auth::router())
        .merge(workspaces::router())
        .merge(invitations::router())
}
