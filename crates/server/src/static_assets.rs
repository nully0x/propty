use std::borrow::Cow;

use axum::http::header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use propty_core::AppError;
use propty_identity::adapters::http::error_response;
use rust_embed::RustEmbed;

// build.rs sets PROPTY_UI_FOLDER.
#[derive(RustEmbed)]
#[folder = "$PROPTY_UI_FOLDER"]
struct Ui;

const INDEX: &str = "index.html";
const HTML: &str = "text/html; charset=utf-8";
const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const REVALIDATE: &str = "no-cache";
const HASHED_ASSETS: &str = "assets/";

pub async fn serve(uri: Uri, method: Method) -> Response {
    respond(uri.path(), method, |path| {
        Ui::get(path).map(|file| file.data)
    })
}

fn respond(
    path: &str,
    method: Method,
    lookup: impl Fn(&str) -> Option<Cow<'static, [u8]>>,
) -> Response {
    let page = match relative_path(path) {
        Some(relative) => {
            let file = if relative.is_empty() { INDEX } else { relative };
            match lookup(file) {
                Some(data) => Some((file, data)),
                // A miss under api/ or assets/ is a real 404, never the entry page.
                None if is_reserved(file) => None,
                None => lookup(INDEX).map(|data| (INDEX, data)),
            }
        }
        None => None,
    };

    match page {
        Some((file, data)) if matches!(method, Method::GET | Method::HEAD) => asset(file, data),
        Some(_) => (
            StatusCode::METHOD_NOT_ALLOWED,
            [(ALLOW, HeaderValue::from_static("GET, HEAD"))],
        )
            .into_response(),
        None => route_not_found(),
    }
}

// Plain names only: rust-embed reads from disk in debug builds.
fn relative_path(path: &str) -> Option<&str> {
    let relative = path.strip_prefix('/')?;
    if relative.is_empty() {
        return Some(relative);
    }
    let is_plain = relative.split('/').all(|segment| {
        !segment.is_empty() && segment != "." && segment != ".." && !segment.contains('\\')
    });
    is_plain.then_some(relative)
}

fn is_reserved(file: &str) -> bool {
    matches!(file.split('/').next(), Some("api" | "assets"))
}

fn asset(file: &str, data: Cow<'static, [u8]>) -> Response {
    let content_type = if file == INDEX {
        HeaderValue::from_static(HTML)
    } else {
        let mime = mime_guess::from_path(file)
            .first_raw()
            .unwrap_or("application/octet-stream");
        HeaderValue::from_str(mime).expect("a MIME type is a valid header value")
    };
    let cache_control = if file.starts_with(HASHED_ASSETS) {
        IMMUTABLE
    } else {
        REVALIDATE
    };
    (
        [
            (CONTENT_TYPE, content_type),
            (CACHE_CONTROL, HeaderValue::from_static(cache_control)),
        ],
        data,
    )
        .into_response()
}

// Same body as the API's 404s.
fn route_not_found() -> Response {
    error_response(AppError::NotFound("route".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::http::{HeaderName, StatusCode, header};
    use std::cell::RefCell;

    const INDEX: &[u8] = b"<!doctype html><div id=\"app\"></div>";
    const SCRIPT: &[u8] = b"console.log('propty')";
    const FAVICON: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>";
    const ROUTE_NOT_FOUND: &str = r#"{"error":{"code":"not_found","message":"route not found"}}"#;

    fn built(path: &str) -> Option<Cow<'static, [u8]>> {
        match path {
            "index.html" => Some(Cow::Borrowed(INDEX)),
            "assets/index-abc123.js" => Some(Cow::Borrowed(SCRIPT)),
            "favicon.svg" => Some(Cow::Borrowed(FAVICON)),
            _ => None,
        }
    }

    fn not_built(path: &str) -> Option<Cow<'static, [u8]>> {
        (path == "index.html").then(|| Cow::Borrowed(b"<p>not built</p>".as_slice()))
    }

    fn no_files(_: &str) -> Option<Cow<'static, [u8]>> {
        None
    }

    fn get(path: &str, lookup: fn(&str) -> Option<Cow<'static, [u8]>>) -> Response {
        respond(path, Method::GET, lookup)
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

    async fn body(response: Response) -> Vec<u8> {
        to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response bodies are readable")
            .to_vec()
    }

    async fn assert_route_not_found(response: Response, path: &str) {
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert_eq!(
            header(&response, header::CONTENT_TYPE),
            "application/json",
            "{path}"
        );
        assert_eq!(body(response).await, ROUTE_NOT_FOUND.as_bytes(), "{path}");
    }

    #[test]
    fn relative_path_keeps_plain_paths() {
        let cases = [
            ("/", Some("")),
            ("/index.html", Some("index.html")),
            ("/assets/index-abc123.js", Some("assets/index-abc123.js")),
            ("/settings/profile", Some("settings/profile")),
            ("/a.b/c-d_e.js", Some("a.b/c-d_e.js")),
        ];

        for (path, want) in cases {
            assert_eq!(relative_path(path), want, "{path}");
        }
    }

    #[test]
    fn relative_path_rejects_everything_that_is_not_a_plain_relative_path() {
        let cases = [
            "",
            "index.html",
            "/.",
            "/..",
            "/../x",
            "/a/..",
            "/a/../b",
            "/./a",
            "/a/./b",
            "//a",
            "/a//b",
            "/a/",
            "/a\\..\\b",
        ];

        for path in cases {
            assert_eq!(relative_path(path), None, "{path}");
        }
    }

    #[tokio::test]
    async fn root_and_index_serve_the_entry_page_uncached() {
        for path in ["/", "/index.html"] {
            let response = get(path, built);
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert_eq!(
                header(&response, header::CONTENT_TYPE),
                "text/html; charset=utf-8",
                "{path}"
            );
            assert_eq!(
                header(&response, header::CACHE_CONTROL),
                "no-cache",
                "{path}"
            );
            assert_eq!(body(response).await, INDEX, "{path}");
        }
    }

    #[tokio::test]
    async fn hashed_assets_are_immutable_with_a_mime_type() {
        let response = get("/assets/index-abc123.js", built);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(header(&response, header::CONTENT_TYPE), "text/javascript");
        assert_eq!(
            header(&response, header::CACHE_CONTROL),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(body(response).await, SCRIPT);
    }

    #[tokio::test]
    async fn unhashed_files_are_revalidated_with_a_mime_type() {
        let response = get("/favicon.svg", built);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(header(&response, header::CONTENT_TYPE), "image/svg+xml");
        assert_eq!(header(&response, header::CACHE_CONTROL), "no-cache");
        assert_eq!(body(response).await, FAVICON);
    }

    #[tokio::test]
    async fn client_routes_serve_the_entry_page() {
        for path in ["/settings", "/settings/profile"] {
            let response = get(path, built);
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert_eq!(
                header(&response, header::CONTENT_TYPE),
                "text/html; charset=utf-8",
                "{path}"
            );
            assert_eq!(
                header(&response, header::CACHE_CONTROL),
                "no-cache",
                "{path}"
            );
            assert_eq!(body(response).await, INDEX, "{path}");
        }
    }

    #[tokio::test]
    async fn reserved_prefixes_never_fall_back_to_the_entry_page() {
        for path in [
            "/api",
            "/api/",
            "/api/does-not-exist",
            "/api/v1/identity",
            "/assets",
            "/assets/",
            "/assets/missing-abc123.js",
        ] {
            assert_route_not_found(get(path, built), path).await;
        }
    }

    #[tokio::test]
    async fn non_plain_paths_never_reach_the_asset_store() {
        let asked = RefCell::new(Vec::new());

        for path in [
            "/.",
            "/..",
            "/../Cargo.toml",
            "/../../Cargo.toml",
            "/assets/../../Cargo.toml",
            "/a/..",
            "/./index.html",
            "/a/./b",
            "//a",
            "/a//b",
            "/healthz/",
            "/assets/",
            "/a\\..\\b",
        ] {
            let response = respond(path, Method::GET, |file| {
                asked.borrow_mut().push(file.to_owned());
                built(file)
            });
            assert_route_not_found(response, path).await;
        }

        assert!(
            asked.borrow().is_empty(),
            "no path may reach the store, but it was asked for {:?}",
            asked.borrow()
        );
    }

    #[tokio::test]
    async fn only_get_and_head_serve_pages() {
        let asked = RefCell::new(Vec::new());

        for method in [Method::POST, Method::PUT, Method::DELETE] {
            let response = respond("/settings", method.clone(), |file| {
                asked.borrow_mut().push(file.to_owned());
                built(file)
            });
            assert_eq!(
                response.status(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{method}"
            );
            assert_eq!(header(&response, header::ALLOW), "GET, HEAD", "{method}");
        }

        assert_eq!(
            *asked.borrow(),
            [
                "settings",
                "index.html",
                "settings",
                "index.html",
                "settings",
                "index.html"
            ],
            "the method decision comes after the lookup for the page"
        );

        for method in [Method::GET, Method::HEAD] {
            let response = respond("/settings", method.clone(), built);
            assert_eq!(response.status(), StatusCode::OK, "{method}");
        }
    }

    #[tokio::test]
    async fn writing_to_a_path_without_a_page_is_not_found_not_method_not_allowed() {
        for path in [
            "/api/other",
            "/assets/missing-abc123.js",
            "/healthz/",
            "/../Cargo.toml",
        ] {
            let response = respond(path, Method::POST, built);
            assert_route_not_found(response, path).await;
        }
    }

    #[tokio::test]
    async fn an_unbuilt_ui_serves_the_placeholder_and_keeps_the_404_rules() {
        let response = get("/", not_built);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            header(&response, header::CONTENT_TYPE),
            "text/html; charset=utf-8"
        );
        assert_eq!(header(&response, header::CACHE_CONTROL), "no-cache");
        assert_eq!(body(response).await, b"<p>not built</p>");

        let response = get("/settings", not_built);
        assert_eq!(response.status(), StatusCode::OK);

        for path in [
            "/api/does-not-exist",
            "/assets/missing-abc123.js",
            "/healthz/",
        ] {
            assert_route_not_found(get(path, not_built), path).await;
        }
    }

    #[tokio::test]
    async fn an_asset_store_without_an_entry_page_is_a_not_found() {
        for path in ["/", "/settings", "/assets/index-abc123.js"] {
            assert_route_not_found(get(path, no_files), path).await;
        }
    }
}
