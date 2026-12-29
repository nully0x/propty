//! The HTTP contract every module's `http` adapter shares: the error body,
//! the `Json`, `Path`, and `Query` extractors whose rejections keep that
//! body, and the session token reader. Wiring only; no module logic.

use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum_extra::extract::CookieJar;
use propty_core::AppError;
use serde::Serialize;
use serde::de::DeserializeOwned;

pub const SESSION_COOKIE: &str = "propty_session";

/// The HTTP form of a rejection; it keeps the error contract and unwraps
/// back into `AppError` for handlers.
pub struct Rejection(pub AppError);

impl From<axum::extract::rejection::JsonRejection> for Rejection {
    fn from(rejection: axum::extract::rejection::JsonRejection) -> Self {
        Rejection(AppError::Validation(rejection.body_text()))
    }
}

impl From<axum::extract::rejection::PathRejection> for Rejection {
    fn from(_: axum::extract::rejection::PathRejection) -> Self {
        // A path argument that does not parse is a route that does not exist.
        Rejection(AppError::NotFound("route".into()))
    }
}

impl From<axum::extract::rejection::QueryRejection> for Rejection {
    fn from(rejection: axum::extract::rejection::QueryRejection) -> Self {
        Rejection(AppError::Validation(rejection.body_text()))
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
        error_response(self.0)
    }
}

/// `axum::Json` for requests and responses. A body that does not parse is a
/// 400 in the error contract.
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
        let inner =
            axum_extra::extract::WithRejection::<axum::extract::Path<T>, Rejection>::from_request_parts(
                parts, state,
            )
            .await?
            .0;
        Ok(Path(inner.0))
    }
}

/// `axum::extract::Query`. A query that does not parse is a 400 in the
/// error contract.
pub struct Query<T>(pub T);

impl<S, T> FromRequestParts<S> for Query<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = Rejection;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let inner =
            axum_extra::extract::WithRejection::<axum::extract::Query<T>, Rejection>::from_request_parts(
                parts, state,
            )
            .await?
            .0;
        Ok(Query(inner.0))
    }
}

/// The session token of a request: a bearer header, or the session cookie.
pub fn token_from(parts: &Parts) -> Option<String> {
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

/// An error in the wire contract. A 500 never carries its cause; that goes
/// to the log.
pub fn error_response(error: AppError) -> Response {
    let (status, code, message) = error.parts();
    if status == StatusCode::INTERNAL_SERVER_ERROR.as_u16() {
        tracing::error!(error = ?error, "request failed");
    }
    let status = StatusCode::from_u16(status).expect("the error table holds valid status codes");
    (
        status,
        axum::Json(ErrorBody {
            error: ErrorDetail { code, message },
        }),
    )
        .into_response()
}

#[derive(Serialize)]
struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Serialize)]
struct ErrorDetail {
    code: &'static str,
    message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::body::to_bytes;
    use axum::http::Request;

    #[tokio::test]
    async fn every_status_renders_the_same_error_body() {
        for (error, status, body) in [
            (
                AppError::validation("limit", "1 to 100"),
                StatusCode::BAD_REQUEST,
                r#"{"error":{"code":"bad_request","message":"limit must be 1 to 100"}}"#,
            ),
            (
                AppError::Forbidden,
                StatusCode::FORBIDDEN,
                r#"{"error":{"code":"forbidden","message":"forbidden"}}"#,
            ),
            (
                AppError::PayloadTooLarge("file is above 10 MiB".into()),
                StatusCode::PAYLOAD_TOO_LARGE,
                r#"{"error":{"code":"payload_too_large","message":"file is above 10 MiB"}}"#,
            ),
            (
                AppError::Internal(anyhow::anyhow!("select * from secrets")),
                StatusCode::INTERNAL_SERVER_ERROR,
                r#"{"error":{"code":"internal_error","message":"internal server error"}}"#,
            ),
        ] {
            let response = error_response(error);
            assert_eq!(response.status(), status);
            let headers = response.headers().clone();
            assert_eq!(
                headers
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok()),
                Some("application/json")
            );
            let text = to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("a readable body");
            assert_eq!(String::from_utf8(text.to_vec()).expect("UTF-8"), body);
        }
    }

    #[tokio::test]
    async fn the_token_comes_from_the_bearer_header_or_the_cookie() {
        let token = |value: &str| {
            Request::builder()
                .header(header::AUTHORIZATION, value)
                .body(Body::empty())
                .expect("a request")
        };
        let parts = |request: Request<Body>| request.into_parts().0;

        assert_eq!(token_from(&parts(token("Bearer abc"))), Some("abc".into()));
        assert_eq!(
            token_from(&parts(token("Bearer   abc  "))),
            Some("abc".into())
        );
        assert_eq!(token_from(&parts(token("Bearer"))), None);
        assert_eq!(token_from(&parts(token("Bearer "))), None);
        assert_eq!(token_from(&parts(token("Token abc"))), None);
        assert_eq!(token_from(&parts(token("Bearer a b"))), Some("a b".into()));

        let cookie = Request::builder()
            .header(header::COOKIE, "other=1; propty_session=xyz; third=2")
            .body(Body::empty())
            .expect("a request");
        assert_eq!(token_from(&parts(cookie)), Some("xyz".into()));

        let both = Request::builder()
            .header(header::COOKIE, "propty_session=cookie")
            .header(header::AUTHORIZATION, "Bearer header")
            .body(Body::empty())
            .expect("a request");
        assert_eq!(
            token_from(&parts(both)),
            Some("header".into()),
            "the header wins over the cookie"
        );

        let none = Request::builder().body(Body::empty()).expect("a request");
        assert_eq!(token_from(&parts(none)), None);
    }
}
