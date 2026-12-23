// Seam tests for the identity API. Every request goes through the router,
// the extractors, and a fresh database that the sqlx harness migrates from
// migrations/. Run them with `just test`, which provides DATABASE_URL.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use propty_core::AppState;
use propty_identity::token_hash;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const PASSWORD: &str = "correct horse battery staple";
const BASE: &str = "/api/v1/identity";

fn app(pool: PgPool) -> Router {
    Router::new().nest(
        "/api/v1/identity",
        propty_identity::router().with_state(AppState { db: pool }),
    )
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

fn register_body(email: &str) -> Value {
    json!({ "email": email, "password": PASSWORD, "full_name": "Test User" })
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
    let path = path.as_str();
    let mut request = Request::builder()
        .method(method)
        .uri(path)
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

async fn register(app: &Router, email: &str) -> (String, String) {
    let (status, _, body) = send(
        app,
        "POST",
        "/auth/register",
        Some(register_body(email)),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    (
        body["user"]["id"].as_str().expect("user id").to_owned(),
        body["token"].as_str().expect("token").to_owned(),
    )
}

async fn login(app: &Router, email: &str, password: &str) -> (StatusCode, Value) {
    let body = json!({ "email": email, "password": password });
    let (status, _, body) = send(app, "POST", "/auth/login", Some(body), None).await;
    (status, body)
}

async fn create_workspace(app: &Router, token: &str, slug: &str) -> String {
    let body = json!({ "name": "Acme Homes", "slug": slug });
    let (status, _, body) = send(app, "POST", "/workspaces", Some(body), bearer(token)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().expect("workspace id").to_owned()
}

async fn invite(
    app: &Router,
    token: &str,
    workspace: &str,
    email: &str,
    role: &str,
) -> (StatusCode, Value) {
    let path = format!("/workspaces/{workspace}/invitations");
    let body = json!({ "email": email, "role": role });
    let (status, _, body) = send(app, "POST", &path, Some(body), bearer(token)).await;
    (status, body)
}

async fn accept(app: &Router, token: &str, invitation_token: &str) -> (StatusCode, Value) {
    let body = json!({ "token": invitation_token });
    let (status, _, body) = send(
        app,
        "POST",
        "/invitations/accept",
        Some(body),
        bearer(token),
    )
    .await;
    (status, body)
}

async fn add_member(pool: &PgPool, workspace: &str, user: &str, role: &str) {
    sqlx::query(
        "insert into memberships (workspace_id, user_id, role)
         values ($1, $2, $3::membership_role)",
    )
    .bind(Uuid::parse_str(workspace).expect("workspace id"))
    .bind(Uuid::parse_str(user).expect("user id"))
    .bind(role)
    .execute(pool)
    .await
    .expect("insert membership");
}

async fn insert_invitation(
    pool: &PgPool,
    workspace: &str,
    email: &str,
    token: &str,
    expires_in: &str,
    created_by: &str,
) {
    sqlx::query(
        "insert into invitations (id, workspace_id, email, role, token_hash, expires_at, created_by)
         values ($1, $2, $3, 'client', $4, now() + $6::interval, $5)",
    )
    .bind(Uuid::new_v4())
    .bind(Uuid::parse_str(workspace).expect("workspace id"))
    .bind(email)
    .bind(token_hash(token))
    .bind(Uuid::parse_str(created_by).expect("user id"))
    .bind(expires_in)
        .execute(pool)
        .await
        .expect("insert invitation");
}

async fn role_in(pool: &PgPool, workspace: &str, user: &str) -> Option<String> {
    sqlx::query_scalar::<_, String>(
        "select role::text from memberships where workspace_id = $1 and user_id = $2",
    )
    .bind(Uuid::parse_str(workspace).expect("workspace id"))
    .bind(Uuid::parse_str(user).expect("user id"))
    .fetch_optional(pool)
    .await
    .expect("read membership")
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

fn protected_routes(
    workspace: &str,
    invitation: &str,
) -> Vec<(&'static str, String, Option<Value>)> {
    vec![
        ("GET", "/auth/me".into(), None),
        ("POST", "/auth/logout".into(), None),
        ("DELETE", "/auth/sessions".into(), None),
        ("GET", "/workspaces".into(), None),
        (
            "POST",
            "/workspaces".into(),
            Some(json!({ "name": "Acme", "slug": "acme" })),
        ),
        ("GET", format!("/workspaces/{workspace}/members"), None),
        ("GET", format!("/workspaces/{workspace}/invitations"), None),
        (
            "POST",
            format!("/workspaces/{workspace}/invitations"),
            Some(json!({ "email": "x@y.z", "role": "client" })),
        ),
        (
            "POST",
            "/invitations/accept".into(),
            Some(json!({ "token": "x" })),
        ),
        ("DELETE", format!("/invitations/{invitation}"), None),
    ]
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_protected_route_rejects_a_missing_or_dead_session(pool: PgPool) {
    let app = app(pool.clone());
    let (_, revoked) = register(&app, "revoked@example.com").await;
    send(&app, "POST", "/auth/logout", None, bearer(&revoked)).await;
    let (_, expired) = register(&app, "expired@example.com").await;
    sqlx::query(
        "update sessions set expires_at = now() - interval '1 second' where token_hash = $1",
    )
    .bind(token_hash(&expired))
    .execute(&pool)
    .await
    .expect("expire the session");

    let rejected: [(&str, Option<Credential>); 6] = [
        ("no credential", None),
        ("empty bearer", Some(Credential::Header("Bearer".into()))),
        ("wrong scheme", Some(Credential::Header("Token abc".into()))),
        ("unknown token", Some(Credential::Bearer("A".repeat(43)))),
        ("revoked", Some(Credential::Bearer(revoked.clone()))),
        ("expired", Some(Credential::Bearer(expired.clone()))),
    ];

    let workspace = Uuid::new_v4().to_string();
    let invitation = Uuid::new_v4().to_string();
    for (index, (method, path, body)) in protected_routes(&workspace, &invitation)
        .into_iter()
        .enumerate()
    {
        // Logout and revoke-all end the live session, so each route gets its own.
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

#[sqlx::test(migrations = "../../migrations")]
async fn a_session_works_as_a_bearer_token_and_as_a_cookie(pool: PgPool) {
    let app = app(pool.clone());
    let (status, headers, body) = send(
        &app,
        "POST",
        "/auth/register",
        Some(register_body("cookie@example.com")),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let token = body["token"].as_str().expect("token").to_owned();

    let cookie = headers
        .get(header::SET_COOKIE)
        .expect("register sets the session cookie")
        .to_str()
        .expect("visible ASCII");
    assert!(
        cookie.contains(&format!("propty_session={token}")),
        "{cookie}"
    );
    assert!(cookie.contains("HttpOnly"), "{cookie}");
    assert!(cookie.contains("SameSite=Lax"), "{cookie}");

    for credential in [
        Credential::Bearer(token.clone()),
        Credential::Cookie(format!("propty_session={token}")),
    ] {
        let (status, _, me) = send(&app, "GET", "/auth/me", None, Some(credential)).await;
        assert_eq!(status, StatusCode::OK, "{me}");
        assert_eq!(me["email"], "cookie@example.com", "{me}");
    }

    let other = Credential::Cookie(format!("other_cookie={token}"));
    let (status, _, _) = send(&app, "GET", "/auth/me", None, Some(other)).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "only propty_session is read"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn workspace_routes_follow_the_role_table(pool: PgPool) {
    let app = app(pool.clone());
    let (developer, developer_token) = register(&app, "developer@example.com").await;
    let workspace = create_workspace(&app, &developer_token, "acme").await;
    assert_eq!(
        role_in(&pool, &workspace, &developer).await.as_deref(),
        Some("developer"),
        "the creator becomes a developer"
    );

    let mut members: Vec<(&str, String)> = Vec::new();
    for (role, email) in [
        ("client", "client@example.com"),
        ("property_manager", "pm@example.com"),
        ("tenant", "tenant@example.com"),
    ] {
        let (id, token) = register(&app, email).await;
        add_member(&pool, &workspace, &id, role).await;
        members.push((role, token));
    }
    let (_, outsider) = register(&app, "outsider@example.com").await;

    let members_path = format!("/workspaces/{workspace}/members");
    let invitations_path = format!("/workspaces/{workspace}/invitations");
    let (status, body) = invite(
        &app,
        &developer_token,
        &workspace,
        "new@example.com",
        "client",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let invitation = body["id"].as_str().expect("invitation id").to_owned();
    let revoke_path = format!("/invitations/{invitation}");
    let invite_body = json!({ "email": "another@example.com", "role": "client" });

    type Case = (
        String,
        String,
        &'static str,
        String,
        Option<Value>,
        StatusCode,
        &'static str,
    );
    let mut cases: Vec<Case> = vec![
        (
            "developer lists members".into(),
            developer_token.clone(),
            "GET",
            members_path.clone(),
            None,
            StatusCode::OK,
            "",
        ),
        (
            "developer lists invitations".into(),
            developer_token.clone(),
            "GET",
            invitations_path.clone(),
            None,
            StatusCode::OK,
            "",
        ),
        (
            "outsider lists members".into(),
            outsider.clone(),
            "GET",
            members_path.clone(),
            None,
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "outsider lists invitations".into(),
            outsider.clone(),
            "GET",
            invitations_path.clone(),
            None,
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "outsider invites".into(),
            outsider.clone(),
            "POST",
            invitations_path.clone(),
            Some(invite_body.clone()),
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "outsider revokes".into(),
            outsider.clone(),
            "DELETE",
            revoke_path.clone(),
            None,
            StatusCode::NOT_FOUND,
            "not_found",
        ),
    ];
    for (role, token) in &members {
        cases.push((
            format!("{role} lists members"),
            token.clone(),
            "GET",
            members_path.clone(),
            None,
            StatusCode::OK,
            "",
        ));
        cases.push((
            format!("{role} lists invitations"),
            token.clone(),
            "GET",
            invitations_path.clone(),
            None,
            StatusCode::FORBIDDEN,
            "forbidden",
        ));
        cases.push((
            format!("{role} invites"),
            token.clone(),
            "POST",
            invitations_path.clone(),
            Some(invite_body.clone()),
            StatusCode::FORBIDDEN,
            "forbidden",
        ));
        cases.push((
            format!("{role} revokes"),
            token.clone(),
            "DELETE",
            revoke_path.clone(),
            None,
            StatusCode::FORBIDDEN,
            "forbidden",
        ));
    }
    cases.push((
        "developer invites".into(),
        developer_token.clone(),
        "POST",
        invitations_path.clone(),
        Some(invite_body.clone()),
        StatusCode::CREATED,
        "",
    ));
    cases.push((
        "developer revokes".into(),
        developer_token.clone(),
        "DELETE",
        revoke_path.clone(),
        None,
        StatusCode::NO_CONTENT,
        "",
    ));

    for (label, token, method, path, body, want, code) in cases {
        let (status, _, response) = send(&app, method, &path, body, bearer(&token)).await;
        assert_eq!(status, want, "{label}: {response}");
        if !code.is_empty() {
            assert_eq!(response["error"]["code"], code, "{label}: {response}");
        }
    }

    let (status, _, response) = send(&app, "GET", &members_path, None, bearer(&outsider)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
    assert_eq!(
        response["error"]["message"], "workspace not found",
        "hidden from non-members: {response}"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn accepting_an_invitation_follows_the_token_table(pool: PgPool) {
    let app = app(pool.clone());
    let (developer, developer_token) = register(&app, "developer@example.com").await;
    let workspace = create_workspace(&app, &developer_token, "acme").await;
    let (invitee, invitee_token) = register(&app, "invitee@example.com").await;
    let (outsider_id, outsider) = register(&app, "outsider@example.com").await;

    let (status, body) = invite(
        &app,
        &developer_token,
        &workspace,
        "invitee@example.com",
        "tenant",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let token = body["token"]
        .as_str()
        .expect("the raw token is returned once")
        .to_owned();
    assert_eq!(token.len(), 43, "{token}");
    let invitation = body["id"].as_str().expect("invitation id").to_owned();

    let (status, response) = accept(&app, &outsider, &token).await;
    assert_error(
        status,
        &response,
        StatusCode::FORBIDDEN,
        "forbidden",
        "forbidden",
        "another email",
    );
    assert_eq!(
        role_in(&pool, &workspace, &outsider_id).await,
        None,
        "no membership for another email"
    );

    let (status, response) = accept(&app, &invitee_token, "unknown-token").await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "invitation not found",
        "unknown token",
    );

    insert_invitation(
        &pool,
        &workspace,
        "expired@example.com",
        "expired-token",
        "-1 day",
        &developer,
    )
    .await;
    let (status, response) = accept(&app, &invitee_token, "expired-token").await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "invitation not found",
        "expired",
    );

    let (status, body) = invite(
        &app,
        &developer_token,
        &workspace,
        "revoked@example.com",
        "client",
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let revoked_token = body["token"].as_str().expect("token").to_owned();
    let path = format!(
        "/invitations/{}",
        body["id"].as_str().expect("invitation id")
    );
    let (status, _, response) = send(&app, "DELETE", &path, None, bearer(&developer_token)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{response}");
    let (status, response) = accept(&app, &invitee_token, &revoked_token).await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "invitation not found",
        "revoked",
    );

    let (status, response) = accept(&app, &invitee_token, &token).await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["workspace_id"], workspace, "{response}");
    assert_eq!(response["role"], "tenant", "{response}");
    assert_eq!(
        role_in(&pool, &workspace, &invitee).await.as_deref(),
        Some("tenant")
    );
    let (status_in_db, accepted_by): (String, Option<Uuid>) =
        sqlx::query_as("select status::text, accepted_by from invitations where id = $1")
            .bind(Uuid::parse_str(&invitation).expect("invitation id"))
            .fetch_one(&pool)
            .await
            .expect("read the invitation");
    assert_eq!(status_in_db, "accepted");
    assert_eq!(accepted_by, Uuid::parse_str(&invitee).ok());

    let (status, response) = accept(&app, &invitee_token, &token).await;
    assert_error(
        status,
        &response,
        StatusCode::NOT_FOUND,
        "not_found",
        "invitation not found",
        "a second accept",
    );

    insert_invitation(
        &pool,
        &workspace,
        "invitee@example.com",
        "member-token",
        "7 days",
        &developer,
    )
    .await;
    let (status, response) = accept(&app, &invitee_token, "member-token").await;
    assert_error(
        status,
        &response,
        StatusCode::CONFLICT,
        "conflict",
        "already a member",
        "a member cannot accept again",
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn conflicts_and_bad_credentials_answer_consistently(pool: PgPool) {
    let app = app(pool.clone());
    register(&app, "a@example.com").await;

    let (status, _, response) = send(
        &app,
        "POST",
        "/auth/register",
        Some(register_body("A@Example.com")),
        None,
    )
    .await;
    assert_error(
        status,
        &response,
        StatusCode::CONFLICT,
        "conflict",
        "email already in use",
        "register, other case",
    );

    for (label, email, password) in [
        ("wrong password", "a@example.com", "wrong password"),
        ("unknown email", "nobody@example.com", PASSWORD),
    ] {
        let (status, response) = login(&app, email, password).await;
        assert_error(
            status,
            &response,
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid email or password",
            label,
        );
    }

    let (_, token) = register(&app, "owner@example.com").await;
    let workspace = create_workspace(&app, &token, "acme").await;
    let body = json!({ "name": "Another", "slug": "acme" });
    let (status, _, response) = send(&app, "POST", "/workspaces", Some(body), bearer(&token)).await;
    assert_error(
        status,
        &response,
        StatusCode::CONFLICT,
        "conflict",
        "slug already in use",
        "create workspace",
    );

    let (status, response) = invite(&app, &token, &workspace, "owner@example.com", "client").await;
    assert_error(
        status,
        &response,
        StatusCode::CONFLICT,
        "conflict",
        "already a member",
        "invite a member",
    );

    let (status, response) = invite(&app, &token, &workspace, "new@example.com", "client").await;
    assert_eq!(status, StatusCode::CREATED, "{response}");
    let (status, response) = invite(&app, &token, &workspace, "new@example.com", "tenant").await;
    assert_error(
        status,
        &response,
        StatusCode::CONFLICT,
        "conflict",
        "invitation already pending",
        "invite twice",
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn invalid_input_answers_400_with_the_field_named(pool: PgPool) {
    let app = app(pool.clone());
    let (_, token) = register(&app, "developer@example.com").await;
    let workspace = create_workspace(&app, &token, "acme").await;
    let invitations_path = format!("/workspaces/{workspace}/invitations");

    let cases = vec![
        (
            "/auth/register",
            json!({ "email": "no-at", "password": PASSWORD, "full_name": "A" }),
            "email",
        ),
        (
            "/auth/register",
            json!({ "email": "a@b.c", "password": "short", "full_name": "A" }),
            "password",
        ),
        (
            "/auth/register",
            json!({ "email": "a@b.c", "password": PASSWORD, "full_name": "  " }),
            "full_name",
        ),
        (
            "/auth/register",
            json!({ "email": "a@b.c", "password": PASSWORD }),
            "full_name",
        ),
        ("/auth/login", json!({ "email": "a@b.c" }), "password"),
        (
            "/workspaces",
            json!({ "name": "A", "slug": "Acme" }),
            "slug",
        ),
        (
            "/workspaces",
            json!({ "name": "A", "slug": "-acme" }),
            "slug",
        ),
        ("/workspaces", json!({ "name": "A", "slug": "ab" }), "slug"),
        (
            "/workspaces",
            json!({ "name": "", "slug": "fresh" }),
            "name",
        ),
        (
            invitations_path.as_str(),
            json!({ "email": "bad", "role": "client" }),
            "email",
        ),
        (
            invitations_path.as_str(),
            json!({ "email": "a@b.c", "role": "owner" }),
            "unknown variant",
        ),
        (
            invitations_path.as_str(),
            json!({ "email": "a@b.c" }),
            "role",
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
        send_raw(&app, "POST", "/auth/register", b"{not json".to_vec(), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
    assert_eq!(response["error"]["code"], "bad_request", "{response}");
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .expect("content type")
        .to_str()
        .expect("visible ASCII");
    assert!(
        content_type.starts_with("application/json"),
        "{content_type}"
    );

    let (status, _, response) = send(
        &app,
        "GET",
        "/workspaces/not-a-uuid/members",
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
        "non-uuid path",
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn sessions_are_revoked_one_by_one_or_all_at_once(pool: PgPool) {
    let app = app(pool.clone());
    register(&app, "user@example.com").await;
    let (status, first) = login(&app, "user@example.com", PASSWORD).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (_, second) = login(&app, "user@example.com", PASSWORD).await;
    let first = first["token"].as_str().expect("token").to_owned();
    let second = second["token"].as_str().expect("token").to_owned();
    assert_ne!(first, second, "every login starts its own session");

    let (status, headers, response) =
        send(&app, "POST", "/auth/logout", None, bearer(&first)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{response}");
    let cookie = headers
        .get(header::SET_COOKIE)
        .expect("logout clears the cookie")
        .to_str()
        .expect("visible ASCII");
    assert!(cookie.contains("Max-Age=0"), "{cookie}");

    let (status, _, _) = send(&app, "GET", "/auth/me", None, bearer(&first)).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the logged-out session is dead"
    );
    let (status, _, _) = send(&app, "GET", "/auth/me", None, bearer(&second)).await;
    assert_eq!(status, StatusCode::OK, "the other session lives");

    let (status, _, response) = send(&app, "DELETE", "/auth/sessions", None, bearer(&second)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{response}");
    let (status, _, _) = send(&app, "GET", "/auth/me", None, bearer(&second)).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "revoke-all kills every session"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_database_stores_hashes_never_secrets(pool: PgPool) {
    let app = app(pool.clone());
    let (user, token) = register(&app, "user@example.com").await;

    let (password_hash, stored_token): (String, String) = sqlx::query_as(
        "select users.password_hash, sessions.token_hash
         from sessions join users on users.id = sessions.user_id
         where users.id = $1",
    )
    .bind(Uuid::parse_str(&user).expect("user id"))
    .fetch_one(&pool)
    .await
    .expect("read the stored secrets");

    assert!(password_hash.starts_with("$argon2id$"), "{password_hash}");
    assert_ne!(password_hash, PASSWORD);
    assert_eq!(stored_token, token_hash(&token));
    assert_ne!(stored_token, token);
}
