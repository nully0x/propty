// Seam tests for the ledger HTTP adapter: routing, extractors, the real
// service, and in-memory repositories and storage.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use chrono::{DateTime, Duration};
use propty_core::{AppError, MilestoneId, ProjectId, Role, UserId, WorkspaceId};
use propty_ledger::LedgerService;
use propty_ledger::adapters::http::router;
use propty_ledger::adapters::notify::LogNotifications;
use propty_ledger::in_memory::{InMemory, MemoryStorage};
use propty_ledger::ports::outbound::{
    ProjectAccess, ProjectLookupPort, SessionResolver, WorkspaceAccessPort,
};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const BASE: &str = "/api/v1/ledger";
const MULTIPART: &str = "multipart/form-data; boundary=propty";
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
const PDF: &[u8] = b"%PDF-1.7 receipt";

type Roles = HashMap<(WorkspaceId, UserId), Vec<Role>>;
type Sessions = HashMap<String, UserId>;

#[derive(Clone, Default)]
struct TestAccess(Arc<Mutex<Roles>>, Arc<Mutex<HashMap<UserId, String>>>);

impl TestAccess {
    fn set_name(&self, user: UserId, name: &str) {
        self.1.lock().unwrap().insert(user, name.to_owned());
    }
}

#[async_trait]
impl WorkspaceAccessPort for TestAccess {
    async fn project_access(
        &self,
        workspace: WorkspaceId,
        _project: ProjectId,
        user: UserId,
    ) -> Result<Option<ProjectAccess>, AppError> {
        let roles = self
            .0
            .lock()
            .unwrap()
            .get(&(workspace, user))
            .cloned()
            .unwrap_or_default();
        Ok((!roles.is_empty()).then_some(ProjectAccess {
            admin: false,
            roles,
        }))
    }

    async fn name_of(&self, user: UserId) -> Result<Option<String>, AppError> {
        Ok(self.1.lock().unwrap().get(&user).cloned())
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
struct TestProjects {
    projects: Arc<Mutex<HashMap<ProjectId, WorkspaceId>>>,
    milestones: Arc<Mutex<HashMap<MilestoneId, ProjectId>>>,
    headers: Arc<Mutex<HashMap<ProjectId, propty_ledger::ports::outbound::ProjectHeader>>>,
    milestone_details:
        Arc<Mutex<HashMap<MilestoneId, propty_ledger::ports::outbound::ProjectMilestone>>>,
}

#[async_trait]
impl ProjectLookupPort for TestProjects {
    async fn project_workspace(&self, project: ProjectId) -> Result<Option<WorkspaceId>, AppError> {
        Ok(self.projects.lock().unwrap().get(&project).copied())
    }

    async fn milestone_in_project(
        &self,
        project: ProjectId,
        milestone: MilestoneId,
    ) -> Result<bool, AppError> {
        Ok(self.milestones.lock().unwrap().get(&milestone) == Some(&project))
    }

    async fn project_header(
        &self,
        project: ProjectId,
    ) -> Result<Option<propty_ledger::ports::outbound::ProjectHeader>, AppError> {
        Ok(self.headers.lock().unwrap().get(&project).cloned())
    }

    async fn project_milestones(
        &self,
        project: ProjectId,
    ) -> Result<Vec<propty_ledger::ports::outbound::ProjectMilestone>, AppError> {
        let members = self.milestones.lock().unwrap();
        let details = self.milestone_details.lock().unwrap();
        let mut found: Vec<propty_ledger::ports::outbound::ProjectMilestone> = details
            .iter()
            .filter(|(id, _)| members.get(id) == Some(&project))
            .map(|(_, milestone)| milestone.clone())
            .collect();
        found.sort_by_key(|milestone| milestone.sequence_order);
        Ok(found)
    }
}

struct App {
    router: Router,
    sessions: TestSessions,
    access: TestAccess,
    store: InMemory,
    workspace: WorkspaceId,
    project: ProjectId,
    milestone: MilestoneId,
    other_project: ProjectId,
}

fn app() -> App {
    let access = TestAccess::default();
    let sessions = TestSessions::default();
    let projects = TestProjects::default();
    let store = InMemory::default();
    let workspace = WorkspaceId(Uuid::new_v4());
    let project = ProjectId(Uuid::new_v4());
    let other_project = ProjectId(Uuid::new_v4());
    let milestone = MilestoneId(Uuid::new_v4());
    projects.projects.lock().unwrap().insert(project, workspace);
    projects
        .projects
        .lock()
        .unwrap()
        .insert(other_project, workspace);
    projects
        .milestones
        .lock()
        .unwrap()
        .insert(milestone, project);
    projects.headers.lock().unwrap().insert(
        project,
        propty_ledger::ports::outbound::ProjectHeader {
            name: "Lekki Villa".into(),
            location: Some("Plot 7, Lekki".into()),
            status: propty_core::ProjectStatus::InProgress,
            planned_budget: propty_core::Money::new(100_000_000, "NGN".parse().expect("currency")),
        },
    );
    projects.milestone_details.lock().unwrap().insert(
        milestone,
        propty_ledger::ports::outbound::ProjectMilestone {
            id: milestone,
            title: "Foundation".into(),
            sequence_order: 1,
            allocated_budget: Some(propty_core::Money::new(
                50_000_000,
                "NGN".parse().expect("currency"),
            )),
        },
    );
    let service = LedgerService::new(
        Arc::new(store.clone()),
        Arc::new(access.clone()),
        Arc::new(projects.clone()),
        Arc::new(MemoryStorage::default()),
        Arc::new(LogNotifications),
    );
    App {
        router: Router::new().nest(BASE, router(Arc::new(service), Arc::new(sessions.clone()))),
        sessions,
        access,
        store,
        workspace,
        project,
        milestone,
        other_project,
    }
}

fn member(app: &App, role: Role, workspace: WorkspaceId) -> String {
    let user = UserId(Uuid::new_v4());
    let token = format!("token-{}", Uuid::new_v4());
    app.access
        .0
        .lock()
        .unwrap()
        .entry((workspace, user))
        .or_default()
        .push(role);
    app.sessions.0.lock().unwrap().insert(token.clone(), user);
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

fn user_of(app: &App, token: &str) -> String {
    app.sessions.0.lock().unwrap()[token].0.to_string()
}

fn set_name(app: &App, token: &str, name: &str) {
    let user = app.sessions.0.lock().unwrap()[token];
    app.access.set_name(user, name);
}

async fn send(
    app: &App,
    method: &str,
    path: &str,
    body: Option<Value>,
    token: Option<&str>,
) -> (StatusCode, HeaderMap, Value) {
    let raw = body.map(|value| value.to_string()).unwrap_or_default();
    let path = if path.starts_with("/api") {
        path.to_owned()
    } else {
        format!("{BASE}{path}")
    };
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .router
        .clone()
        .oneshot(request.body(Body::from(raw)).expect("request"))
        .await
        .expect("served");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("readable");
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, value)
}

async fn send_raw(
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
        .expect("readable");
    (status, headers, bytes.to_vec())
}

fn part(body: &mut Vec<u8>, name: &str, file_name: Option<&str>, content_type: &str, bytes: &[u8]) {
    body.extend_from_slice(
        format!("--propty\r\nContent-Disposition: form-data; name=\"{name}\"").as_bytes(),
    );
    if let Some(file_name) = file_name {
        body.extend_from_slice(format!("; filename=\"{file_name}\"").as_bytes());
    }
    body.extend_from_slice(format!("\r\nContent-Type: {content_type}\r\n\r\n").as_bytes());
    body.extend_from_slice(bytes);
    body.extend_from_slice(b"\r\n");
}

fn finish(mut body: Vec<u8>) -> Vec<u8> {
    body.extend_from_slice(b"--propty--\r\n");
    body
}

fn multipart_with(part_name: &str, json: &Value, proof: Option<(&str, &str, &[u8])>) -> Vec<u8> {
    let mut body = Vec::new();
    part(
        &mut body,
        part_name,
        None,
        "application/json",
        json.to_string().as_bytes(),
    );
    if let Some((file_name, content_type, bytes)) = proof {
        part(&mut body, "proof", Some(file_name), content_type, bytes);
    }
    finish(body)
}

fn payment(_project: ProjectId, milestone: Option<MilestoneId>) -> Value {
    json!({
        "amount": "500000.00",
        "currency": "NGN",
        "direction": "payment_in",
        "payment_reference": "BANK-REF-1",
        "description": "First bank transfer",
        "paid_at": "2026-03-01",
        "milestone_id": milestone.map(|id| id.0.to_string()),
    })
}

async fn log(app: &App, token: &str, with_proof: bool) -> (StatusCode, HeaderMap, Value) {
    let body = payment(app.project, Some(app.milestone));
    if with_proof {
        let raw = multipart_with(
            "transaction",
            &body,
            Some(("receipt.png", "image/png", PNG)),
        );
        let (status, headers, bytes) = send_raw(
            app,
            "POST",
            &format!("/projects/{}/transactions", app.project.0),
            raw,
            MULTIPART,
            Some(token),
        )
        .await;
        (
            status,
            headers,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    } else {
        send(
            app,
            "POST",
            &format!("/projects/{}/transactions", app.project.0),
            Some(body),
            Some(token),
        )
        .await
    }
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
async fn every_route_rejects_a_missing_or_dead_session() {
    let app = app();
    let client = member(&app, Role::Client, app.workspace);
    let (status, _, tx) = log(&app, &client, true).await;
    assert_eq!(status, StatusCode::CREATED, "{tx}");
    let id = tx["id"].as_str().expect("id");
    let uuid = Uuid::new_v4().to_string();
    let routes: [(&str, String, Option<Value>); 10] = [
        (
            "POST",
            format!("/projects/{}/transactions", app.project.0),
            Some(payment(app.project, None)),
        ),
        (
            "GET",
            format!("/projects/{}/transactions", app.project.0),
            None,
        ),
        ("GET", format!("/transactions/{uuid}"), None),
        ("POST", format!("/transactions/{uuid}/verify"), None),
        (
            "POST",
            format!("/transactions/{uuid}/dispute"),
            Some(json!({ "reason": "x" })),
        ),
        (
            "PATCH",
            format!("/transactions/{uuid}/resubmit"),
            Some(json!({})),
        ),
        ("POST", format!("/transactions/{uuid}/void"), None),
        ("GET", format!("/transactions/{uuid}/proof"), None),
        ("GET", format!("/projects/{}/summary", app.project.0), None),
        (
            "GET",
            format!("/projects/{}/audit-pack?include_voided=true", app.project.0),
            None,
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
        let (status, _, _) = send(&app, method, path, body.clone(), Some(&client)).await;
        assert_ne!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
    let _ = id;
}

#[tokio::test]
async fn the_role_table_holds_over_http_for_every_route() {
    let app = app();
    let client = member(&app, Role::Client, app.workspace);
    let (_, _, tx) = log(&app, &client, true).await;
    let id = tx["id"].as_str().expect("id").to_owned();
    let manager = member(&app, Role::PropertyManager, app.workspace);
    let tenant = member(&app, Role::Tenant, app.workspace);
    let outsider = stranger(&app);

    for (label, token, expected) in [
        (
            "manager",
            &manager,
            (StatusCode::FORBIDDEN, "forbidden", "forbidden"),
        ),
        (
            "tenant",
            &tenant,
            (StatusCode::FORBIDDEN, "forbidden", "forbidden"),
        ),
        (
            "outsider",
            &outsider,
            (StatusCode::NOT_FOUND, "not_found", "workspace not found"),
        ),
    ] {
        let checks = [
            send(
                &app,
                "GET",
                &format!("/projects/{}/summary", app.project.0),
                None,
                Some(token),
            )
            .await,
            send(
                &app,
                "GET",
                &format!("/projects/{}/audit-pack", app.project.0),
                None,
                Some(token),
            )
            .await,
            send(
                &app,
                "POST",
                &format!("/projects/{}/transactions", app.project.0),
                Some(payment(app.project, None)),
                Some(token),
            )
            .await,
            send(
                &app,
                "GET",
                &format!("/projects/{}/transactions", app.project.0),
                None,
                Some(token),
            )
            .await,
            send(
                &app,
                "GET",
                &format!("/transactions/{id}"),
                None,
                Some(token),
            )
            .await,
            send(
                &app,
                "POST",
                &format!("/transactions/{id}/verify"),
                None,
                Some(token),
            )
            .await,
            send(
                &app,
                "POST",
                &format!("/transactions/{id}/dispute"),
                Some(json!({ "reason": "x" })),
                Some(token),
            )
            .await,
            send(
                &app,
                "PATCH",
                &format!("/transactions/{id}/resubmit"),
                Some(json!({})),
                Some(token),
            )
            .await,
            send(
                &app,
                "POST",
                &format!("/transactions/{id}/void"),
                None,
                Some(token),
            )
            .await,
            send(
                &app,
                "GET",
                &format!("/transactions/{id}/proof"),
                None,
                Some(token),
            )
            .await,
        ];
        for response in checks {
            assert_error(
                response.0,
                &response.2,
                expected.0,
                expected.1,
                expected.2,
                label,
            );
        }
    }
    for role in [Role::Developer, Role::Client] {
        let token = member(&app, role, app.workspace);
        let (status, _, list) = send(
            &app,
            "GET",
            &format!("/projects/{}/transactions", app.project.0),
            None,
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{role:?}: {list}");
        let (status, _, detail) = send(
            &app,
            "GET",
            &format!("/transactions/{id}"),
            None,
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{role:?}: {detail}");
        let (status, _, summary) = send(
            &app,
            "GET",
            &format!("/projects/{}/summary", app.project.0),
            None,
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{role:?}: {summary}");
        let (status, _, pack) = send(
            &app,
            "GET",
            &format!("/projects/{}/audit-pack", app.project.0),
            None,
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{role:?}: {pack}");
        let (status, _, _) = send_raw(
            &app,
            "GET",
            &format!("/transactions/{id}/proof"),
            Vec::new(),
            "application/json",
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{role:?}: proof");
    }
}

#[tokio::test]
async fn the_dual_signoff_flow_leaves_four_immutable_events_and_a_proof() {
    let app = app();
    let client = member(&app, Role::Client, app.workspace);
    let developer = member(&app, Role::Developer, app.workspace);

    let (status, _, created) = log(&app, &client, true).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["status"], "pending");
    assert_eq!(created["amount"], "500000.00");
    assert_eq!(created["currency"], "NGN");
    assert_eq!(created["direction"], "payment_in");
    assert_eq!(created["payment_reference"], "BANK-REF-1");
    assert_eq!(created["created_by_role"], "client");
    assert_eq!(created["created_by_user_id"], user_of(&app, &client));
    assert_eq!(created["scope_type"], "project");
    assert_eq!(created["scope_id"], app.project.0.to_string());
    assert_eq!(created["milestone_id"], app.milestone.0.to_string());
    assert!(created["acknowledged_by_user_id"].is_null());
    assert!(created["dispute_reason"].is_null());
    let tx = created["id"].as_str().expect("id").to_owned();
    let proof = &created["proof"];
    assert_eq!(proof["file_name"], "receipt.png");
    assert_eq!(proof["content_type"], "image/png");
    assert_eq!(proof["file_size_bytes"], PNG.len());
    assert_eq!(
        proof["download_url"],
        format!("/api/v1/ledger/transactions/{tx}/proof")
    );
    assert!(
        proof.get("storage_key").is_none(),
        "the key is not on the wire"
    );

    // Maker-checker: the client cannot verify or dispute their own entry.
    let (status, _, response) = send(
        &app,
        "POST",
        &format!("/transactions/{tx}/verify"),
        None,
        Some(&client),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::CONFLICT,
        "conflict",
        "the creator cannot verify their own transaction",
        "self verify",
    );
    let (status, _, response) = send(
        &app,
        "POST",
        &format!("/transactions/{tx}/dispute"),
        Some(json!({ "reason": "late" })),
        Some(&client),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::CONFLICT,
        "conflict",
        "the creator cannot dispute their own transaction",
        "self dispute",
    );

    // The counterparty disputes with a reason.
    for body in [json!({}), json!({ "reason": "   " })] {
        let (status, _, response) = send(
            &app,
            "POST",
            &format!("/transactions/{tx}/dispute"),
            Some(body),
            Some(&developer),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
        assert_eq!(response["error"]["code"], "bad_request", "{response}");
    }
    let (status, _, disputed) = send(
        &app,
        "POST",
        &format!("/transactions/{tx}/dispute"),
        Some(json!({ "reason": "wrong bank reference" })),
        Some(&developer),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{disputed}");
    assert_eq!(disputed["status"], "disputed");
    assert_eq!(disputed["dispute_reason"], "wrong bank reference");
    assert!(disputed["acknowledged_by_user_id"].is_null());

    // Only the creator resubmits, with the amended fields and a new receipt.
    let (status, _, response) = send(
        &app,
        "PATCH",
        &format!("/transactions/{tx}/resubmit"),
        Some(json!({ "payment_reference": "X" })),
        Some(&developer),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::CONFLICT,
        "conflict",
        "only the creator can resubmit a disputed transaction",
        "counterparty resubmit",
    );
    let resubmit = json!({
        "amount": "650000.00",
        "payment_reference": "BANK-REF-2",
        "description": "Corrected transfer",
        "paid_at": "2026-03-02",
    });
    let raw = multipart_with(
        "resubmit",
        &resubmit,
        Some(("second.pdf", "application/pdf", PDF)),
    );
    let (status, _, bytes) = send_raw(
        &app,
        "PATCH",
        &format!("/transactions/{tx}/resubmit"),
        raw,
        MULTIPART,
        Some(&client),
    )
    .await;
    let resubmitted: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{resubmitted}");
    assert_eq!(resubmitted["status"], "pending");
    assert_eq!(resubmitted["amount"], "650000.00");
    assert_eq!(resubmitted["payment_reference"], "BANK-REF-2");
    assert_eq!(resubmitted["description"], "Corrected transfer");
    assert_eq!(resubmitted["paid_at"], "2026-03-02");
    assert!(resubmitted["dispute_reason"].is_null());
    assert_eq!(resubmitted["proof"]["file_name"], "second.pdf");
    assert_eq!(resubmitted["proof"]["content_type"], "application/pdf");

    // The counterparty verifies, and the record locks.
    let (status, _, verified) = send(
        &app,
        "POST",
        &format!("/transactions/{tx}/verify"),
        None,
        Some(&developer),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{verified}");
    assert_eq!(verified["status"], "verified");
    assert_eq!(
        verified["acknowledged_by_user_id"],
        user_of(&app, &developer)
    );
    assert_eq!(verified["acknowledged_by_role"], "developer");
    assert!(verified["acknowledged_at"].is_string());

    for (method, path, body) in [
        ("POST", format!("/transactions/{tx}/verify"), None),
        (
            "POST",
            format!("/transactions/{tx}/dispute"),
            Some(json!({ "reason": "no" })),
        ),
        (
            "PATCH",
            format!("/transactions/{tx}/resubmit"),
            Some(json!({})),
        ),
        ("POST", format!("/transactions/{tx}/void"), None),
    ] {
        let (status, _, response) = send(&app, method, &path, body, Some(&client)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{method} {path}: {response}");
        assert_eq!(response["error"]["code"], "conflict", "{response}");
    }

    // The detail carries all four immutable events in order.
    let (status, _, detail) = send(
        &app,
        "GET",
        &format!("/transactions/{tx}"),
        None,
        Some(&developer),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["status"], "verified");
    assert_eq!(detail["events"].as_array().expect("events").len(), 4);
    let types: Vec<&str> = detail["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event_type"].as_str().expect("type"))
        .collect();
    assert_eq!(
        types,
        vec!["created", "disputed", "resubmitted", "verified"]
    );
    let roles: Vec<&str> = detail["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["actor_role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, vec!["client", "developer", "client", "developer"]);
    assert_eq!(detail["events"][1]["note"], "wrong bank reference");
    assert_eq!(
        detail["events"][3]["actor_user_id"],
        user_of(&app, &developer)
    );

    // Proof download is a PDF attachment with the security headers.
    let (status, headers, body) = send_raw(
        &app,
        "GET",
        &format!("/transactions/{tx}/proof"),
        Vec::new(),
        "application/json",
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, PDF);
    assert_eq!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/pdf")
    );
    assert_eq!(
        headers
            .get(header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok()),
        Some("attachment; filename=\"second.pdf\"")
    );
    assert_eq!(
        headers
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert!(
        headers
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("no-store"))
    );

    // The feed filters to this entry.
    for query in [
        "",
        "?status=verified",
        "?direction=payment_in",
        &format!("?milestone_id={}", app.milestone.0),
    ] {
        let (status, _, page) = send(
            &app,
            "GET",
            &format!("/projects/{}/transactions{}", app.project.0, query),
            None,
            Some(&client),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{query}: {page}");
        assert_eq!(page["items"].as_array().expect("items").len(), 1, "{query}");
        assert_eq!(page["items"][0]["id"], tx, "{query}");
        assert!(page["next_cursor"].is_null(), "{query}");
    }
    let (status, _, page) = send(
        &app,
        "GET",
        &format!("/projects/{}/transactions?status=pending", app.project.0),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert!(page["items"].as_array().unwrap().is_empty(), "{page}");
}

#[tokio::test]
async fn a_disputed_entry_keeps_its_proof_when_resubmit_has_no_new_receipt_and_can_be_voided() {
    let app = app();
    let client = member(&app, Role::Client, app.workspace);
    let developer = member(&app, Role::Developer, app.workspace);
    let (_, _, created) = log(&app, &client, true).await;
    let tx = created["id"].as_str().expect("id").to_owned();
    send(
        &app,
        "POST",
        &format!("/transactions/{tx}/dispute"),
        Some(json!({ "reason": "ref" })),
        Some(&developer),
    )
    .await;

    let (status, _, resubmitted) = send(
        &app,
        "PATCH",
        &format!("/transactions/{tx}/resubmit"),
        Some(json!({ "payment_reference": "BANK-REF-3" })),
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resubmitted}");
    assert_eq!(resubmitted["proof"]["file_name"], "receipt.png");
    let (status, _, bytes) = send_raw(
        &app,
        "GET",
        &format!("/transactions/{tx}/proof"),
        Vec::new(),
        "application/json",
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PNG);

    // The creator voids a pending entry; a non-creator cannot.
    let (status, _, response) = send(
        &app,
        "POST",
        &format!("/transactions/{tx}/void"),
        None,
        Some(&developer),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::CONFLICT,
        "conflict",
        "only the creator can void a pending transaction",
        "counterparty void",
    );
    let (status, _, voided) = send(
        &app,
        "POST",
        &format!("/transactions/{tx}/void"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{voided}");
    assert_eq!(voided["status"], "voided");
    let (status, _, detail) = send(
        &app,
        "GET",
        &format!("/transactions/{tx}"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let types: Vec<&str> = detail["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event_type"].as_str().expect("type"))
        .collect();
    assert_eq!(types, vec!["created", "disputed", "resubmitted", "voided"]);
}

#[tokio::test]
async fn proof_files_cannot_be_read_without_a_member_session() {
    let app = app();
    let client = member(&app, Role::Client, app.workspace);
    let developer = member(&app, Role::Developer, app.workspace);
    let manager = member(&app, Role::PropertyManager, app.workspace);
    let outsider = stranger(&app);
    let (_, _, created) = log(&app, &client, true).await;
    let tx = created["id"].as_str().expect("id").to_owned();
    let path = format!("/transactions/{tx}/proof");

    let (status, _, body) =
        send_raw(&app, "GET", &path, Vec::new(), "application/json", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "unauthenticated");
    let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    assert_eq!(parsed["error"]["code"], "unauthorized");

    let (status, _, body) = send_raw(
        &app,
        "GET",
        &path,
        Vec::new(),
        "application/json",
        Some(&outsider),
    )
    .await;
    let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::NOT_FOUND, "{parsed}");
    assert_eq!(parsed["error"]["message"], "workspace not found");

    let (status, _, body) = send_raw(
        &app,
        "GET",
        &path,
        Vec::new(),
        "application/json",
        Some(&manager),
    )
    .await;
    let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::FORBIDDEN, "{parsed}");
    assert_eq!(parsed["error"]["message"], "forbidden");

    for token in [&client, &developer] {
        let (status, headers, body) = send_raw(
            &app,
            "GET",
            &path,
            Vec::new(),
            "application/json",
            Some(token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, PNG);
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
            Some("inline; filename=\"receipt.png\"")
        );
    }

    let (_, _, no_proof) = log(&app, &client, false).await;
    let (status, _, response) = send(
        &app,
        "GET",
        &format!(
            "/transactions/{}/proof",
            no_proof["id"].as_str().expect("id")
        ),
        None,
        Some(&client),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "proof not found",
        "no proof on the entry",
    );
    let (status, _, response) = send(
        &app,
        "GET",
        &format!("/transactions/{}/proof", Uuid::new_v4()),
        None,
        Some(&client),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "transaction not found",
        "unknown transaction",
    );
}

#[tokio::test]
async fn invalid_fields_and_files_answer_in_the_error_contract() {
    let app = app();
    let client = member(&app, Role::Client, app.workspace);
    let developer = member(&app, Role::Developer, app.workspace);
    let (_, _, created) = log(&app, &client, false).await;
    let tx = created["id"].as_str().expect("id").to_owned();

    let mut bad = payment(app.project, None);
    bad["amount"] = json!("0");
    let mut cases: Vec<(&str, String, Option<Value>, &str, &str)> = vec![
        (
            "POST",
            format!("/projects/{}/transactions", app.project.0),
            Some(bad),
            "bad_request",
            "amount must be greater than zero",
        ),
        (
            "GET",
            format!("/projects/{}/transactions?status=paid", app.project.0),
            None,
            "bad_request",
            "status must be one of pending, verified, disputed, voided",
        ),
        (
            "GET",
            format!("/projects/{}/transactions?direction=cash", app.project.0),
            None,
            "bad_request",
            "direction must be one of payment_in, expense_out, rent_payment",
        ),
        (
            "GET",
            format!("/projects/{}/transactions?limit=0", app.project.0),
            None,
            "bad_request",
            "limit must be 1 to 100",
        ),
        (
            "GET",
            format!("/projects/{}/transactions?cursor=nope", app.project.0),
            None,
            "bad_request",
            "cursor must be one the feed issued",
        ),
        (
            "GET",
            format!(
                "/projects/{}/transactions?milestone_id={}",
                app.project.0,
                Uuid::new_v4()
            ),
            None,
            "not_found",
            "milestone not found",
        ),
        (
            "GET",
            format!("/projects/{}/transactions", Uuid::new_v4()),
            None,
            "not_found",
            "project not found",
        ),
        (
            "GET",
            format!("/transactions/{}", Uuid::new_v4()),
            None,
            "not_found",
            "transaction not found",
        ),
    ];
    let mut amount_bad = payment(app.project, None);
    amount_bad["amount"] = json!("1.234");
    cases.push((
        "POST",
        format!("/projects/{}/transactions", app.project.0),
        Some(amount_bad),
        "bad_request",
        "amount must be a decimal amount with at most two fraction digits",
    ));
    let mut currency = payment(app.project, None);
    currency["currency"] = json!("ngn");
    cases.push((
        "POST",
        format!("/projects/{}/transactions", app.project.0),
        Some(currency),
        "bad_request",
        "currency must be three uppercase ISO 4217 letters",
    ));
    let mut unsupported = payment(app.project, None);
    unsupported["currency"] = json!("ABC");
    cases.push((
        "POST",
        format!("/projects/{}/transactions", app.project.0),
        Some(unsupported),
        "bad_request",
        "currency must be one of NGN, USD, GBP, EUR, GHS, KES, ZAR",
    ));
    let mut direction = payment(app.project, None);
    direction["direction"] = json!("cash");
    cases.push((
        "POST",
        format!("/projects/{}/transactions", app.project.0),
        Some(direction),
        "bad_request",
        "direction must be one of payment_in, expense_out, rent_payment",
    ));
    let mut reference = payment(app.project, None);
    reference["payment_reference"] = json!(" ");
    cases.push((
        "POST",
        format!("/projects/{}/transactions", app.project.0),
        Some(reference),
        "bad_request",
        "payment_reference must be 1 to 255 characters",
    ));
    let mut milestone = payment(app.project, None);
    milestone["milestone_id"] = json!(Uuid::new_v4().to_string());
    cases.push((
        "POST",
        format!("/projects/{}/transactions", app.project.0),
        Some(milestone),
        "not_found",
        "milestone not found",
    ));
    cases.push((
        "POST",
        format!("/transactions/{tx}/dispute"),
        Some(json!({ "reason": "" })),
        "bad_request",
        "dispute_reason must not be empty",
    ));
    cases.push((
        "POST",
        format!("/transactions/{tx}/dispute"),
        Some(json!({})),
        "bad_request",
        "reason",
    ));
    cases.push((
        "PATCH",
        format!("/transactions/{tx}/resubmit"),
        Some(json!({})),
        "conflict",
        "transaction is pending",
    ));

    for (method, path, body, code, needle) in cases {
        let (status, _, response) = send(&app, method, &path, body, Some(&developer)).await;
        assert_eq!(
            response["error"]["code"], code,
            "{method} {path}: {status} {response}"
        );
        let message = response["error"]["message"].as_str().expect("message");
        assert!(
            message.contains(needle),
            "{method} {path}: {message:?} lacks {needle:?}"
        );
    }

    // Malformed JSON is 400 in the error contract.
    let (status, _, bytes) = send_raw(
        &app,
        "POST",
        &format!("/projects/{}/transactions", app.project.0),
        b"{not json".to_vec(),
        "application/json",
        Some(&client),
    )
    .await;
    let parsed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::BAD_REQUEST, "{parsed}");
    assert_eq!(parsed["error"]["code"], "bad_request");

    // Malformed multipart, bad proofs, and oversized bodies.
    let endpoint = format!("/projects/{}/transactions", app.project.0);
    let mut cases: Vec<(Vec<u8>, StatusCode, &str, &str)> = vec![
        (
            Vec::new(),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "multipart body",
        ),
        (
            multipart_with("transaction", &payment(app.project, None), None),
            StatusCode::CREATED,
            "",
            "",
        ),
        (
            multipart_with(
                "transaction",
                &payment(app.project, None),
                Some(("x.png", "image/png", b"<html>")),
            ),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "proof must be the bytes of image/png",
        ),
        (
            multipart_with(
                "transaction",
                &payment(app.project, None),
                Some(("x.svg", "image/svg+xml", b"<svg/>")),
            ),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "proof_content_type must be one of",
        ),
        (
            multipart_with(
                "transaction",
                &payment(app.project, None),
                Some(("x.png", "image/png", b"")),
            ),
            StatusCode::BAD_REQUEST,
            "bad_request",
            "proof must not be empty",
        ),
    ];
    let mut over = PNG.to_vec();
    over.resize(propty_ledger::domain::MAX_FILE_SIZE_BYTES + 1, 0);
    cases.push((
        multipart_with(
            "transaction",
            &payment(app.project, None),
            Some(("big.png", "image/png", &over)),
        ),
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
        "proof is above 10 MiB",
    ));

    for (body, status, code, needle) in cases {
        let (got, _, bytes) =
            send_raw(&app, "POST", &endpoint, body, MULTIPART, Some(&client)).await;
        let response: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status == StatusCode::CREATED {
            assert_eq!(got, status, "{response}");
            continue;
        }
        assert_eq!(got, status, "{response}");
        assert_eq!(response["error"]["code"], code, "{response}");
        let message = response["error"]["message"].as_str().expect("message");
        assert!(message.contains(needle), "{message:?} lacks {needle:?}");
    }

    let big = json!({
        "amount": "1.00",
        "currency": "NGN",
        "direction": "payment_in",
        "payment_reference": "X",
        "description": "a".repeat(1_050_000),
        "paid_at": "2026-03-01",
    });
    let (status, _, response) = send(&app, "POST", &endpoint, Some(big), Some(&client)).await;
    assert_error(
        status,
        &response,
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
        "the request body is above 1 MiB",
        "oversized JSON",
    );

    // Authorization happens before field checks in the service.
    let manager = member(&app, Role::PropertyManager, app.workspace);
    let mut bad = payment(app.project, None);
    bad["payment_reference"] = json!(" ");
    let (status, _, response) = send(&app, "POST", &endpoint, Some(bad), Some(&manager)).await;
    assert_error(
        status,
        &response,
        StatusCode::FORBIDDEN,
        "forbidden",
        "forbidden",
        "a manager with a bad field",
    );
    let outsider = stranger(&app);
    let mut bad = payment(app.project, None);
    bad["payment_reference"] = json!(" ");
    let (status, _, response) = send(&app, "POST", &endpoint, Some(bad), Some(&outsider)).await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "workspace not found",
        "a non-member with a bad field",
    );

    // A valid payment with the same fields still creates; the developer can read it.
    let (status, _, _) = send(
        &app,
        "GET",
        &format!("/transactions/{tx}"),
        None,
        Some(&developer),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, response) = send(
        &app,
        "GET",
        "/transactions/not-a-uuid",
        None,
        Some(&developer),
    )
    .await;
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
async fn the_list_pages_filters_and_stays_in_its_scope() {
    let app = app();
    let client = member(&app, Role::Client, app.workspace);
    let developer = member(&app, Role::Developer, app.workspace);

    let (_, _, a) = log(&app, &client, false).await;
    let mut expense = payment(app.project, None);
    expense["direction"] = json!("expense_out");
    let (_, _, b) = send(
        &app,
        "POST",
        &format!("/projects/{}/transactions", app.project.0),
        Some(expense),
        Some(&developer),
    )
    .await;
    let (_, _, c) = log(&app, &client, false).await;
    let (status, _, _) = send(
        &app,
        "POST",
        &format!("/transactions/{}/verify", c["id"].as_str().unwrap()),
        None,
        Some(&developer),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, _, d) = log(&app, &client, false).await;
    let (status, _, _) = send(
        &app,
        "POST",
        &format!("/transactions/{}/void", d["id"].as_str().unwrap()),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // A transaction in another project is not shown in this project's list.
    let other = payment(app.other_project, None);
    let (status, _, _) = send(
        &app,
        "POST",
        &format!("/projects/{}/transactions", app.other_project.0),
        Some(other),
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let base = DateTime::from_timestamp_micros(1_767_225_600_123_456).expect("date");
    app.store.edit(|data| {
        for (index, tx) in data.transactions.iter_mut().enumerate() {
            tx.created_at = base + Duration::days(index as i64);
        }
    });
    let ids = |value: &Value| -> Vec<String> {
        value["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item["id"].as_str().expect("id").to_owned())
            .collect()
    };
    let path = |query: &str| format!("/projects/{}/transactions{}", app.project.0, query);
    let a = a["id"].as_str().unwrap().to_owned();
    let b = b["id"].as_str().unwrap().to_owned();
    let c = c["id"].as_str().unwrap().to_owned();
    let d = d["id"].as_str().unwrap().to_owned();

    let (status, _, page) = send(&app, "GET", &path(""), None, Some(&client)).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(ids(&page), vec![d.clone(), c.clone(), b.clone(), a.clone()]);
    assert!(page["next_cursor"].is_null());

    let (_, _, page) = send(&app, "GET", &path("?status=verified"), None, Some(&client)).await;
    assert_eq!(ids(&page), vec![c.clone()]);
    let (_, _, page) = send(
        &app,
        "GET",
        &path("?direction=expense_out"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(ids(&page), vec![b.clone()]);
    let (_, _, page) = send(&app, "GET", &path("?status=voided"), None, Some(&client)).await;
    assert_eq!(ids(&page), vec![d.clone()]);
    let (_, _, page) = send(
        &app,
        "GET",
        &path(&format!("?milestone_id={}", app.milestone.0)),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(ids(&page), vec![d.clone(), c.clone(), a.clone()]);

    let (status, _, first) = send(&app, "GET", &path("?limit=2"), None, Some(&client)).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(ids(&first), vec![d.clone(), c.clone()]);
    let cursor = first["next_cursor"].as_str().expect("cursor");
    let (status, _, second) = send(
        &app,
        "GET",
        &path(&format!("?limit=2&cursor={cursor}")),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(ids(&second), vec![b, a]);
    assert!(second["next_cursor"].is_null());
}

#[tokio::test]
async fn the_summary_and_audit_pack_show_live_totals_names_and_receipts() {
    let app = app();
    let client = member(&app, Role::Client, app.workspace);
    let developer = member(&app, Role::Developer, app.workspace);
    set_name(&app, &client, "Ada Client");
    set_name(&app, &developer, "Grace Developer");

    let (_, _, created) = log(&app, &client, false).await;
    let id = created["id"].as_str().expect("id").to_owned();
    let project = format!("/projects/{}", app.project.0);

    let (status, _, summary) = send(
        &app,
        "GET",
        &format!("{project}/summary"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    assert_eq!(summary["currency"], "NGN");
    assert_eq!(summary["planned_budget"], "1000000.00");
    assert_eq!(summary["verified_paid"], "0.00");
    assert_eq!(summary["pending_amount"], "500000.00");
    assert_eq!(summary["disputed_amount"], "0.00");
    assert_eq!(summary["remaining_budget"], "1000000.00");
    assert_eq!(summary["percent_funded"], 0.0);
    assert_eq!(summary["pending_count"], 1);
    assert_eq!(summary["verified_count"], 0);
    let milestone = &summary["milestones"][0];
    assert_eq!(milestone["title"], "Foundation");
    assert_eq!(milestone["allocated_budget"], "500000.00");
    assert_eq!(milestone["verified_paid"], "0.00");
    assert_eq!(milestone["pending_amount"], "500000.00");
    assert_eq!(milestone["remaining_budget"], "500000.00");

    let (status, _, _) = send(
        &app,
        "POST",
        &format!("/transactions/{id}/verify"),
        None,
        Some(&developer),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, summary) = send(
        &app,
        "GET",
        &format!("{project}/summary"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    assert_eq!(summary["verified_paid"], "500000.00");
    assert_eq!(summary["pending_amount"], "0.00");
    assert_eq!(summary["remaining_budget"], "500000.00");
    assert_eq!(summary["percent_funded"], 50.0);
    assert_eq!(summary["verified_count"], 1);
    assert_eq!(summary["milestones"][0]["verified_paid"], "500000.00");
    assert_eq!(summary["milestones"][0]["pending_amount"], "0.00");
    assert_eq!(summary["milestones"][0]["remaining_budget"], "0.00");

    let mut void_payment = payment(app.project, None);
    void_payment["amount"] = json!("100.00");
    void_payment["payment_reference"] = json!("VOID-REF");
    let (status, _, voided) = send(
        &app,
        "POST",
        &format!("{project}/transactions"),
        Some(void_payment),
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{voided}");
    let voided_id = voided["id"].as_str().expect("id");
    let (status, _, _) = send(
        &app,
        "POST",
        &format!("/transactions/{voided_id}/void"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, _, summary) = send(
        &app,
        "GET",
        &format!("{project}/summary"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(summary["voided_count"], 1);
    assert_eq!(summary["verified_paid"], "500000.00");
    assert_eq!(summary["remaining_budget"], "500000.00");

    let (status, headers, pack) = send(
        &app,
        "GET",
        &format!("{project}/audit-pack?include_voided=false"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pack}");
    assert_eq!(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/json")
    );
    assert!(headers.get(header::CONTENT_DISPOSITION).is_none());
    assert_eq!(pack["project_name"], "Lekki Villa");
    assert_eq!(pack["project_location"], "Plot 7, Lekki");
    assert_eq!(pack["project_status"], "in_progress");
    assert!(pack["generated_at"].is_string());
    assert_eq!(pack["requested_by"], "Ada Client");
    assert_eq!(pack["summary"]["verified_paid"], "500000.00");
    assert_eq!(pack["summary"]["remaining_budget"], "500000.00");
    assert_eq!(pack["summary"]["milestones"][0]["title"], "Foundation");
    assert_eq!(pack["summary"]["milestones"][0]["remaining_budget"], "0.00");
    let transactions = pack["transactions"].as_array().expect("transactions");
    assert_eq!(transactions.len(), 1, "voided is excluded by default");
    let entry = &transactions[0];
    assert_eq!(entry["transaction"]["id"], id);
    assert_eq!(entry["transaction"]["payment_reference"], "BANK-REF-1");
    assert_eq!(entry["transaction"]["amount"], "500000.00");
    assert_eq!(entry["transaction"]["status"], "verified");
    assert_eq!(entry["created_by_name"], "Ada Client");
    assert_eq!(entry["acknowledged_by_name"], "Grace Developer");
    let events = entry["events"].as_array().expect("events");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event_type"], "created");
    assert_eq!(events[1]["event_type"], "verified");

    let (status, _, pack) = send(
        &app,
        "GET",
        &format!("{project}/audit-pack?include_voided=true"),
        None,
        Some(&developer),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pack}");
    let references: Vec<&str> = pack["transactions"]
        .as_array()
        .expect("transactions")
        .iter()
        .map(|entry| {
            entry["transaction"]["payment_reference"]
                .as_str()
                .expect("ref")
        })
        .collect();
    assert!(references.contains(&"BANK-REF-1"));
    assert!(references.contains(&"VOID-REF"));
    assert_eq!(references.len(), 2);

    let (status, _, pack) = send(
        &app,
        "GET",
        &format!("{project}/audit-pack?include_voided=true&status=verified"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pack}");
    let transactions = pack["transactions"].as_array().expect("transactions");
    assert_eq!(transactions.len(), 1);
    assert_eq!(
        transactions[0]["transaction"]["payment_reference"],
        "BANK-REF-1"
    );

    let (status, _, pack) = send(
        &app,
        "GET",
        &format!("{project}/audit-pack"),
        None,
        Some(&client),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pack}");
    assert_eq!(
        pack["transactions"].as_array().expect("transactions").len(),
        1
    );

    let (status, _, response) = send(
        &app,
        "GET",
        &format!("{project}/audit-pack?status=bogus"),
        None,
        Some(&client),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::BAD_REQUEST,
        "bad_request",
        "status must be one of pending, verified, disputed, voided",
        "invalid audit pack status",
    );
    let (status, _, response) = send(
        &app,
        "GET",
        &format!("/projects/{}/audit-pack", Uuid::new_v4()),
        None,
        Some(&client),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "project not found",
        "unknown project audit pack",
    );
    let (status, _, response) = send(
        &app,
        "GET",
        &format!("/projects/{}/summary", Uuid::new_v4()),
        None,
        Some(&client),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "project not found",
        "unknown project summary",
    );
}
