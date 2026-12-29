use std::sync::Arc;

use async_trait::async_trait;
use propty_core::{AppError, Role, UserId, WorkspaceId};
use propty_identity::IdentityUseCases;
use propty_projects::ports::outbound::{SessionResolver, WorkspaceAccessPort};

/// The two narrow ports `projects` needs from identity, filled from
/// identity's inbound port. Nothing below `server` knows both crates.
pub struct IdentityAccess(pub Arc<dyn IdentityUseCases>);

#[async_trait]
impl WorkspaceAccessPort for IdentityAccess {
    async fn roles_in(&self, workspace: WorkspaceId, user: UserId) -> Result<Vec<Role>, AppError> {
        let context = self.0.current_context(user).await?;
        Ok(context
            .memberships
            .iter()
            .filter(|membership| membership.workspace.id == workspace)
            .map(|membership| membership.role)
            .collect())
    }
}

#[async_trait]
impl SessionResolver for IdentityAccess {
    async fn resolve(&self, token: &str) -> Result<Option<UserId>, AppError> {
        let authenticated = self.0.resolve_session(token).await?;
        Ok(authenticated.map(|authenticated| authenticated.user.id))
    }
}
