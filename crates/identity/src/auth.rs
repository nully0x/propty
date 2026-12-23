use std::sync::OnceLock;

use argon2::password_hash::{Error as HashError, PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::Router;
use axum::extract::{FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum_extra::extract::CookieJar;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use propty_core::extract::Json;
use propty_core::{AppError, AppState};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

const SESSION_TTL: Duration = Duration::days(7);
const COOKIE: &str = "propty_session";
const PASSWORD_MIN: usize = 8;
const PASSWORD_MAX: usize = 256;
// Equalizes the cost of a login for an unknown email.
const DECOY_PASSWORD: &str = "decoy for timing";
static DECOY_HASH: OnceLock<String> = OnceLock::new();

#[derive(Debug, Clone, sqlx::FromRow, Serialize)]
pub struct User {
    pub id: Uuid,
    pub email: String,
    pub full_name: String,
    pub created_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct ActiveSession {
    session_id: Uuid,
    #[sqlx(flatten)]
    user: User,
}

/// The signed-in user behind a request.
pub struct CurrentUser {
    pub user: User,
    pub session_id: Uuid,
}

#[derive(Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    pub full_name: String,
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Serialize)]
struct SessionResponse {
    token: String,
    expires_at: DateTime<Utc>,
    user: User,
}

pub fn hash_password(password: &str) -> Result<String, AppError> {
    let hash = hasher()
        .hash_password(password.as_bytes())
        .map_err(anyhow::Error::new)?;
    Ok(hash.to_string())
}

pub fn verify_password(hash: &str, password: &str) -> Result<bool, AppError> {
    match hasher().verify_password(password.as_bytes(), hash) {
        Ok(()) => Ok(true),
        Err(HashError::PasswordInvalid) => Ok(false),
        Err(error) => Err(AppError::Internal(anyhow::Error::new(error))),
    }
}

// OWASP parameters: 19 MiB, 2 iterations, 1 lane.
fn hasher() -> Argon2<'static> {
    let params = Params::new(19_456, 2, 1, None).expect("the constant Argon2 parameters are valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

pub fn new_token() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}

pub fn token_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn validate_email(raw: &str) -> Result<String, AppError> {
    let email = raw.trim().to_lowercase();
    let shape = matches!(email.split_once('@'), Some((local, domain))
        if !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.'));
    let spaced = email.chars().any(char::is_whitespace);
    if !(3..=254).contains(&email.len()) || !shape || spaced {
        return Err(AppError::BadRequest("email must be a valid address".into()));
    }
    Ok(email)
}

pub fn validate_password(raw: &str) -> Result<(), AppError> {
    if !(PASSWORD_MIN..=PASSWORD_MAX).contains(&raw.chars().count()) {
        return Err(AppError::BadRequest(
            "password must be 8 to 256 characters".into(),
        ));
    }
    Ok(())
}

fn validate_full_name(raw: &str) -> Result<String, AppError> {
    let full_name = raw.trim();
    if full_name.is_empty() || full_name.chars().count() > 100 {
        return Err(AppError::BadRequest(
            "full_name must be 1 to 100 characters".into(),
        ));
    }
    Ok(full_name.to_owned())
}

pub async fn register(
    State(state): State<AppState>,
    Json(request): Json<RegisterRequest>,
) -> Result<Response, AppError> {
    let email = validate_email(&request.email)?;
    validate_password(&request.password)?;
    let full_name = validate_full_name(&request.full_name)?;

    let taken: Option<Uuid> = sqlx::query_scalar("select id from users where email = $1")
        .bind(&email)
        .fetch_optional(&state.db)
        .await?;
    if taken.is_some() {
        return Err(AppError::Conflict("email already in use".into()));
    }

    let password = request.password;
    let password_hash = tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(anyhow::Error::from)??;

    let user = User {
        id: Uuid::new_v4(),
        email,
        full_name,
        created_at: Utc::now(),
    };
    sqlx::query("insert into users (id, email, password_hash, full_name, created_at) values ($1, $2, $3, $4, $5)")
        .bind(user.id)
        .bind(&user.email)
        .bind(password_hash)
        .bind(&user.full_name)
        .bind(user.created_at)
        .execute(&state.db)
        .await?;

    let (token, expires_at) = start_session(&state.db, user.id).await?;
    Ok(signed_in(StatusCode::CREATED, &token, expires_at, &user))
}

pub async fn login(
    State(state): State<AppState>,
    Json(request): Json<LoginRequest>,
) -> Result<Response, AppError> {
    let email = request.email.trim().to_lowercase();
    let stored: Option<String> =
        sqlx::query_scalar("select password_hash from users where email = $1")
            .bind(&email)
            .fetch_optional(&state.db)
            .await?;

    let hash = match stored {
        Some(hash) => hash,
        None => {
            let decoy = DECOY_HASH
                .get_or_init(|| {
                    hash_password(DECOY_PASSWORD).expect("hashing the decoy password works")
                })
                .clone();
            check_password(decoy, request.password).await?;
            return Err(AppError::InvalidCredentials);
        }
    };
    if !check_password(hash, request.password).await? {
        return Err(AppError::InvalidCredentials);
    }

    let user = sqlx::query_as::<_, User>(
        "select id, email, full_name, created_at from users where email = $1",
    )
    .bind(&email)
    .fetch_one(&state.db)
    .await?;
    let (token, expires_at) = start_session(&state.db, user.id).await?;
    Ok(signed_in(StatusCode::OK, &token, expires_at, &user))
}

pub async fn me(current: CurrentUser) -> Json<User> {
    Json(current.user)
}

pub async fn logout(
    current: CurrentUser,
    State(state): State<AppState>,
) -> Result<Response, AppError> {
    sqlx::query("update sessions set revoked_at = now() where id = $1")
        .bind(current.session_id)
        .execute(&state.db)
        .await?;
    Ok(signed_out())
}

pub async fn logout_all(
    current: CurrentUser,
    State(state): State<AppState>,
) -> Result<Response, AppError> {
    sqlx::query("update sessions set revoked_at = now() where user_id = $1 and revoked_at is null")
        .bind(current.user.id)
        .execute(&state.db)
        .await?;
    Ok(signed_out())
}

async fn check_password(hash: String, password: String) -> Result<bool, AppError> {
    tokio::task::spawn_blocking(move || verify_password(&hash, &password))
        .await
        .map_err(anyhow::Error::from)?
}

async fn start_session(db: &PgPool, user: Uuid) -> Result<(String, DateTime<Utc>), AppError> {
    let token = new_token();
    let expires_at = Utc::now() + SESSION_TTL;
    sqlx::query("insert into sessions (id, user_id, token_hash, created_at, expires_at) values ($1, $2, $3, $4, $5)")
        .bind(Uuid::new_v4())
        .bind(user)
        .bind(token_hash(&token))
        .bind(Utc::now())
        .bind(expires_at)
        .execute(db)
        .await?;
    Ok((token, expires_at))
}

fn signed_in(status: StatusCode, token: &str, expires_at: DateTime<Utc>, user: &User) -> Response {
    let cookie = format!(
        "{COOKIE}={token}; HttpOnly; Path=/; SameSite=Lax; Max-Age={}",
        SESSION_TTL.num_seconds()
    );
    let body = Json(SessionResponse {
        token: token.to_owned(),
        expires_at,
        user: user.clone(),
    });
    let cookie = HeaderValue::from_str(&cookie).expect("a session cookie is a valid header value");
    (status, [(header::SET_COOKIE, cookie)], body).into_response()
}

fn signed_out() -> Response {
    let clear = format!("{COOKIE}=; HttpOnly; Path=/; SameSite=Lax; Max-Age=0");
    let clear = HeaderValue::from_str(&clear).expect("a cookie reset is a valid header value");
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, clear)]).into_response()
}

fn token_from(parts: &Parts) -> Option<String> {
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
            .get(COOKIE)
            .map(|c| c.value().to_owned())
    })
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = token_from(parts).ok_or(AppError::Unauthorized)?;
        let active = sqlx::query_as::<_, ActiveSession>(
            "select sessions.id as session_id, users.id, users.email, users.full_name, users.created_at
             from sessions join users on users.id = sessions.user_id
             where sessions.token_hash = $1 and sessions.revoked_at is null and sessions.expires_at > now()",
        )
        .bind(token_hash(&token))
        .fetch_optional(&state.db)
        .await?
        .ok_or(AppError::Unauthorized)?;
        Ok(CurrentUser {
            user: active.user,
            session_id: active.session_id,
        })
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/register", post(register))
        .route("/auth/login", post(login))
        .route("/auth/me", get(me))
        .route("/auth/logout", post(logout))
        .route("/auth/sessions", delete(logout_all))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "correct horse battery staple";

    #[test]
    fn password_hash_is_argon2id_and_verifies() {
        let hash = hash_password(PASSWORD).expect("hash");
        assert!(
            hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{hash}"
        );
        assert!(verify_password(&hash, PASSWORD).expect("verify"));
        assert!(!verify_password(&hash, "wrong").expect("verify"));
        let again = hash_password(PASSWORD).expect("hash");
        assert_ne!(hash, again, "every hash has its own salt");
    }

    #[test]
    fn a_broken_hash_is_an_internal_error_not_a_mismatch() {
        let error = verify_password("not-a-hash", "x").expect_err("a malformed hash");
        assert!(matches!(error, AppError::Internal(_)), "{error:?}");
    }

    #[test]
    fn tokens_are_32_random_bytes_in_base64url_and_only_their_hash_is_stored() {
        let token = new_token();
        assert_eq!(token.len(), 43, "{token}");
        assert!(
            token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "{token}"
        );

        let digest = token_hash(&token);
        assert_eq!(digest.len(), 64, "{digest}");
        assert!(digest.bytes().all(|b| b.is_ascii_hexdigit()), "{digest}");
        assert_eq!(digest, token_hash(&token));
        assert_ne!(digest, token);
        assert_ne!(token, new_token());
    }

    #[test]
    fn email_is_trimmed_lowercased_and_must_have_a_shape() {
        assert_eq!(
            validate_email("  Person@Example.COM ").expect("valid"),
            "person@example.com"
        );

        let bad = ["", "no-at", "a@b", "@b.c", "a@.c", "a@b.", "a b@c.d"];
        for bad in bad {
            assert!(validate_email(bad).is_err(), "{bad:?}");
        }

        let long = format!("{}@x.y", "a".repeat(260));
        assert!(validate_email(&long).is_err());
    }

    #[test]
    fn password_needs_8_to_256_characters() {
        assert!(validate_password("1234567").is_err());
        assert!(validate_password("12345678").is_ok());
        assert!(validate_password(&"a".repeat(257)).is_err());
    }
}
