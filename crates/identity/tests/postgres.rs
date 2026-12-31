// Adapter seam tests: every repository method against a real Postgres that
// the sqlx harness migrates from migrations/. Run them with `just test`.

use chrono::{Duration, Utc};
use propty_core::{InvitationId, MembershipId, Role, ScopeId, SessionId, UserId, WorkspaceId};
use propty_identity::adapters::postgres::Postgres;
use propty_identity::domain::*;
use propty_identity::ports::*;
use sqlx::PgPool;
use uuid::Uuid;

fn conflict() -> (u16, &'static str, String) {
    (
        409,
        "conflict",
        "a record with these values already exists".into(),
    )
}
fn missing() -> (u16, &'static str, String) {
    (404, "not_found", "referenced record not found".into())
}

fn user(email: &str) -> User {
    User {
        id: UserId(Uuid::new_v4()),
        email: email.into(),
        password_hash: "hash".into(),
        full_name: "Test User".into(),
        created_at: Utc::now(),
    }
}

fn workspace(created_by: UserId, name: &str) -> Workspace {
    Workspace {
        id: WorkspaceId(Uuid::new_v4()),
        name: name.into(),
        slug: format!("{}-{}", name, Uuid::new_v4().simple()),
        created_by,
        owner_role: Role::Developer,
        created_at: Utc::now(),
    }
}

fn membership(workspace: WorkspaceId, user: UserId, role: Role, scope: Scope) -> Membership {
    Membership {
        id: MembershipId(Uuid::new_v4()),
        workspace_id: workspace,
        user_id: user,
        role,
        scope,
        invited_by: None,
        created_at: Utc::now(),
    }
}

fn invitation(
    workspace: WorkspaceId,
    email: &str,
    role: Role,
    scope: Scope,
    invited_by: UserId,
) -> Invitation {
    Invitation {
        id: InvitationId(Uuid::new_v4()),
        workspace_id: workspace,
        email: email.into(),
        role,
        scope,
        invited_by,
        token_hash: Uuid::new_v4().to_string(),
        status: InvitationStatus::Pending,
        expires_at: Utc::now() + Duration::days(7),
        created_at: Utc::now(),
    }
}

fn session(user: UserId, token_hash: &str) -> Session {
    Session {
        id: SessionId(Uuid::new_v4()),
        user_id: user,
        token_hash: token_hash.into(),
        created_at: Utc::now(),
        expires_at: Utc::now() + Duration::days(7),
    }
}

/// A user who created a workspace, committed.
async fn owner_with_workspace(postgres: &Postgres) -> (User, Workspace) {
    let mut tx = postgres.begin().await.expect("begin");
    let owner = user("owner@example.com");
    tx.create_user(&owner).await.expect("create the owner");
    let workspace = workspace(owner.id, "acme");
    tx.create_workspace(&workspace)
        .await
        .expect("create the workspace");
    tx.add_membership(&membership(
        workspace.id,
        owner.id,
        Role::WorkspaceAdmin,
        Scope::workspace(),
    ))
    .await
    .expect("the owner joins the workspace");
    tx.commit().await.expect("commit");
    (owner, workspace)
}

#[sqlx::test(migrations = "../../migrations")]
async fn users_round_trip_and_constraints_map_to_domain_errors(pool: PgPool) {
    let postgres = Postgres::new(pool);

    let mut tx = postgres.begin().await.expect("begin");
    let ada = user("ada@example.com");
    tx.create_user(&ada).await.expect("create");
    let found = tx
        .find_user_by_email("ada@example.com")
        .await
        .expect("find by email")
        .expect("found");
    assert_eq!(
        (found.id, found.password_hash.clone()),
        (ada.id, "hash".to_owned())
    );
    let found = tx
        .find_user(ada.id)
        .await
        .expect("find by id")
        .expect("found");
    assert_eq!(found.email, "ada@example.com");
    assert!(
        tx.find_user(UserId(Uuid::new_v4()))
            .await
            .expect("find")
            .is_none()
    );
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let error = tx
        .create_user(&user("ada@example.com"))
        .await
        .expect_err("a duplicate email");
    assert_eq!(error.parts(), conflict(), "{error}");

    let mut tx = postgres.begin().await.expect("begin");
    let error = tx
        .create_workspace(&workspace(UserId(Uuid::new_v4()), "dangling"))
        .await
        .expect_err("a foreign key violation");
    assert_eq!(error.parts(), missing(), "{error}");

    let mut tx = postgres.begin().await.expect("begin");
    let found = tx
        .find_workspace(WorkspaceId(Uuid::new_v4()))
        .await
        .expect("find");
    assert!(found.is_none());
    tx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn memberships_are_unique_per_role_and_scope_including_a_null_scope(pool: PgPool) {
    let postgres = Postgres::new(pool);
    let (owner, workspace) = owner_with_workspace(&postgres).await;

    let mut tx = postgres.begin().await.expect("begin");
    let error = tx
        .add_membership(&membership(
            workspace.id,
            owner.id,
            Role::WorkspaceAdmin,
            Scope::workspace(),
        ))
        .await
        .expect_err("a null scope still counts in the unique key");
    assert_eq!(error.parts(), conflict(), "{error}");
    drop(tx);

    let mut tx = postgres.begin().await.expect("begin");
    let member = user("member@example.com");
    tx.create_user(&member).await.expect("create the member");
    let project = Scope::project(ScopeId(Uuid::new_v4()));
    let asset = Scope::asset(ScopeId(Uuid::new_v4()));
    tx.add_membership(&membership(workspace.id, member.id, Role::Client, project))
        .await
        .expect("the first membership");
    tx.add_membership(&membership(
        workspace.id,
        member.id,
        Role::PropertyManager,
        asset,
    ))
    .await
    .expect("another role");
    tx.add_membership(&membership(workspace.id, member.id, Role::Client, asset))
        .await
        .expect("the same role at another scope");
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let views = tx
        .memberships_with_workspaces(owner.id)
        .await
        .expect("views");
    assert_eq!(views.len(), 1, "the owner");
    assert_eq!(views[0].workspace.slug, workspace.slug);
    let views = tx
        .memberships_with_workspaces(member.id)
        .await
        .expect("views");
    assert_eq!(views.len(), 3);
    assert!(views.iter().all(|view| view.workspace.id == workspace.id));
    assert!(
        views
            .iter()
            .all(|view| view.workspace.owner_role == Role::Developer)
    );
    tx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn roles_cover_the_target_scope(pool: PgPool) {
    let postgres = Postgres::new(pool);
    let (wide, workspace) = owner_with_workspace(&postgres).await;
    let asset = Scope::asset(ScopeId(Uuid::new_v4()));
    let other_asset = Scope::asset(ScopeId(Uuid::new_v4()));

    let mut tx = postgres.begin().await.expect("begin");
    let narrow = user("narrow@example.com");
    tx.create_user(&narrow).await.expect("create");
    tx.add_membership(&membership(
        workspace.id,
        narrow.id,
        Role::PropertyManager,
        asset,
    ))
    .await
    .expect("add");

    let roles = tx
        .roles_in(workspace.id, narrow.id)
        .await
        .expect("roles in");
    assert_eq!(roles, vec![Role::PropertyManager]);
    assert!(
        tx.roles_in(workspace.id, UserId(Uuid::new_v4()))
            .await
            .expect("roles in")
            .is_empty()
    );

    let roles = tx
        .roles_covering(workspace.id, wide.id, asset)
        .await
        .expect("covering");
    assert_eq!(roles, vec![Role::WorkspaceAdmin]);
    let roles = tx
        .roles_covering(workspace.id, narrow.id, asset)
        .await
        .expect("covering");
    assert_eq!(roles, vec![Role::PropertyManager]);
    assert!(
        tx.roles_covering(workspace.id, narrow.id, other_asset)
            .await
            .expect("covering")
            .is_empty()
    );
    assert!(
        tx.roles_covering(workspace.id, narrow.id, Scope::workspace())
            .await
            .expect("covering")
            .is_empty()
    );

    assert!(
        tx.has_membership(
            workspace.id,
            wide.id,
            Role::WorkspaceAdmin,
            Scope::workspace()
        )
        .await
        .expect("has")
    );
    assert!(
        !tx.has_membership(workspace.id, wide.id, Role::Tenant, asset)
            .await
            .expect("has")
    );
    tx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn invitations_allow_one_pending_per_target_and_flip_once(pool: PgPool) {
    let postgres = Postgres::new(pool);
    let (owner, workspace) = owner_with_workspace(&postgres).await;
    let project = Scope::project(ScopeId(Uuid::new_v4()));
    let make = || {
        invitation(
            workspace.id,
            "new@example.com",
            Role::Client,
            project,
            owner.id,
        )
    };

    let mut tx = postgres.begin().await.expect("begin");
    let first = make();
    tx.create_invitation(&first).await.expect("create");
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let error = tx
        .create_invitation(&make())
        .await
        .expect_err("a second pending invitation");
    assert_eq!(error.parts(), conflict(), "{error}");
    drop(tx);

    let mut tx = postgres.begin().await.expect("begin");
    let found = tx
        .find_invitation_by_token(&first.token_hash)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(
        (found.id, found.role, found.scope),
        (first.id, Role::Client, project)
    );
    assert_eq!(
        tx.find_invitation(first.id)
            .await
            .expect("find")
            .map(|i| i.id),
        Some(first.id)
    );
    assert!(
        tx.has_pending(workspace.id, "new@example.com", Role::Client, project)
            .await
            .expect("pending")
    );
    assert_eq!(
        tx.pending_invitations(workspace.id)
            .await
            .expect("pending")
            .len(),
        1
    );
    tx.mark_accepted(first.id).await.expect("accept");
    assert!(
        tx.pending_invitations(workspace.id)
            .await
            .expect("pending")
            .is_empty()
    );
    assert_eq!(
        tx.find_invitation(first.id)
            .await
            .expect("find")
            .expect("found")
            .status,
        InvitationStatus::Accepted
    );
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let error = tx
        .mark_revoked(first.id)
        .await
        .expect_err("only a pending invitation flips");
    assert_eq!(
        error.parts(),
        (404, "not_found", "invitation not found".into()),
        "{error}"
    );
    drop(tx);

    let mut tx = postgres.begin().await.expect("begin");
    let second = make();
    tx.create_invitation(&second)
        .await
        .expect("a new invitation after the last one was accepted");
    tx.mark_revoked(second.id).await.expect("revoke");
    assert_eq!(
        tx.find_invitation(second.id)
            .await
            .expect("find")
            .expect("found")
            .status,
        InvitationStatus::Revoked
    );
    tx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn sessions_are_found_while_active_and_deleted_once(pool: PgPool) {
    let postgres = Postgres::new(pool);
    let (owner, _) = owner_with_workspace(&postgres).await;

    let mut tx = postgres.begin().await.expect("begin");
    let live = session(owner.id, "live-hash");
    tx.create_session(&live).await.expect("create");
    let found = tx
        .find_active_session("live-hash", Utc::now())
        .await
        .expect("find")
        .expect("active");
    assert_eq!(found.id, live.id);
    assert!(
        tx.find_active_session("live-hash", live.expires_at + Duration::seconds(1))
            .await
            .expect("find")
            .is_none()
    );
    assert!(
        tx.find_active_session("unknown", Utc::now())
            .await
            .expect("find")
            .is_none()
    );
    tx.delete_session(live.id).await.expect("delete");
    assert!(
        tx.find_active_session("live-hash", Utc::now())
            .await
            .expect("find")
            .is_none()
    );
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let error = tx
        .delete_session(live.id)
        .await
        .expect_err("already deleted");
    assert_eq!(
        error.parts(),
        (404, "not_found", "session not found".into()),
        "{error}"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_transaction_that_is_dropped_writes_nothing(pool: PgPool) {
    let postgres = Postgres::new(pool);

    let mut tx = postgres.begin().await.expect("begin");
    let ghost = user("ghost@example.com");
    tx.create_user(&ghost)
        .await
        .expect("create inside the transaction");
    drop(tx);

    let mut tx = postgres.begin().await.expect("begin");
    assert!(
        tx.find_user(ghost.id).await.expect("find").is_none(),
        "the rollback discarded the write"
    );
    tx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_schema_rejects_what_the_domain_rejects(pool: PgPool) {
    let postgres = Postgres::new(pool.clone());
    let (owner, workspace) = owner_with_workspace(&postgres).await;

    for (sql, label) in [
        (
            "insert into memberships (id, workspace_id, user_id, role, scope_type)
             values (gen_random_uuid(), $1, $2, 'owner', 'workspace')",
            "an unknown role",
        ),
        (
            "insert into memberships (id, workspace_id, user_id, role, scope_type)
             values (gen_random_uuid(), $1, $2, 'client', 'building')",
            "an unknown scope type",
        ),
        (
            "insert into memberships (id, workspace_id, user_id, role, scope_type, scope_id)
             values (gen_random_uuid(), $1, $2, 'client', 'project', $3),
                    (gen_random_uuid(), $1, $2, 'client', 'project', $3)",
            "two identical memberships with the same scope",
        ),
        (
            "insert into memberships (id, workspace_id, user_id, role, scope_type)
             values (gen_random_uuid(), $1, $2, 'client', 'workspace')",
            "an operational role at workspace scope",
        ),
        (
            "insert into memberships (id, workspace_id, user_id, role, scope_type, scope_id)
             values (gen_random_uuid(), $1, $2, 'workspace_admin', 'workspace', $3)",
            "a workspace admin with a scope id",
        ),
    ] {
        let result = sqlx::query(sql)
            .bind(workspace.id.0)
            .bind(owner.id.0)
            .bind(Uuid::new_v4())
            .execute(&pool)
            .await;
        assert!(result.is_err(), "{label} must be rejected");
    }
}
