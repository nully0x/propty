mod config;
mod state;
mod static_assets;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::routing::get;
use axum::{Json, Router};
use clap::Parser;
use propty_identity::IdentityService;
use propty_identity::adapters::crypto::{ArgonHasher, RandomTokens};
use propty_identity::adapters::http::{CookieOptions, router as identity_router};
use propty_identity::adapters::postgres::Postgres;
use serde::Serialize;
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

use crate::config::{Config, load_env_file};
use crate::state::AppState;

/// Every SQL file in `migrations/`, in version order. Relative to this crate.
pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// How long a request waits for a connection before it fails.
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

/// Why the server could not get a ready database.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("the database refused the connection: {0}")]
    Connect(#[from] sqlx::Error),
    #[error("a migration failed: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

/// Connects to Postgres, applies every pending migration, and returns the
/// pool. Call it before binding the listener, so the server never accepts
/// traffic on a schema it was not built for.
pub async fn connect(database_url: &str, max_connections: u32) -> Result<PgPool, ConnectError> {
    let pool = PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect(database_url)
        .await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // First, so RUST_LOG in .env applies to tracing too.
    load_env_file()?;
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = Config::parse();
    let db = connect(&config.database_url, config.db_max_connections).await?;
    tracing::info!(migrations = MIGRATOR.iter().count(), "database ready");

    // Adapters go into the services, the services into the state, and the
    // state into the router. Nothing else in this crate knows a concrete type.
    let identity = Arc::new(IdentityService::new(
        Arc::new(Postgres::new(db)),
        Arc::new(ArgonHasher),
        Arc::new(RandomTokens),
    ));
    let app = router(
        AppState { identity },
        CookieOptions {
            secure: config.cookie_secure,
        },
    );

    let address = config.listen_address();
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .with_context(|| format!("listen on {address}"))?;
    tracing::info!(
        listen = %listener.local_addr()?,
        "propty-server listening"
    );
    axum::serve(listener, app).await?;
    Ok(())
}

/// The API under `/api/v1`, plus the UI for every other path.
fn router(state: AppState, cookies: CookieOptions) -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .nest(
            "/api/v1/identity",
            identity_router(state.identity.clone(), cookies),
        )
        .fallback(static_assets::serve)
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
}

async fn health() -> Json<Health> {
    Json(Health { status: "ok" })
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::{HeaderName, Request, StatusCode, header};
    use axum::response::Response;
    use propty_identity::adapters::crypto::{ArgonHasher, RandomTokens};
    use propty_identity::in_memory::InMemory;
    use tower::ServiceExt;

    use super::*;

    const ROUTE_NOT_FOUND: &str = r#"{"error":{"code":"not_found","message":"route not found"}}"#;

    /// The real identity service over the in-memory repositories; the
    /// routing tests do not touch the database.
    fn state() -> AppState {
        AppState {
            identity: Arc::new(IdentityService::new(
                Arc::new(InMemory::default()),
                Arc::new(ArgonHasher),
                Arc::new(RandomTokens),
            )),
        }
    }

    fn request(method: &str, uri: &str) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .expect("test requests are well-formed")
    }

    async fn send(method: &str, uri: &str) -> Response {
        router(state(), CookieOptions { secure: false })
            .oneshot(request(method, uri))
            .await
            .expect("the router serves every request without an error")
    }

    async fn text(response: Response) -> String {
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response bodies are readable");
        String::from_utf8(bytes.to_vec()).expect("response bodies are UTF-8")
    }

    fn header(response: &Response, name: HeaderName) -> String {
        response
            .headers()
            .get(name)
            .expect("header is present")
            .to_str()
            .expect("header value is visible ASCII")
            .to_owned()
    }

    async fn assert_json(response: Response, status: StatusCode, body: &str, path: &str) {
        assert_eq!(response.status(), status, "{path}");
        assert_eq!(
            header(&response, header::CONTENT_TYPE),
            "application/json",
            "{path}"
        );
        assert_eq!(text(response).await, body, "{path}");
    }

    fn assert_entry_page(response: &Response, path: &str) {
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let content_type = header(response, header::CONTENT_TYPE);
        assert!(
            content_type.starts_with("text/html"),
            "{path}: expected HTML, got {content_type}"
        );
        assert_eq!(
            header(response, header::CACHE_CONTROL),
            "no-cache",
            "{path}"
        );
    }

    #[tokio::test]
    async fn health_answers_ok_as_json() {
        let response = send("GET", "/api/v1/health").await;
        assert_json(
            response,
            StatusCode::OK,
            r#"{"status":"ok"}"#,
            "/api/v1/health",
        )
        .await;
    }

    #[tokio::test]
    async fn the_identity_routes_are_mounted() {
        let response = send("POST", "/api/v1/identity/register").await;
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "an empty body is refused in the error contract"
        );
        assert_eq!(header(&response, header::CONTENT_TYPE), "application/json");
        let response = send("GET", "/api/v1/identity/me").await;
        assert_json(
            response,
            StatusCode::UNAUTHORIZED,
            r#"{"error":{"code":"unauthorized","message":"authentication required"}}"#,
            "/api/v1/identity/me",
        )
        .await;
    }

    #[tokio::test]
    async fn unmatched_api_paths_answer_json_not_the_ui() {
        let paths = [
            "/api",
            "/api/",
            "/api/other",
            "/api/v1",
            "/api/v1/",
            "/api/v1/identity",
            "/api/v1/identity/",
            "/api/v1/identity/anything",
        ];

        for path in paths {
            let response = send("GET", path).await;
            assert_json(response, StatusCode::NOT_FOUND, ROUTE_NOT_FOUND, path).await;
        }
    }

    #[tokio::test]
    async fn posting_to_an_api_path_without_a_page_is_not_found() {
        let response = send("POST", "/api/other").await;
        assert_json(
            response,
            StatusCode::NOT_FOUND,
            ROUTE_NOT_FOUND,
            "POST /api/other",
        )
        .await;
    }

    #[tokio::test]
    async fn root_and_index_serve_the_entry_page_uncached() {
        for path in ["/", "/index.html"] {
            let response = send("GET", path).await;
            assert_entry_page(&response, path);
        }
    }

    #[tokio::test]
    async fn client_routes_serve_the_entry_page() {
        for path in ["/login", "/signup", "/workspaces/abc/invitations"] {
            let response = send("GET", path).await;
            assert_entry_page(&response, path);
        }
    }

    #[tokio::test]
    async fn client_routes_reject_non_get_methods() {
        let response = send("POST", "/login").await;
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(header(&response, header::ALLOW), "GET, HEAD");
    }

    #[tokio::test]
    async fn missing_assets_answer_json_not_found() {
        let response = send("GET", "/assets/missing-abc123.js").await;
        assert_json(
            response,
            StatusCode::NOT_FOUND,
            ROUTE_NOT_FOUND,
            "/assets/missing-abc123.js",
        )
        .await;
    }

    #[tokio::test]
    async fn trailing_slashes_and_parent_paths_are_not_found() {
        for path in [
            "/api/v1/health/",
            "/login/",
            "/assets/",
            "/../Cargo.toml",
            "/./index.html",
        ] {
            let response = send("GET", path).await;
            assert_json(response, StatusCode::NOT_FOUND, ROUTE_NOT_FOUND, path).await;
        }
    }

    #[tokio::test]
    async fn connect_fails_on_an_unreachable_database() {
        // Nothing listens on port 1, so the connection is refused.
        let error = connect("postgres://propty:propty@127.0.0.1:1/propty", 1)
            .await
            .expect_err("port 1 is closed");
        assert!(
            matches!(error, ConnectError::Connect(_)),
            "a refused connection is a Connect error, got {error:?}"
        );
    }

    #[tokio::test]
    async fn connect_records_every_migration_and_is_repeatable() {
        let Some(url) = std::env::var("TEST_DATABASE_URL").ok() else {
            eprintln!("skipped: TEST_DATABASE_URL is not set");
            return;
        };

        let pool = connect(&url, 2).await.expect("connect and migrate");
        let applied: i64 = sqlx::query_scalar("select count(*) from _sqlx_migrations")
            .fetch_one(&pool)
            .await
            .expect("count the applied migrations");
        assert_eq!(
            applied as usize,
            MIGRATOR.iter().count(),
            "every file in migrations/ is recorded as applied"
        );

        connect(&url, 2)
            .await
            .expect("a second startup finds nothing to apply and succeeds");
    }
}
