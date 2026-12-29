const INTERNAL_MESSAGE: &str = "internal server error";

/// The error every layer returns. Each variant maps to one HTTP status and
/// one stable code; `Internal` never carries its source to the client.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    Validation(String),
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
    #[error("{0}")]
    PayloadTooLarge(String),
    #[error("internal error")]
    Internal(#[from] anyhow::Error),
}

impl AppError {
    /// The status, code, and message the client sees.
    pub fn parts(&self) -> (u16, &'static str, String) {
        match self {
            AppError::Validation(message) => (400, "bad_request", message.clone()),
            AppError::Unauthorized => (401, "unauthorized", "authentication required".into()),
            AppError::InvalidCredentials => {
                (401, "unauthorized", "invalid email or password".into())
            }
            AppError::Forbidden => (403, "forbidden", "forbidden".into()),
            AppError::NotFound(what) => (404, "not_found", format!("{what} not found")),
            AppError::Conflict(message) => (409, "conflict", message.clone()),
            AppError::PayloadTooLarge(message) => (413, "payload_too_large", message.clone()),
            AppError::Internal(_) => (500, "internal_error", INTERNAL_MESSAGE.into()),
        }
    }

    pub fn validation(field: &str, rule: &str) -> Self {
        AppError::Validation(format!("{field} must be {rule}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    #[test]
    fn each_variant_maps_to_its_status_code_and_body() {
        let cases = [
            (
                AppError::Validation("email must be a valid address".into()),
                400,
                "bad_request",
                "email must be a valid address",
            ),
            (
                AppError::Unauthorized,
                401,
                "unauthorized",
                "authentication required",
            ),
            (
                AppError::InvalidCredentials,
                401,
                "unauthorized",
                "invalid email or password",
            ),
            (AppError::Forbidden, 403, "forbidden", "forbidden"),
            (
                AppError::NotFound("workspace".into()),
                404,
                "not_found",
                "workspace not found",
            ),
            (
                AppError::Conflict("already a member".into()),
                409,
                "conflict",
                "already a member",
            ),
            (
                AppError::PayloadTooLarge("file is above 10 MiB".into()),
                413,
                "payload_too_large",
                "file is above 10 MiB",
            ),
        ];
        for (error, status, code, message) in cases {
            assert_eq!(error.parts(), (status, code, message.to_owned()), "{error}");
        }
    }

    #[test]
    fn internal_errors_carry_the_fixed_message_and_nothing_else() {
        let error = AppError::Internal(anyhow!("query failed: password=hunter2"));
        let parts = error.parts();
        assert_eq!(
            parts,
            (500, "internal_error", "internal server error".into())
        );
        assert!(!format!("{error}").contains("hunter2"), "{error}");
    }

    #[test]
    fn validation_names_the_field_and_the_rule() {
        let error = AppError::validation("slug", "3 to 32 characters");
        assert_eq!(
            error.parts(),
            (400, "bad_request", "slug must be 3 to 32 characters".into())
        );
    }
}
