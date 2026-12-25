mod dto;
mod extractors;
mod handlers;
mod routes;

use axum::Extension;

pub use dto::error_response;
pub use routes::router;

/// Cookie attributes that depend on the deployment.
#[derive(Clone, Copy)]
pub struct CookieOptions {
    pub secure: bool,
}

impl CookieOptions {
    pub fn layer(self) -> Extension<CookieOptions> {
        Extension(self)
    }
}
