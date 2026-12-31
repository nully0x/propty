// Seam tests for the HTTP adapter: every request goes through the routing
// table, the extractors, the real service, the real crypto adapter, and the
// in-memory repositories. No Postgres is needed here; tests/postgres.rs
// covers the SQL adapter against a real database.

use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use propty_core::{MembershipId, Role, UserId, WorkspaceId};
use propty_identity::adapters::crypto::{ArgonHasher, RandomTokens};
use propty_identity::adapters::http::{CookieOptions, router};
use propty_identity::domain::Scope as IdentityScope;
use propty_identity::domain::{InvitationStatus, Membership, Scope};
use propty_identity::in_memory::InMemory;
use propty_identity::ports::outbound::ScopeDirectoryPort;
use propty_identity::{IdentityService, IdentityUseCases};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const PASSWORD: &str = "correct horse battery staple";
const BASE: &str = "/api/v1/identity";

struct AllScopes;

#[async_trait::async_trait]
impl ScopeDirectoryPort for AllScopes {
    async fn scope_exists(
        &self,
        _workspace: WorkspaceId,
        _scope: IdentityScope,
    ) -> Result<bool, propty_core::AppError> {
        Ok(true)
    }
}

fn app(secure: bool) -> (Router, InMemory) {
    let store = InMemory::default();
    let identity: Arc<dyn IdentityUseCases> = Arc::new(IdentityService::new(
        Arc::new(store.clone()),
        Arc::new(ArgonHasher),
        Arc::new(RandomTokens),
        Arc::new(AllScopes),
    ));
    let router = router(identity, CookieOptions { secure });
    (Router::new().nest(BASE, router), store)
}

#[derive(Clone)]
enum Credential {
    Bearer(String),
    Header(String),
    Cookie(String),
}

fn bearer(token: &str) -> Option<Credential> {
    Some(Credential::Bearer(token.to_owned()))
}

async fn send(
    app: &Router,
    method: &str,
    path: &str,
    body: Option<Value>,
    credential: Option<Credential>,
) -> (StatusCode, HeaderMap, Value) {
    let body = body.map(|value| value.to_string()).unwrap_or_default();
    send_raw(app, method, path, body.into_bytes(), credential).await
}

async fn send_raw(
    app: &Router,
    method: &str,
    path: &str,
    body: Vec<u8>,
    credential: Option<Credential>,
) -> (StatusCode, HeaderMap, Value) {
    let path = if path.starts_with("/api") {
        path.to_owned()
    } else {
        format!("{BASE}{path}")
    };
    let mut request = Request::builder()
        .method(method)
        .uri(path.as_str())
        .header(header::CONTENT_TYPE, "application/json");
    request = match credential {
        Some(Credential::Bearer(token)) => {
            request.header(header::AUTHORIZATION, format!("Bearer {token}"))
        }
        Some(Credential::Header(raw)) => request.header(header::AUTHORIZATION, raw),
        Some(Credential::Cookie(raw)) => request.header(header::COOKIE, raw),
        None => request,
    };
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body)).expect("test request"))
        .await
        .expect("the router serves the request");

    let status = response.status();
    let headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response bodies are readable");
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, value)
}

fn register_body(email: &str, starting_role: &str) -> Value {
    json!({
        "email": email,
        "password": PASSWORD,
        "full_name": "Test User",
        "workspace_name": "Acme Homes",
        "starting_role": starting_role,
    })
}

/// Registers a developer and returns (user id, token, her workspace id).
async fn developer(app: &Router, email: &str) -> (String, String, String) {
    let (status, _, body) = send(
        app,
        "POST",
        "/register",
        Some(register_body(email, "developer")),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    (
        body["user"]["id"].as_str().expect("user id").to_owned(),
        body["token"].as_str().expect("token").to_owned(),
        body["memberships"][0]["workspace_id"]
            .as_str()
            .expect("workspace id")
            .to_owned(),
    )
}

async fn register(app: &Router, email: &str) -> (String, String) {
    let (status, _, body) = send(
        app,
        "POST",
        "/register",
        Some(register_body(email, "client")),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    (
        body["user"]["id"].as_str().expect("user id").to_owned(),
        body["token"].as_str().expect("token").to_owned(),
    )
}

async fn invite(
    app: &Router,
    token: &str,
    workspace: &str,
    email: &str,
    role: &str,
    scope: Value,
) -> (StatusCode, Value) {
    let mut body = json!({ "email": email, "role": role, "scope_type": scope["scope_type"] });
    if let Some(id) = scope.get("scope_id") {
        body["scope_id"] = id.clone();
    }
    let path = format!("/workspaces/{workspace}/invitations");
    let (status, _, body) = send(app, "POST", &path, Some(body), bearer(token)).await;
    (status, body)
}

async fn accept(
    app: &Router,
    credential: Option<Credential>,
    body: Value,
) -> (StatusCode, HeaderMap, Value) {
    send(app, "POST", "/invitations/accept", Some(body), credential).await
}

fn add_member(store: &InMemory, workspace: &str, user: &str, role: Role, scope: Scope) {
    store.edit(|data| {
        data.memberships.push(Membership {
            id: MembershipId(Uuid::new_v4()),
            workspace_id: WorkspaceId(Uuid::parse_str(workspace).expect("uuid")),
            user_id: UserId(Uuid::parse_str(user).expect("uuid")),
            role,
            scope,
            invited_by: None,
            created_at: chrono::Utc::now(),
        });
    });
}

fn assert_error(
    status: StatusCode,
    body: &Value,
    want: StatusCode,
    want_code: &str,
    want_message: &str,
    context: &str,
) {
    assert_eq!(status, want, "{context}: {body}");
    assert_eq!(body["error"]["code"], want_code, "{context}: {body}");
    assert_eq!(body["error"]["message"], want_message, "{context}: {body}");
}

#[tokio::test]
async fn every_protected_route_rejects_a_missing_or_dead_session() {
    let (app, _) = app(false);
    let (_, _, workspace) = developer(&app, "live@example.com").await;
    let (_, dead) = register(&app, "dead@example.com").await;
    send(&app, "POST", "/logout", None, bearer(&dead)).await;
    let invitation = Uuid::new_v4().to_string();

    let routes: [(&str, String, Option<Value>); 5] = [
        ("GET", "/me".into(), None),
        ("POST", "/logout".into(), None),
        ("GET", format!("/workspaces/{workspace}/invitations"), None),
        (
            "POST",
            format!("/workspaces/{workspace}/invitations"),
            Some(json!({ "email": "x@y.z", "role": "client", "scope_type": "workspace" })),
        ),
        (
            "POST",
            format!("/workspaces/{workspace}/invitations/{invitation}/revoke"),
            None,
        ),
    ];
    let rejected: [(&str, Option<Credential>); 5] = [
        ("no credential", None),
        ("empty bearer", Some(Credential::Header("Bearer".into()))),
        ("wrong scheme", Some(Credential::Header("Token abc".into()))),
        ("unknown token", Some(Credential::Bearer("A".repeat(43)))),
        ("logged out", Some(Credential::Bearer(dead.clone()))),
    ];

    for (index, (method, path, body)) in routes.into_iter().enumerate() {
        // Logout ends the live session, so each route gets its own.
        let (_, live) = register(&app, &format!("live-{index}@example.com")).await;
        for (label, credential) in &rejected {
            let context = format!("{label}: {method} {path}");
            let (status, _, response) =
                send(&app, method, &path, body.clone(), credential.clone()).await;
            assert_error(
                status,
                &response,
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "authentication required",
                &context,
            );
        }
        let (status, _, _) = send(&app, method, &path, body, bearer(&live)).await;
        assert_ne!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
}

#[tokio::test]
async fn a_session_works_as_a_bearer_token_and_as_a_cookie_with_the_right_flags() {
    for secure in [false, true] {
        let (app, _) = app(secure);
        let (status, headers, body) = send(
            &app,
            "POST",
            "/register",
            Some(register_body("cookie@example.com", "client")),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let token = body["token"].as_str().expect("token").to_owned();
        let cookie = headers
            .get(header::SET_COOKIE)
            .expect("register sets the cookie")
            .to_str()
            .expect("ASCII")
            .to_owned();
        assert!(
            cookie.starts_with(&format!("propty_session={token};")),
            "{cookie}"
        );
        assert!(
            cookie.contains("HttpOnly")
                && cookie.contains("SameSite=Lax")
                && cookie.contains("Path=/"),
            "{cookie}"
        );
        assert_eq!(
            cookie.contains("Secure"),
            secure,
            "secure={secure}: {cookie}"
        );

        for credential in [
            Credential::Bearer(token.clone()),
            Credential::Cookie(format!("propty_session={token}")),
        ] {
            let (status, _, me) = send(&app, "GET", "/me", None, Some(credential)).await;
            assert_eq!(status, StatusCode::OK, "{me}");
            assert_eq!(me["user"]["email"], "cookie@example.com", "{me}");
            assert_eq!(me["memberships"][0]["role"], "workspace_admin", "{me}");
            assert_eq!(
                me["memberships"][0]["workspace_owner_role"], "client",
                "{me}"
            );
            assert_eq!(me["memberships"][0]["workspace_name"], "Acme Homes", "{me}");
            assert_eq!(me["memberships"][0]["scope_type"], "workspace", "{me}");
        }

        let (status, headers, response) = send(&app, "POST", "/logout", None, bearer(&token)).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{response}");
        let cleared = headers
            .get(header::SET_COOKIE)
            .expect("logout clears the cookie")
            .to_str()
            .expect("ASCII");
        assert!(cleared.contains("Max-Age=0"), "{cleared}");
        let (status, _, _) = send(&app, "GET", "/me", None, bearer(&token)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "the session is gone");
    }
}

#[tokio::test]
async fn register_creates_the_workspace_and_refuses_a_taken_email_or_a_role_that_cannot_start_one()
{
    let (app, _) = app(false);
    let (status, _, body) = send(
        &app,
        "POST",
        "/register",
        Some(register_body("ada@example.com", "developer")),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["memberships"][0]["role"], "workspace_admin", "{body}");
    assert_eq!(
        body["memberships"][0]["workspace_owner_role"], "developer",
        "{body}"
    );
    assert!(
        body["memberships"][0]["workspace_slug"]
            .as_str()
            .unwrap()
            .starts_with("acme-homes-"),
        "{body}"
    );
    assert!(
        body.get("password_hash").is_none() && body["user"].get("password_hash").is_none(),
        "{body}"
    );

    let (status, _, response) = send(
        &app,
        "POST",
        "/register",
        Some(register_body("ADA@example.com", "client")),
        None,
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::CONFLICT,
        "conflict",
        "email already in use",
        "a taken email",
    );

    for role in ["tenant", "property_manager", "workspace_admin", "owner"] {
        let (status, _, response) = send(
            &app,
            "POST",
            "/register",
            Some(register_body("new@example.com", role)),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{role}: {response}");
        assert_eq!(
            response["error"]["code"], "bad_request",
            "{role}: {response}"
        );
        assert!(
            response["error"]["message"]
                .as_str()
                .unwrap()
                .contains("starting_role"),
            "{role}: {response}"
        );
    }
}

#[tokio::test]
async fn login_answers_the_same_401_for_a_wrong_password_and_an_unknown_email() {
    let (app, _) = app(false);
    developer(&app, "dev@example.com").await;
    for (label, email, password) in [
        ("wrong password", "dev@example.com", "wrong password"),
        ("unknown email", "nobody@example.com", PASSWORD),
    ] {
        let body = json!({ "email": email, "password": password });
        let (status, _, response) = send(&app, "POST", "/login", Some(body), None).await;
        assert_error(
            status,
            &response,
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid email or password",
            label,
        );
    }
    let body = json!({ "email": " Dev@Example.com ", "password": PASSWORD });
    let (status, _, response) = send(&app, "POST", "/login", Some(body), None).await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert!(response["token"].as_str().is_some(), "{response}");
}

#[tokio::test]
async fn invitations_follow_the_matrix_over_http() {
    let (app, store) = app(false);
    let (developer_id, developer_token, workspace) = developer(&app, "developer@example.com").await;
    let project = Uuid::new_v4();
    let other_project = Uuid::new_v4();
    let asset = Uuid::new_v4();
    let project_scope = json!({ "scope_type": "project", "scope_id": project.to_string() });
    let other_project_scope =
        json!({ "scope_type": "project", "scope_id": other_project.to_string() });
    let asset_scope = json!({ "scope_type": "asset", "scope_id": asset.to_string() });
    let workspace_scope = json!({ "scope_type": "workspace" });

    let project_dev = register(&app, "project-dev@example.com").await;
    let project_client = register(&app, "project-client@example.com").await;
    let asset_client = register(&app, "asset-client@example.com").await;
    let manager = register(&app, "manager@example.com").await;
    let tenant = register(&app, "tenant@example.com").await;
    let (_, outsider) = register(&app, "outsider@example.com").await;
    add_member(
        &store,
        &workspace,
        &project_dev.0,
        Role::Developer,
        IdentityScope::project(propty_core::ScopeId(project)),
    );
    add_member(
        &store,
        &workspace,
        &project_client.0,
        Role::Client,
        IdentityScope::project(propty_core::ScopeId(project)),
    );
    add_member(
        &store,
        &workspace,
        &asset_client.0,
        Role::Client,
        IdentityScope::asset(propty_core::ScopeId(asset)),
    );
    add_member(
        &store,
        &workspace,
        &manager.0,
        Role::PropertyManager,
        IdentityScope::asset(propty_core::ScopeId(asset)),
    );
    add_member(
        &store,
        &workspace,
        &tenant.0,
        Role::Tenant,
        IdentityScope::asset(propty_core::ScopeId(asset)),
    );

    let cases: Vec<(&str, &str, &str, Value, StatusCode, &str)> = vec![
        (
            "owner invites a client at the project",
            &developer_token,
            "client",
            project_scope.clone(),
            StatusCode::CREATED,
            "",
        ),
        (
            "owner invites a client at the asset",
            &developer_token,
            "client",
            asset_scope.clone(),
            StatusCode::CREATED,
            "",
        ),
        (
            "owner invites a manager at the asset",
            &developer_token,
            "property_manager",
            asset_scope.clone(),
            StatusCode::CREATED,
            "",
        ),
        (
            "owner invites a tenant at the asset",
            &developer_token,
            "tenant",
            asset_scope.clone(),
            StatusCode::CREATED,
            "",
        ),
        (
            "owner invites a client at the workspace",
            &developer_token,
            "client",
            workspace_scope.clone(),
            StatusCode::BAD_REQUEST,
            "bad_request",
        ),
        (
            "owner invites another admin",
            &developer_token,
            "workspace_admin",
            workspace_scope.clone(),
            StatusCode::FORBIDDEN,
            "forbidden",
        ),
        (
            "project developer invites a client on the project",
            &project_dev.1,
            "client",
            project_scope.clone(),
            StatusCode::CREATED,
            "",
        ),
        (
            "project developer invites on another project",
            &project_dev.1,
            "client",
            other_project_scope.clone(),
            StatusCode::FORBIDDEN,
            "forbidden",
        ),
        (
            "project client invites a developer on the project",
            &project_client.1,
            "developer",
            project_scope.clone(),
            StatusCode::CREATED,
            "",
        ),
        (
            "project client invites a manager on an asset",
            &project_client.1,
            "property_manager",
            asset_scope.clone(),
            StatusCode::FORBIDDEN,
            "forbidden",
        ),
        (
            "asset client invites a manager on the asset",
            &asset_client.1,
            "property_manager",
            asset_scope.clone(),
            StatusCode::CREATED,
            "",
        ),
        (
            "asset client invites a tenant on the asset",
            &asset_client.1,
            "tenant",
            asset_scope.clone(),
            StatusCode::CREATED,
            "",
        ),
        (
            "manager invites a tenant at the asset",
            &manager.1,
            "tenant",
            asset_scope.clone(),
            StatusCode::CREATED,
            "",
        ),
        (
            "tenant invites anyone",
            &tenant.1,
            "client",
            asset_scope.clone(),
            StatusCode::FORBIDDEN,
            "forbidden",
        ),
        (
            "a non-member invites",
            &outsider,
            "client",
            project_scope.clone(),
            StatusCode::NOT_FOUND,
            "not_found",
        ),
    ];
    for (index, (label, caller, role, scope, want, code)) in cases.into_iter().enumerate() {
        let (status, response) = invite(
            &app,
            caller,
            &workspace,
            &format!("new-{index}@example.com"),
            role,
            scope.clone(),
        )
        .await;
        assert_eq!(status, want, "{label}: {response}");
        if want == StatusCode::CREATED {
            assert_eq!(response["role"], role, "{label}: {response}");
            assert_eq!(
                response["scope_type"], scope["scope_type"],
                "{label}: {response}"
            );
            assert_eq!(
                response["scope_id"], scope["scope_id"],
                "{label}: {response}"
            );
            assert_eq!(response["status"], "pending", "{label}: {response}");
            assert!(
                response["token"].as_str().is_some(),
                "{label}: the raw token is returned once"
            );
            assert!(
                response.get("token_hash").is_none(),
                "{label}: the hash never leaves"
            );
        } else {
            assert_eq!(response["error"]["code"], code, "{label}: {response}");
        }
    }
    let _ = (developer_id, other_project);
}

fn workspace_scope() -> Value {
    json!({ "scope_type": "project", "scope_id": Uuid::new_v4().to_string() })
}

#[tokio::test]
async fn accepting_creates_an_account_for_a_new_email_and_needs_the_session_for_an_existing_one() {
    let (app, store) = app(false);
    let (_, developer_token, workspace) = developer(&app, "developer@example.com").await;
    let (status, created) = invite(
        &app,
        &developer_token,
        &workspace,
        "new@example.com",
        "client",
        workspace_scope(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let token = created["token"].as_str().expect("token").to_owned();

    for body in [
        json!({ "token": token }),
        json!({ "token": token, "password": PASSWORD }),
    ] {
        let (status, _, response) = accept(&app, None, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
        assert_eq!(response["error"]["code"], "bad_request", "{response}");
    }

    let body = json!({ "token": token, "password": PASSWORD, "full_name": "New Person" });
    let (status, headers, response) = accept(&app, None, body).await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["user"]["email"], "new@example.com", "{response}");
    assert_eq!(response["memberships"][0]["role"], "client", "{response}");
    assert_eq!(
        response["memberships"][0]["workspace_id"], workspace,
        "{response}"
    );
    assert!(
        headers.get(header::SET_COOKIE).is_some(),
        "a session cookie is set"
    );
    assert!(
        response["token"].as_str().is_some(),
        "a session token is returned"
    );

    let body = json!({ "token": token, "password": PASSWORD, "full_name": "Again" });
    let (status, _, response) = accept(&app, None, body).await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "invitation not found",
        "a used token",
    );

    let (existing_id, existing_token) = register(&app, "existing@example.com").await;
    let (_, other_token) = register(&app, "other@example.com").await;
    let (status, created) = invite(
        &app,
        &developer_token,
        &workspace,
        "existing@example.com",
        "client",
        workspace_scope(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let token = created["token"].as_str().expect("token").to_owned();
    let body = json!({ "token": token });

    let (status, _, response) = accept(&app, None, body.clone()).await;
    assert_error(
        status,
        &response,
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "authentication required",
        "no session",
    );
    let (status, _, response) = accept(&app, bearer(&other_token), body.clone()).await;
    assert_error(
        status,
        &response,
        StatusCode::FORBIDDEN,
        "forbidden",
        "forbidden",
        "another user's session",
    );
    let status_in_store = store
        .snapshot()
        .invitations
        .iter()
        .find(|i| i.email == "existing@example.com")
        .expect("invitation")
        .status;
    assert_eq!(
        status_in_store,
        InvitationStatus::Pending,
        "nothing changed"
    );

    let (status, _, response) = accept(&app, bearer(&existing_token), body).await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["user"]["id"], existing_id, "no new account");
    let joined = response["memberships"]
        .as_array()
        .expect("memberships")
        .iter()
        .any(|m| m["workspace_id"] == workspace && m["role"] == "client");
    assert!(joined, "{response}");
}

#[tokio::test]
async fn revoke_is_for_the_inviter_or_the_workspace_creator() {
    let (app, store) = app(false);
    let (_, creator_token, workspace) = developer(&app, "creator@example.com").await;
    let project_id = Uuid::new_v4();
    let project_scope = json!({ "scope_type": "project", "scope_id": project_id.to_string() });
    let asset_scope = json!({ "scope_type": "asset", "scope_id": Uuid::new_v4().to_string() });
    let mut members = Vec::new();
    for local in ["client", "another", "tenant"] {
        let (id, token) = register(&app, &format!("{local}@example.com")).await;
        let (role, scope) = if local == "tenant" {
            (
                Role::Tenant,
                IdentityScope::asset(propty_core::ScopeId(
                    Uuid::parse_str(asset_scope["scope_id"].as_str().unwrap()).unwrap(),
                )),
            )
        } else {
            (
                Role::Client,
                IdentityScope::project(propty_core::ScopeId(project_id)),
            )
        };
        add_member(&store, &workspace, &id, role, scope);
        members.push(token);
    }
    let (client, another, tenant) = (&members[0], &members[1], &members[2]);
    let (_, outsider) = register(&app, "outsider@example.com").await;

    let (_, by_client) = invite(
        &app,
        client,
        &workspace,
        "x@example.com",
        "developer",
        project_scope.clone(),
    )
    .await;
    let (_, by_another) = invite(
        &app,
        another,
        &workspace,
        "y@example.com",
        "developer",
        project_scope.clone(),
    )
    .await;
    let (_, pending) = invite(
        &app,
        another,
        &workspace,
        "z@example.com",
        "developer",
        project_scope.clone(),
    )
    .await;
    let revoke = |id: &Value| {
        format!(
            "/workspaces/{workspace}/invitations/{}/revoke",
            id["id"].as_str().expect("id")
        )
    };
    let revoke = &revoke;

    let (status, _, response) = send(&app, "POST", &revoke(&by_client), None, bearer(client)).await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "the inviter revokes: {response}"
    );
    let (status, _, response) = send(
        &app,
        "POST",
        &revoke(&by_another),
        None,
        bearer(&creator_token),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "the creator revokes: {response}"
    );
    let (status, _, response) = send(
        &app,
        "POST",
        &revoke(&by_another),
        None,
        bearer(&creator_token),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "invitation not found",
        "only a pending invitation",
    );

    let (status, _, response) = send(&app, "POST", &revoke(&pending), None, bearer(client)).await;
    assert_error(
        status,
        &response,
        StatusCode::FORBIDDEN,
        "forbidden",
        "forbidden",
        "neither inviter nor creator",
    );
    let (status, _, response) = send(
        &app,
        "POST",
        &revoke(&pending),
        None,
        bearer(outsider.as_str()),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "workspace not found",
        "a non-member",
    );

    let list = format!("/workspaces/{workspace}/invitations");
    let (status, _, listed) = send(&app, "GET", &list, None, bearer(&creator_token)).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(
        listed.as_array().expect("array").len(),
        1,
        "only the pending one: {listed}"
    );
    let (status, _, response) = send(&app, "GET", &list, None, bearer(tenant)).await;
    assert_error(
        status,
        &response,
        StatusCode::FORBIDDEN,
        "forbidden",
        "forbidden",
        "a tenant may not invite, so may not list",
    );
    let (status, _, response) = send(&app, "GET", &list, None, bearer(outsider.as_str())).await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "workspace not found",
        "a non-member lists",
    );
}

#[tokio::test]
async fn invalid_input_answers_in_the_error_contract() {
    let (app, _) = app(false);
    let (_, token, workspace) = developer(&app, "developer@example.com").await;
    let invitations = format!("/workspaces/{workspace}/invitations");

    let cases = vec![
        (
            "/register",
            json!({ "email": "no-at", "password": PASSWORD, "full_name": "A", "workspace_name": "W", "starting_role": "client" }),
            "email",
        ),
        (
            "/register",
            json!({ "email": "a@b.c", "password": "short", "full_name": "A", "workspace_name": "W", "starting_role": "client" }),
            "password",
        ),
        (
            "/register",
            json!({ "email": "a@b.c", "password": PASSWORD, "full_name": "A", "workspace_name": "  ", "starting_role": "client" }),
            "workspace_name",
        ),
        (
            "/register",
            json!({ "email": "a@b.c", "password": PASSWORD, "full_name": "A", "workspace_name": "W" }),
            "starting_role",
        ),
        ("/login", json!({ "email": "a@b.c" }), "password"),
        (
            invitations.as_str(),
            json!({ "email": "bad", "role": "client", "scope_type": "workspace" }),
            "email",
        ),
        (
            invitations.as_str(),
            json!({ "email": "a@b.c", "role": "owner", "scope_type": "workspace" }),
            "role",
        ),
        (
            invitations.as_str(),
            json!({ "email": "a@b.c", "role": "client", "scope_type": "building" }),
            "scope_type",
        ),
        (
            invitations.as_str(),
            json!({ "email": "a@b.c", "role": "tenant", "scope_type": "asset" }),
            "scope_id",
        ),
        ("/invitations/accept", json!({}), "token"),
    ];
    for (path, body, needle) in cases {
        let (status, _, response) = send(&app, "POST", path, Some(body), bearer(&token)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {response}");
        assert_eq!(
            response["error"]["code"], "bad_request",
            "{path}: {response}"
        );
        let message = response["error"]["message"].as_str().expect("message");
        assert!(
            message.contains(needle),
            "{path}: {message:?} lacks {needle:?}"
        );
    }

    let (status, headers, response) =
        send_raw(&app, "POST", "/register", b"{not json".to_vec(), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
    assert_eq!(response["error"]["code"], "bad_request", "{response}");
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .expect("content type")
        .to_str()
        .expect("ASCII");
    assert!(
        content_type.starts_with("application/json"),
        "{content_type}"
    );

    let (status, _, response) = send(
        &app,
        "GET",
        "/workspaces/not-a-uuid/invitations",
        None,
        bearer(&token),
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "route not found",
        "a non-uuid path",
    );
}
