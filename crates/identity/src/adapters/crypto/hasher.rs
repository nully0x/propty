use argon2::password_hash::{Error as HashError, PasswordHasher as ArgonHashing, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use async_trait::async_trait;
use propty_core::AppError;
use tokio::task::spawn_blocking;

use crate::ports::outbound::PasswordHasher;

pub struct ArgonHasher;

// OWASP parameters: 19 MiB, 2 iterations, 1 lane.
fn hasher() -> Argon2<'static> {
    let params = Params::new(19_456, 2, 1, None).expect("the constant Argon2 parameters are valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

#[async_trait]
impl PasswordHasher for ArgonHasher {
    async fn hash_password(&self, password: &str) -> Result<String, AppError> {
        let password = password.to_owned();
        let hash = spawn_blocking(move || {
            hasher()
                .hash_password(password.as_bytes())
                .map(|hash| hash.to_string())
                .map_err(anyhow::Error::new)
        })
        .await
        .map_err(anyhow::Error::from)??;
        Ok(hash)
    }

    async fn verify_password(&self, hash: &str, password: &str) -> Result<bool, AppError> {
        let hash = hash.to_owned();
        let password = password.to_owned();
        let verified = spawn_blocking(move || {
            match hasher().verify_password(password.as_bytes(), hash.as_str()) {
                Ok(()) => Ok(true),
                Err(HashError::PasswordInvalid) => Ok(false),
                Err(error) => Err(AppError::Internal(anyhow::Error::new(error))),
            }
        })
        .await
        .map_err(anyhow::Error::from)??;
        Ok(verified)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "correct horse battery staple";

    #[tokio::test]
    async fn password_hash_is_argon2id_and_verifies() {
        let hash = ArgonHasher.hash_password(PASSWORD).await.expect("hash");
        assert!(
            hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{hash}"
        );
        assert!(
            ArgonHasher
                .verify_password(&hash, PASSWORD)
                .await
                .expect("verify")
        );
        assert!(
            !ArgonHasher
                .verify_password(&hash, "wrong")
                .await
                .expect("verify")
        );
        let again = ArgonHasher.hash_password(PASSWORD).await.expect("hash");
        assert_ne!(hash, again, "every hash has its own salt");
    }

    #[tokio::test]
    async fn a_broken_hash_is_an_internal_error_not_a_mismatch() {
        let error = ArgonHasher
            .verify_password("not-a-hash", "x")
            .await
            .expect_err("a malformed hash");
        assert!(matches!(error, AppError::Internal(_)), "{error:?}");
    }
}
