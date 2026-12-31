// Seam tests for the HTTP adapter: every request goes through the routing
// table, the extractors, the real service, and the in-memory repositories.
// No Postgres is needed here; tests/postgres.rs covers the SQL adapter.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use propty_core::{AppError, ProjectId, Role, UserId, WorkspaceId};
use propty_projects::adapters::http::router;
use propty_projects::domain::MAX_FILE_SIZE_BYTES;
use propty_projects::in_memory::{InMemory, MemoryStorage};
use propty_projects::ports::outbound::{
    ProjectAccess, SessionResolver, WorkspaceAccess, WorkspaceAccessPort,
};
use propty_projects::{ProjectsService, ProjectsUseCases};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const BASE: &str = "/api/v1/projects";

type Roles = HashMap<(WorkspaceId, UserId), Vec<Role>>;
type Sessions = HashMap<String, UserId>;

#[derive(Clone)]
struct TestAccess {
    roles: Arc<Mutex<Roles>>,
    store: InMemory,
}

#[async_trait::async_trait]
impl WorkspaceAccessPort for TestAccess {
    async fn workspace_access(
        &self,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Option<WorkspaceAccess>, AppError> {
        let roles = self
            .roles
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
        let mut project_ids: Vec<ProjectId> = self
            .store
            .snapshot()
            .projects
            .iter()
            .filter(|project| project.workspace_id == workspace)
            .map(|project| project.id)
            .collect();
        project_ids.sort_by_key(|id| id.0);
        Ok(Some(WorkspaceAccess::Scoped { roles, project_ids }))
    }

    async fn project_access(
        &self,
        workspace: WorkspaceId,
        _project: ProjectId,
        user: UserId,
    ) -> Result<Option<ProjectAccess>, AppError> {
        let roles = self
            .roles
            .lock()
            .unwrap()
            .get(&(workspace, user))
            .cloned()
            .unwrap_or_default();
        if roles.is_empty() {
            return Ok(None);
        }
        if roles.contains(&Role::WorkspaceAdmin) {
            let owner_role = if roles.contains(&Role::Client) && !roles.contains(&Role::Developer) {
                Role::Client
            } else {
                Role::Developer
            };
            return Ok(Some(ProjectAccess {
                admin: true,
                roles: vec![owner_role],
            }));
        }
        Ok(Some(ProjectAccess {
            admin: false,
            roles,
        }))
    }
}

#[derive(Clone, Default)]
struct TestSessions(Arc<Mutex<Sessions>>);

#[async_trait::async_trait]
impl SessionResolver for TestSessions {
    async fn resolve(&self, token: &str) -> Result<Option<UserId>, AppError> {
        Ok(self.0.lock().unwrap().get(token).copied())
    }
}

struct App {
    router: Router,
    sessions: TestSessions,
    access: TestAccess,
    workspace: WorkspaceId,
}

fn app() -> App {
    let store = InMemory::default();
    let access = TestAccess {
        roles: Arc::new(Mutex::new(HashMap::new())),
        store: store.clone(),
    };
    let sessions = TestSessions::default();
    let workspace = WorkspaceId(Uuid::new_v4());
    let service: Arc<dyn ProjectsUseCases> = Arc::new(ProjectsService::new(
        Arc::new(store),
        Arc::new(access.clone()),
        Arc::new(MemoryStorage::default()),
    ));
    App {
        router: Router::new().nest(BASE, router(service, Arc::new(sessions.clone()))),
        sessions,
        access,
        workspace,
    }
}

/// A token for a user who holds `role` in the workspace.
fn member(app: &App, role: Role) -> String {
    let user = UserId(Uuid::new_v4());
    let token = format!("token-{}", Uuid::new_v4());
    app.access
        .roles
        .lock()
        .unwrap()
        .entry((app.workspace, user))
        .or_default()
        .push(role);
    app.sessions.0.lock().unwrap().insert(token.clone(), user);
    token
}

fn grant(app: &App, token: &str, role: Role) {
    let user = app.sessions.0.lock().unwrap()[token];
    app.access
        .roles
        .lock()
        .unwrap()
        .entry((app.workspace, user))
        .or_default()
        .push(role);
}
/// A token for a user with a session and no membership at all.
fn stranger(app: &App) -> String {
    let token = format!("token-{}", Uuid::new_v4());
    app.sessions
        .0
        .lock()
        .unwrap()
        .insert(token.clone(), UserId(Uuid::new_v4()));
    token
}

async fn send(
    app: &App,
    method: &str,
    path: &str,
    body: Option<Value>,
    token: Option<&str>,
) -> (StatusCode, HeaderMap, Value) {
    let body = body.map(|value| value.to_string()).unwrap_or_default();
    send_raw(
        app,
        method,
        path,
        body.into_bytes(),
        "application/json",
        token,
    )
    .await
}

async fn send_raw(
    app: &App,
    method: &str,
    path: &str,
    body: Vec<u8>,
    content_type: &str,
    token: Option<&str>,
) -> (StatusCode, HeaderMap, Value) {
    let path = if path.starts_with("/api") {
        path.to_owned()
    } else {
        format!("{BASE}{path}")
    };
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, content_type);
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .router
        .clone()
        .oneshot(request.body(Body::from(body)).expect("a test request"))
        .await
        .expect("the router serves the request");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("a readable body");
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, value)
}

const BOUNDARY: &str = "propty";
const MULTIPART: &str = "multipart/form-data; boundary=propty";

/// One part of a multipart body, without the closing boundary.
fn part(body: &mut Vec<u8>, name: &str, file_name: Option<&str>, content_type: &str, bytes: &[u8]) {
    body.extend_from_slice(
        format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"").as_bytes(),
    );
    if let Some(file_name) = file_name {
        body.extend_from_slice(format!("; filename=\"{file_name}\"").as_bytes());
    }
    body.extend_from_slice(format!("\r\nContent-Type: {content_type}\r\n\r\n").as_bytes());
    body.extend_from_slice(bytes);
    body.extend_from_slice(b"\r\n");
}

fn finish(mut body: Vec<u8>) -> Vec<u8> {
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

fn multipart(
    field_name: &str,
    file_name: Option<&str>,
    content_type: &str,
    bytes: &[u8],
) -> Vec<u8> {
    let mut body = Vec::new();
    part(&mut body, field_name, file_name, content_type, bytes);
    finish(body)
}

/// An update with its files in one request: a JSON part named `update`
/// and one part named `file` per file.
fn update_with_files(update: &Value, files: &[(&str, &str, &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    part(
        &mut body,
        "update",
        None,
        "application/json",
        update.to_string().as_bytes(),
    );
    for (file_name, content_type, bytes) in files {
        part(&mut body, "file", Some(file_name), content_type, bytes);
    }
    finish(body)
}

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];

fn project_body() -> Value {
    json!({
        "name": "Lekki Villa",
        "description": "A duplex",
        "location": "Plot 7, Lekki",
        "planned_budget": "1250000.00",
        "currency": "NGN",
        "start_date": "2026-01-15",
        "target_completion_date": "2026-12-15"
    })
}

async fn create_project(app: &App, token: &str) -> Value {
    let (status, _, body) = send(
        app,
        "POST",
        &format!("/workspaces/{}", app.workspace.0),
        Some(project_body()),
        Some(token),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

async fn create_milestone(app: &App, token: &str, project: &str, title: &str) -> Value {
    let (status, _, body) = send(
        app,
        "POST",
        &format!("/{project}/milestones"),
        Some(json!({ "title": title, "allocated_budget": "25000", "target_date": "2026-06-15" })),
        Some(token),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

async fn create_update(app: &App, token: &str, project: &str, milestone: Option<&str>) -> Value {
    let mut body = json!({ "title": "Week 1", "body": "Cleared the site." });
    if let Some(milestone) = milestone {
        body["milestone_id"] = json!(milestone);
    }
    let (status, _, body) = send(
        app,
        "POST",
        &format!("/{project}/updates"),
        Some(body),
        Some(token),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

fn assert_error(
    status: StatusCode,
    body: &Value,
    want: StatusCode,
    code: &str,
    message: &str,
    context: &str,
) {
    assert_eq!(status, want, "{context}: {body}");
    assert_eq!(body["error"]["code"], code, "{context}: {body}");
    assert_eq!(body["error"]["message"], message, "{context}: {body}");
}

#[tokio::test]
async fn every_route_rejects_a_missing_or_dead_session_before_anything_else() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let project = create_project(&app, &dev).await;
    let project = project["id"].as_str().expect("id").to_owned();
    let milestone = create_milestone(&app, &dev, &project, "Foundation").await;
    let update = create_update(&app, &dev, &project, None).await;
    let workspace = app.workspace.0.to_string();
    let (status, _, media) = send_raw(
        &app,
        "POST",
        &format!(
            "/{project}/updates/{}/media",
            update["id"].as_str().unwrap()
        ),
        multipart("file", Some("site.png"), "image/png", PNG),
        "multipart/form-data; boundary=propty",
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{media}");

    let uuid = Uuid::new_v4().to_string();
    let routes: [(&str, String, Option<Value>); 13] = [
        (
            "POST",
            format!("/workspaces/{workspace}"),
            Some(project_body()),
        ),
        ("GET", format!("/workspaces/{workspace}"), None),
        ("GET", format!("/{uuid}"), None),
        ("PATCH", format!("/{uuid}"), Some(json!({}))),
        (
            "POST",
            format!("/{uuid}/milestones"),
            Some(json!({ "title": "x" })),
        ),
        ("GET", format!("/{uuid}/milestones"), None),
        (
            "PATCH",
            format!("/{uuid}/milestones/{uuid}"),
            Some(json!({})),
        ),
        (
            "POST",
            format!("/{uuid}/updates"),
            Some(json!({ "title": "x", "body": "y" })),
        ),
        ("GET", format!("/{uuid}/updates"), None),
        (
            "POST",
            format!(
                "/{project}/updates/{}/media",
                update["id"].as_str().unwrap()
            ),
            None,
        ),
        (
            "GET",
            format!("/media/{}/download", media["id"].as_str().unwrap()),
            None,
        ),
        (
            "DELETE",
            format!("/media/{}", media["id"].as_str().unwrap()),
            None,
        ),
        (
            "PUT",
            format!("/{project}/milestones/order"),
            Some(json!({ "milestone_ids": [] })),
        ),
    ];
    for (method, path, body) in &routes {
        for (label, token) in [
            ("no credential", None),
            ("unknown token", Some("no-such-token")),
        ] {
            let (status, _, response) = send(&app, method, path, body.clone(), token).await;
            assert_error(
                status,
                &response,
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "authentication required",
                &format!("{label}: {method} {path}"),
            );
        }
        let (status, _, _) = send(&app, method, path, body.clone(), Some(&dev)).await;
        assert_ne!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
    let _ = milestone;
}

#[tokio::test]
async fn the_role_table_holds_over_http() {
    let all = |verdict: StatusCode| [verdict; 13];
    let developer = [
        StatusCode::FORBIDDEN,  // create
        StatusCode::OK,         // list
        StatusCode::OK,         // get
        StatusCode::OK,         // patch
        StatusCode::CREATED,    // create milestone
        StatusCode::OK,         // list milestones
        StatusCode::OK,         // patch milestone
        StatusCode::CREATED,    // create update
        StatusCode::OK,         // list updates
        StatusCode::CREATED,    // attach media
        StatusCode::OK,         // download
        StatusCode::OK,         // reorder
        StatusCode::NO_CONTENT, // delete
    ];
    let client = [
        StatusCode::FORBIDDEN, // create
        StatusCode::OK,        // list
        StatusCode::OK,        // get
        StatusCode::OK,        // patch
        StatusCode::FORBIDDEN, // create milestone
        StatusCode::OK,        // list milestones
        StatusCode::FORBIDDEN, // patch milestone
        StatusCode::FORBIDDEN, // create update
        StatusCode::OK,        // list updates
        StatusCode::FORBIDDEN, // attach media
        StatusCode::OK,        // download
        StatusCode::FORBIDDEN, // reorder
        StatusCode::FORBIDDEN, // delete
    ];

    let owner = [
        StatusCode::CREATED,    // create
        StatusCode::OK,         // list
        StatusCode::OK,         // get
        StatusCode::OK,         // patch
        StatusCode::CREATED,    // create milestone
        StatusCode::OK,         // list milestones
        StatusCode::OK,         // patch milestone
        StatusCode::CREATED,    // create update
        StatusCode::OK,         // list updates
        StatusCode::CREATED,    // attach media
        StatusCode::OK,         // download
        StatusCode::OK,         // reorder
        StatusCode::NO_CONTENT, // delete
    ];

    let cases: [(Role, Option<&str>, [StatusCode; 13]); 6] = [
        (Role::WorkspaceAdmin, None, owner),
        (Role::Developer, None, developer),
        (Role::Client, None, client),
        (Role::PropertyManager, None, all(StatusCode::FORBIDDEN)),
        (Role::Tenant, None, all(StatusCode::FORBIDDEN)),
        (
            Role::Developer,
            Some("outsider"),
            all(StatusCode::NOT_FOUND),
        ),
    ];

    for (role, label, expected) in cases {
        let app = app();
        let dev = member(&app, Role::WorkspaceAdmin);
        let project = create_project(&app, &dev).await;
        let project = project["id"].as_str().expect("id").to_owned();
        let milestone = create_milestone(&app, &dev, &project, "Foundation").await;
        let update = create_update(&app, &dev, &project, None).await;
        let (status, _, media) = send_raw(
            &app,
            "POST",
            &format!(
                "/{project}/updates/{}/media",
                update["id"].as_str().unwrap()
            ),
            multipart("file", Some("site.png"), "image/png", PNG),
            "multipart/form-data; boundary=propty",
            Some(&dev),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{media}");
        let token = match label {
            Some(_) => stranger(&app),
            None => member(&app, role),
        };
        let who = label.unwrap_or(role.as_str());
        let workspace = app.workspace.0.to_string();
        let uuid = Uuid::new_v4().to_string();

        let results = [
            send(
                &app,
                "POST",
                &format!("/workspaces/{workspace}"),
                Some(project_body()),
                Some(&token),
            )
            .await,
            send(
                &app,
                "GET",
                &format!("/workspaces/{workspace}"),
                None,
                Some(&token),
            )
            .await,
            send(&app, "GET", &format!("/{project}"), None, Some(&token)).await,
            send(
                &app,
                "PATCH",
                &format!("/{project}"),
                Some(json!({ "name": "Renamed" })),
                Some(&token),
            )
            .await,
            send(
                &app,
                "POST",
                &format!("/{project}/milestones"),
                Some(json!({ "title": "x" })),
                Some(&token),
            )
            .await,
            send(
                &app,
                "GET",
                &format!("/{project}/milestones"),
                None,
                Some(&token),
            )
            .await,
            send(
                &app,
                "PATCH",
                &format!(
                    "/{project}/milestones/{}",
                    milestone["id"].as_str().unwrap()
                ),
                Some(json!({ "status": "completed" })),
                Some(&token),
            )
            .await,
            send(
                &app,
                "POST",
                &format!("/{project}/updates"),
                Some(json!({ "title": "x", "body": "y" })),
                Some(&token),
            )
            .await,
            send(
                &app,
                "GET",
                &format!("/{project}/updates"),
                None,
                Some(&token),
            )
            .await,
            send_raw(
                &app,
                "POST",
                &format!(
                    "/{project}/updates/{}/media",
                    update["id"].as_str().unwrap()
                ),
                multipart("file", Some("site.png"), "image/png", PNG),
                "multipart/form-data; boundary=propty",
                Some(&token),
            )
            .await,
            send_raw(
                &app,
                "GET",
                &format!("/media/{}/download", media["id"].as_str().unwrap()),
                Vec::new(),
                "application/json",
                Some(&token),
            )
            .await,
            // The developer's create call above may have added a milestone, so the
            // order is read from the project right before it is sent.
            async {
                let (_, _, listed) = send(
                    &app,
                    "GET",
                    &format!("/{project}/milestones"),
                    None,
                    Some(&dev),
                )
                .await;
                let order: Vec<String> = listed
                    .as_array()
                    .expect("the developer lists")
                    .iter()
                    .map(|m| m["id"].as_str().expect("id").to_owned())
                    .collect();
                send(
                    &app,
                    "PUT",
                    &format!("/{project}/milestones/order"),
                    Some(json!({ "milestone_ids": order })),
                    Some(&token),
                )
                .await
            }
            .await,
            send(
                &app,
                "DELETE",
                &format!("/media/{}", media["id"].as_str().unwrap()),
                None,
                Some(&token),
            )
            .await,
        ];
        let names = [
            "create",
            "list",
            "get",
            "patch",
            "create milestone",
            "list milestones",
            "patch milestone",
            "create update",
            "list updates",
            "attach media",
            "download",
            "reorder",
            "delete",
        ];
        for (((status, _, body), want), name) in results.iter().zip(expected).zip(names) {
            assert_eq!(*status, want, "{who}: {name}: {body}");
        }
        assert_eq!(
            (results.len(), names.len()),
            (expected.len(), expected.len()),
            "{who}: every use case of the table is checked"
        );
        let _ = uuid;
    }
}

#[tokio::test]
async fn the_developer_workflow_and_the_client_view() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);

    let (status, _, created) = send(
        &app,
        "POST",
        &format!("/workspaces/{}", app.workspace.0),
        Some(project_body()),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let project = created["id"].as_str().expect("id").to_owned();
    assert_eq!(created["workspace_id"], app.workspace.0.to_string());
    assert_eq!(created["name"], "Lekki Villa");
    assert_eq!(
        created["planned_budget"], "1250000.00",
        "money is a decimal string"
    );
    assert_eq!(created["currency"], "NGN");
    assert_eq!(created["status"], "planning");
    assert_eq!(created["start_date"], "2026-01-15");
    assert_eq!(created["target_completion_date"], "2026-12-15");
    assert_eq!(
        created["created_by"],
        app.sessions.0.lock().unwrap()[&dev].0.to_string()
    );
    assert_eq!(created["milestones_total"], 0);
    assert_eq!(created["milestones_completed"], 0);

    let (status, _, listed) = send(
        &app,
        "GET",
        &format!("/workspaces/{}", app.workspace.0),
        None,
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed.as_array().expect("an array").len(), 1);
    assert_eq!(listed[0]["id"], project);

    let (status, _, patched) = send(&app, "PATCH", &format!("/{project}"), Some(json!({ "name": "Lekki Villas", "status": "in_progress", "planned_budget": "1500000.5" })), Some(&dev)).await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["name"], "Lekki Villas");
    assert_eq!(patched["status"], "in_progress");
    assert_eq!(
        patched["planned_budget"], "1500000.50",
        "the amount changed and the currency stayed"
    );
    assert_eq!(patched["currency"], "NGN");
    assert_eq!(patched["location"], "Plot 7, Lekki", "untouched");

    let mut milestones = Vec::new();
    for title in ["Foundation", "Framing", "Roof"] {
        milestones.push(create_milestone(&app, &dev, &project, title).await);
    }
    assert_eq!(
        milestones[2]["sequence_order"], 3,
        "the next position by default"
    );
    assert_eq!(milestones[0]["allocated_budget"], "25000.00");
    assert_eq!(milestones[0]["status"], "not_started");
    assert!(milestones[0]["completed_at"].is_null());

    let first = milestones[0]["id"].as_str().unwrap().to_owned();
    let (status, _, done) = send(
        &app,
        "PATCH",
        &format!("/{project}/milestones/{first}"),
        Some(json!({ "status": "completed" })),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["status"], "completed");
    assert!(done["completed_at"].as_str().is_some(), "{done}");

    let (status, _, listed) = send(
        &app,
        "GET",
        &format!("/{project}/milestones"),
        None,
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let ids: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            milestones[0]["id"].as_str().unwrap(),
            milestones[1]["id"].as_str().unwrap(),
            milestones[2]["id"].as_str().unwrap()
        ]
    );

    let (status, _, detail) = send(&app, "GET", &format!("/{project}"), None, Some(&dev)).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["milestones_total"], 3);
    assert_eq!(detail["milestones_completed"], 1);

    let (status, _, patched) = send(
        &app,
        "PATCH",
        &format!("/{project}"),
        Some(json!({ "name": "Lekki Villas" })),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["name"], "Lekki Villas");
    assert_eq!(
        patched["milestones_total"], 3,
        "a patch answers with the real counts: {patched}"
    );
    assert_eq!(patched["milestones_completed"], 1, "{patched}");

    let (status, _, update) = send(&app, "POST", &format!("/{project}/updates"), Some(json!({ "title": "Week 4", "body": "Poured the foundation.", "milestone_id": first, "recorded_at": "2026-03-01T09:00:00Z" })), Some(&dev)).await;
    assert_eq!(status, StatusCode::CREATED, "{update}");
    assert_eq!(update["milestone_id"], first);
    assert_eq!(
        update["recorded_at"], "2026-03-01T09:00:00Z",
        "a backdated site visit"
    );
    assert_eq!(update["author_user_id"], created["created_by"]);
    assert_eq!(update["media"].as_array().unwrap().len(), 0);

    let update_id = update["id"].as_str().unwrap().to_owned();
    let (status, _, media) = send_raw(
        &app,
        "POST",
        &format!("/{project}/updates/{update_id}/media"),
        multipart("file", Some("C:\\photos\\site.png"), "image/png", PNG),
        "multipart/form-data; boundary=propty",
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{media}");
    assert_eq!(media["file_name"], "site.png", "the base name");
    assert_eq!(media["content_type"], "image/png");
    assert_eq!(media["file_size_bytes"], PNG.len());
    assert_eq!(media["progress_update_id"], update_id);
    assert_eq!(
        media["download_url"],
        format!(
            "/api/v1/projects/media/{}/download",
            media["id"].as_str().unwrap()
        )
    );
    assert!(
        media.get("storage_key").is_none(),
        "the key is not on the wire"
    );

    let (status, _, feed) = send(
        &app,
        "GET",
        &format!("/{project}/updates"),
        None,
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{feed}");
    assert_eq!(feed["items"].as_array().unwrap().len(), 1);
    assert_eq!(feed["items"][0]["id"], update_id);
    assert_eq!(feed["items"][0]["media"][0]["id"], media["id"]);
    assert!(feed["next_cursor"].is_null());

    let media_id = media["id"].as_str().unwrap().to_owned();
    let (status, headers, _) = send_raw(
        &app,
        "GET",
        &format!("/media/{media_id}/download"),
        Vec::new(),
        "application/json",
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("image/png")
    );
    assert_eq!(
        headers
            .get(header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok()),
        Some("inline; filename=\"site.png\"")
    );
    assert_eq!(
        headers
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("private, no-store")
    );
    assert!(headers.get(header::CONTENT_SECURITY_POLICY).is_some());

    let client = member(&app, Role::Client);
    grant(&app, &client, Role::WorkspaceAdmin);
    let (status, _, listed) = send(
        &app,
        "GET",
        &format!("/workspaces/{}", app.workspace.0),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed[0]["milestones_total"], 3);
    assert_eq!(listed[0]["milestones_completed"], 1, "1 of 3");
    let (status, _, feed) = send(
        &app,
        "GET",
        &format!("/{project}/updates"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{feed}");
    assert_eq!(feed["items"][0]["media"][0]["id"], media_id);
    let (status, _, _) = send_raw(
        &app,
        "GET",
        &format!("/media/{media_id}/download"),
        Vec::new(),
        "application/json",
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the client sees the photo");
    let (status, _, created) = send(
        &app,
        "POST",
        &format!("/workspaces/{}", app.workspace.0),
        Some(project_body()),
        Some(&client),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "a client creates a project: {created}"
    );
    let client_project = created["id"].as_str().expect("id").to_owned();
    let (status, _, updated) = send(
        &app,
        "PATCH",
        &format!("/{client_project}"),
        Some(json!({
            "name": "Client Renamed",
            "planned_budget": "1300000.00",
            "start_date": "2026-02-01",
            "target_completion_date": "2027-01-31",
        })),
        Some(&client),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a client edits the project: {updated}"
    );
    assert_eq!(updated["name"], "Client Renamed");
    assert_eq!(updated["planned_budget"], "1300000.00");
    assert_eq!(updated["start_date"], "2026-02-01");
    assert_eq!(updated["target_completion_date"], "2027-01-31");
    let (status, _, updated) = send(
        &app,
        "PATCH",
        &format!("/{client_project}"),
        Some(json!({ "status": "completed" })),
        Some(&client),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a client completes the project: {updated}"
    );
    assert_eq!(updated["status"], "completed");
    let (status, _, updated) = send(
        &app,
        "PATCH",
        &format!("/{client_project}"),
        Some(json!({ "status": "archived" })),
        Some(&client),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a client archives the project: {updated}"
    );
    assert_eq!(updated["status"], "archived");
    let (status, _, response) = send(
        &app,
        "PATCH",
        &format!("/{client_project}"),
        Some(json!({ "name": "" })),
        Some(&client),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::BAD_REQUEST,
        "bad_request",
        "name must be 1 to 120 characters",
        "a client's project edit is validated after authorization",
    );
    for (method, path, body) in [
        (
            "POST",
            format!("/{project}/milestones"),
            Some(json!({ "title": "x" })),
        ),
        (
            "PATCH",
            format!("/{project}/milestones/{first}"),
            Some(json!({ "status": "in_progress" })),
        ),
        (
            "POST",
            format!("/{project}/updates"),
            Some(json!({ "title": "x", "body": "y" })),
        ),
    ] {
        let (status, _, response) = send(&app, method, &path, body, Some(&client)).await;
        assert_error(
            status,
            &response,
            StatusCode::FORBIDDEN,
            "forbidden",
            "forbidden",
            &format!("a client: {method} {path}"),
        );
    }
    let (status, _, response) = send_raw(
        &app,
        "POST",
        &format!("/{project}/updates/{update_id}/media"),
        multipart("file", Some("x.png"), "image/png", PNG),
        "multipart/form-data; boundary=propty",
        Some(&client),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::FORBIDDEN,
        "forbidden",
        "forbidden",
        "a client uploads",
    );
}

#[tokio::test]
async fn a_locked_project_answers_conflict_over_http() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let project = create_project(&app, &dev).await;
    let project = project["id"].as_str().expect("id").to_owned();
    let milestone = create_milestone(&app, &dev, &project, "Foundation").await;
    let update = create_update(&app, &dev, &project, None).await;
    let (status, _, media) = send_raw(
        &app,
        "POST",
        &format!(
            "/{project}/updates/{}/media",
            update["id"].as_str().unwrap()
        ),
        multipart("file", Some("site.png"), "image/png", PNG),
        MULTIPART,
        Some(&dev),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "uploaded before the lock: {media}"
    );
    let (status, _, _) = send(
        &app,
        "PATCH",
        &format!("/{project}"),
        Some(json!({ "status": "completed" })),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let first = milestone["id"].as_str().unwrap().to_owned();
    let update_id = update["id"].as_str().unwrap().to_owned();
    let writes = [
        send(
            &app,
            "POST",
            &format!("/{project}/milestones"),
            Some(json!({ "title": "x" })),
            Some(&dev),
        )
        .await,
        send(
            &app,
            "PUT",
            &format!("/{project}/milestones/order"),
            Some(json!({ "milestone_ids": [milestone["id"].as_str().unwrap()] })),
            Some(&dev),
        )
        .await,
        send(
            &app,
            "DELETE",
            &format!("/media/{}", media["id"].as_str().unwrap()),
            None,
            Some(&dev),
        )
        .await,
        send(
            &app,
            "PATCH",
            &format!("/{project}/milestones/{first}"),
            Some(json!({ "status": "in_progress" })),
            Some(&dev),
        )
        .await,
        send(
            &app,
            "POST",
            &format!("/{project}/updates"),
            Some(json!({ "title": "x", "body": "y" })),
            Some(&dev),
        )
        .await,
        send(
            &app,
            "PATCH",
            &format!("/{project}"),
            Some(json!({ "name": "x" })),
            Some(&dev),
        )
        .await,
        send_raw(
            &app,
            "POST",
            &format!("/{project}/updates/{update_id}/media"),
            multipart("file", Some("x.png"), "image/png", PNG),
            "multipart/form-data; boundary=propty",
            Some(&dev),
        )
        .await,
    ];
    for (status, _, body) in writes {
        assert_error(
            status,
            &body,
            StatusCode::CONFLICT,
            "conflict",
            "project is completed",
            "a write on a completed project",
        );
    }
    let (status, _, reopened) = send(
        &app,
        "PATCH",
        &format!("/{project}"),
        Some(json!({ "status": "in_progress" })),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reopened}");
    assert_eq!(reopened["status"], "in_progress");
}

#[tokio::test]
async fn nullable_fields_clear_with_null_and_absent_fields_stay() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let project = create_project(&app, &dev).await;
    let project = project["id"].as_str().expect("id").to_owned();
    let milestone = create_milestone(&app, &dev, &project, "Foundation").await;

    let (status, _, patched) = send(
        &app,
        "PATCH",
        &format!("/{project}"),
        Some(json!({ "description": "Two duplexes" })),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["location"], "Plot 7, Lekki", "absent");
    let (status, _, patched) = send(
        &app,
        "PATCH",
        &format!("/{project}"),
        Some(json!({ "location": null })),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert!(
        patched["location"].is_null(),
        "cleared with null: {patched}"
    );

    let first = milestone["id"].as_str().unwrap().to_owned();
    let (status, _, patched) = send(
        &app,
        "PATCH",
        &format!("/{project}/milestones/{first}"),
        Some(json!({ "allocated_budget": null, "target_date": null })),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert!(
        patched["allocated_budget"].is_null() && patched["target_date"].is_null(),
        "{patched}"
    );
    assert_eq!(patched["title"], "Foundation", "absent");
    let (status, _, patched) = send(
        &app,
        "PATCH",
        &format!("/{project}/milestones/{first}"),
        Some(json!({ "allocated_budget": "300.5", "sequence_order": 5 })),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["allocated_budget"], "300.50");
    assert_eq!(patched["sequence_order"], 5);
}

#[tokio::test]
async fn the_feed_pages_with_a_cursor_and_filters_by_milestone() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let project = create_project(&app, &dev).await;
    let project = project["id"].as_str().expect("id").to_owned();
    let foundation = create_milestone(&app, &dev, &project, "Foundation").await;
    let foundation = foundation["id"].as_str().unwrap().to_owned();
    for (index, (milestone, at)) in [
        (None, "2026-01-10T08:00:00Z"),
        (Some(&foundation), "2026-01-12T08:00:00Z"),
        (None, "2026-01-11T08:00:00Z"),
        (Some(&foundation), "2026-01-13T08:00:00Z"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut body =
            json!({ "title": format!("Visit {index}"), "body": "Notes.", "recorded_at": at });
        if let Some(milestone) = milestone {
            body["milestone_id"] = json!(milestone);
        }
        let (status, _, created) = send(
            &app,
            "POST",
            &format!("/{project}/updates"),
            Some(body),
            Some(&dev),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
    }

    let (status, _, page) = send(
        &app,
        "GET",
        &format!("/{project}/updates?limit=3"),
        None,
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let titles: Vec<&str> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Visit 3", "Visit 1", "Visit 2"], "newest first");
    let cursor = page["next_cursor"].as_str().expect("more pages");
    let (status, _, page) = send(
        &app,
        "GET",
        &format!("/{project}/updates?limit=3&cursor={cursor}"),
        None,
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["items"][0]["title"], "Visit 0");
    assert!(page["next_cursor"].is_null(), "the last page");

    let (status, _, page) = send(
        &app,
        "GET",
        &format!("/{project}/updates?milestone_id={foundation}"),
        None,
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let titles: Vec<&str> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Visit 3", "Visit 1"]);
}

#[tokio::test]
async fn invalid_input_answers_in_the_error_contract() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let workspace = app.workspace.0.to_string();
    let project = create_project(&app, &dev).await;
    let project = project["id"].as_str().expect("id").to_owned();
    let milestone = create_milestone(&app, &dev, &project, "Foundation").await;
    let first = milestone["id"].as_str().unwrap().to_owned();

    let cases: Vec<(&str, String, Value, &str)> = vec![
        (
            "POST",
            format!("/workspaces/{workspace}"),
            json!({ "name": " ", "planned_budget": "1", "currency": "NGN", "start_date": "2026-01-15", "target_completion_date": "2026-12-15" }),
            "name must be 1 to 120 characters",
        ),
        (
            "POST",
            format!("/workspaces/{workspace}"),
            json!({ "name": "x", "planned_budget": "1", "currency": "NGN", "start_date": "2026-12-15", "target_completion_date": "2026-01-15" }),
            "target_completion_date must be on or after start_date",
        ),
        (
            "POST",
            format!("/workspaces/{workspace}"),
            json!({ "name": "x", "planned_budget": "-1", "currency": "NGN", "start_date": "2026-01-15", "target_completion_date": "2026-12-15" }),
            "planned_budget must be zero or more",
        ),
        (
            "POST",
            format!("/workspaces/{workspace}"),
            json!({ "name": "x", "planned_budget": "1.234", "currency": "NGN", "start_date": "2026-01-15", "target_completion_date": "2026-12-15" }),
            "planned_budget must be a decimal amount with at most two fraction digits",
        ),
        (
            "POST",
            format!("/workspaces/{workspace}"),
            json!({ "name": "x", "planned_budget": "10000000000000.00", "currency": "NGN", "start_date": "2026-01-15", "target_completion_date": "2026-12-15" }),
            "planned_budget must be at most 9999999999999.99",
        ),
        (
            "POST",
            format!("/workspaces/{workspace}"),
            json!({ "name": "x", "planned_budget": "1", "currency": "ngn", "start_date": "2026-01-15", "target_completion_date": "2026-12-15" }),
            "currency must be three uppercase ISO 4217 letters",
        ),
        (
            "POST",
            format!("/workspaces/{workspace}"),
            json!({ "name": "x", "planned_budget": "1", "currency": "NGN", "start_date": "2026-01-15" }),
            "target_completion_date",
        ),
        (
            "PATCH",
            format!("/{project}"),
            json!({ "status": "done" }),
            "status must be one of planning, in_progress, on_hold, completed, archived",
        ),
        (
            "PATCH",
            format!("/{project}"),
            json!({ "currency": "US" }),
            "currency must be three uppercase ISO 4217 letters",
        ),
        (
            "POST",
            format!("/workspaces/{workspace}"),
            json!({ "name": "x", "planned_budget": "1", "currency": "ABC", "start_date": "2026-01-15", "target_completion_date": "2026-12-15" }),
            "currency must be one of NGN, USD, GBP, EUR, GHS, KES, ZAR",
        ),
        (
            "PATCH",
            format!("/{project}"),
            json!({ "currency": "ABC" }),
            "currency must be one of NGN, USD, GBP, EUR, GHS, KES, ZAR",
        ),
        (
            "POST",
            format!("/{project}/milestones"),
            json!({ "title": "x", "sequence_order": 0 }),
            "sequence_order must be 1 or more",
        ),
        (
            "POST",
            format!("/{project}/milestones"),
            json!({ "title": "x", "allocated_budget": "-5" }),
            "allocated_budget must be zero or more",
        ),
        (
            "PATCH",
            format!("/{project}/milestones/{first}"),
            json!({ "status": "done" }),
            "status must be one of not_started, in_progress, completed",
        ),
        (
            "PATCH",
            format!("/{project}/milestones/{first}"),
            json!({ "title": "" }),
            "title must be 1 to 120 characters",
        ),
        (
            "POST",
            format!("/{project}/updates"),
            json!({ "title": "x", "body": " " }),
            "body must be 1 to 10000 characters",
        ),
        (
            "POST",
            format!("/{project}/updates"),
            json!({ "title": "x", "body": "y", "recorded_at": "2999-01-01T00:00:00Z" }),
            "recorded_at must not be in the future",
        ),
        (
            "GET",
            format!("/{project}/updates?limit=0"),
            Value::Null,
            "limit must be 1 to 100",
        ),
        (
            "GET",
            format!("/{project}/updates?limit=101"),
            Value::Null,
            "limit must be 1 to 100",
        ),
        (
            "GET",
            format!("/{project}/updates?limit=x"),
            Value::Null,
            "limit",
        ),
        (
            "GET",
            format!("/{project}/updates?cursor=nope"),
            Value::Null,
            "cursor must be one the feed issued",
        ),
    ];
    for (method, path, body, needle) in cases {
        let (status, headers, response) = send(
            &app,
            method,
            &path,
            if body.is_null() { None } else { Some(body) },
            Some(&dev),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "{method} {path}: {response}"
        );
        assert_eq!(
            response["error"]["code"], "bad_request",
            "{method} {path}: {response}"
        );
        let message = response["error"]["message"].as_str().expect("message");
        assert!(
            message.contains(needle),
            "{method} {path}: {message:?} lacks {needle:?}"
        );
        assert_eq!(
            headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
    }

    let (status, _, response) = send(
        &app,
        "GET",
        &format!("/{project}/updates?cursor=%00&limit=1"),
        None,
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");

    for (method, path) in [
        ("PATCH", format!("/{project}/milestones/not-a-uuid")),
        ("GET", "/workspaces/not-a-uuid".to_string()),
        ("PATCH", "/not-a-uuid".to_string()),
        ("GET", "/media/not-a-uuid/download".to_string()),
        ("POST", format!("/{project}/updates/not-a-uuid/media")),
    ] {
        let (status, _, response) = send(&app, method, &path, Some(json!({})), Some(&dev)).await;
        assert_error(
            status,
            &response,
            StatusCode::NOT_FOUND,
            "not_found",
            "route not found",
            &path,
        );
    }

    for (method, path, body) in [
        (
            "POST",
            format!("/{project}/updates"),
            Some(json!({ "title": "x", "body": "y", "milestone_id": Uuid::new_v4().to_string() })),
        ),
        (
            "PATCH",
            format!("/{project}/milestones/{}", Uuid::new_v4()),
            Some(json!({})),
        ),
        (
            "GET",
            format!("/{project}/updates?milestone_id={}", Uuid::new_v4()),
            None,
        ),
    ] {
        let (status, _, response) = send(&app, method, &path, body, Some(&dev)).await;
        assert_error(
            status,
            &response,
            StatusCode::NOT_FOUND,
            "not_found",
            "milestone not found",
            &format!("a milestone outside the project: {method} {path}"),
        );
    }

    let (status, headers, response) = send_raw(
        &app,
        "POST",
        &format!("/workspaces/{workspace}"),
        b"{not json".to_vec(),
        "application/json",
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
    assert_eq!(response["error"]["code"], "bad_request", "{response}");
    assert!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .starts_with("application/json")
    );

    let (status, _, response) = send(
        &app,
        "GET",
        &format!("/{}", Uuid::new_v4()),
        None,
        Some(&dev),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "project not found",
        "a missing project",
    );
}

#[tokio::test]
async fn uploads_are_checked_at_the_boundary() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let project = create_project(&app, &dev).await;
    let project = project["id"].as_str().expect("id").to_owned();
    let update = create_update(&app, &dev, &project, None).await;
    let path = format!(
        "/{project}/updates/{}/media",
        update["id"].as_str().unwrap()
    );
    let upload = |file_name: &str, content_type: &str, bytes: &[u8]| {
        multipart("file", Some(file_name), content_type, bytes)
    };
    let boundary = "multipart/form-data; boundary=propty";

    let cases: Vec<(Vec<u8>, StatusCode, &str, &str)> = vec![
        (
            upload("fake.png", "image/png", b"<html>"),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "file must be the bytes of image/png",
        ),
        (
            upload("site.svg", "image/svg+xml", b"<svg/>"),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "content_type must be one of",
        ),
        (
            upload("notes.txt", "text/plain", b"notes"),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "content_type must be one of",
        ),
        (
            upload("empty.jpg", "image/jpeg", b""),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "file must not be empty",
        ),
        (
            multipart("title", None, "text/plain", b"a plain field"),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "file must be a file part",
        ),
        (
            Vec::new(),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "file must be a file part",
        ),
    ];
    for (body, status, code, needle) in cases {
        let (got, _, response) = send_raw(&app, "POST", &path, body, boundary, Some(&dev)).await;
        assert_eq!(got, status, "{response}");
        assert_eq!(response["error"]["code"], code, "{response}");
        let message = response["error"]["message"].as_str().expect("message");
        assert!(message.contains(needle), "{message:?} lacks {needle:?}");
    }

    let mut over = PNG.to_vec();
    over.resize(MAX_FILE_SIZE_BYTES + 1, 0);
    let (status, _, response) = send_raw(
        &app,
        "POST",
        &path,
        upload("big.png", "image/png", &over),
        boundary,
        Some(&dev),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
        "file is above 10 MiB",
        "one byte over the limit",
    );
    let mut huge = PNG.to_vec();
    huge.resize(MAX_FILE_SIZE_BYTES + 2_000_000, 0);
    let (status, _, response) = send_raw(
        &app,
        "POST",
        &path,
        upload("huge.png", "image/png", &huge),
        boundary,
        Some(&dev),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
        "file is above 10 MiB",
        "the server's own body limit cuts a body far over, in the error contract",
    );

    let (status, _, response) = send(
        &app,
        "GET",
        &format!("/{project}/updates"),
        None,
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert!(
        response["items"][0]["media"].as_array().unwrap().is_empty(),
        "nothing refused was stored: {response}"
    );

    let mut two = Vec::new();
    two.extend_from_slice(b"--propty\r\n");
    two.extend_from_slice(b"Content-Disposition: form-data; name=\"file\"; filename=\"a.png\"\r\nContent-Type: image/png\r\n\r\n");
    two.extend_from_slice(PNG);
    two.extend_from_slice(b"\r\n");
    two.extend_from_slice(&multipart("file", Some("b.png"), "image/png", PNG));
    let (status, _, response) = send_raw(&app, "POST", &path, two, boundary, Some(&dev)).await;
    assert_error(
        status,
        &response,
        StatusCode::BAD_REQUEST,
        "bad_request",
        "file must be the only part of the request",
        "two files in one request",
    );
}

#[tokio::test]
async fn a_pdf_downloads_as_an_attachment_with_an_ascii_name() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let project = create_project(&app, &dev).await;
    let project = project["id"].as_str().expect("id").to_owned();
    let update = create_update(&app, &dev, &project, None).await;
    let path = format!(
        "/{project}/updates/{}/media",
        update["id"].as_str().unwrap()
    );
    let pdf = b"%PDF-1.7 rest";
    let (status, _, media) = send_raw(
        &app,
        "POST",
        &path,
        multipart(
            "file",
            Some("rapport d'\u{e9}t\u{e9}.pdf"),
            "application/pdf",
            pdf,
        ),
        "multipart/form-data; boundary=propty",
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{media}");
    assert_eq!(
        media["file_name"], "rapport d'\u{e9}t\u{e9}.pdf",
        "the stored name keeps its accents"
    );

    let media_id = media["id"].as_str().unwrap().to_owned();
    let (status, headers, _) = send_raw(
        &app,
        "GET",
        &format!("/media/{media_id}/download"),
        Vec::new(),
        "application/json",
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/pdf")
    );
    let disposition = headers
        .get(header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .expect("a disposition");
    assert!(
        disposition.starts_with("attachment; filename=\""),
        "{disposition}"
    );
    assert!(
        disposition.is_ascii(),
        "a header carries visible ASCII only: {disposition}"
    );
    assert!(!disposition.contains('\u{e9}'), "{disposition}");
}

#[tokio::test]
async fn a_workspace_scoped_route_and_an_id_route_do_not_shadow_each_other() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let (status, _, response) = send(
        &app,
        "GET",
        &format!("/workspaces/{}", app.workspace.0),
        None,
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the list route: {response}");
    let (status, _, response) = send(&app, "GET", "/workspaces", None, Some(&dev)).await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "route not found",
        "a bare word where an id goes",
    );
    let (status, _, response) = send(&app, "GET", "/projects", None, Some(&dev)).await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "route not found",
        "a reserved word",
    );
    let (status, _, response) = send(&app, "POST", "/media/x/download", None, Some(&dev)).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{response}");
}

async fn feed_size(app: &App, token: &str, project: &str) -> usize {
    let (status, _, feed) = send(
        app,
        "GET",
        &format!("/{project}/updates"),
        None,
        Some(token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{feed}");
    feed["items"].as_array().expect("items").len()
}

#[tokio::test]
async fn an_update_is_created_with_its_files_in_one_request() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let project = create_project(&app, &dev).await;
    let project = project["id"].as_str().expect("id").to_owned();
    let path = format!("/{project}/updates");

    let update = json!({ "title": "Week 5", "body": "Ring beam poured." });
    let files = [
        ("site.png", "image/png", PNG),
        ("plan.pdf", "application/pdf", b"%PDF-1.7 plan".as_slice()),
    ];
    let (status, _, created) = send_raw(
        &app,
        "POST",
        &path,
        update_with_files(&update, &files),
        MULTIPART,
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["title"], "Week 5");
    let media = created["media"].as_array().expect("media");
    assert_eq!(media.len(), 2);
    assert_eq!(media[0]["file_name"], "site.png");
    assert_eq!(media[1]["content_type"], "application/pdf");
    assert_eq!(media[1]["file_size_bytes"], b"%PDF-1.7 plan".len());
    assert!(
        media
            .iter()
            .all(|m| m["progress_update_id"] == created["id"]),
        "{created}"
    );
    for (attachment, kind) in media.iter().zip(["image/png", "application/pdf"]) {
        let (status, headers, _) = send_raw(
            &app,
            "GET",
            attachment["download_url"].as_str().expect("url"),
            Vec::new(),
            "application/json",
            Some(&dev),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(kind)
        );
    }
    assert_eq!(feed_size(&app, &dev, &project).await, 1);

    // One bad file refuses the whole request; the feed is as it was.
    let refused: Vec<(Vec<u8>, StatusCode, &str, &str)> = vec![
        (
            update_with_files(
                &update,
                &[
                    ("site.png", "image/png", PNG),
                    ("fake.png", "image/png", b"<html>".as_slice()),
                ],
            ),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "file must be the bytes of image/png",
        ),
        (
            update_with_files(
                &update,
                &(0..6)
                    .map(|_| ("site.png", "image/png", PNG))
                    .collect::<Vec<_>>(),
            ),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "files must be at most 5",
        ),
        (
            update_with_files(&json!({ "title": " ", "body": "y" }), &[]),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "title must be 1 to 160 characters",
        ),
        (
            update_with_files(
                &json!({ "title": "x", "body": "y", "recorded_at": "2999-01-01T00:00:00Z" }),
                &[],
            ),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "recorded_at must not be in the future",
        ),
        (
            finish({
                let mut body = Vec::new();
                part(&mut body, "update", None, "application/json", b"{not json");
                body
            }),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "update",
        ),
        (
            multipart("file", Some("site.png"), "image/png", PNG),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "update must have one update part and file parts",
        ),
        (
            finish({
                let mut body = Vec::new();
                part(
                    &mut body,
                    "update",
                    None,
                    "application/json",
                    update.to_string().as_bytes(),
                );
                part(
                    &mut body,
                    "update",
                    None,
                    "application/json",
                    update.to_string().as_bytes(),
                );
                body
            }),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "update must have one update part and file parts",
        ),
        (
            finish({
                let mut body = Vec::new();
                part(
                    &mut body,
                    "update",
                    None,
                    "application/json",
                    update.to_string().as_bytes(),
                );
                part(&mut body, "photo", Some("x.png"), "image/png", PNG);
                body
            }),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "update must have one update part and file parts",
        ),
    ];
    for (body, status, code, needle) in refused {
        let (got, _, response) = send_raw(&app, "POST", &path, body, MULTIPART, Some(&dev)).await;
        assert_eq!(got, status, "{response}");
        assert_eq!(response["error"]["code"], code, "{response}");
        let message = response["error"]["message"].as_str().expect("message");
        assert!(message.contains(needle), "{message:?} lacks {needle:?}");
    }
    assert_eq!(
        feed_size(&app, &dev, &project).await,
        1,
        "nothing refused was stored"
    );

    let mut giant = PNG.to_vec();
    giant.resize(MAX_FILE_SIZE_BYTES + 1, 0);
    let (status, _, response) = send_raw(
        &app,
        "POST",
        &path,
        update_with_files(&update, &[("big.png", "image/png", &giant)]),
        MULTIPART,
        Some(&dev),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
        "file is above 10 MiB",
        "a file over 10 MiB in the create request",
    );
    assert_eq!(
        feed_size(&app, &dev, &project).await,
        1,
        "nothing refused was stored"
    );

    // The JSON form of the same route is checked by length before it is read.
    let big = json!({ "title": "x", "body": "a".repeat(1_048_600) });
    let (status, _, response) = send(&app, "POST", &path, Some(big), Some(&dev)).await;
    assert_error(
        status,
        &response,
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
        "the request body is above 1 MiB",
        "an oversized JSON body",
    );
    assert_eq!(feed_size(&app, &dev, &project).await, 1);
}

#[tokio::test]
async fn milestones_are_reordered_as_one_list() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let project = create_project(&app, &dev).await;
    let project = project["id"].as_str().expect("id").to_owned();
    let mut ids = Vec::new();
    for title in ["Foundation", "Framing", "Roof"] {
        ids.push(
            create_milestone(&app, &dev, &project, title).await["id"]
                .as_str()
                .expect("id")
                .to_owned(),
        );
    }
    let path = format!("/{project}/milestones/order");

    let reversed: Vec<&str> = ids.iter().rev().map(String::as_str).collect();
    let (status, _, listed) = send(
        &app,
        "PUT",
        &path,
        Some(json!({ "milestone_ids": reversed })),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let got: Vec<&str> = listed
        .as_array()
        .expect("a list")
        .iter()
        .map(|m| m["id"].as_str().expect("id"))
        .collect();
    assert_eq!(got, reversed, "the response is the new order");
    assert_eq!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["sequence_order"].as_u64().expect("order"))
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let (_, _, stored) = send(
        &app,
        "GET",
        &format!("/{project}/milestones"),
        None,
        Some(&dev),
    )
    .await;
    let got: Vec<&str> = stored
        .as_array()
        .expect("a list")
        .iter()
        .map(|m| m["id"].as_str().expect("id"))
        .collect();
    assert_eq!(got, reversed, "the stored order is the new order");

    for (label, order) in [
        ("one left out", json!([ids[0], ids[1]])),
        ("a duplicate", json!([ids[0], ids[0], ids[2]])),
        (
            "a milestone of another project",
            json!([ids[0], ids[1], Uuid::new_v4().to_string()]),
        ),
    ] {
        let (status, _, response) = send(
            &app,
            "PUT",
            &path,
            Some(json!({ "milestone_ids": order })),
            Some(&dev),
        )
        .await;
        assert_error(
            status,
            &response,
            StatusCode::BAD_REQUEST,
            "bad_request",
            "milestone_ids must be every milestone of the project, once",
            label,
        );
    }
    let (_, _, response) = send(
        &app,
        "PUT",
        &path,
        Some(json!({ "milestone_ids": ["not-a-uuid"] })),
        Some(&dev),
    )
    .await;
    assert_eq!(response["error"]["code"], "bad_request", "{response}");
    let (_, _, response) = send(&app, "PUT", &path, Some(json!({})), Some(&dev)).await;
    assert_eq!(response["error"]["code"], "bad_request", "{response}");

    let (status, _, response) = send(
        &app,
        "PATCH",
        &format!("/{project}/milestones/order"),
        Some(json!({})),
        Some(&dev),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::METHOD_NOT_ALLOWED,
        "the order route answers PUT only: {response}"
    );
    let (status, _, _) = send(
        &app,
        "PUT",
        &format!("/{project}/milestones/{}", ids[0]),
        Some(json!({})),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn an_attachment_is_deleted_by_its_developer_and_gone_for_everyone() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let client = member(&app, Role::Client);
    let project = create_project(&app, &dev).await;
    let project = project["id"].as_str().expect("id").to_owned();
    let update = create_update(&app, &dev, &project, None).await;
    let upload_path = format!(
        "/{project}/updates/{}/media",
        update["id"].as_str().unwrap()
    );
    let (status, _, media) = send_raw(
        &app,
        "POST",
        &upload_path,
        multipart("file", Some("site.png"), "image/png", PNG),
        MULTIPART,
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{media}");
    let media_id = media["id"].as_str().unwrap().to_owned();
    let download = format!("/media/{media_id}/download");
    let delete = format!("/media/{media_id}");

    let (status, _, _) = send_raw(
        &app,
        "GET",
        &download,
        Vec::new(),
        "application/json",
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the client sees it first");

    let (status, _, response) = send(&app, "DELETE", &delete, None, Some(&client)).await;
    assert_error(
        status,
        &response,
        StatusCode::FORBIDDEN,
        "forbidden",
        "forbidden",
        "a client deletes",
    );

    let (status, _, response) = send(&app, "DELETE", &delete, None, Some(&dev)).await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "204 and no body: {response}"
    );
    assert!(response.is_null(), "{response}");

    for (label, token) in [("the developer", &dev), ("the client", &client)] {
        let (status, _, response) = send(&app, "GET", &download, None, Some(token)).await;
        assert_error(
            status,
            &response,
            StatusCode::NOT_FOUND,
            "not_found",
            "attachment not found",
            label,
        );
    }
    let (status, _, response) = send(&app, "DELETE", &delete, None, Some(&dev)).await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "attachment not found",
        "twice",
    );

    let (_, _, feed) = send(
        &app,
        "GET",
        &format!("/{project}/updates"),
        None,
        Some(&dev),
    )
    .await;
    assert_eq!(
        feed["items"].as_array().unwrap().len(),
        1,
        "the update stays: {feed}"
    );
    assert!(
        feed["items"][0]["media"].as_array().unwrap().is_empty(),
        "{feed}"
    );

    let (status, _, response) = send(&app, "DELETE", "/media/not-a-uuid", None, Some(&dev)).await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "route not found",
        "a word where an id goes",
    );
}

#[tokio::test]
async fn a_project_currency_is_supported_and_immutable_after_creation() {
    let app = app();
    let dev = member(&app, Role::WorkspaceAdmin);
    let mut body = project_body();
    body["currency"] = json!("USD");
    let (status, _, created) = send(
        &app,
        "POST",
        &format!("/workspaces/{}", app.workspace.0),
        Some(body),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["currency"], "USD");
    let project = created["id"].as_str().expect("id").to_owned();

    let (status, _, updated) = send(
        &app,
        "PATCH",
        &format!("/{project}"),
        Some(json!({ "currency": "USD", "name": "Renamed" })),
        Some(&dev),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["currency"], "USD");
    assert_eq!(updated["name"], "Renamed");

    let (status, _, response) = send(
        &app,
        "PATCH",
        &format!("/{project}"),
        Some(json!({ "currency": "NGN" })),
        Some(&dev),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::BAD_REQUEST,
        "bad_request",
        "currency cannot be changed after the project is created",
        "currency is immutable",
    );
}
