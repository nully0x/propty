use std::path::PathBuf;

use async_trait::async_trait;
use propty_core::AppError;
use tokio::task::spawn_blocking;

use crate::StoragePort;

/// Files under one directory, one per key. A key is an attachment id, so a
/// name is a plain file name and nothing can traverse out of the directory.
/// The disk is reached off the async runtime, like the password hasher.
pub struct LocalDisk {
    root: PathBuf,
}

impl LocalDisk {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        LocalDisk { root: root.into() }
    }

    fn path(&self, key: &str) -> Result<PathBuf, AppError> {
        crate::check_key(key)?;
        Ok(self.root.join(key))
    }
}

fn io_error(error: std::io::Error) -> AppError {
    AppError::Internal(anyhow::Error::new(error))
}

#[async_trait]
impl StoragePort for LocalDisk {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), AppError> {
        let path = self.path(key)?;
        let bytes = bytes.to_vec();
        spawn_blocking(move || {
            let parent = path.parent().expect("a key under the root has a parent");
            std::fs::create_dir_all(parent).map_err(io_error)?;
            std::fs::write(&path, bytes).map_err(io_error)
        })
        .await
        .map_err(|error| AppError::Internal(anyhow::Error::new(error)))??;
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, AppError> {
        let path = self.path(key)?;
        spawn_blocking(move || match std::fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(io_error(error)),
        })
        .await
        .map_err(|error| AppError::Internal(anyhow::Error::new(error)))?
    }

    async fn delete(&self, key: &str) -> Result<(), AppError> {
        let path = self.path(key)?;
        spawn_blocking(move || match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(error)),
        })
        .await
        .map_err(|error| AppError::Internal(anyhow::Error::new(error)))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn disk() -> (Arc<LocalDisk>, PathBuf) {
        let root = std::env::temp_dir().join(format!("propty-{}", uuid::Uuid::new_v4()));
        (Arc::new(LocalDisk::new(root.clone())), root)
    }

    fn code(result: Result<impl Sized, AppError>) -> (u16, &'static str) {
        match result {
            Ok(_) => (200, "ok"),
            Err(error) => {
                let (status, code, _) = error.parts();
                (status, code)
            }
        }
    }

    #[tokio::test]
    async fn files_round_trip_under_their_key_in_a_directory_that_did_not_exist() {
        let (disk, root) = disk();
        assert!(!root.exists());
        let key = uuid::Uuid::new_v4().to_string();

        assert_eq!(disk.get(&key).await.expect("missing"), None);
        disk.put(&key, b"\x89PNG\r\n\x1a\n").await.expect("put");
        assert!(root.join(&key).exists(), "the directory was made");
        assert_eq!(
            disk.get(&key).await.expect("get"),
            Some(b"\x89PNG\r\n\x1a\n".to_vec())
        );

        disk.delete(&key).await.expect("delete");
        assert_eq!(disk.get(&key).await.expect("gone"), None);
        disk.delete(&key)
            .await
            .expect("delete again is not an error");
    }

    #[tokio::test]
    async fn a_key_that_is_not_a_plain_name_is_refused_before_the_disk_is_touched() {
        let (disk, root) = disk();
        std::fs::create_dir_all(&root).expect("the root");
        let outside = root.parent().expect("tmp").join("propty-outside-secret");
        std::fs::write(&outside, b"secret").expect("a file outside");

        let bad_keys = [
            "",
            " ",
            ".",
            "..",
            "../x",
            "a//b",
            "a/b/..",
            "a/b/.",
            "a\\b",
            "/etc/passwd",
            "x y",
            "x\0",
            "é",
            "-",
            "C:\\x",
            "a:b",
            &"a".repeat(129),
            "..\\..\\x",
        ];
        for key in bad_keys {
            assert_eq!(
                code(disk.put(key, b"x").await),
                (500, "internal_error"),
                "put {key:?}"
            );
            assert_eq!(
                code(disk.get(key).await),
                (500, "internal_error"),
                "get {key:?}"
            );
            assert_eq!(
                code(disk.delete(key).await),
                (500, "internal_error"),
                "delete {key:?}"
            );
        }
        assert_eq!(std::fs::read(&outside).expect("untouched"), b"secret");
        assert_eq!(
            std::fs::read_dir(&root).expect("root").count(),
            0,
            "nothing was written"
        );

        let good = [
            "0190c2a0-7c1e-4b1e-9f3a-2b6f1e0c9d11",
            "a",
            "A1",
            &"a".repeat(128),
        ];
        for key in good {
            disk.put(key, b"ok")
                .await
                .expect("a plain name is accepted");
        }
        assert_eq!(std::fs::read_dir(&root).expect("root").count(), good.len());
        std::fs::remove_dir_all(&root).ok();
    }

    #[tokio::test]
    async fn nested_object_keys_round_trip_and_traversal_is_refused() {
        let (disk, root) = disk();
        let key = "workspaces/0190c2a0-7c1e-4b1e-9f3a-2b6f1e0c9d11/imports/0190c2a0-7c1e-4b1e-9f3a-2b6f1e0c9d11.csv";
        disk.put(key, b"name,asset_type\n").await.expect("put");
        assert_eq!(
            disk.get(key).await.expect("get"),
            Some(b"name,asset_type\n".to_vec())
        );
        assert_eq!(
            disk.get("workspaces/x/../x")
                .await
                .expect_err("traversal")
                .parts()
                .0,
            500
        );
        disk.delete(key).await.expect("delete");
        assert_eq!(disk.get(key).await.expect("gone"), None);
        std::fs::remove_dir_all(&root).ok();
    }

    #[tokio::test]
    async fn a_write_under_a_missing_parent_fails_loudly_when_it_cannot_be_made() {
        let (disk, _) = disk();
        let _ = disk;
        // A file where the root should be: no directory can be made under it.
        let blocker = std::env::temp_dir().join(format!("propty-file-{}", uuid::Uuid::new_v4()));
        std::fs::write(&blocker, b"not a directory").expect("the blocker");
        let blocked = LocalDisk::new(blocker.clone());
        let error = blocked
            .put("key", b"x")
            .await
            .expect_err("the root cannot be made");
        assert_eq!(code(Err::<(), _>(error)), (500, "internal_error"));
        std::fs::remove_file(&blocker).ok();
    }
}
