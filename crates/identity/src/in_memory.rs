use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use chrono::Utc;
use propty_core::{AppError, InvitationId, Role, SessionId, UserId, WorkspaceId};

use crate::domain::*;
use crate::ports::*;

#[derive(Clone, Default)]
pub struct Data {
    pub users: Vec<User>,
    pub workspaces: Vec<Workspace>,
    pub memberships: Vec<Membership>,
    pub invitations: Vec<Invitation>,
    pub sessions: Vec<Session>,
}

#[derive(Clone, Default)]
pub struct InMemory(pub Arc<Mutex<Data>>);

impl InMemory {
    pub fn edit(&self, change: impl FnOnce(&mut Data)) {
        change(&mut self.0.lock().unwrap());
    }

    pub fn snapshot(&self) -> Data {
        (*self.0.lock().unwrap()).clone()
    }
}

struct Tx(Arc<Mutex<Data>>);

impl Tx {
    fn lock(&self) -> MutexGuard<'_, Data> {
        self.0.lock().unwrap()
    }
}

#[async_trait]
impl Transactor for InMemory {
    async fn begin(&self) -> Result<Box<dyn Transaction>, AppError> {
        Ok(Box::new(Tx(self.0.clone())))
    }
}

#[async_trait]
impl UserRepository for Tx {
    async fn find_user_by_email(&mut self, email: &str) -> Result<Option<User>, AppError> {
        Ok(self
            .lock()
            .users
            .iter()
            .find(|user| user.email == email)
            .cloned())
    }

    async fn find_user(&mut self, id: UserId) -> Result<Option<User>, AppError> {
        Ok(self.lock().users.iter().find(|user| user.id == id).cloned())
    }

    async fn create_user(&mut self, user: &User) -> Result<(), AppError> {
        let mut data = self.lock();
        if data.users.iter().any(|other| other.email == user.email) {
            return Err(AppError::Conflict("email already in use".into()));
        }
        data.users.push(user.clone());
        Ok(())
    }
}

#[async_trait]
impl WorkspaceRepository for Tx {
    async fn find_workspace(&mut self, id: WorkspaceId) -> Result<Option<Workspace>, AppError> {
        Ok(self
            .lock()
            .workspaces
            .iter()
            .find(|workspace| workspace.id == id)
            .cloned())
    }

    async fn create_workspace(&mut self, workspace: &Workspace) -> Result<(), AppError> {
        let mut data = self.lock();
        if data
            .workspaces
            .iter()
            .any(|other| other.slug == workspace.slug)
        {
            return Err(AppError::Conflict("slug already in use".into()));
        }
        data.workspaces.push(workspace.clone());
        Ok(())
    }

    async fn memberships_with_workspaces(
        &mut self,
        user: UserId,
    ) -> Result<Vec<MembershipView>, AppError> {
        let data = self.lock();
        let mut views = Vec::new();
        for membership in data.memberships.iter().filter(|m| m.user_id == user) {
            let workspace = data
                .workspaces
                .iter()
                .find(|workspace| workspace.id == membership.workspace_id)
                .cloned()
                .expect("a membership refers to a stored workspace");
            views.push(MembershipView {
                membership_id: membership.id,
                workspace,
                role: membership.role,
                scope: membership.scope,
            });
        }
        Ok(views)
    }

    async fn roles_in(
        &mut self,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Vec<Role>, AppError> {
        Ok(self
            .lock()
            .memberships
            .iter()
            .filter(|m| m.workspace_id == workspace && m.user_id == user)
            .map(|m| m.role)
            .collect())
    }

    async fn roles_covering(
        &mut self,
        workspace: WorkspaceId,
        user: UserId,
        target: Scope,
    ) -> Result<Vec<Role>, AppError> {
        Ok(self
            .lock()
            .memberships
            .iter()
            .filter(|m| m.workspace_id == workspace && m.user_id == user && m.scope.covers(target))
            .map(|m| m.role)
            .collect())
    }

    async fn has_membership(
        &mut self,
        workspace: WorkspaceId,
        user: UserId,
        role: Role,
        scope: Scope,
    ) -> Result<bool, AppError> {
        Ok(self.lock().memberships.iter().any(|m| {
            m.workspace_id == workspace && m.user_id == user && m.role == role && m.scope == scope
        }))
    }

    async fn scope_members(
        &mut self,
        workspace: WorkspaceId,
        role: Role,
        scope: Scope,
    ) -> Result<Vec<UserId>, AppError> {
        let mut users: Vec<UserId> = self
            .lock()
            .memberships
            .iter()
            .filter(|m| m.workspace_id == workspace && m.role == role && m.scope == scope)
            .map(|m| m.user_id)
            .collect();
        users.sort_by_key(|id| id.0);
        users.dedup();
        Ok(users)
    }

    async fn add_membership(&mut self, membership: &Membership) -> Result<(), AppError> {
        let mut data = self.lock();
        let duplicate = data.memberships.iter().any(|m| {
            m.workspace_id == membership.workspace_id
                && m.user_id == membership.user_id
                && m.role == membership.role
                && m.scope == membership.scope
        });
        if duplicate {
            return Err(AppError::Conflict("already a member".into()));
        }
        data.memberships.push(membership.clone());
        Ok(())
    }
}

#[async_trait]
impl InvitationRepository for Tx {
    async fn create_invitation(&mut self, invitation: &Invitation) -> Result<(), AppError> {
        let mut data = self.lock();
        let duplicate = data.invitations.iter().any(|other| {
            other.status == InvitationStatus::Pending
                && other.workspace_id == invitation.workspace_id
                && other.email == invitation.email
                && other.role == invitation.role
                && other.scope == invitation.scope
        });
        if duplicate {
            return Err(AppError::Conflict("invitation already pending".into()));
        }
        data.invitations.push(invitation.clone());
        Ok(())
    }

    async fn find_invitation(&mut self, id: InvitationId) -> Result<Option<Invitation>, AppError> {
        Ok(self
            .lock()
            .invitations
            .iter()
            .find(|invitation| invitation.id == id)
            .cloned())
    }

    async fn find_invitation_by_token(
        &mut self,
        token_hash: &str,
    ) -> Result<Option<Invitation>, AppError> {
        Ok(self
            .lock()
            .invitations
            .iter()
            .find(|invitation| invitation.token_hash == token_hash)
            .cloned())
    }

    async fn pending_invitations(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<Invitation>, AppError> {
        Ok(self
            .lock()
            .invitations
            .iter()
            .filter(|invitation| {
                invitation.workspace_id == workspace
                    && invitation.status == InvitationStatus::Pending
            })
            .cloned()
            .collect())
    }

    async fn has_pending(
        &mut self,
        workspace: WorkspaceId,
        email: &str,
        role: Role,
        scope: Scope,
    ) -> Result<bool, AppError> {
        Ok(self.lock().invitations.iter().any(|invitation| {
            invitation.status == InvitationStatus::Pending
                && invitation.workspace_id == workspace
                && invitation.email == email
                && invitation.role == role
                && invitation.scope == scope
        }))
    }

    async fn mark_accepted(&mut self, id: InvitationId) -> Result<(), AppError> {
        self.flip(id, InvitationStatus::Accepted)
    }

    async fn mark_revoked(&mut self, id: InvitationId) -> Result<(), AppError> {
        self.flip(id, InvitationStatus::Revoked)
    }
}

impl Tx {
    fn flip(&self, id: InvitationId, status: InvitationStatus) -> Result<(), AppError> {
        let mut data = self.lock();
        let invitation = data
            .invitations
            .iter_mut()
            .find(|invitation| {
                invitation.id == id && invitation.status == InvitationStatus::Pending
            })
            .ok_or_else(|| AppError::NotFound("invitation".into()))?;
        invitation.status = status;
        Ok(())
    }
}

#[async_trait]
impl SessionRepository for Tx {
    async fn create_session(&mut self, session: &Session) -> Result<(), AppError> {
        self.lock().sessions.push(session.clone());
        Ok(())
    }

    async fn find_active_session(
        &mut self,
        token_hash: &str,
        now: chrono::DateTime<Utc>,
    ) -> Result<Option<Session>, AppError> {
        Ok(self
            .lock()
            .sessions
            .iter()
            .find(|session| session.token_hash == token_hash && session.expires_at > now)
            .cloned())
    }

    async fn delete_session(&mut self, id: SessionId) -> Result<(), AppError> {
        let mut data = self.lock();
        let before = data.sessions.len();
        data.sessions.retain(|session| session.id != id);
        if data.sessions.len() == before {
            return Err(AppError::NotFound("session".into()));
        }
        Ok(())
    }
}

#[async_trait]
impl Transaction for Tx {
    async fn commit(self: Box<Self>) -> Result<(), AppError> {
        Ok(())
    }
}
