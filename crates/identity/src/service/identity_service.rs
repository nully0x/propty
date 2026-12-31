use std::sync::Arc;

use anyhow::anyhow;
use async_trait::async_trait;
use chrono::{Duration, Utc};
use propty_core::{AppError, InvitationId, MembershipId, Role, SessionId, UserId, WorkspaceId};
use uuid::Uuid;

use crate::domain::*;
use crate::ports::*;

pub const SESSION_TTL: Duration = Duration::days(7);
pub const INVITATION_TTL: Duration = Duration::days(7);
// Hashed once per login for an unknown email, so the response time does
// not reveal which emails have accounts.
const DECOY_PASSWORD: &str = "decoy for timing";

pub struct IdentityService {
    transactor: Arc<dyn Transactor>,
    hasher: Arc<dyn PasswordHasher>,
    tokens: Arc<dyn TokenGenerator>,
    scope_directory: Arc<dyn ScopeDirectoryPort>,
}

impl IdentityService {
    pub fn new(
        transactor: Arc<dyn Transactor>,
        hasher: Arc<dyn PasswordHasher>,
        tokens: Arc<dyn TokenGenerator>,
        scope_directory: Arc<dyn ScopeDirectoryPort>,
    ) -> Self {
        IdentityService {
            transactor,
            hasher,
            tokens,
            scope_directory,
        }
    }

    async fn sign_in(
        tx: &mut dyn Transaction,
        tokens: &dyn TokenGenerator,
        user: UserProfile,
    ) -> Result<SignedIn, AppError> {
        let token = tokens.generate();
        let created_at = Utc::now();
        let session = Session {
            id: SessionId(Uuid::new_v4()),
            user_id: user.id,
            token_hash: tokens.hash(&token),
            created_at,
            expires_at: created_at + SESSION_TTL,
        };
        tx.create_session(&session).await?;
        let memberships = tx.memberships_with_workspaces(user.id).await?;
        Ok(SignedIn {
            user,
            memberships,
            token,
            expires_at: session.expires_at,
        })
    }

    async fn load_user(tx: &mut dyn Transaction, id: UserId) -> Result<UserProfile, AppError> {
        let user = tx
            .find_user(id)
            .await?
            .ok_or_else(|| AppError::NotFound("user".into()))?;
        Ok(user.into())
    }
}

#[async_trait]
impl IdentityUseCases for IdentityService {
    async fn register(&self, request: Register) -> Result<SignedIn, AppError> {
        let email = validate_email(&request.email)?;
        validate_password(&request.password)?;
        let full_name = validate_full_name(&request.full_name)?;
        let workspace_name = validate_workspace_name(&request.workspace_name)?;
        if !matches!(request.starting_role, Role::Developer | Role::Client) {
            return Err(AppError::validation("starting_role", "developer or client"));
        }

        let mut tx = self.transactor.begin().await?;
        if tx.find_user_by_email(&email).await?.is_some() {
            return Err(AppError::Conflict("email already in use".into()));
        }

        let password_hash = self.hasher.hash_password(&request.password).await?;
        let created_at = Utc::now();
        let user = User {
            id: UserId(Uuid::new_v4()),
            email,
            password_hash,
            full_name,
            created_at,
        };
        tx.create_user(&user).await?;

        let suffix = self.tokens.suffix();
        let slug = slug_for(&workspace_name, &suffix);
        let workspace = Workspace {
            id: WorkspaceId(Uuid::new_v4()),
            name: workspace_name,
            slug,
            created_by: user.id,
            owner_role: request.starting_role,
            created_at,
        };
        tx.create_workspace(&workspace).await?;
        let creator = Membership {
            id: MembershipId(Uuid::new_v4()),
            workspace_id: workspace.id,
            user_id: user.id,
            role: Role::WorkspaceAdmin,
            scope: Scope::workspace(),
            invited_by: None,
            created_at,
        };
        tx.add_membership(&creator).await?;

        let signed = IdentityService::sign_in(&mut *tx, self.tokens.as_ref(), user.into()).await?;
        tx.commit().await?;
        Ok(signed)
    }

    async fn login(&self, request: Login) -> Result<SignedIn, AppError> {
        let email = request.email.trim().to_lowercase();
        let mut tx = self.transactor.begin().await?;
        let user = match tx.find_user_by_email(&email).await? {
            Some(user) => {
                let valid = self
                    .hasher
                    .verify_password(&user.password_hash, &request.password)
                    .await?;
                valid.then_some(user)
            }
            None => {
                self.hasher.hash_password(DECOY_PASSWORD).await?;
                None
            }
        }
        .ok_or(AppError::InvalidCredentials)?;

        let signed = IdentityService::sign_in(&mut *tx, self.tokens.as_ref(), user.into()).await?;
        tx.commit().await?;
        Ok(signed)
    }

    async fn logout(&self, session: SessionId) -> Result<(), AppError> {
        let mut tx = self.transactor.begin().await?;
        tx.delete_session(session).await?;
        tx.commit().await
    }

    async fn resolve_session(&self, token: &str) -> Result<Option<Authenticated>, AppError> {
        let mut tx = self.transactor.begin().await?;
        let Some(session) = tx
            .find_active_session(&self.tokens.hash(token), Utc::now())
            .await?
        else {
            return Ok(None);
        };
        let user = IdentityService::load_user(&mut *tx, session.user_id).await?;
        tx.commit().await?;
        Ok(Some(Authenticated {
            session_id: session.id,
            user,
        }))
    }

    async fn current_context(&self, user: UserId) -> Result<Context, AppError> {
        let mut tx = self.transactor.begin().await?;
        let user = IdentityService::load_user(&mut *tx, user).await?;
        let memberships = tx.memberships_with_workspaces(user.id).await?;
        tx.commit().await?;
        Ok(Context { user, memberships })
    }

    async fn create_invitation(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
        request: Invite,
    ) -> Result<CreatedInvitation, AppError> {
        let email = validate_email(&request.email)?;
        check_scope(request.role, request.scope)?;

        let mut tx = self.transactor.begin().await?;
        let member_roles = tx.roles_in(workspace, caller).await?;
        if member_roles.is_empty() {
            return Err(AppError::NotFound("workspace".into()));
        }
        let roles = tx.roles_covering(workspace, caller, request.scope).await?;
        if roles.is_empty() {
            return Err(AppError::Forbidden);
        }
        if !self
            .scope_directory
            .scope_exists(workspace, request.scope)
            .await?
        {
            let kind = match request.scope.scope_type {
                propty_core::ScopeType::Project => "project",
                propty_core::ScopeType::Asset => "asset",
                propty_core::ScopeType::Workspace => "workspace",
            };
            return Err(AppError::NotFound(kind.into()));
        }
        let mut verdict = Err(InviteRefusal::Forbidden);
        let mut allowed = None;
        for role in roles {
            verdict = check_invitation(role, request.role, request.scope.scope_type);
            if verdict.is_ok() {
                break;
            }
            if verdict == Err(InviteRefusal::InvalidScope) {
                allowed = allowed_scopes(role, request.role);
            }
        }
        match verdict {
            Ok(()) => {}
            Err(InviteRefusal::Forbidden) => return Err(AppError::Forbidden),
            Err(InviteRefusal::InvalidScope) => {
                let scopes: Vec<&str> = allowed
                    .unwrap_or_default()
                    .iter()
                    .map(|scope| scope.as_str())
                    .collect();
                return Err(AppError::validation(
                    "scope_type",
                    &format!(
                        "{} for a {} invitation",
                        scopes.join(" or "),
                        request.role.as_str()
                    ),
                ));
            }
        }

        if let Some(invitee) = tx.find_user_by_email(&email).await?
            && tx
                .has_membership(workspace, invitee.id, request.role, request.scope)
                .await?
        {
            return Err(AppError::Conflict("already a member".into()));
        }
        if tx
            .has_pending(workspace, &email, request.role, request.scope)
            .await?
        {
            return Err(AppError::Conflict("invitation already pending".into()));
        }

        let token = self.tokens.generate();
        let created_at = Utc::now();
        let invitation = Invitation {
            id: InvitationId(Uuid::new_v4()),
            workspace_id: workspace,
            email,
            role: request.role,
            scope: request.scope,
            invited_by: caller,
            token_hash: self.tokens.hash(&token),
            status: InvitationStatus::Pending,
            expires_at: created_at + INVITATION_TTL,
            created_at,
        };
        tx.create_invitation(&invitation).await?;
        tx.commit().await?;
        Ok(CreatedInvitation { invitation, token })
    }

    async fn list_invitations(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
    ) -> Result<Vec<Invitation>, AppError> {
        let mut tx = self.transactor.begin().await?;
        let roles = tx.roles_in(workspace, caller).await?;
        if roles.is_empty() {
            return Err(AppError::NotFound("workspace".into()));
        }
        let mut pending = tx.pending_invitations(workspace).await?;
        if !roles.contains(&Role::WorkspaceAdmin) {
            let memberships: Vec<_> = tx
                .memberships_with_workspaces(caller)
                .await?
                .into_iter()
                .filter(|view| view.workspace.id == workspace)
                .collect();
            if memberships.is_empty() || memberships.iter().all(|view| !may_invite(view.role)) {
                return Err(AppError::Forbidden);
            }
            pending.retain(|invitation| {
                memberships
                    .iter()
                    .any(|view| view.scope == invitation.scope)
            });
        }
        tx.commit().await?;
        Ok(pending)
    }

    async fn revoke_invitation(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
        invitation: InvitationId,
    ) -> Result<(), AppError> {
        let mut tx = self.transactor.begin().await?;
        let invitation = tx
            .find_invitation(invitation)
            .await?
            .filter(|invitation| invitation.workspace_id == workspace)
            .ok_or_else(|| AppError::NotFound("invitation".into()))?;
        if tx.roles_in(workspace, caller).await?.is_empty() {
            return Err(AppError::NotFound("workspace".into()));
        }
        let created_by = tx
            .find_workspace(workspace)
            .await?
            .ok_or_else(|| {
                anyhow!(
                    "invitation {} refers to a missing workspace",
                    invitation.id.0
                )
            })?
            .created_by;
        if invitation.invited_by != caller && created_by != caller {
            return Err(AppError::Forbidden);
        }
        tx.mark_revoked(invitation.id).await?;
        tx.commit().await
    }

    async fn accept_invitation(
        &self,
        caller: Option<UserId>,
        request: Accept,
    ) -> Result<SignedIn, AppError> {
        let mut tx = self.transactor.begin().await?;
        let invitation = tx
            .find_invitation_by_token(&self.tokens.hash(&request.token))
            .await?
            .ok_or_else(|| AppError::NotFound("invitation".into()))?;
        check_acceptable(&invitation, Utc::now())?;

        let user = match tx.find_user_by_email(&invitation.email).await? {
            Some(existing) => {
                // An existing account can only be joined through its own session.
                let caller = caller.ok_or(AppError::Unauthorized)?;
                if caller != existing.id {
                    return Err(AppError::Forbidden);
                }
                existing
            }
            None => {
                let password = request.password.ok_or_else(|| {
                    AppError::validation("password", "provided to create the account")
                })?;
                let full_name = request.full_name.ok_or_else(|| {
                    AppError::validation("full_name", "provided to create the account")
                })?;
                validate_password(&password)?;
                let full_name = validate_full_name(&full_name)?;
                let password_hash = self.hasher.hash_password(&password).await?;
                let user = User {
                    id: UserId(Uuid::new_v4()),
                    email: invitation.email.clone(),
                    password_hash,
                    full_name,
                    created_at: Utc::now(),
                };
                tx.create_user(&user).await?;
                user
            }
        };

        if tx
            .has_membership(
                invitation.workspace_id,
                user.id,
                invitation.role,
                invitation.scope,
            )
            .await?
        {
            return Err(AppError::Conflict("already a member".into()));
        }
        let membership = Membership {
            id: MembershipId(Uuid::new_v4()),
            workspace_id: invitation.workspace_id,
            user_id: user.id,
            role: invitation.role,
            scope: invitation.scope,
            invited_by: Some(invitation.invited_by),
            created_at: Utc::now(),
        };
        tx.add_membership(&membership).await?;
        tx.mark_accepted(invitation.id).await?;

        let signed = IdentityService::sign_in(&mut *tx, self.tokens.as_ref(), user.into()).await?;
        tx.commit().await?;
        Ok(signed)
    }

    async fn grant_scope_membership(
        &self,
        workspace: WorkspaceId,
        user: UserId,
        role: Role,
        scope: Scope,
    ) -> Result<(), AppError> {
        if role == Role::WorkspaceAdmin {
            return Err(AppError::Forbidden);
        }
        check_scope(role, scope)?;
        let mut tx = self.transactor.begin().await?;
        if tx.find_workspace(workspace).await?.is_none() {
            return Err(AppError::NotFound("workspace".into()));
        }
        if tx.find_user(user).await?.is_none() {
            return Err(AppError::NotFound("user".into()));
        }
        if tx.has_membership(workspace, user, role, scope).await? {
            tx.commit().await?;
            return Ok(());
        }
        tx.add_membership(&Membership {
            id: MembershipId(Uuid::new_v4()),
            workspace_id: workspace,
            user_id: user,
            role,
            scope,
            invited_by: None,
            created_at: Utc::now(),
        })
        .await?;
        tx.commit().await
    }

    async fn list_scope_members(
        &self,
        workspace: WorkspaceId,
        role: Role,
        scope: Scope,
    ) -> Result<Vec<UserId>, AppError> {
        check_scope(role, scope)?;
        let mut tx = self.transactor.begin().await?;
        let users = tx.scope_members(workspace, role, scope).await?;
        tx.commit().await?;
        Ok(users)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::in_memory::InMemory;
    use propty_core::ScopeId;
    use uuid::Uuid;

    const PASSWORD: &str = "correct horse battery staple";

    struct PlainHasher;

    #[async_trait]
    impl PasswordHasher for PlainHasher {
        async fn hash_password(&self, password: &str) -> Result<String, AppError> {
            Ok(format!("hash:{password}"))
        }

        async fn verify_password(&self, hash: &str, password: &str) -> Result<bool, AppError> {
            Ok(hash == format!("hash:{password}"))
        }
    }

    #[derive(Default)]
    struct CountingTokens(AtomicUsize);

    impl TokenGenerator for CountingTokens {
        fn generate(&self) -> String {
            format!("token-{}", self.0.fetch_add(1, Ordering::SeqCst))
        }

        fn hash(&self, token: &str) -> String {
            format!("sha:{token}")
        }

        fn suffix(&self) -> String {
            format!("{:04x}", self.0.fetch_add(1, Ordering::SeqCst) & 0xffff)
        }
    }

    struct AllScopes;

    #[async_trait]
    impl ScopeDirectoryPort for AllScopes {
        async fn scope_exists(
            &self,
            _workspace: WorkspaceId,
            _scope: Scope,
        ) -> Result<bool, AppError> {
            Ok(true)
        }
    }

    fn service() -> (IdentityService, InMemory) {
        let store = InMemory::default();
        let service = IdentityService::new(
            Arc::new(store.clone()),
            Arc::new(PlainHasher),
            Arc::new(CountingTokens::default()),
            Arc::new(AllScopes),
        );
        (service, store)
    }

    fn register_request(email: &str, name: &str, starting_role: Role) -> Register {
        Register {
            email: email.into(),
            password: PASSWORD.into(),
            full_name: name.into(),
            workspace_name: format!("{name} Homes"),
            starting_role,
        }
    }

    async fn developer(service: &IdentityService) -> SignedIn {
        service
            .register(register_request("dev@example.com", "Dev", Role::Developer))
            .await
            .expect("the developer registers")
    }

    fn asset_scope() -> Scope {
        Scope::asset(ScopeId(Uuid::new_v4()))
    }

    fn project_scope() -> Scope {
        Scope::project(ScopeId(Uuid::new_v4()))
    }

    fn add_membership(
        store: &InMemory,
        workspace: WorkspaceId,
        user: UserId,
        role: Role,
        scope: Scope,
    ) {
        store.edit(|data| {
            data.memberships.push(Membership {
                id: MembershipId(Uuid::new_v4()),
                workspace_id: workspace,
                user_id: user,
                role,
                scope,
                invited_by: None,
                created_at: Utc::now(),
            });
        });
    }

    fn outcome(result: Result<CreatedInvitation, AppError>) -> String {
        match result {
            Ok(_) => "ok".into(),
            Err(error) => error.parts().1.to_string(),
        }
    }

    #[tokio::test]
    async fn register_creates_the_user_the_workspace_the_membership_and_a_session() {
        let (service, store) = service();
        let signed = service
            .register(register_request("ada@example.com", "Acme", Role::Client))
            .await
            .expect("register");

        assert_eq!(signed.user.email, "ada@example.com");
        assert_eq!(signed.user.full_name, "Acme");
        assert_eq!(signed.memberships.len(), 1);
        assert_eq!(signed.memberships[0].role, Role::WorkspaceAdmin);
        assert_eq!(signed.memberships[0].scope, Scope::workspace());
        assert_eq!(signed.memberships[0].workspace.owner_role, Role::Client);
        assert_eq!(signed.memberships[0].workspace.name, "Acme Homes");
        assert!(
            signed.memberships[0]
                .workspace
                .slug
                .starts_with("acme-homes-"),
            "{}",
            signed.memberships[0].workspace.slug
        );

        let resolved = service
            .resolve_session(&signed.token)
            .await
            .expect("resolve");
        assert_eq!(resolved.expect("a live session").user.id, signed.user.id);

        let data = store.snapshot();
        assert_eq!(data.users.len(), 1);
        assert_eq!(data.workspaces.len(), 1);
        assert_eq!(data.memberships.len(), 1);
        assert_eq!(data.sessions.len(), 1);
        assert_ne!(data.users[0].password_hash, PASSWORD);
        assert_ne!(
            data.sessions[0].token_hash, signed.token,
            "only the hash is stored"
        );
    }

    #[tokio::test]
    async fn register_refuses_a_taken_email_and_a_role_that_cannot_start_a_workspace() {
        let (service, _) = service();
        developer(&service).await;

        let error = service
            .register(register_request(
                "DEV@example.com",
                "Other",
                Role::Developer,
            ))
            .await
            .err()
            .expect("a taken email");
        assert_eq!(
            error.parts(),
            (409, "conflict", "email already in use".into())
        );

        for role in [Role::Tenant, Role::PropertyManager, Role::WorkspaceAdmin] {
            let error = service
                .register(register_request("new@example.com", "New", role))
                .await
                .err()
                .expect("a role that cannot start a workspace");
            let parts = error.parts();
            assert_eq!(
                (&parts.0, parts.1),
                (&400, "bad_request"),
                "{role:?}: {error}"
            );
            assert!(parts.2.contains("starting_role"), "{role:?}: {error}");
        }
    }

    #[tokio::test]
    async fn login_issues_a_session_and_hides_which_credential_was_wrong() {
        let (service, _) = service();
        developer(&service).await;

        let bad = Login {
            email: "dev@example.com".into(),
            password: "wrong password".into(),
        };
        let unknown = Login {
            email: "nobody@example.com".into(),
            password: PASSWORD.into(),
        };
        for request in [bad, unknown] {
            let error = service.login(request).await.err().expect("rejected");
            assert_eq!(
                error.parts(),
                (401, "unauthorized", "invalid email or password".into())
            );
        }

        let signed = service
            .login(Login {
                email: " Dev@Example.com ".into(),
                password: PASSWORD.into(),
            })
            .await
            .expect("login");
        assert!(
            service
                .resolve_session(&signed.token)
                .await
                .expect("resolve")
                .is_some()
        );
        assert_eq!(signed.memberships.len(), 1);
    }

    #[tokio::test]
    async fn logout_ends_that_session_and_no_other() {
        let (service, _) = service();
        developer(&service).await;
        let login = || Login {
            email: "dev@example.com".into(),
            password: PASSWORD.into(),
        };
        let first = service.login(login()).await.expect("login");
        let second = service.login(login()).await.expect("login");
        assert_ne!(first.token, second.token);

        service
            .logout(first_token_session(&service, &first.token).await)
            .await
            .expect("logout");

        assert!(
            service
                .resolve_session(&first.token)
                .await
                .expect("resolve")
                .is_none()
        );
        assert!(
            service
                .resolve_session(&second.token)
                .await
                .expect("resolve")
                .is_some()
        );
    }

    async fn first_token_session(service: &IdentityService, token: &str) -> SessionId {
        service
            .resolve_session(token)
            .await
            .expect("resolve")
            .expect("live")
            .session_id
    }

    #[tokio::test]
    async fn current_context_lists_every_membership_with_its_scope() {
        let (service, store) = service();
        let signed = developer(&service).await;
        let workspace = signed.memberships[0].workspace.id;
        let asset = asset_scope();
        add_membership(
            &store,
            workspace,
            signed.user.id,
            Role::PropertyManager,
            asset,
        );

        let context = service
            .current_context(signed.user.id)
            .await
            .expect("context");
        assert_eq!(context.user.id, signed.user.id);
        assert_eq!(context.memberships.len(), 2);
        let manager = context
            .memberships
            .iter()
            .find(|m| m.role == Role::PropertyManager)
            .expect("the property membership");
        assert_eq!(manager.scope, asset);
    }

    #[tokio::test]
    async fn invitations_follow_the_matrix() {
        let (service, store) = service();
        let owner = developer(&service).await;
        let workspace = owner.memberships[0].workspace.id;
        let project = project_scope();
        let other_project = project_scope();
        let asset = asset_scope();

        let mut users = Vec::new();
        for (email, role, scope) in [
            ("project-dev@example.com", Role::Developer, project),
            ("project-client@example.com", Role::Client, project),
            ("asset-client@example.com", Role::Client, asset),
            ("manager@example.com", Role::PropertyManager, asset),
            ("tenant@example.com", Role::Tenant, asset),
        ] {
            let user = service
                .register(register_request(email, "Member", Role::Developer))
                .await
                .expect("register")
                .user
                .id;
            add_membership(&store, workspace, user, role, scope);
            users.push((role, user));
        }
        let project_dev = users[0].1;
        let project_client = users[1].1;
        let asset_client = users[2].1;
        let manager = users[3].1;
        let tenant = users[4].1;
        let outsider = service
            .register(register_request(
                "outsider@example.com",
                "Outsider",
                Role::Developer,
            ))
            .await
            .expect("register")
            .user
            .id;

        let invite = |email: &str, role: Role, scope: Scope| Invite {
            email: format!("{email}@example.com"),
            role,
            scope,
        };
        let cases: Vec<(UserId, &str, Invite, &str)> = vec![
            (
                owner.user.id,
                "owner invites a client at the project",
                invite("a", Role::Client, project),
                "ok",
            ),
            (
                owner.user.id,
                "owner invites a client at the asset",
                invite("b", Role::Client, asset),
                "ok",
            ),
            (
                owner.user.id,
                "owner invites a manager at the asset",
                invite("c", Role::PropertyManager, asset),
                "ok",
            ),
            (
                owner.user.id,
                "owner invites a tenant at the asset",
                invite("d", Role::Tenant, asset),
                "ok",
            ),
            (
                owner.user.id,
                "owner invites a client at the workspace",
                invite("e", Role::Client, Scope::workspace()),
                "bad_request",
            ),
            (
                owner.user.id,
                "owner invites another owner",
                invite("f", Role::WorkspaceAdmin, Scope::workspace()),
                "forbidden",
            ),
            (
                project_dev,
                "project developer invites a client on that project",
                invite("g", Role::Client, project),
                "ok",
            ),
            (
                project_dev,
                "project developer invites on another project",
                invite("h", Role::Client, other_project),
                "forbidden",
            ),
            (
                project_client,
                "project client invites a developer on that project",
                invite("i", Role::Developer, project),
                "ok",
            ),
            (
                project_client,
                "project client invites a manager on an asset",
                invite("j", Role::PropertyManager, asset),
                "forbidden",
            ),
            (
                asset_client,
                "asset client invites a manager on that asset",
                invite("k", Role::PropertyManager, asset),
                "ok",
            ),
            (
                asset_client,
                "asset client invites a tenant on that asset",
                invite("l", Role::Tenant, asset),
                "ok",
            ),
            (
                manager,
                "manager invites a tenant on that asset",
                invite("m", Role::Tenant, asset),
                "ok",
            ),
            (
                tenant,
                "tenant invites anyone",
                invite("n", Role::Client, asset),
                "forbidden",
            ),
            (
                outsider,
                "a non-member",
                invite("o", Role::Client, project),
                "not_found",
            ),
        ];

        for (caller, label, request, expected) in cases {
            let result = service.create_invitation(caller, workspace, request).await;
            let error = result.as_ref().err();
            if expected == "not_found" {
                assert_eq!(
                    error.map(|e| e.parts().2),
                    Some("workspace not found".into()),
                    "{label}"
                );
            }
            assert_eq!(outcome(result), expected, "{label}");
        }

        let stored = store.snapshot().invitations;
        let at_asset = stored
            .iter()
            .find(|i| i.email == "c@example.com")
            .expect("stored");
        assert_eq!(at_asset.scope, asset, "the scope is kept");
        assert_eq!(at_asset.invited_by, owner.user.id);
        assert!(stored.iter().all(|i| i.status == InvitationStatus::Pending));
    }

    struct RejectingScopes;

    #[async_trait]
    impl ScopeDirectoryPort for RejectingScopes {
        async fn scope_exists(
            &self,
            _workspace: WorkspaceId,
            _scope: Scope,
        ) -> Result<bool, AppError> {
            Ok(false)
        }
    }

    #[tokio::test]
    async fn an_invitation_to_a_missing_resource_is_not_found() {
        let store = InMemory::default();
        let service = IdentityService::new(
            Arc::new(store.clone()),
            Arc::new(PlainHasher),
            Arc::new(CountingTokens::default()),
            Arc::new(RejectingScopes),
        );
        let owner = developer(&service).await;
        let workspace = owner.memberships[0].workspace.id;
        let error = service
            .create_invitation(
                owner.user.id,
                workspace,
                Invite {
                    email: "new@example.com".into(),
                    role: Role::Client,
                    scope: project_scope(),
                },
            )
            .await
            .err()
            .expect("a missing project");
        assert_eq!(
            error.parts(),
            (404, "not_found", "project not found".into())
        );
        let error = service
            .create_invitation(
                owner.user.id,
                workspace,
                Invite {
                    email: "new@example.com".into(),
                    role: Role::Tenant,
                    scope: asset_scope(),
                },
            )
            .await
            .err()
            .expect("a missing asset");
        assert_eq!(error.parts(), (404, "not_found", "asset not found".into()));
    }

    #[tokio::test]
    async fn an_invitation_conflicts_with_an_existing_membership_or_a_duplicate() {
        let (service, store) = service();
        let signed = developer(&service).await;
        let workspace = signed.memberships[0].workspace.id;
        let other = service
            .register(register_request(
                "other@example.com",
                "Other",
                Role::Developer,
            ))
            .await
            .expect("register")
            .user
            .id;
        let project = project_scope();
        add_membership(&store, workspace, other, Role::Client, project);

        let request = |email: &str| Invite {
            email: email.into(),
            role: Role::Client,
            scope: project,
        };
        let error = service
            .create_invitation(signed.user.id, workspace, request("other@example.com"))
            .await
            .err()
            .expect("a member with that role");
        assert_eq!(error.parts(), (409, "conflict", "already a member".into()));

        service
            .create_invitation(signed.user.id, workspace, request("new@example.com"))
            .await
            .expect("the first invitation");
        let error = service
            .create_invitation(signed.user.id, workspace, request("new@example.com"))
            .await
            .err()
            .expect("a duplicate");
        assert_eq!(
            error.parts(),
            (409, "conflict", "invitation already pending".into())
        );
    }

    #[tokio::test]
    async fn revoke_is_for_the_inviter_or_the_workspace_creator() {
        let (service, store) = service();
        let creator = developer(&service).await;
        let workspace = creator.memberships[0].workspace.id;
        let client = service
            .register(register_request(
                "client@example.com",
                "Client",
                Role::Developer,
            ))
            .await
            .expect("register")
            .user
            .id;
        let another = service
            .register(register_request(
                "another@example.com",
                "Another",
                Role::Developer,
            ))
            .await
            .expect("register")
            .user
            .id;
        let outsider = service
            .register(register_request(
                "outsider@example.com",
                "Outsider",
                Role::Developer,
            ))
            .await
            .expect("register")
            .user
            .id;
        let project = project_scope();
        for user in [client, another] {
            add_membership(&store, workspace, user, Role::Client, project);
        }

        let invite = |email: &str| Invite {
            email: email.into(),
            role: Role::Developer,
            scope: project,
        };
        let by_client = service
            .create_invitation(client, workspace, invite("x@example.com"))
            .await
            .expect("invite")
            .invitation
            .id;
        let by_another = service
            .create_invitation(another, workspace, invite("y@example.com"))
            .await
            .expect("invite")
            .invitation
            .id;

        service
            .revoke_invitation(client, workspace, by_client)
            .await
            .expect("the inviter revokes");
        service
            .revoke_invitation(creator.user.id, workspace, by_another)
            .await
            .expect("the creator revokes");
        let error = service
            .revoke_invitation(creator.user.id, workspace, by_another)
            .await
            .expect_err("the creator already revoked it");
        assert_eq!(
            error.parts(),
            (404, "not_found", "invitation not found".into()),
            "only a pending invitation"
        );

        let pending = service
            .create_invitation(another, workspace, invite("z@example.com"))
            .await
            .expect("invite")
            .invitation
            .id;
        let error = service
            .revoke_invitation(client, workspace, pending)
            .await
            .expect_err("neither inviter nor creator");
        assert_eq!(error.parts(), (403, "forbidden", "forbidden".into()));
        let error = service
            .revoke_invitation(outsider, workspace, pending)
            .await
            .expect_err("a non-member");
        assert_eq!(
            error.parts(),
            (404, "not_found", "workspace not found".into())
        );
    }

    fn accept(token: &str) -> Accept {
        Accept {
            token: token.into(),
            password: Some(PASSWORD.into()),
            full_name: Some("New Person".into()),
        }
    }

    #[tokio::test]
    async fn accept_creates_the_account_for_a_new_email() {
        let (service, store) = service();
        let signed = developer(&service).await;
        let workspace = signed.memberships[0].workspace.id;
        let project = project_scope();
        let created = service
            .create_invitation(
                signed.user.id,
                workspace,
                Invite {
                    email: "new@example.com".into(),
                    role: Role::Client,
                    scope: project,
                },
            )
            .await
            .expect("invite");

        for incomplete in [
            Accept {
                token: created.token.clone(),
                password: None,
                full_name: Some("New Person".into()),
            },
            Accept {
                token: created.token.clone(),
                password: Some(PASSWORD.into()),
                full_name: None,
            },
        ] {
            let error = service
                .accept_invitation(None, incomplete)
                .await
                .err()
                .expect("incomplete");
            let parts = error.parts();
            assert_eq!((&parts.0, parts.1), (&400, "bad_request"), "{error}");
        }

        let accepted = service
            .accept_invitation(None, accept(&created.token))
            .await
            .expect("accept");
        assert_eq!(accepted.user.email, "new@example.com");
        assert_eq!(accepted.user.full_name, "New Person");
        assert_eq!(accepted.memberships.len(), 1);
        assert_eq!(accepted.memberships[0].role, Role::Client);
        assert_eq!(accepted.memberships[0].scope, project);
        assert_eq!(accepted.memberships[0].workspace.id, workspace);
        assert!(
            service
                .resolve_session(&accepted.token)
                .await
                .expect("resolve")
                .is_some(),
            "a session is issued"
        );

        let data = store.snapshot();
        assert_eq!(data.users.len(), 2);
        assert_eq!(data.memberships[1].invited_by, Some(signed.user.id));
        assert_eq!(data.invitations[0].status, InvitationStatus::Accepted);
    }

    #[tokio::test]
    async fn accept_for_an_existing_email_needs_that_users_session() {
        let (service, store) = service();
        let signed = developer(&service).await;
        let workspace = signed.memberships[0].workspace.id;
        let project = project_scope();
        let existing = service
            .register(register_request(
                "existing@example.com",
                "Existing",
                Role::Developer,
            ))
            .await
            .expect("register")
            .user
            .id;
        let other = service
            .register(register_request(
                "other@example.com",
                "Other",
                Role::Developer,
            ))
            .await
            .expect("register")
            .user
            .id;
        let created = service
            .create_invitation(
                signed.user.id,
                workspace,
                Invite {
                    email: "existing@example.com".into(),
                    role: Role::Client,
                    scope: project,
                },
            )
            .await
            .expect("invite");
        let request = || Accept {
            token: created.token.clone(),
            password: None,
            full_name: None,
        };

        let error = service
            .accept_invitation(None, request())
            .await
            .err()
            .expect("no session");
        assert_eq!(error.parts().0, 401, "{error}");
        let error = service
            .accept_invitation(Some(other), request())
            .await
            .err()
            .expect("another user");
        assert_eq!(error.parts(), (403, "forbidden", "forbidden".into()));
        assert_eq!(
            store.snapshot().invitations[0].status,
            InvitationStatus::Pending,
            "nothing changed"
        );

        let accepted = service
            .accept_invitation(
                Some(existing),
                Accept {
                    token: created.token.clone(),
                    password: None,
                    full_name: None,
                },
            )
            .await
            .expect("accept with the right session");
        assert_eq!(accepted.user.id, existing);
        assert!(
            accepted
                .memberships
                .iter()
                .any(|m| m.workspace.id == workspace && m.role == Role::Client)
        );
        assert_eq!(store.snapshot().users.len(), 3, "no new account");
    }

    #[tokio::test]
    async fn accept_refuses_used_revoked_and_expired_tokens() {
        let (service, store) = service();
        let signed = developer(&service).await;
        let workspace = signed.memberships[0].workspace.id;
        let project = project_scope();
        let invite = |email: &'static str| {
            let service = &service;
            async move {
                let created = service
                    .create_invitation(
                        signed.user.id,
                        workspace,
                        Invite {
                            email: email.into(),
                            role: Role::Client,
                            scope: project,
                        },
                    )
                    .await
                    .expect("invite");
                (created.invitation.id, created.token)
            }
        };

        let (_, used) = invite("used@example.com").await;
        service
            .accept_invitation(None, accept(&used))
            .await
            .expect("the first accept");
        let (revoked_id, revoked) = invite("revoked@example.com").await;
        store.edit(|data| {
            if let Some(i) = data.invitations.iter_mut().find(|i| i.id == revoked_id) {
                i.status = InvitationStatus::Revoked;
            }
        });
        let (_, expired) = invite("expired@example.com").await;
        store.edit(|data| {
            if let Some(i) = data
                .invitations
                .iter_mut()
                .find(|i| i.status == InvitationStatus::Pending)
            {
                i.expires_at = Utc::now() - chrono::Duration::seconds(1);
            }
        });

        for (label, token) in [
            ("used", used),
            ("revoked", revoked),
            ("expired", expired),
            ("unknown", "no-such-token".to_owned()),
        ] {
            let error = service
                .accept_invitation(None, accept(&token))
                .await
                .err()
                .expect(label);
            assert_eq!(
                error.parts(),
                (404, "not_found", "invitation not found".into()),
                "{label}"
            );
        }
    }

    #[tokio::test]
    async fn accept_conflicts_when_the_role_is_already_held() {
        let (service, store) = service();
        let signed = developer(&service).await;
        let workspace = signed.memberships[0].workspace.id;
        let project = project_scope();
        let existing = service
            .register(register_request(
                "existing@example.com",
                "Existing",
                Role::Developer,
            ))
            .await
            .expect("register")
            .user
            .id;
        add_membership(&store, workspace, existing, Role::Developer, project);
        let created = service
            .create_invitation(
                signed.user.id,
                workspace,
                Invite {
                    email: "existing@example.com".into(),
                    role: Role::Client,
                    scope: project,
                },
            )
            .await
            .expect("invite");
        // The role is granted by another path after the invite went out.
        add_membership(&store, workspace, existing, Role::Client, project);
        let request = Accept {
            token: created.token,
            password: None,
            full_name: None,
        };
        let error = service
            .accept_invitation(Some(existing), request)
            .await
            .err()
            .expect("already holds the role");
        assert_eq!(error.parts(), (409, "conflict", "already a member".into()));
    }

    #[tokio::test]
    async fn listing_invitations_needs_a_member_who_may_invite() {
        let (service, store) = service();
        let signed = developer(&service).await;
        let workspace = signed.memberships[0].workspace.id;
        let project = project_scope();
        let asset = asset_scope();
        service
            .create_invitation(
                signed.user.id,
                workspace,
                Invite {
                    email: "new@example.com".into(),
                    role: Role::Client,
                    scope: project,
                },
            )
            .await
            .expect("project invite");
        service
            .create_invitation(
                signed.user.id,
                workspace,
                Invite {
                    email: "new-tenant@example.com".into(),
                    role: Role::Tenant,
                    scope: asset,
                },
            )
            .await
            .expect("asset invite");

        let tenant = service
            .register(register_request(
                "tenant@example.com",
                "Tenant",
                Role::Developer,
            ))
            .await
            .expect("register")
            .user
            .id;
        add_membership(&store, workspace, tenant, Role::Tenant, asset);
        let outsider = service
            .register(register_request(
                "outsider@example.com",
                "Outsider",
                Role::Developer,
            ))
            .await
            .expect("register")
            .user
            .id;

        let listed = service
            .list_invitations(signed.user.id, workspace)
            .await
            .expect("the owner lists");
        assert_eq!(listed.len(), 2, "the owner sees both scopes");

        for (email, role, scope, want) in [
            (
                "client@example.com",
                Role::Client,
                project,
                "new@example.com",
            ),
            (
                "manager@example.com",
                Role::PropertyManager,
                asset,
                "new-tenant@example.com",
            ),
        ] {
            let member = service
                .register(register_request(email, "Member", Role::Developer))
                .await
                .expect("register")
                .user
                .id;
            add_membership(&store, workspace, member, role, scope);
            let listed = service
                .list_invitations(member, workspace)
                .await
                .unwrap_or_else(|error| panic!("a {role:?} may invite, so lists: {error:?}"));
            assert_eq!(listed.len(), 1, "a {role:?} sees only its scope");
            assert_eq!(listed[0].email, want);
        }

        let error = service
            .list_invitations(tenant, workspace)
            .await
            .expect_err("a tenant");
        assert_eq!(error.parts(), (403, "forbidden", "forbidden".into()));
        let error = service
            .list_invitations(outsider, workspace)
            .await
            .expect_err("a non-member");
        assert_eq!(
            error.parts(),
            (404, "not_found", "workspace not found".into())
        );
    }
}
