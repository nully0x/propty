use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

const INTERNAL_MESSAGE: &str = "internal server error";

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    BadRequest(String),
    #[error("authentication required")]
    Unauthorized,
    #[error("invalid email or password")]
    InvalidCredentials,
    #[error("forbidden")]
    Forbidden,
    #[error("{0} not found")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("database error")]
    Database(#[from] sqlx::Error),
    #[error("internal error")]
    Internal(#[from] anyhow::Error),
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ErrorDetail {
    pub code: &'static str,
    pub message: String,
}

impl AppError {
    fn parts(&self) -> (StatusCode, &'static str, String) {
        match self {
            AppError::BadRequest(message) => {
                (StatusCode::BAD_REQUEST, "bad_request", message.clone())
            }
            AppError::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "authentication required".into(),
            ),
            AppError::InvalidCredentials => (
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "invalid email or password".into(),
            ),
            AppError::Forbidden => (StatusCode::FORBIDDEN, "forbidden", "forbidden".into()),
            AppError::NotFound(what) => (
                StatusCode::NOT_FOUND,
                "not_found",
                format!("{what} not found"),
            ),
            AppError::Conflict(message) => (StatusCode::CONFLICT, "conflict", message.clone()),
            AppError::Database(source) => database_parts(source),
            AppError::Internal(_) => internal_parts(),
        }
    }
}

// The client never sees SQL or constraint names.
fn database_parts(error: &sqlx::Error) -> (StatusCode, &'static str, String) {
    match error {
        sqlx::Error::RowNotFound => (
            StatusCode::NOT_FOUND,
            "not_found",
            "record not found".into(),
        ),
        sqlx::Error::Database(db) if db.is_unique_violation() => (
            StatusCode::CONFLICT,
            "conflict",
            "a record with these values already exists".into(),
        ),
        _ => internal_parts(),
    }
}

fn internal_parts() -> (StatusCode, &'static str, String) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        INTERNAL_MESSAGE.into(),
    )
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code, message) = self.parts();
        if status == StatusCode::INTERNAL_SERVER_ERROR {
            tracing::error!(error = ?self, "request failed");
        }
        (
            status,
            Json(ErrorBody {
                error: ErrorDetail { code, message },
            }),
        )
            .into_response()
    }
}

impl From<axum::extract::rejection::JsonRejection> for AppError {
    fn from(rejection: axum::extract::rejection::JsonRejection) -> Self {
        AppError::BadRequest(rejection.body_text())
    }
}

impl From<axum::extract::rejection::PathRejection> for AppError {
    fn from(_: axum::extract::rejection::PathRejection) -> Self {
        AppError::NotFound("route".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_database_url;
    use axum::body::to_bytes;
    use axum::http::header;

    const INTERNAL_BODY: &str =
        r#"{"error":{"code":"internal_error","message":"internal server error"}}"#;

    async fn respond(error: AppError) -> (StatusCode, String, String) {
        let response = error.into_response();
        let status = response.status();
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .expect("every error response has a content type")
            .to_str()
            .expect("the content type is visible ASCII")
            .to_owned();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("error bodies are readable");
        let body = String::from_utf8(body.to_vec()).expect("error bodies are UTF-8");
        (status, content_type, body)
    }

    #[tokio::test]
    async fn each_variant_maps_to_its_status_and_body() {
        let cases = [
            (
                AppError::BadRequest("name is required".into()),
                StatusCode::BAD_REQUEST,
                r#"{"error":{"code":"bad_request","message":"name is required"}}"#,
            ),
            (
                AppError::Unauthorized,
                StatusCode::UNAUTHORIZED,
                r#"{"error":{"code":"unauthorized","message":"authentication required"}}"#,
            ),
            (
                AppError::InvalidCredentials,
                StatusCode::UNAUTHORIZED,
                r#"{"error":{"code":"unauthorized","message":"invalid email or password"}}"#,
            ),
            (
                AppError::Forbidden,
                StatusCode::FORBIDDEN,
                r#"{"error":{"code":"forbidden","message":"forbidden"}}"#,
            ),
            (
                AppError::NotFound("workspace".into()),
                StatusCode::NOT_FOUND,
                r#"{"error":{"code":"not_found","message":"workspace not found"}}"#,
            ),
            (
                AppError::Conflict("email already in use".into()),
                StatusCode::CONFLICT,
                r#"{"error":{"code":"conflict","message":"email already in use"}}"#,
            ),
            (
                AppError::Database(sqlx::Error::RowNotFound),
                StatusCode::NOT_FOUND,
                r#"{"error":{"code":"not_found","message":"record not found"}}"#,
            ),
        ];

        for (error, status, body) in cases {
            let (got_status, content_type, got_body) = respond(error).await;
            assert_eq!(got_status, status, "{body}");
            assert_eq!(content_type, "application/json", "{body}");
            assert_eq!(got_body, body);
        }
    }

    #[tokio::test]
    async fn internal_errors_carry_the_fixed_message_and_nothing_else() {
        let secret = "password=hunter2";
        let cases = [
            AppError::Internal(anyhow::anyhow!("query failed: {secret}")),
            AppError::Internal(anyhow::Error::msg(secret).context("load user")),
            AppError::Database(sqlx::Error::PoolClosed),
            AppError::Database(sqlx::Error::Io(std::io::Error::other(secret))),
        ];

        for error in cases {
            let (status, content_type, body) = respond(error).await;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
            assert_eq!(content_type, "application/json");
            assert_eq!(body, INTERNAL_BODY, "a 500 must not carry the source error");
        }
    }

    #[tokio::test]
    async fn a_unique_violation_from_postgres_is_a_conflict() {
        let Some(url) = test_database_url() else {
            eprintln!("skipped: TEST_DATABASE_URL is not set");
            return;
        };

        let pool = sqlx::PgPool::connect(&url)
            .await
            .expect("connect to the test database");
        sqlx::query("drop table if exists app_error_probe")
            .execute(&pool)
            .await
            .expect("remove a probe table from an earlier run");
        sqlx::query("create table app_error_probe (id integer primary key)")
            .execute(&pool)
            .await
            .expect("create the probe table");

        let probe_insert = || sqlx::query("insert into app_error_probe (id) values (1)");
        probe_insert()
            .execute(&pool)
            .await
            .expect("the first insert");
        let error = probe_insert()
            .execute(&pool)
            .await
            .expect_err("the second insert violates the primary key");

        let (status, _, body) = respond(AppError::from(error)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(
            body,
            r#"{"error":{"code":"conflict","message":"a record with these values already exists"}}"#
        );

        sqlx::query("drop table app_error_probe")
            .execute(&pool)
            .await
            .expect("remove the probe table");
    }
}
