use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use propty_core::{
    AppError, MilestoneId, ProjectId, Role, ScopeId, ScopeType, UserId, WorkspaceId,
};
use propty_identity::IdentityUseCases;
use propty_identity::domain::Scope;
use propty_identity::ports::inbound::MembershipView;
use propty_identity::ports::outbound::ScopeDirectoryPort;
use propty_ledger::ports::outbound::{
    ProjectAccess as LedgerProjectAccess, ProjectHeader as LedgerProjectHeader,
    ProjectLookupPort as LedgerProjectLookupPort, ProjectMilestone as LedgerProjectMilestone,
    SessionResolver as LedgerSessionResolver, WorkspaceAccessPort as LedgerWorkspaceAccessPort,
};
use propty_projects::ProjectDirectory;
use propty_projects::ports::inbound::{
    ProjectHeader as ProjectsProjectHeader, ProjectMilestone as ProjectsProjectMilestone,
};
use propty_projects::ports::outbound::{
    ProjectAccess as ProjectsProjectAccess, SessionResolver as ProjectsSessionResolver,
    WorkspaceAccess as ProjectsWorkspaceAccess, WorkspaceAccessPort as ProjectsWorkspaceAccessPort,
};

/// The narrow ports the identity, projects and ledger modules need, filled
/// from identity's inbound port and the project directory.
pub struct IdentityAccess(pub Arc<dyn IdentityUseCases>);

impl IdentityAccess {
    async fn workspace_memberships(
        &self,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Option<Vec<MembershipView>>, AppError> {
        let context = self.0.current_context(user).await?;
        let memberships: Vec<MembershipView> = context
            .memberships
            .into_iter()
            .filter(|membership| membership.workspace.id == workspace)
            .collect();
        Ok((!memberships.is_empty()).then_some(memberships))
    }

    fn is_admin(memberships: &[MembershipView]) -> bool {
        memberships.iter().any(|membership| {
            membership.role == Role::WorkspaceAdmin
                && membership.scope.scope_type == ScopeType::Workspace
                && membership.scope.scope_id.is_none()
        })
    }

    fn owner_role(memberships: &[MembershipView]) -> Role {
        memberships[0].workspace.owner_role
    }

    fn project_roles(memberships: &[MembershipView], project: ProjectId) -> (bool, Vec<Role>) {
        let admin = Self::is_admin(memberships);
        let mut roles = Vec::new();
        if admin {
            roles.push(Self::owner_role(memberships));
        }
        for membership in memberships {
            if membership.scope.scope_type == ScopeType::Project
                && membership.scope.scope_id == Some(ScopeId(project.0))
                && matches!(membership.role, Role::Developer | Role::Client)
                && !roles.contains(&membership.role)
            {
                roles.push(membership.role);
            }
        }
        (admin, roles)
    }

    async fn session_user(&self, token: &str) -> Result<Option<UserId>, AppError> {
        let authenticated = self.0.resolve_session(token).await?;
        Ok(authenticated.map(|authenticated| authenticated.user.id))
    }
}

#[async_trait]
impl ProjectsWorkspaceAccessPort for IdentityAccess {
    async fn workspace_access(
        &self,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Option<ProjectsWorkspaceAccess>, AppError> {
        let Some(memberships) = self.workspace_memberships(workspace, user).await? else {
            return Ok(None);
        };
        if Self::is_admin(&memberships) {
            return Ok(Some(ProjectsWorkspaceAccess::Admin));
        }
        let roles: Vec<Role> = memberships
            .iter()
            .map(|membership| membership.role)
            .collect();
        let mut project_ids: Vec<ProjectId> = memberships
            .iter()
            .filter(|membership| {
                membership.scope.scope_type == ScopeType::Project
                    && matches!(membership.role, Role::Developer | Role::Client)
            })
            .filter_map(|membership| membership.scope.scope_id.map(|id| ProjectId(id.0)))
            .collect();
        project_ids.sort_by_key(|id| id.0);
        project_ids.dedup();
        Ok(Some(ProjectsWorkspaceAccess::Scoped { roles, project_ids }))
    }

    async fn project_access(
        &self,
        workspace: WorkspaceId,
        project: ProjectId,
        user: UserId,
    ) -> Result<Option<ProjectsProjectAccess>, AppError> {
        let Some(memberships) = self.workspace_memberships(workspace, user).await? else {
            return Ok(None);
        };
        let (admin, roles) = Self::project_roles(&memberships, project);
        Ok(Some(ProjectsProjectAccess { admin, roles }))
    }
}

#[async_trait]
impl LedgerWorkspaceAccessPort for IdentityAccess {
    async fn project_access(
        &self,
        workspace: WorkspaceId,
        project: ProjectId,
        user: UserId,
    ) -> Result<Option<LedgerProjectAccess>, AppError> {
        let Some(memberships) = self.workspace_memberships(workspace, user).await? else {
            return Ok(None);
        };
        let (admin, roles) = Self::project_roles(&memberships, project);
        Ok(Some(LedgerProjectAccess { admin, roles }))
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

/// Resolves project scopes for identity invitations. Assets arrive in Slice
/// 05, so asset scopes are carried until their directory exists.
#[derive(Clone, Default)]
pub struct ProjectScopeDirectory {
    directory: Arc<OnceLock<Arc<dyn ProjectDirectory>>>,
}

impl ProjectScopeDirectory {
    pub fn set(&self, directory: Arc<dyn ProjectDirectory>) {
        let _ = self.directory.set(directory);
    }
}

#[async_trait]
impl ScopeDirectoryPort for ProjectScopeDirectory {
    async fn scope_exists(&self, workspace: WorkspaceId, scope: Scope) -> Result<bool, AppError> {
        match scope.scope_type {
            ScopeType::Workspace => Ok(scope.scope_id.is_none()),
            ScopeType::Project => {
                let Some(id) = scope.scope_id else {
                    return Ok(false);
                };
                let directory = self.directory.get().ok_or_else(|| {
                    AppError::Internal(anyhow::anyhow!("the project directory is not wired"))
                })?;
                Ok(directory.project_workspace(ProjectId(id.0)).await? == Some(workspace))
            }
            ScopeType::Asset => Ok(scope.scope_id.is_some()),
        }
    }
}
