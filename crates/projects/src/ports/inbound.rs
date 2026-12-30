use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{
    AppError, Currency, MediaAttachmentId, MilestoneId, MilestoneStatus, Money, ProgressUpdateId,
    ProjectId, ProjectStatus, UserId, WorkspaceId,
};

use crate::domain::{MediaAttachment, Milestone, ProgressUpdate, Project};

pub struct CreateProject {
    pub name: String,
    pub description: String,
    pub location: Option<String>,
    pub planned_budget: Money,
    pub start_date: NaiveDate,
    pub target_completion_date: NaiveDate,
}

/// Every field is a change; `None` leaves the field as it is. A nullable
/// field is `Some(None)` to clear it.
pub struct UpdateProject {
    pub name: Option<String>,
    pub description: Option<String>,
    pub location: Option<Option<String>>,
    /// In minor units; the currency stays unless `currency` is set too.
    pub planned_budget: Option<i64>,
    pub currency: Option<Currency>,
    pub start_date: Option<NaiveDate>,
    pub target_completion_date: Option<NaiveDate>,
    pub status: Option<ProjectStatus>,
}

/// A project with its milestone progress.
#[derive(Debug)]
pub struct ProjectSummary {
    pub project: Project,
    pub milestones_total: usize,
    pub milestones_completed: usize,
}

/// `allocated_budget` is in minor units of the project's currency.
pub struct CreateMilestone {
    pub title: String,
    pub description: String,
    pub sequence_order: Option<i32>,
    pub allocated_budget: Option<i64>,
    pub target_date: Option<NaiveDate>,
}

pub struct UpdateMilestone {
    pub title: Option<String>,
    pub description: Option<String>,
    pub sequence_order: Option<i32>,
    pub allocated_budget: Option<Option<i64>>,
    pub target_date: Option<Option<NaiveDate>>,
    pub status: Option<MilestoneStatus>,
}

pub struct CreateProgressUpdate {
    pub title: String,
    pub body: String,
    pub milestone_id: Option<MilestoneId>,
    /// Absent means now.
    pub recorded_at: Option<DateTime<Utc>>,
    /// Stored with the update, in the same unit of work.
    pub files: Vec<MediaUpload>,
}

/// One page of the feed, newest first.
#[derive(Debug)]
pub struct UpdatePage {
    pub items: Vec<UpdateWithMedia>,
    /// `None` on the last page.
    pub next_cursor: Option<String>,
}

#[derive(Debug)]
pub struct UpdateWithMedia {
    pub update: ProgressUpdate,
    pub media: Vec<MediaAttachment>,
}

#[derive(Debug)]
pub struct MediaUpload {
    pub file_name: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub struct MediaDownload {
    pub attachment: MediaAttachment,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ProjectHeader {
    pub name: String,
    pub location: Option<String>,
    pub status: ProjectStatus,
    pub planned_budget: Money,
}

#[derive(Debug, Clone)]
pub struct ProjectMilestone {
    pub id: MilestoneId,
    pub title: String,
    pub sequence_order: i32,
    pub allocated_budget: Option<Money>,
}

/// Narrow project lookups for another module's bridge; no caller check.
#[async_trait]
pub trait ProjectDirectory: Send + Sync {
    async fn project_workspace(&self, project: ProjectId) -> Result<Option<WorkspaceId>, AppError>;
    async fn milestone_in_project(
        &self,
        project: ProjectId,
        milestone: MilestoneId,
    ) -> Result<bool, AppError>;
    async fn project_header(&self, project: ProjectId) -> Result<Option<ProjectHeader>, AppError>;
    async fn project_milestones(
        &self,
        project: ProjectId,
    ) -> Result<Vec<ProjectMilestone>, AppError>;
}

/// What the delivery layer may ask of the projects module.
#[async_trait]
pub trait ProjectsUseCases: Send + Sync {
    async fn create_project(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
        request: CreateProject,
    ) -> Result<Project, AppError>;
    async fn list_projects(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
    ) -> Result<Vec<ProjectSummary>, AppError>;
    async fn get_project(
        &self,
        caller: UserId,
        project: ProjectId,
    ) -> Result<ProjectSummary, AppError>;
    async fn update_project(
        &self,
        caller: UserId,
        project: ProjectId,
        request: UpdateProject,
    ) -> Result<ProjectSummary, AppError>;
    async fn create_milestone(
        &self,
        caller: UserId,
        project: ProjectId,
        request: CreateMilestone,
    ) -> Result<Milestone, AppError>;
    async fn list_milestones(
        &self,
        caller: UserId,
        project: ProjectId,
    ) -> Result<Vec<Milestone>, AppError>;
    async fn update_milestone(
        &self,
        caller: UserId,
        project: ProjectId,
        milestone: MilestoneId,
        request: UpdateMilestone,
    ) -> Result<Milestone, AppError>;

    async fn create_progress_update(
        &self,
        caller: UserId,
        project: ProjectId,
        request: CreateProgressUpdate,
    ) -> Result<UpdateWithMedia, AppError>;
    /// `order` is every milestone of the project, once, in its new order.
    async fn reorder_milestones(
        &self,
        caller: UserId,
        project: ProjectId,
        order: Vec<MilestoneId>,
    ) -> Result<Vec<Milestone>, AppError>;
    /// `limit` is the page size and `cursor` the `next_cursor` of the page
    /// before.
    async fn list_progress_updates(
        &self,
        caller: UserId,
        project: ProjectId,
        milestone: Option<MilestoneId>,
        limit: Option<usize>,
        cursor: Option<String>,
    ) -> Result<UpdatePage, AppError>;

    async fn attach_media(
        &self,
        caller: UserId,
        project: ProjectId,
        update: ProgressUpdateId,
        file: MediaUpload,
    ) -> Result<MediaAttachment, AppError>;
    async fn download_media(
        &self,
        caller: UserId,
        media: MediaAttachmentId,
    ) -> Result<MediaDownload, AppError>;
    async fn delete_media(&self, caller: UserId, media: MediaAttachmentId) -> Result<(), AppError>;
}
