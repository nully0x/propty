mod local;
mod s3;

pub use local::LocalDisk;
pub use s3::{S3, S3Settings};

use anyhow::anyhow;
use propty_core::AppError;

/// A key is a plain name: ASCII letters, digits, and hyphens, at most 128
/// of them. Both adapters enforce it, so no adapter accepts a key another
/// refuses.
pub(super) fn check_key(key: &str) -> Result<(), AppError> {
    let Some(first) = key.as_bytes().first() else {
        return Err(not_plain(key));
    };
    let plain = first.is_ascii_alphanumeric()
        && key.len() <= 128
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    if plain { Ok(()) } else { Err(not_plain(key)) }
}

fn not_plain(key: &str) -> AppError {
    AppError::Internal(anyhow!("a storage key is a plain name, not {key:?}"))
}
