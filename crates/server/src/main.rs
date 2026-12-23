mod ui;

use std::net::{IpAddr, SocketAddr};

use axum::routing::get;
use axum::{Json, Router};
use clap::Parser;
use propty_core::AppState;
use serde::Serialize;
use tracing_subscriber::EnvFilter;

// No Debug derive: the database URL carries a password.
#[derive(Parser)]
#[command(
    name = "propty-server",
    about = "Serves the propty API and UI from one binary"
)]
struct Args {
    /// IP address to listen on. 0.0.0.0 reaches every interface.
    #[arg(long, env = "HOST", default_value = "127.0.0.1")]
    host: IpAddr,

    /// Port to listen on.
    #[arg(
        long,
        env = "PORT",
        default_value = "4000",
        value_parser = clap::value_parser!(u16).range(1..)
    )]
    port: u16,

    #[arg(long, env = "DATABASE_URL")]
    database_url: String,

    #[arg(
        long,
        env = "PROPTY_DB_MAX_CONNECTIONS",
        default_value_t = 10,
        value_parser = clap::value_parser!(u32).range(1..)
    )]
    db_max_connections: u32,
}

impl Args {
    fn listen_address(&self) -> SocketAddr {
        SocketAddr::new(self.host, self.port)
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    use anyhow::Context;

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();

    // Migrate before the server accepts traffic.
    let db = propty_core::db::connect(&args.database_url, args.db_max_connections).await?;
    tracing::info!(
        migrations = propty_core::db::MIGRATOR.iter().count(),
        "database ready"
    );

    let address = args.listen_address();
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .with_context(|| format!("listen on {address}"))?;
    tracing::info!(
        listen = %listener.local_addr()?,
        "propty-server listening"
    );
    axum::serve(listener, router(AppState { db })).await?;
    Ok(())
}

fn router(state: AppState) -> Router {
    let api: Router<AppState> = Router::new()
        .route("/health", get(health))
        .nest("/identity", propty_identity::router());
    Router::new()
        .nest("/api/v1", api.with_state(state))
        .fallback(ui::serve)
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
    use clap::{CommandFactory, Parser};
    use propty_core::{AppState, db::DbPool};
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use tower::ServiceExt;

    use crate::{Args, router};

    const ROUTE_NOT_FOUND: &str = r#"{"error":{"code":"not_found","message":"route not found"}}"#;

    // Never connects; routing tests do not touch the database.
    fn state() -> AppState {
        let db = DbPool::connect_lazy("postgres://propty:propty@127.0.0.1:1/propty")
            .expect("the test URL parses");
        AppState { db }
    }

    fn request(method: &str, uri: &str) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .expect("test requests are well-formed")
    }

    async fn send(method: &str, uri: &str) -> Response {
        router(state())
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
    async fn health_rejects_other_methods() {
        let response = send("POST", "/api/v1/health").await;
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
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
        for path in ["/settings", "/settings/profile"] {
            let response = send("GET", path).await;
            assert_entry_page(&response, path);
        }
    }

    #[tokio::test]
    async fn client_routes_reject_non_get_methods() {
        let response = send("POST", "/settings").await;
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
    async fn trailing_slashes_are_not_found() {
        for path in ["/healthz/", "/settings/", "/assets/"] {
            let response = send("GET", path).await;
            assert_json(response, StatusCode::NOT_FOUND, ROUTE_NOT_FOUND, path).await;
        }
    }

    #[tokio::test]
    async fn parent_directory_paths_do_not_reach_the_asset_lookup() {
        for path in [
            "/../Cargo.toml",
            "/../../Cargo.toml",
            "/assets/../../Cargo.toml",
            "/a/..",
            "/./index.html",
        ] {
            let response = send("GET", path).await;
            assert_json(response, StatusCode::NOT_FOUND, ROUTE_NOT_FOUND, path).await;
        }
    }

    fn parse(extra: [&str; 2]) -> Result<Args, clap::Error> {
        Args::try_parse_from([
            "propty-server",
            "--database-url",
            "postgres://x",
            extra[0],
            extra[1],
        ])
    }

    #[test]
    fn host_and_port_form_the_listen_address() {
        let args = Args::try_parse_from([
            "propty-server",
            "--database-url",
            "postgres://x",
            "--host",
            "192.168.100.2",
            "--port",
            "4000",
        ])
        .expect("a valid host and port");
        assert_eq!(
            args.listen_address(),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 100, 2)), 4000)
        );
    }

    #[test]
    fn an_invalid_host_or_port_stops_startup_and_names_the_flag() {
        let cases = [
            ("--host", "localhost"),
            ("--host", ""),
            ("--port", "0"),
            ("--port", "65536"),
            ("--port", "four thousand"),
        ];

        for (flag, value) in cases {
            let result = parse([flag, value]);
            let error = result
                .err()
                .unwrap_or_else(|| panic!("{flag} {value} must be rejected"));
            let message = error.to_string();
            assert!(message.contains(flag), "{flag} {value}: {message}");
        }
    }

    #[test]
    fn the_server_is_private_by_default() {
        let defaults = |id: &str| -> Vec<String> {
            Args::command()
                .get_arguments()
                .find(|argument| argument.get_id() == id)
                .unwrap_or_else(|| panic!("{id} is an argument"))
                .get_default_values()
                .iter()
                .map(|value| value.to_string_lossy().into_owned())
                .collect()
        };

        assert_eq!(
            defaults("host"),
            ["127.0.0.1"],
            "without HOST the server must not accept network connections"
        );
        assert_eq!(defaults("port"), ["4000"]);
    }
}
