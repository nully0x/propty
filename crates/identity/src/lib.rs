use axum::Router;
use propty_core::AppState;

// Mounted at /api/v1/identity.
pub fn router() -> Router<AppState> {
    Router::new()
}
