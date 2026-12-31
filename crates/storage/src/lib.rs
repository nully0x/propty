mod local;
mod s3;

pub use local::LocalDisk;
pub use s3::{S3, S3Settings};

use anyhow::anyhow;
use async_trait::async_trait;
use propty_core::AppError;

/// Where the uploaded files live. A key is the attachment id, never a name.
#[async_trait]
pub trait StoragePort: Send + Sync {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), AppError>;
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, AppError>;
    /// Absent is not an error.
    async fn delete(&self, key: &str) -> Result<(), AppError>;
}

/// A key is a relative path of safe object segments: ASCII letters, digits,
/// hyphens, underscores, and dots, up to 128 bytes per segment and 512 in
/// total. Both adapters enforce it; a slash separates segments.
fn check_key(key: &str) -> Result<(), AppError> {
    let valid = !key.is_empty()
        && key.len() <= 512
        && key.split('/').all(|segment| {
            let Some(first) = segment.as_bytes().first() else {
                return false;
            };
            first.is_ascii_alphanumeric()
                && segment.len() <= 128
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        });
    if valid { Ok(()) } else { Err(not_plain(key)) }
}

fn not_plain(key: &str) -> AppError {
    AppError::Internal(anyhow!("a storage key is a safe object key, not {key:?}"))
}
