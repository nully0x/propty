mod access;
mod config;
mod state;
mod static_assets;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::routing::get;
use axum::{Json, Router};
use clap::Parser;
use propty_assets::AssetsService;
use propty_assets::adapters::http::router as assets_router;
use propty_assets::adapters::postgres::Postgres as AssetStore;
use propty_assets::ports::inbound::AssetDirectory;
use propty_identity::IdentityService;
use propty_identity::adapters::crypto::{ArgonHasher, RandomTokens};
use propty_identity::adapters::http::{CookieOptions, router as identity_router};
use propty_identity::adapters::postgres::Postgres as IdentityStore;
use propty_ledger::LedgerService;
use propty_ledger::adapters::http::router as ledger_router;
use propty_ledger::adapters::notify::LogNotifications;
use propty_ledger::adapters::postgres::Postgres as LedgerStore;
use propty_projects::ProjectDirectory;
use propty_projects::ProjectsService;
use propty_projects::adapters::http::router as projects_router;
use propty_projects::adapters::postgres::Postgres as ProjectStore;
use propty_projects::ports::outbound::StoragePort;
use propty_storage::{LocalDisk, S3, S3Settings};
use serde::Serialize;
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

use crate::access::{
    IdentityAccess, ProjectDirectoryBridge, ProjectHandoverBridge, ProjectScopeDirectory,
};
use crate::config::{Config, StorageSettings, load_env_file};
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
    let storage_settings = config.storage_settings()?;
    let db = connect(&config.database_url, config.db_max_connections).await?;
    tracing::info!(migrations = MIGRATOR.iter().count(), "database ready");

    // Adapters go into the services, the services into the state, and the
    // state into the router. Nothing else in this crate knows a concrete type.
    let scope_directory = Arc::new(ProjectScopeDirectory::default());
    let identity = Arc::new(IdentityService::new(
        Arc::new(IdentityStore::new(db.clone())),
        Arc::new(ArgonHasher),
        Arc::new(RandomTokens),
        scope_directory.clone(),
    ));
    let access = Arc::new(IdentityAccess(identity.clone()));
    let storage: Arc<dyn StoragePort> = match storage_settings {
        StorageSettings::Local { dir } => Arc::new(LocalDisk::new(dir)),
        StorageSettings::S3 {
            endpoint,
            bucket,
            region,
            access_key,
            secret_key,
        } => Arc::new(
            S3::connect(S3Settings {
                endpoint,
                bucket,
                region,
                access_key,
                secret_key,
            })
            .await?,
        ),
    };
    tracing::info!(backend = ?config.storage_backend, "storage ready");
    let projects_service = Arc::new(ProjectsService::new(
        Arc::new(ProjectStore::new(db.clone())),
        access,
        storage.clone(),
    ));
    let project_directory: Arc<dyn ProjectDirectory> = projects_service.clone();
    scope_directory.set(project_directory.clone());
    let projects: Arc<dyn propty_projects::ProjectsUseCases> = projects_service;
    let ledger = Arc::new(LedgerService::new(
        Arc::new(LedgerStore::new(db.clone())),
        Arc::new(IdentityAccess(identity.clone())),
        Arc::new(ProjectDirectoryBridge(project_directory.clone())),
        storage.clone(),
        Arc::new(LogNotifications),
    ));
    let assets_service = Arc::new(AssetsService::new(
        Arc::new(AssetStore::new(db)),
        Arc::new(IdentityAccess(identity.clone())),
        Arc::new(ProjectHandoverBridge {
            directory: project_directory,
            identity: identity.clone(),
        }),
        Arc::new(IdentityAccess(identity.clone())),
        storage,
    ));
    let asset_directory: Arc<dyn AssetDirectory> = assets_service.clone();
    scope_directory.set_assets(asset_directory);
    let assets: Arc<dyn propty_assets::AssetsUseCases> = assets_service;
    let app = router(
        AppState {
            identity,
            projects,
            ledger,
            assets,
        },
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
    // The session port the projects handlers use is identity's own resolver.
    let project_sessions: Arc<dyn propty_projects::ports::outbound::SessionResolver> =
        Arc::new(IdentityAccess(state.identity.clone()));
    let ledger_sessions: Arc<dyn propty_ledger::ports::outbound::SessionResolver> =
        Arc::new(IdentityAccess(state.identity.clone()));
    let asset_sessions: Arc<dyn propty_assets::ports::outbound::SessionResolver> =
        Arc::new(IdentityAccess(state.identity.clone()));
    Router::new()
        .route("/api/v1/health", get(health))
        .nest(
            "/api/v1/identity",
            identity_router(state.identity.clone(), cookies),
        )
        .nest(
            "/api/v1/projects",
            projects_router(state.projects.clone(), project_sessions),
        )
        .nest(
            "/api/v1/ledger",
            ledger_router(state.ledger.clone(), ledger_sessions),
        )
        .nest(
            "/api/v1/assets",
            assets_router(state.assets.clone(), asset_sessions),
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
    use axum::http::{HeaderMap, HeaderName, Request, StatusCode, header};
    use axum::response::Response;
    use propty_identity::adapters::crypto::{ArgonHasher, RandomTokens};
    use propty_identity::in_memory::InMemory;
    use propty_projects::in_memory::InMemory as ProjectMemory;
    use propty_storage::LocalDisk;
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;

    const ROUTE_NOT_FOUND: &str = r#"{"error":{"code":"not_found","message":"route not found"}}"#;

    /// The real services over the in-memory repositories; the routing tests
    /// do not touch the database. Uploads go to `folder`.
    fn state_in(folder: std::path::PathBuf) -> AppState {
        let scope_directory = Arc::new(ProjectScopeDirectory::default());
        let identity: Arc<dyn propty_identity::IdentityUseCases> = Arc::new(IdentityService::new(
            Arc::new(InMemory::default()),
            Arc::new(ArgonHasher),
            Arc::new(RandomTokens),
            scope_directory.clone(),
        ));
        let projects_service = Arc::new(ProjectsService::new(
            Arc::new(ProjectMemory::default()),
            Arc::new(IdentityAccess(identity.clone())),
            Arc::new(LocalDisk::new(folder.clone())),
        ));
        let directory: Arc<dyn propty_projects::ProjectDirectory> = projects_service.clone();
        scope_directory.set(directory.clone());
        let projects: Arc<dyn propty_projects::ProjectsUseCases> = projects_service;
        let ledger: Arc<dyn propty_ledger::LedgerUseCases> = Arc::new(LedgerService::new(
            Arc::new(propty_ledger::in_memory::InMemory::default()),
            Arc::new(IdentityAccess(identity.clone())),
            Arc::new(ProjectDirectoryBridge(directory.clone())),
            Arc::new(LocalDisk::new(folder.clone())),
            Arc::new(LogNotifications),
        ));
        let assets_service = Arc::new(AssetsService::new(
            Arc::new(propty_assets::in_memory::InMemory::default()),
            Arc::new(IdentityAccess(identity.clone())),
            Arc::new(ProjectHandoverBridge {
                directory,
                identity: identity.clone(),
            }),
            Arc::new(IdentityAccess(identity.clone())),
            Arc::new(LocalDisk::new(folder)),
        ));
        let asset_directory: Arc<dyn AssetDirectory> = assets_service.clone();
        scope_directory.set_assets(asset_directory);
        let assets: Arc<dyn propty_assets::AssetsUseCases> = assets_service;
        AppState {
            identity,
            projects,
            ledger,
            assets,
        }
    }

    fn state() -> AppState {
        state_in(std::env::temp_dir().join(format!(
            "propty-server-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("the clock")
                .as_nanos()
        )))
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

    fn cookie_of(headers: &HeaderMap) -> String {
        let set_cookie = headers
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .expect("a set-cookie header");
        set_cookie
            .split(';')
            .next()
            .expect("a cookie attribute")
            .to_owned()
    }

    async fn call(
        app: &Router,
        method: &str,
        uri: &str,
        cookie: Option<&str>,
        content_type: Option<&str>,
        body: Vec<u8>,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        if let Some(content_type) = content_type {
            request = request.header(header::CONTENT_TYPE, content_type);
        }
        let response = app
            .clone()
            .oneshot(request.body(Body::from(body)).expect("a test request"))
            .await
            .expect("the router serves the request");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("a readable body");
        (status, headers, bytes.to_vec())
    }

    async fn json_call(
        app: &Router,
        method: &str,
        uri: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, HeaderMap, Value) {
        let body = body
            .map(|value| value.to_string().into_bytes())
            .unwrap_or_default();
        let (status, headers, bytes) =
            call(app, method, uri, cookie, Some("application/json"), body).await;
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, headers, value)
    }

    fn field(value: &Value, name: &str) -> String {
        value[name].as_str().expect(name).to_owned()
    }

    #[tokio::test]
    async fn the_ledger_routes_are_mounted() {
        let response = send(
            "GET",
            "/api/v1/ledger/transactions/00000000-0000-4000-8000-000000000000",
        )
        .await;
        assert_json(
            response,
            StatusCode::UNAUTHORIZED,
            r#"{"error":{"code":"unauthorized","message":"authentication required"}}"#,
            "/api/v1/ledger/transactions/{id}",
        )
        .await;
    }

    #[tokio::test]
    async fn the_projects_routes_are_mounted() {
        let response = send(
            "GET",
            "/api/v1/projects/00000000-0000-4000-8000-000000000000",
        )
        .await;
        assert_json(
            response,
            StatusCode::UNAUTHORIZED,
            r#"{"error":{"code":"unauthorized","message":"authentication required"}}"#,
            "/api/v1/projects/{id}",
        )
        .await;
        let response = send(
            "GET",
            "/api/v1/projects/workspaces/00000000-0000-4000-8000-000000000000",
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    /// The seam between the two modules: a session identity issues is a
    /// session projects accepts, and the roles identity holds for a member
    /// are the roles projects enforces. The bridge is the real one.
    #[tokio::test]
    async fn the_identity_bridge_carries_sessions_and_roles_into_projects() {
        let folder = std::env::temp_dir().join(format!(
            "propty-server-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("the clock")
                .as_nanos()
        ));
        let app = router(state_in(folder.clone()), CookieOptions { secure: false });
        let register = |email: &str, role: &str| {
            serde_json::json!({
                "email": email, "password": "correct horse battery staple",
                "full_name": "Test User", "workspace_name": "Acme Homes", "starting_role": role
            })
        };

        let (status, headers, dev) = json_call(
            &app,
            "POST",
            "/api/v1/identity/register",
            None,
            Some(register("dev@example.com", "developer")),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{dev}");
        let dev_cookie = cookie_of(&headers);
        let workspace = field(&dev["memberships"][0], "workspace_id");

        let project_body = serde_json::json!({
            "name": "Lekki Villa", "planned_budget": "1250000.00", "currency": "NGN",
            "start_date": "2026-01-15", "target_completion_date": "2026-12-15"
        });
        let (status, _, project) = json_call(
            &app,
            "POST",
            &format!("/api/v1/projects/workspaces/{workspace}"),
            Some(&dev_cookie),
            Some(project_body.clone()),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::CREATED,
            "the session cookie signs the developer in: {project}"
        );
        let project_id = field(&project, "id");

        let (status, _, created) = json_call(
            &app,
            "POST",
            &format!("/api/v1/identity/workspaces/{workspace}/invitations"),
            Some(&dev_cookie),
            Some(serde_json::json!({ "email": "client@example.com", "role": "client", "scope_type": "project", "scope_id": project_id })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        let (status, headers, accepted) = json_call(
            &app,
            "POST",
            "/api/v1/identity/invitations/accept",
            None,
            Some(serde_json::json!({ "token": field(&created, "token"), "password": "correct horse battery staple", "full_name": "Client" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{accepted}");
        let client_cookie = cookie_of(&headers);

        let (status, _, refused) = json_call(
            &app,
            "POST",
            &format!("/api/v1/projects/workspaces/{workspace}"),
            Some(&client_cookie),
            Some(project_body.clone()),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "an invited client cannot create another project in the owner's workspace: {refused}"
        );
        let (status, _, updated) = json_call(
            &app,
            "PATCH",
            &format!("/api/v1/projects/{project_id}"),
            Some(&client_cookie),
            Some(serde_json::json!({ "planned_budget": "950000.00", "status": "in_progress" })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "the project-scoped client edits the project: {updated}"
        );
        assert_eq!(updated["planned_budget"], "950000.00");
        assert_eq!(updated["status"], "in_progress");
        let (status, _, listed) = json_call(
            &app,
            "GET",
            &format!("/api/v1/projects/workspaces/{workspace}"),
            Some(&client_cookie),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "and the client reads: {listed}");
        assert_eq!(listed.as_array().expect("an array").len(), 1);
        let (status, _, refused) = json_call(
            &app,
            "POST",
            &format!("/api/v1/projects/{project_id}/updates"),
            Some(&client_cookie),
            Some(serde_json::json!({ "title": "x", "body": "y" })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "the client cannot post site progress: {refused}"
        );

        let (status, headers, _) = json_call(
            &app,
            "POST",
            "/api/v1/identity/register",
            None,
            Some(register("stranger@example.com", "developer")),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let stranger_cookie = cookie_of(&headers);
        let (status, _, response) = json_call(
            &app,
            "GET",
            &format!("/api/v1/projects/workspaces/{workspace}"),
            Some(&stranger_cookie),
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "a session without a membership is a non-member: {response}"
        );
        assert_eq!(response["error"]["message"], "workspace not found");

        let (status, _, update) = json_call(
            &app,
            "POST",
            &format!("/api/v1/projects/{project_id}/updates"),
            Some(&dev_cookie),
            Some(serde_json::json!({ "title": "Week 1", "body": "Cleared the site." })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{update}");

        let png: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
        let mut body =
            b"--propty\r\nContent-Disposition: form-data; name=\"file\"; filename=\"site.png\"\r\nContent-Type: image/png\r\n\r\n"
                .to_vec();
        body.extend_from_slice(png);
        body.extend_from_slice(b"\r\n--propty--\r\n");
        let (status, _, media) = call(
            &app,
            "POST",
            &format!(
                "/api/v1/projects/{project_id}/updates/{}/media",
                field(&update, "id")
            ),
            Some(&dev_cookie),
            Some("multipart/form-data; boundary=propty"),
            body,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let media: Value = serde_json::from_slice(&media).expect("the attachment");
        let media_id = field(&media, "id");
        assert_eq!(
            std::fs::read(folder.join(&media_id)).expect("the file is on disk"),
            png,
            "the local disk adapter writes under the configured folder"
        );

        let (status, headers, bytes) = call(
            &app,
            "GET",
            &format!("/api/v1/projects/media/{media_id}/download"),
            Some(&client_cookie),
            None,
            Vec::new(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "the client downloads the photo");
        assert_eq!(bytes, png);
        assert_eq!(
            headers
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("image/png")
        );
        std::fs::remove_dir_all(&folder).expect("the test removes its folder");
    }
}
