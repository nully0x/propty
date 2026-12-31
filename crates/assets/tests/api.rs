use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use chrono::{Duration as ChronoDuration, Utc};
use propty_assets::AssetsService;
use propty_assets::adapters::http::router;
use propty_assets::in_memory::{InMemory, MemoryStorage};
use propty_assets::ports::outbound::{
    AssetAccess, MembershipGrantPort, ProjectAccess, ProjectHandoverData, ProjectHandoverPort,
    SessionResolver, WorkspaceAccess, WorkspaceAccessPort,
};
use propty_core::{AppError, AssetId, ProjectId, ProjectStatus, Role, UserId, WorkspaceId};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const BASE: &str = "/api/v1/assets";
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
const PDF: &[u8] = b"%PDF-1.7 plan";

type Sessions = HashMap<String, UserId>;
type WorkspaceKey = (WorkspaceId, UserId);
type ProjectKey = (WorkspaceId, ProjectId, UserId);
type AssetKey = (WorkspaceId, AssetId, UserId);
type WorkspaceRoles = Arc<Mutex<HashMap<WorkspaceKey, Vec<Role>>>>;
type ProjectRoles = Arc<Mutex<HashMap<ProjectKey, Vec<Role>>>>;
type AssetRoles = Arc<Mutex<HashMap<AssetKey, Vec<Role>>>>;

#[derive(Clone, Default)]
struct TestAccess {
    admins: Arc<Mutex<Vec<WorkspaceKey>>>,
    workspace_roles: WorkspaceRoles,
    project_roles: ProjectRoles,
    asset_roles: AssetRoles,
}

impl TestAccess {
    fn admin(&self, workspace: WorkspaceId, user: UserId) {
        self.admins.lock().unwrap().push((workspace, user));
    }
    fn workspace_role(&self, workspace: WorkspaceId, user: UserId, role: Role) {
        self.workspace_roles
            .lock()
            .unwrap()
            .entry((workspace, user))
            .or_default()
            .push(role);
    }
    fn project_role(&self, workspace: WorkspaceId, project: ProjectId, user: UserId, role: Role) {
        self.project_roles
            .lock()
            .unwrap()
            .entry((workspace, project, user))
            .or_default()
            .push(role);
    }
    fn asset_role(&self, workspace: WorkspaceId, asset: AssetId, user: UserId, role: Role) {
        self.asset_roles
            .lock()
            .unwrap()
            .entry((workspace, asset, user))
            .or_default()
            .push(role);
    }
    fn is_member(&self, workspace: WorkspaceId, user: UserId) -> bool {
        self.admins.lock().unwrap().contains(&(workspace, user))
            || self
                .workspace_roles
                .lock()
                .unwrap()
                .contains_key(&(workspace, user))
            || self
                .project_roles
                .lock()
                .unwrap()
                .keys()
                .any(|(w, _, u)| *w == workspace && *u == user)
            || self
                .asset_roles
                .lock()
                .unwrap()
                .keys()
                .any(|(w, _, u)| *w == workspace && *u == user)
    }
}

#[async_trait]
impl WorkspaceAccessPort for TestAccess {
    async fn workspace_access(
        &self,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Option<WorkspaceAccess>, AppError> {
        if !self.is_member(workspace, user) {
            return Ok(None);
        }
        if self.admins.lock().unwrap().contains(&(workspace, user)) {
            return Ok(Some(WorkspaceAccess::Admin));
        }
        let mut roles = self
            .workspace_roles
            .lock()
            .unwrap()
            .get(&(workspace, user))
            .cloned()
            .unwrap_or_default();
        let project_roles: Vec<Role> = self
            .project_roles
            .lock()
            .unwrap()
            .iter()
            .filter(|((w, _, u), _)| *w == workspace && *u == user)
            .flat_map(|(_, roles)| roles.clone())
            .collect();
        roles.extend(project_roles);
        let mut asset_ids = Vec::new();
        for ((w, asset, u), roles_granted) in self.asset_roles.lock().unwrap().iter() {
            if *w == workspace && *u == user {
                asset_ids.push(*asset);
                roles.extend(roles_granted.clone());
            }
        }
        asset_ids.sort_by_key(|id| id.0);
        asset_ids.dedup();
        Ok(Some(WorkspaceAccess::Scoped { roles, asset_ids }))
    }

    async fn project_access(
        &self,
        workspace: WorkspaceId,
        project: ProjectId,
        user: UserId,
    ) -> Result<Option<ProjectAccess>, AppError> {
        if !self.is_member(workspace, user) {
            return Ok(None);
        }
        let admin = self.admins.lock().unwrap().contains(&(workspace, user));
        let roles = self
            .project_roles
            .lock()
            .unwrap()
            .get(&(workspace, project, user))
            .cloned()
            .unwrap_or_default();
        Ok(Some(ProjectAccess { admin, roles }))
    }

    async fn asset_access(
        &self,
        workspace: WorkspaceId,
        asset: AssetId,
        user: UserId,
    ) -> Result<Option<AssetAccess>, AppError> {
        if !self.is_member(workspace, user) {
            return Ok(None);
        }
        let admin = self.admins.lock().unwrap().contains(&(workspace, user));
        let roles = self
            .asset_roles
            .lock()
            .unwrap()
            .get(&(workspace, asset, user))
            .cloned()
            .unwrap_or_default();
        Ok(Some(AssetAccess { admin, roles }))
    }
}

#[derive(Clone, Default)]
struct TestSessions(Arc<Mutex<Sessions>>);

#[async_trait]
impl SessionResolver for TestSessions {
    async fn resolve(&self, token: &str) -> Result<Option<UserId>, AppError> {
        Ok(self.0.lock().unwrap().get(token).copied())
    }
}

#[derive(Clone, Default)]
struct TestProjects(Arc<Mutex<HashMap<ProjectId, ProjectHandoverData>>>);

#[async_trait]
impl ProjectHandoverPort for TestProjects {
    async fn project_for_handover(
        &self,
        project: ProjectId,
    ) -> Result<Option<ProjectHandoverData>, AppError> {
        Ok(self.0.lock().unwrap().get(&project).cloned())
    }
}

#[derive(Clone, Default)]
struct TestMemberships(Arc<Mutex<Vec<(WorkspaceId, AssetId, UserId)>>>);

#[async_trait]
impl MembershipGrantPort for TestMemberships {
    async fn grant_asset_client(
        &self,
        workspace: WorkspaceId,
        asset: AssetId,
        user: UserId,
    ) -> Result<(), AppError> {
        self.0.lock().unwrap().push((workspace, asset, user));
        Ok(())
    }
}

struct App {
    router: Router,
    sessions: TestSessions,
    access: TestAccess,
    memberships: TestMemberships,
    workspace: WorkspaceId,
    project: ProjectId,
}

fn app() -> App {
    let access = TestAccess::default();
    let sessions = TestSessions::default();
    let projects = TestProjects::default();
    let memberships = TestMemberships::default();
    let store = InMemory::default();
    let workspace = WorkspaceId(Uuid::new_v4());
    let project = ProjectId(Uuid::new_v4());
    let client = UserId(Uuid::new_v4());
    projects.0.lock().unwrap().insert(
        project,
        ProjectHandoverData {
            workspace_id: workspace,
            name: "Lekki Villa".into(),
            location: Some("Plot 7, Lekki".into()),
            status: ProjectStatus::Completed,
            client_user_ids: vec![client],
        },
    );
    let service = AssetsService::new(
        Arc::new(store.clone()),
        Arc::new(access.clone()),
        Arc::new(projects),
        Arc::new(memberships.clone()),
        Arc::new(MemoryStorage::default()),
    );
    App {
        router: Router::new().nest(BASE, router(Arc::new(service), Arc::new(sessions.clone()))),
        sessions,
        access,
        memberships,
        workspace,
        project,
    }
}

fn member(app: &App, role: Role) -> String {
    let user = UserId(Uuid::new_v4());
    let token = format!("token-{}", Uuid::new_v4());
    app.sessions.0.lock().unwrap().insert(token.clone(), user);
    match role {
        Role::WorkspaceAdmin => app.access.admin(app.workspace, user),
        Role::Developer | Role::Client | Role::PropertyManager | Role::Tenant => {
            app.access.workspace_role(app.workspace, user, role)
        }
    }
    token
}

fn project_member(app: &App, project: ProjectId, role: Role) -> String {
    let user = UserId(Uuid::new_v4());
    let token = format!("token-{}", Uuid::new_v4());
    app.sessions.0.lock().unwrap().insert(token.clone(), user);
    app.access.project_role(app.workspace, project, user, role);
    token
}

fn asset_member(app: &App, asset: AssetId, role: Role) -> String {
    let user = UserId(Uuid::new_v4());
    let token = format!("token-{}", Uuid::new_v4());
    app.sessions.0.lock().unwrap().insert(token.clone(), user);
    app.access.asset_role(app.workspace, asset, user, role);
    token
}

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
    let raw = body.map(|v| v.to_string()).unwrap_or_default();
    send_raw(app, method, path, raw.into_bytes(), token).await
}

async fn send_raw(
    app: &App,
    method: &str,
    path: &str,
    body: Vec<u8>,
    token: Option<&str>,
) -> (StatusCode, HeaderMap, Value) {
    let path = if path.starts_with("/api") {
        path.to_owned()
    } else {
        format!("{BASE}{path}")
    };
    let mut request = Request::builder().method(method).uri(path);
    if token.is_some() {
        request = request.header(header::CONTENT_TYPE, "application/json");
    }
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .router
        .clone()
        .oneshot(request.body(Body::from(body)).expect("request"))
        .await
        .expect("served");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read");
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, value)
}

async fn send_bytes(
    app: &App,
    method: &str,
    path: &str,
    body: Vec<u8>,
    content_type: &str,
    token: Option<&str>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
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
        .oneshot(request.body(Body::from(body)).expect("request"))
        .await
        .expect("served");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read");
    (status, headers, bytes.to_vec())
}

fn multipart(
    document: &Value,
    file_name: &str,
    content_type: &str,
    bytes: &[u8],
) -> (String, Vec<u8>) {
    let boundary = "propty";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"document\"\r\nContent-Type: application/json\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(document.to_string().as_bytes());
    body.extend_from_slice(
        format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\nContent-Type: {content_type}\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

fn external_body() -> Value {
    json!({
        "name": "Palm Court",
        "asset_type": "residential",
        "location": "Victoria Island",
        "size": 120.5,
        "bedrooms": 3,
        "bathrooms": 2
    })
}

#[tokio::test]
async fn every_assets_route_requires_a_session() {
    let app = app();
    let asset = Uuid::new_v4();
    let document = Uuid::new_v4();
    let project = Uuid::new_v4();
    let routes = [
        ("POST", format!("/handover/{project}"), Some(json!({}))),
        (
            "POST",
            format!("/workspaces/{}/external", app.workspace.0),
            Some(json!({})),
        ),
        ("GET", format!("/workspaces/{}", app.workspace.0), None),
        ("GET", format!("/{asset}"), None),
        ("GET", format!("/projects/{project}/asset"), None),
        ("PATCH", format!("/{asset}"), Some(json!({}))),
        ("GET", format!("/{asset}/documents"), None),
        ("DELETE", format!("/documents/{document}"), None),
        ("GET", format!("/documents/{document}/download"), None),
        (
            "POST",
            format!("/workspaces/{}/import", app.workspace.0),
            Some(json!({})),
        ),
        (
            "POST",
            format!("/workspaces/{}/import/{document}/commit", app.workspace.0),
            None,
        ),
        (
            "GET",
            format!("/workspaces/{}/imports", app.workspace.0),
            None,
        ),
        ("GET", format!("/imports/{document}/download"), None),
    ];
    for (method, path, body) in routes {
        let (status, _, response) = send(&app, method, &path, body, None).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{method} {path}: {response}"
        );
        assert_eq!(response["error"]["code"], "unauthorized");
    }
}

fn project_access_on(app: &App, project: ProjectId, role: Role) -> String {
    project_member(app, project, role)
}

fn grant_asset(app: &App, asset: AssetId, role: Role) -> String {
    asset_member(app, asset, role)
}

#[tokio::test]
async fn handover_creates_an_asset_once_and_grants_clients_asset_scope() {
    let app = app();
    let owner = member(&app, Role::WorkspaceAdmin);
    let client_token = project_access_on(&app, app.project, Role::Client);

    let (status, _, asset) = send(
        &app,
        "POST",
        &format!("/handover/{}", app.project.0),
        Some(json!({ "asset_type": "residential", "size": 240.0, "bedrooms": 4, "bathrooms": 3 })),
        Some(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{asset}");
    let asset_id = asset["id"].as_str().expect("id");
    assert_eq!(asset["source_type"], "project_handover");
    assert_eq!(asset["source_project_id"], app.project.0.to_string());
    assert_eq!(asset["name"], "Lekki Villa");
    assert_eq!(asset["location"], "Plot 7, Lekki");
    assert_eq!(asset["asset_type"], "residential");
    assert_eq!(asset["status"], "active");
    assert!(asset["handed_over_at"].is_string());
    {
        let grants = app.memberships.0.lock().unwrap();
        assert_eq!(grants.len(), 1);
        assert_eq!(grants[0].1.0.to_string(), asset_id);
    }

    let (status, _, response) = send(
        &app,
        "POST",
        &format!("/handover/{}", app.project.0),
        Some(json!({})),
        Some(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{response}");
    assert_eq!(
        response["error"]["message"],
        "Project has already been handed over"
    );

    let (status, _, found) = send(
        &app,
        "GET",
        &format!("/projects/{}/asset", app.project.0),
        None,
        Some(&client_token),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["asset_id"], asset_id);

    let (status, _, response) = send(
        &app,
        "POST",
        &format!("/handover/{}", app.project.0),
        Some(json!({})),
        Some(&stranger(&app)),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
}

#[tokio::test]
async fn external_asset_and_vault_documents_follow_role_and_visibility_rules() {
    let app = app();
    let owner = member(&app, Role::WorkspaceAdmin);
    let (status, _, created) = send(
        &app,
        "POST",
        &format!("/workspaces/{}/external", app.workspace.0),
        Some(external_body()),
        Some(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let asset_id = created["id"].as_str().expect("id");
    let asset = AssetId(Uuid::parse_str(asset_id).unwrap());
    assert_eq!(created["source_type"], "external_direct");
    assert_eq!(created["asset_type"], "residential");
    assert_eq!(created["size"], 120.5);
    assert!(created["source_project_id"].is_null());

    let client = grant_asset(&app, asset, Role::Client);
    let manager = grant_asset(&app, asset, Role::PropertyManager);
    let tenant = grant_asset(&app, asset, Role::Tenant);

    let expiry = (Utc::now() + ChronoDuration::days(10))
        .format("%Y-%m-%d")
        .to_string();
    let (ct, body) = multipart(
        &json!({
            "title": "Title Deed",
            "category": "title_deed",
            "expires_at": expiry,
            "visible_to_tenant": false
        }),
        "deed.pdf",
        "application/pdf",
        PDF,
    );
    let (status, headers, raw) = send_bytes(
        &app,
        "POST",
        &format!("/{asset_id}/documents"),
        body,
        &ct,
        Some(&owner),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&raw)
    );
    let deed: Value = serde_json::from_slice(&raw).expect("deed json");
    assert_eq!(deed["category"], "title_deed");
    assert_eq!(deed["visible_to_tenant"], false);
    assert!(deed["expiry_warning"].as_bool().expect("warning"));
    assert!(deed.get("storage_key").is_none());
    let deed_id = deed["id"].as_str().expect("deed id").to_owned();
    assert_eq!(
        deed["download_url"],
        format!("/api/v1/assets/documents/{deed_id}/download")
    );
    let _ = headers;

    let (ct, body) = multipart(
        &json!({ "title": "Manual", "category": "manual", "visible_to_tenant": true }),
        "manual.png",
        "image/png",
        PNG,
    );
    let (status, _, raw) = send_bytes(
        &app,
        "POST",
        &format!("/{asset_id}/documents"),
        body,
        &ct,
        Some(&client),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&raw)
    );
    let manual: Value = serde_json::from_slice(&raw).expect("manual json");
    let manual_id = manual["id"].as_str().expect("manual id").to_owned();

    let (ct, body) = multipart(
        &json!({ "title": "Warranty", "category": "warranty" }),
        "warranty.pdf",
        "application/pdf",
        PDF,
    );
    let (status, _, raw) = send_bytes(
        &app,
        "POST",
        &format!("/{asset_id}/documents"),
        body,
        &ct,
        Some(&manager),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&raw)
    );

    let (ct, body) = multipart(
        &json!({ "title": "Deed", "category": "title_deed" }),
        "deed2.pdf",
        "application/pdf",
        PDF,
    );
    let (status, _, raw) = send_bytes(
        &app,
        "POST",
        &format!("/{asset_id}/documents"),
        body,
        &ct,
        Some(&manager),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "{}",
        String::from_utf8_lossy(&raw)
    );

    let (status, _, docs) = send(
        &app,
        "GET",
        &format!("/{asset_id}/documents"),
        None,
        Some(&tenant),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{docs}");
    let tenant_docs = docs.as_array().expect("array");
    assert_eq!(tenant_docs.len(), 1);
    assert_eq!(tenant_docs[0]["id"], manual_id);

    let (status, _, docs) = send(
        &app,
        "GET",
        &format!("/{asset_id}/documents"),
        None,
        Some(&manager),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{docs}");
    let manager_docs = docs.as_array().expect("array");
    assert_eq!(manager_docs.len(), 2);
    assert!(manager_docs.iter().all(|d| d["category"] != "title_deed"));

    let (status, headers, bytes) = send_bytes(
        &app,
        "GET",
        &format!("/documents/{manual_id}/download"),
        Vec::new(),
        "application/json",
        Some(&tenant),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PNG);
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
        Some("inline; filename=\"manual.png\"")
    );

    let (status, _, response) = send(
        &app,
        "GET",
        &format!("/documents/{deed_id}/download"),
        None,
        Some(&tenant),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");

    let (status, _, response) = send(
        &app,
        "DELETE",
        &format!("/documents/{deed_id}"),
        None,
        Some(&manager),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
    let (status, _, _) = send(
        &app,
        "DELETE",
        &format!("/documents/{manual_id}"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let second = send(
        &app,
        "POST",
        &format!("/workspaces/{}/external", app.workspace.0),
        Some(json!({ "name": "Second", "asset_type": "land" })),
        Some(&owner),
    )
    .await;
    assert_eq!(second.0, StatusCode::CREATED);
    let (status, _, list) = send(
        &app,
        "GET",
        &format!("/workspaces/{}", app.workspace.0),
        None,
        Some(&tenant),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list.as_array().expect("assets").len(), 1);
    let (status, _, list) = send(
        &app,
        "GET",
        &format!("/workspaces/{}", app.workspace.0),
        None,
        Some(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list.as_array().expect("assets").len(), 2);

    let (status, _, response) = send(
        &app,
        "POST",
        &format!("/workspaces/{}/external", app.workspace.0),
        Some(json!({ "name": "Nope", "asset_type": "land" })),
        Some(&member(&app, Role::Developer)),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
    let (status, _, response) = send(
        &app,
        "PATCH",
        &format!("/{asset_id}"),
        Some(json!({ "name": "Renamed", "status": "maintenance" })),
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["name"], "Renamed");
    assert_eq!(response["status"], "maintenance");
    let (status, _, response) = send(
        &app,
        "PATCH",
        &format!("/{asset_id}"),
        Some(json!({ "status": "archived" })),
        Some(&manager),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
}

#[tokio::test]
async fn document_upload_rejects_bad_files_and_oversized_bodies() {
    let app = app();
    let owner = member(&app, Role::WorkspaceAdmin);
    let (_, _, asset) = send(
        &app,
        "POST",
        &format!("/workspaces/{}/external", app.workspace.0),
        Some(json!({ "name": "Vault", "asset_type": "unit" })),
        Some(&owner),
    )
    .await;
    let asset_id = asset["id"].as_str().expect("id");
    let (ct, body) = multipart(
        &json!({ "title": "Bad", "category": "other" }),
        "bad.pdf",
        "application/pdf",
        b"<html>",
    );
    let (status, _, raw) = send_bytes(
        &app,
        "POST",
        &format!("/{asset_id}/documents"),
        body,
        &ct,
        Some(&owner),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "{}",
        String::from_utf8_lossy(&raw)
    );

    let large = vec![0u8; 26 * 1024 * 1024];
    let (ct, body) = multipart(
        &json!({ "title": "Huge", "category": "blueprint" }),
        "huge.pdf",
        "application/pdf",
        &large,
    );
    let (status, _, raw) = send_bytes(
        &app,
        "POST",
        &format!("/{asset_id}/documents"),
        body,
        &ct,
        Some(&owner),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        String::from_utf8_lossy(&raw)
    );
    assert!(String::from_utf8_lossy(&raw).contains("file is above 25 MiB"));

    let (status, _, response) = send(
        &app,
        "POST",
        &format!("/{asset_id}/documents"),
        Some(json!({})),
        Some(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
}

fn file_multipart(file_name: &str, content_type: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    let boundary = "propty";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\nContent-Type: {content_type}\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

// AssetResponse gained import_batch_id; keep the auth route test's dummy JSON shape irrelevant.
#[tokio::test]
async fn csv_import_previews_commits_lists_downloads_and_is_idempotent() {
    let app = app();
    let owner = member(&app, Role::WorkspaceAdmin);
    let csv = b"name,asset_type,location,size,bedrooms,bathrooms\nVilla,residential,Lekki,120.5,3,2\nBad,house,,,,\n";
    let (ct, body) = file_multipart("properties.csv", "text/csv", csv);
    let (status, _, raw) = send_bytes(
        &app,
        "POST",
        &format!("/workspaces/{}/import", app.workspace.0),
        body,
        &ct,
        Some(&owner),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&raw)
    );
    let report: Value = serde_json::from_slice(&raw).expect("report");
    let batch_id = report["batch_id"].as_str().expect("batch id").to_owned();
    assert_eq!(report["format"], "csv");
    assert_eq!(report["status"], "previewed");
    assert_eq!(report["total_rows"], 2);
    assert_eq!(report["valid_count"], 1);
    assert_eq!(report["failed_count"], 1);
    assert_eq!(report["errors"][0]["row"], 3);
    assert_eq!(report["original_file_name"], "properties.csv");
    assert!(report["download_url"].is_string());
    assert!(report["committed_at"].is_null());

    let (status, headers, bytes) = send_bytes(
        &app,
        "GET",
        &format!("/imports/{batch_id}/download"),
        Vec::new(),
        "application/json",
        Some(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, csv);
    assert_eq!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("text/csv")
    );
    assert!(
        headers
            .get(header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .expect("disposition")
            .contains("properties.csv")
    );

    let (status, _, response) = send(
        &app,
        "POST",
        &format!("/workspaces/{}/import/{batch_id}/commit", app.workspace.0),
        None,
        Some(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
    assert!(
        response["error"]["message"]
            .as_str()
            .unwrap()
            .contains("skip_invalid=true")
    );

    let (status, _, committed) = send(
        &app,
        "POST",
        &format!(
            "/workspaces/{}/import/{batch_id}/commit?skip_invalid=true",
            app.workspace.0
        ),
        None,
        Some(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{committed}");
    assert_eq!(committed["status"], "committed");
    assert!(committed["committed_at"].is_string());
    assert_eq!(committed["valid_count"], 1);
    assert_eq!(committed["failed_count"], 1);

    let (status, _, response) = send(
        &app,
        "POST",
        &format!(
            "/workspaces/{}/import/{batch_id}/commit?skip_invalid=true",
            app.workspace.0
        ),
        None,
        Some(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{response}");
    assert_eq!(
        response["error"]["message"],
        "import has already been committed"
    );

    let (status, _, assets) = send(
        &app,
        "GET",
        &format!("/workspaces/{}", app.workspace.0),
        None,
        Some(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{assets}");
    let assets = assets.as_array().expect("assets");
    assert_eq!(assets.len(), 1);
    assert_eq!(assets[0]["name"], "Villa");
    assert_eq!(assets[0]["source_type"], "external_direct");
    assert_eq!(assets[0]["import_batch_id"], batch_id);
    assert_eq!(assets[0]["bedrooms"], 3);

    let (status, _, history) = send(
        &app,
        "GET",
        &format!("/workspaces/{}/imports", app.workspace.0),
        None,
        Some(&owner),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{history}");
    let history = history.as_array().expect("history");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["batch_id"], batch_id);
    assert_eq!(history[0]["status"], "committed");
    assert_eq!(
        history[0]["uploaded_by_user_id"],
        user_of_uuid(&app, &owner)
    );

    let tenant = asset_member(
        &app,
        AssetId(Uuid::parse_str(assets[0]["id"].as_str().unwrap()).unwrap()),
        Role::Tenant,
    );
    let (status, _, response) = send(
        &app,
        "GET",
        &format!("/workspaces/{}/imports", app.workspace.0),
        None,
        Some(&tenant),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
    let (status, _, response) = send(
        &app,
        "GET",
        &format!("/imports/{batch_id}/download"),
        None,
        Some(&stranger(&app)),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
}

fn user_of_uuid(app: &App, token: &str) -> String {
    app.sessions.0.lock().unwrap()[token].0.to_string()
}
