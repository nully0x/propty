use std::sync::Arc;

use async_trait::async_trait;
use propty_core::{AppError, MilestoneId, ProjectId, Role, UserId, WorkspaceId};
use propty_identity::IdentityUseCases;
use propty_ledger::ports::outbound::{
    ProjectHeader as LedgerProjectHeader, ProjectLookupPort as LedgerProjectLookupPort,
    ProjectMilestone as LedgerProjectMilestone, SessionResolver as LedgerSessionResolver,
    WorkspaceAccessPort as LedgerWorkspaceAccessPort,
};
use propty_projects::ProjectDirectory;
use propty_projects::ports::inbound::{
    ProjectHeader as ProjectsProjectHeader, ProjectMilestone as ProjectsProjectMilestone,
};
use propty_projects::ports::outbound::{
    SessionResolver as ProjectsSessionResolver, WorkspaceAccessPort as ProjectsWorkspaceAccessPort,
};

/// The narrow ports the ledger and projects modules need from identity,
/// filled from identity's inbound port. Nothing below `server` knows both
/// crates.
pub struct IdentityAccess(pub Arc<dyn IdentityUseCases>);

impl IdentityAccess {
    async fn workspace_roles(
        &self,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Vec<Role>, AppError> {
        let context = self.0.current_context(user).await?;
        Ok(context
            .memberships
            .iter()
            .filter(|membership| membership.workspace.id == workspace)
            .map(|membership| membership.role)
            .collect())
    }

    async fn session_user(&self, token: &str) -> Result<Option<UserId>, AppError> {
        let authenticated = self.0.resolve_session(token).await?;
        Ok(authenticated.map(|authenticated| authenticated.user.id))
    }
}

#[async_trait]
impl ProjectsWorkspaceAccessPort for IdentityAccess {
    async fn roles_in(&self, workspace: WorkspaceId, user: UserId) -> Result<Vec<Role>, AppError> {
        self.workspace_roles(workspace, user).await
    }
}

#[async_trait]
impl LedgerWorkspaceAccessPort for IdentityAccess {
    async fn roles_in(&self, workspace: WorkspaceId, user: UserId) -> Result<Vec<Role>, AppError> {
        self.workspace_roles(workspace, user).await
    }

    async fn name_of(&self, user: UserId) -> Result<Option<String>, AppError> {
        let context = self.0.current_context(user).await?;
        Ok(Some(context.user.full_name))
    }
}

#[async_trait]
impl ProjectsSessionResolver for IdentityAccess {
    async fn resolve(&self, token: &str) -> Result<Option<UserId>, AppError> {
        self.session_user(token).await
    }
}

#[async_trait]
impl LedgerSessionResolver for IdentityAccess {
    async fn resolve(&self, token: &str) -> Result<Option<UserId>, AppError> {
        self.session_user(token).await
    }
}

/// The ledger's narrow project lookup, filled from the projects module.
pub struct ProjectDirectoryBridge(pub Arc<dyn ProjectDirectory>);

#[async_trait]
impl LedgerProjectLookupPort for ProjectDirectoryBridge {
    async fn project_workspace(&self, project: ProjectId) -> Result<Option<WorkspaceId>, AppError> {
        self.0.project_workspace(project).await
    }

    async fn milestone_in_project(
        &self,
        project: ProjectId,
        milestone: MilestoneId,
    ) -> Result<bool, AppError> {
        self.0.milestone_in_project(project, milestone).await
    }

    async fn project_header(
        &self,
        project: ProjectId,
    ) -> Result<Option<LedgerProjectHeader>, AppError> {
        let header: Option<ProjectsProjectHeader> = self.0.project_header(project).await?;
        Ok(header.map(|header| LedgerProjectHeader {
            name: header.name,
            location: header.location,
            status: header.status,
            planned_budget: header.planned_budget,
        }))
    }

    async fn project_milestones(
        &self,
        project: ProjectId,
    ) -> Result<Vec<LedgerProjectMilestone>, AppError> {
        let milestones: Vec<ProjectsProjectMilestone> = self.0.project_milestones(project).await?;
        Ok(milestones
            .into_iter()
            .map(|milestone| LedgerProjectMilestone {
                id: milestone.id,
                title: milestone.title,
                sequence_order: milestone.sequence_order,
                allocated_budget: milestone.allocated_budget,
            })
            .collect())
    }
}
