use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{AppError, InvitationId, Role, SessionId, UserId, WorkspaceId};

use crate::domain::{Invitation, Membership, Scope, Session, User, Workspace};

#[async_trait]
pub trait UserRepository: Send + Sync {
    async fn find_user_by_email(&mut self, email: &str) -> Result<Option<User>, AppError>;
    async fn find_user(&mut self, id: UserId) -> Result<Option<User>, AppError>;
    async fn create_user(&mut self, user: &User) -> Result<(), AppError>;
}

#[async_trait]
pub trait WorkspaceRepository: Send + Sync {
    async fn find_workspace(&mut self, id: WorkspaceId) -> Result<Option<Workspace>, AppError>;
    async fn create_workspace(&mut self, workspace: &Workspace) -> Result<(), AppError>;
    async fn memberships_with_workspaces(
        &mut self,
        user: UserId,
    ) -> Result<Vec<MembershipView>, AppError>;
    /// The user's roles in the workspace, whatever their scope.
    async fn roles_in(
        &mut self,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Vec<Role>, AppError>;
    /// The user's roles in the workspace whose scope covers `target`.
    async fn roles_covering(
        &mut self,
        workspace: WorkspaceId,
        user: UserId,
        target: Scope,
    ) -> Result<Vec<Role>, AppError>;
    async fn has_membership(
        &mut self,
        workspace: WorkspaceId,
        user: UserId,
        role: Role,
        scope: Scope,
    ) -> Result<bool, AppError>;
    async fn add_membership(&mut self, membership: &Membership) -> Result<(), AppError>;
    async fn scope_members(
        &mut self,
        workspace: WorkspaceId,
        role: Role,
        scope: Scope,
    ) -> Result<Vec<UserId>, AppError>;
}

#[async_trait]
pub trait InvitationRepository: Send + Sync {
    async fn create_invitation(&mut self, invitation: &Invitation) -> Result<(), AppError>;
    async fn find_invitation(&mut self, id: InvitationId) -> Result<Option<Invitation>, AppError>;
    async fn find_invitation_by_token(
        &mut self,
        token_hash: &str,
    ) -> Result<Option<Invitation>, AppError>;
    async fn pending_invitations(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<Invitation>, AppError>;
    async fn has_pending(
        &mut self,
        workspace: WorkspaceId,
        email: &str,
        role: Role,
        scope: Scope,
    ) -> Result<bool, AppError>;
    async fn mark_accepted(&mut self, id: InvitationId) -> Result<(), AppError>;
    async fn mark_revoked(&mut self, id: InvitationId) -> Result<(), AppError>;
}

#[async_trait]
pub trait SessionRepository: Send + Sync {
    async fn create_session(&mut self, session: &Session) -> Result<(), AppError>;
    async fn find_active_session(
        &mut self,
        token_hash: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<Session>, AppError>;
    async fn delete_session(&mut self, id: SessionId) -> Result<(), AppError>;
}

#[async_trait]
pub trait PasswordHasher: Send + Sync {
    async fn hash_password(&self, password: &str) -> Result<String, AppError>;
    async fn verify_password(&self, hash: &str, password: &str) -> Result<bool, AppError>;
}

/// Resolves a resource scope for an invitation. The composition root
/// implements this over the projects and assets modules.
#[async_trait]
pub trait ScopeDirectoryPort: Send + Sync {
    async fn scope_exists(&self, workspace: WorkspaceId, scope: Scope) -> Result<bool, AppError>;
}

pub trait TokenGenerator: Send + Sync {
    fn generate(&self) -> String;
    fn hash(&self, token: &str) -> String;
    /// Four lowercase alphanumeric characters, unique per call.
    fn suffix(&self) -> String;
}

#[async_trait]
pub trait Transactor: Send + Sync {
    async fn begin(&self) -> Result<Box<dyn Transaction>, AppError>;
}

/// One unit of work over all four repositories. Every write a workflow makes
/// happens inside one transaction; dropping it without `commit` rolls
/// everything back.
#[async_trait]
pub trait Transaction:
    UserRepository + WorkspaceRepository + InvitationRepository + SessionRepository + Send
{
    async fn commit(self: Box<Self>) -> Result<(), AppError>;
}

use crate::ports::inbound::MembershipView;
