// Adapter seam tests against a real S3-compatible service: the RustFS
// service in compose.yaml. They run only when TEST_S3_ENDPOINT,
// TEST_S3_ACCESS_KEY, and TEST_S3_SECRET_KEY are set.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::NaiveDate;
use propty_core::{AppError, Money, Role, UserId, WorkspaceId};
use propty_projects::ProjectsService;
use propty_projects::in_memory::InMemory;
use propty_projects::ports::inbound::{
    CreateProgressUpdate, CreateProject, MediaUpload, ProjectsUseCases,
};
use propty_projects::ports::outbound::{
    ProjectAccess, StoragePort, WorkspaceAccess, WorkspaceAccessPort,
};
use propty_storage::{S3, S3Settings};
use s3::Bucket;
use s3::creds::Credentials;
use s3::region::Region;
use uuid::Uuid;

fn settings(bucket: &str) -> Option<S3Settings> {
    let endpoint = std::env::var("TEST_S3_ENDPOINT").ok()?;
    let access_key = std::env::var("TEST_S3_ACCESS_KEY").ok()?;
    let secret_key = std::env::var("TEST_S3_SECRET_KEY").ok()?;
    Some(S3Settings {
        endpoint,
        region: "us-east-1".into(),
        bucket: bucket.into(),
        access_key,
        secret_key,
    })
}

fn skip(label: &str) -> bool {
    if std::env::var("TEST_S3_ENDPOINT").is_err() {
        eprintln!("skipped: {label}: TEST_S3_ENDPOINT is not set");
        return true;
    }
    false
}

fn bucket_name() -> String {
    format!("propty-test-{}", Uuid::new_v4().simple())
}

async fn remove_bucket(settings: &S3Settings) {
    let region = Region::Custom {
        region: settings.region.clone(),
        endpoint: settings.endpoint.clone(),
    };
    let Ok(credentials) = Credentials::new(
        Some(&settings.access_key),
        Some(&settings.secret_key),
        None,
        None,
        None,
    ) else {
        return;
    };
    let Ok(bucket) = Bucket::new(&settings.bucket, region, credentials) else {
        return;
    };
    let _ = bucket.with_path_style().delete().await;
}

fn code<T>(result: Result<T, AppError>) -> (u16, &'static str) {
    match result {
        Ok(_) => (200, "ok"),
        Err(error) => {
            let (status, code, _) = error.parts();
            (status, code)
        }
    }
}

#[tokio::test]
async fn connect_creates_a_missing_bucket_and_finds_it_again() {
    if skip("connect") {
        return;
    }
    let settings = settings(&bucket_name()).expect("the test settings");
    let storage = S3::connect(settings.clone())
        .await
        .expect("the first connect creates the bucket");
    let key = Uuid::new_v4().to_string();
    storage.put(&key, b"site").await.expect("put");
    let again = S3::connect(settings.clone())
        .await
        .expect("a second connect finds the bucket");
    assert_eq!(again.get(&key).await.expect("get"), Some(b"site".to_vec()));
    again.delete(&key).await.expect("delete");
    remove_bucket(&settings).await;
}

#[tokio::test]
async fn objects_round_trip_and_a_missing_key_is_none() {
    if skip("round trip") {
        return;
    }
    let settings = settings(&bucket_name()).expect("the test settings");
    let storage = S3::connect(settings.clone()).await.expect("connect");
    let key = Uuid::new_v4().to_string();
    let other = Uuid::new_v4().to_string();

    assert_eq!(storage.get(&key).await.expect("missing"), None);
    storage
        .put(&key, b"\x89PNG\r\n\x1a\nsite")
        .await
        .expect("put");
    assert_eq!(
        storage.get(&key).await.expect("get"),
        Some(b"\x89PNG\r\n\x1a\nsite".to_vec())
    );

    storage.put(&other, b"other").await.expect("put another");
    assert_eq!(
        storage.get(&key).await.expect("get"),
        Some(b"\x89PNG\r\n\x1a\nsite".to_vec()),
        "another key does not disturb the first"
    );

    storage.delete(&key).await.expect("delete");
    assert_eq!(storage.get(&key).await.expect("gone"), None);
    storage
        .delete(&key)
        .await
        .expect("delete again is not an error");
    assert_eq!(
        storage.get(&other).await.expect("still there"),
        Some(b"other".to_vec())
    );

    let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    storage.put(&other, &big).await.expect("overwrite");
    assert_eq!(storage.get(&other).await.expect("big"), Some(big));

    storage.delete(&other).await.expect("delete");
    remove_bucket(&settings).await;
}

#[tokio::test]
async fn a_key_that_is_not_a_plain_name_is_refused() {
    if skip("key names") {
        return;
    }
    let settings = settings(&bucket_name()).expect("the test settings");
    let storage = S3::connect(settings.clone()).await.expect("connect");
    let long = "a".repeat(129);
    let bad_keys = [
        "",
        " ",
        ".",
        "..",
        "../x",
        "a/b",
        "a\\b",
        "/etc/passwd",
        "x y",
        "x\0",
        "é",
        "-",
        "C:\\x",
        "a.b",
        "a:b",
        long.as_str(),
    ];
    for key in bad_keys {
        assert_eq!(
            code(storage.put(key, b"x").await),
            (500, "internal_error"),
            "put {key:?}"
        );
        assert_eq!(
            code(storage.get(key).await.map(|_| ())),
            (500, "internal_error"),
            "get {key:?}"
        );
        assert_eq!(
            code(storage.delete(key).await),
            (500, "internal_error"),
            "delete {key:?}"
        );
    }
    remove_bucket(&settings).await;
}

type Roles = HashMap<(WorkspaceId, UserId), Vec<Role>>;

#[derive(Clone, Default)]
struct TestAccess(Arc<Mutex<Roles>>);

#[async_trait]
impl WorkspaceAccessPort for TestAccess {
    async fn workspace_access(
        &self,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Option<WorkspaceAccess>, AppError> {
        let roles = self
            .0
            .lock()
            .unwrap()
            .get(&(workspace, user))
            .cloned()
            .unwrap_or_default();
        if roles.is_empty() {
            return Ok(None);
        }
        if roles.contains(&Role::WorkspaceAdmin) {
            return Ok(Some(WorkspaceAccess::Admin));
        }
        Ok(Some(WorkspaceAccess::Scoped {
            roles,
            project_ids: Vec::new(),
        }))
    }

    async fn project_access(
        &self,
        workspace: WorkspaceId,
        _project: propty_core::ProjectId,
        user: UserId,
    ) -> Result<Option<ProjectAccess>, AppError> {
        let roles = self
            .0
            .lock()
            .unwrap()
            .get(&(workspace, user))
            .cloned()
            .unwrap_or_default();
        if roles.is_empty() {
            return Ok(None);
        }
        if roles.contains(&Role::WorkspaceAdmin) {
            return Ok(Some(ProjectAccess {
                admin: true,
                roles: vec![Role::Developer],
            }));
        }
        Ok(Some(ProjectAccess {
            admin: false,
            roles,
        }))
    }
}

#[tokio::test]
async fn the_service_stores_serves_and_deletes_media_in_s3() {
    if skip("service") {
        return;
    }
    let settings = settings(&bucket_name()).expect("the test settings");
    let storage = S3::connect(settings.clone()).await.expect("connect");
    let access = TestAccess::default();
    let workspace = WorkspaceId(Uuid::new_v4());
    let developer = UserId(Uuid::new_v4());
    access
        .0
        .lock()
        .unwrap()
        .insert((workspace, developer), vec![Role::WorkspaceAdmin]);
    let service = ProjectsService::new(
        Arc::new(InMemory::default()),
        Arc::new(access),
        Arc::new(storage),
    );

    let day = |month: u32| NaiveDate::from_ymd_opt(2026, month, 15).expect("a date");
    let project = service
        .create_project(
            developer,
            workspace,
            CreateProject {
                name: "Lekki Villa".into(),
                description: String::new(),
                location: None,
                planned_budget: Money::new(125_000_000, "NGN".parse().expect("a currency")),
                start_date: day(1),
                target_completion_date: day(12),
            },
        )
        .await
        .expect("a project");
    let png = [
        &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..],
        &[7u8; 200][..],
    ]
    .concat();
    let created = service
        .create_progress_update(
            developer,
            project.id,
            CreateProgressUpdate {
                title: "Week 1".into(),
                body: "Poured the foundation.".into(),
                milestone_id: None,
                recorded_at: None,
                files: vec![MediaUpload {
                    file_name: "site.png".into(),
                    content_type: "image/png".into(),
                    bytes: png.clone(),
                }],
            },
        )
        .await
        .expect("an update with a file");
    assert_eq!(created.media.len(), 1);
    let attachment = &created.media[0];

    let download = service
        .download_media(developer, attachment.id)
        .await
        .expect("download");
    assert_eq!(download.bytes, png);
    assert_eq!(download.attachment.file_name, "site.png");

    service
        .delete_media(developer, attachment.id)
        .await
        .expect("delete");
    let error = service
        .download_media(developer, attachment.id)
        .await
        .expect_err("gone");
    assert_eq!(
        error.parts(),
        (404, "not_found", "attachment not found".into())
    );
    remove_bucket(&settings).await;
}
