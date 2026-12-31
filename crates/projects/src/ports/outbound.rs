use async_trait::async_trait;
use propty_core::{
    AppError, MediaAttachmentId, MilestoneId, ProgressUpdateId, ProjectId, Role, UserId,
    WorkspaceId,
};

use crate::domain::{MediaAttachment, Milestone, ProgressUpdate, Project, UpdateQuery};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectAccess {
    pub admin: bool,
    pub roles: Vec<Role>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceAccess {
    Admin,
    Scoped {
        roles: Vec<Role>,
        project_ids: Vec<ProjectId>,
    },
}

/// How the caller reaches the workspace and one project in it. The
/// composition root fills this from identity's scoped memberships.
#[async_trait]
pub trait WorkspaceAccessPort: Send + Sync {
    /// None when the caller has no membership in the workspace.
    async fn workspace_access(
        &self,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Option<WorkspaceAccess>, AppError>;
    /// None when the caller has no membership in the workspace; Some holds
    /// the roles that cover this project. A workspace owner carries their
    /// operating role here.
    async fn project_access(
        &self,
        workspace: WorkspaceId,
        project: ProjectId,
        user: UserId,
    ) -> Result<Option<ProjectAccess>, AppError>;
}

/// The user behind a session token, or `None` when the token is unknown,
/// expired, or logged out. The composition root fills it from identity.
#[async_trait]
pub trait SessionResolver: Send + Sync {
    async fn resolve(&self, token: &str) -> Result<Option<UserId>, AppError>;
}

#[async_trait]
pub trait ProjectRepository: Send + Sync {
    async fn create_project(&mut self, project: &Project) -> Result<(), AppError>;
    async fn find_project(&mut self, id: ProjectId) -> Result<Option<Project>, AppError>;
    async fn list_workspace_projects(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<Project>, AppError>;
    async fn update_project(&mut self, project: &Project) -> Result<(), AppError>;
    /// One row per project of `projects` that has a milestone.
    async fn project_milestone_counts(
        &mut self,
        projects: &[ProjectId],
    ) -> Result<Vec<MilestoneCount>, AppError>;
}

#[derive(Debug)]
pub struct MilestoneCount {
    pub project_id: ProjectId,
    pub total: i64,
    pub completed: i64,
}

#[async_trait]
pub trait MilestoneRepository: Send + Sync {
    async fn create_milestone(&mut self, milestone: &Milestone) -> Result<(), AppError>;
    async fn find_milestone(&mut self, id: MilestoneId) -> Result<Option<Milestone>, AppError>;
    /// Ordered by `sequence_order`, then `created_at`.
    async fn list_project_milestones(
        &mut self,
        project: ProjectId,
    ) -> Result<Vec<Milestone>, AppError>;
    async fn update_milestone(&mut self, milestone: &Milestone) -> Result<(), AppError>;
    /// The last position plus one, or 1 for the first milestone.
    async fn next_sequence_order(&mut self, project: ProjectId) -> Result<i32, AppError>;
    /// Sets the positions 1, 2, … in the given order, for the milestones of
    /// `project` that the order lists.
    async fn reorder_milestones(
        &mut self,
        project: ProjectId,
        ordered: &[MilestoneId],
    ) -> Result<(), AppError>;
}

#[async_trait]
pub trait UpdateRepository: Send + Sync {
    async fn create_update(&mut self, update: &ProgressUpdate) -> Result<(), AppError>;
    async fn find_update(
        &mut self,
        id: ProgressUpdateId,
    ) -> Result<Option<ProgressUpdate>, AppError>;
    /// Newest first: `recorded_at` descending, then `id` descending.
    async fn list_project_updates(
        &mut self,
        project: ProjectId,
        query: &UpdateQuery,
    ) -> Result<Vec<ProgressUpdate>, AppError>;
}

#[async_trait]
pub trait MediaRepository: Send + Sync {
    async fn create_attachment(&mut self, media: &MediaAttachment) -> Result<(), AppError>;
    async fn find_attachment(
        &mut self,
        id: MediaAttachmentId,
    ) -> Result<Option<MediaAttachment>, AppError>;
    /// Every attachment of every update in `updates`, oldest first.
    async fn attachments_for_updates(
        &mut self,
        updates: &[ProgressUpdateId],
    ) -> Result<Vec<MediaAttachment>, AppError>;
    async fn delete_attachment(&mut self, id: MediaAttachmentId) -> Result<(), AppError>;
}

/// Where the files live. A key is the attachment id, never a user's text.
pub use propty_storage::StoragePort;

#[async_trait]
pub trait Transactor: Send + Sync {
    async fn begin(&self) -> Result<Box<dyn Transaction>, AppError>;
}

/// One unit of work over all four repositories. Every write a workflow
/// makes happens inside one transaction; dropping it without `commit`
/// rolls everything back.
#[async_trait]
pub trait Transaction:
    ProjectRepository + MilestoneRepository + UpdateRepository + MediaRepository + Send
{
    async fn commit(self: Box<Self>) -> Result<(), AppError>;
}
