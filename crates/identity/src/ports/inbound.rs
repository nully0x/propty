use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{AppError, InvitationId, MembershipId, Role, SessionId, UserId, WorkspaceId};

use crate::domain::{Invitation, Scope, UserProfile, Workspace};

pub struct Register {
    pub email: String,
    pub password: String,
    pub full_name: String,
    pub workspace_name: String,
    pub starting_role: Role,
}

pub struct Login {
    pub email: String,
    pub password: String,
}

pub struct Invite {
    pub email: String,
    pub role: Role,
    pub scope: Scope,
}

pub struct Accept {
    pub token: String,
    pub password: Option<String>,
    pub full_name: Option<String>,
}

pub struct Authenticated {
    pub session_id: SessionId,
    pub user: UserProfile,
}

pub struct MembershipView {
    pub membership_id: MembershipId,
    pub workspace: Workspace,
    pub role: Role,
    pub scope: Scope,
}

pub struct Context {
    pub user: UserProfile,
    pub memberships: Vec<MembershipView>,
}

pub struct SignedIn {
    pub user: UserProfile,
    pub memberships: Vec<MembershipView>,
    pub token: String,
    pub expires_at: DateTime<Utc>,
}

pub struct CreatedInvitation {
    pub invitation: Invitation,
    pub token: String,
}

/// What the delivery layer may ask of the identity module.
#[async_trait]
pub trait IdentityUseCases: Send + Sync {
    async fn register(&self, request: Register) -> Result<SignedIn, AppError>;
    async fn login(&self, request: Login) -> Result<SignedIn, AppError>;
    async fn logout(&self, session: SessionId) -> Result<(), AppError>;
    async fn resolve_session(&self, token: &str) -> Result<Option<Authenticated>, AppError>;
    async fn current_context(&self, user: UserId) -> Result<Context, AppError>;
    async fn create_invitation(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
        request: Invite,
    ) -> Result<CreatedInvitation, AppError>;
    async fn list_invitations(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
    ) -> Result<Vec<Invitation>, AppError>;
    async fn revoke_invitation(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
        invitation: InvitationId,
    ) -> Result<(), AppError>;
    async fn accept_invitation(
        &self,
        caller: Option<UserId>,
        request: Accept,
    ) -> Result<SignedIn, AppError>;
    async fn grant_scope_membership(
        &self,
        workspace: WorkspaceId,
        user: UserId,
        role: Role,
        scope: Scope,
    ) -> Result<(), AppError>;
    async fn list_scope_members(
        &self,
        workspace: WorkspaceId,
        role: Role,
        scope: Scope,
    ) -> Result<Vec<UserId>, AppError>;
}
