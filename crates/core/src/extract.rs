use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use serde::{Serialize, de::DeserializeOwned};

/// `axum::Json` for requests and responses. A body that does not parse is a
/// 400 in the error contract.
pub struct Json<T>(pub T);

impl<S, T> FromRequest<S> for Json<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = crate::AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let inner =
            axum_extra::extract::WithRejection::<axum::Json<T>, crate::AppError>::from_request(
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
    type Rejection = crate::AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let inner =
            axum_extra::extract::WithRejection::<axum::extract::Path<T>, crate::AppError>::from_request_parts(parts, state)
                .await?
                .0;
        Ok(Path(inner.0))
    }
}
