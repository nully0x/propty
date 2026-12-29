use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{MilestoneStatus, Money, ProjectStatus};
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use crate::domain::MediaAttachment;
use crate::ports::inbound::{ProjectSummary, UpdatePage, UpdateWithMedia};

#[derive(Deserialize)]
pub struct CreateProjectRequest {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub location: Option<String>,
    pub planned_budget: String,
    pub currency: String,
    pub start_date: NaiveDate,
    pub target_completion_date: NaiveDate,
}

/// Every field is a change; absent leaves the field as it is, and a
/// nullable field set to null clears it.
#[derive(Deserialize)]
pub struct UpdateProjectRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub location: Option<Option<String>>,
    pub planned_budget: Option<String>,
    pub currency: Option<String>,
    pub start_date: Option<NaiveDate>,
    pub target_completion_date: Option<NaiveDate>,
    pub status: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateMilestoneRequest {
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub sequence_order: Option<i32>,
    pub allocated_budget: Option<String>,
    pub target_date: Option<NaiveDate>,
}

#[derive(Deserialize)]
pub struct UpdateMilestoneRequest {
    pub title: Option<String>,
    pub description: Option<String>,
    pub sequence_order: Option<i32>,
    #[serde(default, deserialize_with = "present")]
    pub allocated_budget: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub target_date: Option<Option<NaiveDate>>,
    pub status: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateProgressUpdateRequest {
    pub title: String,
    pub body: String,
    pub milestone_id: Option<Uuid>,
    pub recorded_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
pub struct ListUpdatesQuery {
    pub milestone_id: Option<Uuid>,
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

/// A field that is present, whatever it holds: `None` only when absent.
fn present<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

#[derive(Serialize)]
pub struct ProjectResponse {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub description: String,
    pub location: Option<String>,
    pub planned_budget: String,
    pub currency: String,
    pub status: ProjectStatus,
    pub start_date: NaiveDate,
    pub target_completion_date: NaiveDate,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub milestones_total: usize,
    pub milestones_completed: usize,
}

#[derive(Serialize)]
pub struct MilestoneResponse {
    pub id: Uuid,
    pub project_id: Uuid,
    pub title: String,
    pub description: String,
    pub sequence_order: i32,
    pub allocated_budget: Option<String>,
    pub target_date: Option<NaiveDate>,
    pub status: MilestoneStatus,
    pub completed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct MediaResponse {
    pub id: Uuid,
    pub progress_update_id: Uuid,
    pub file_name: String,
    pub content_type: String,
    pub file_size_bytes: i64,
    pub created_at: DateTime<Utc>,
    pub download_url: String,
}

#[derive(Serialize)]
pub struct ProgressUpdateResponse {
    pub id: Uuid,
    pub project_id: Uuid,
    pub milestone_id: Option<Uuid>,
    pub author_user_id: Uuid,
    pub title: String,
    pub body: String,
    pub recorded_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub media: Vec<MediaResponse>,
}

#[derive(Serialize)]
pub struct UpdatePageResponse {
    pub items: Vec<ProgressUpdateResponse>,
    pub next_cursor: Option<String>,
}

impl From<ProjectSummary> for ProjectResponse {
    fn from(summary: ProjectSummary) -> Self {
        let project = summary.project;
        ProjectResponse {
            id: project.id.0,
            workspace_id: project.workspace_id.0,
            name: project.name,
            description: project.description,
            location: project.location,
            planned_budget: Money::format_minor_units(project.planned_budget.minor_units),
            currency: project.planned_budget.currency.as_str().to_owned(),
            status: project.status,
            start_date: project.start_date,
            target_completion_date: project.target_completion_date,
            created_by: project.created_by.0,
            created_at: project.created_at,
            updated_at: project.updated_at,
            milestones_total: summary.milestones_total,
            milestones_completed: summary.milestones_completed,
        }
    }
}

impl From<crate::domain::Project> for ProjectResponse {
    fn from(project: crate::domain::Project) -> Self {
        ProjectSummary {
            milestones_total: 0,
            milestones_completed: 0,
            project,
        }
        .into()
    }
}

impl From<crate::domain::Milestone> for MilestoneResponse {
    fn from(milestone: crate::domain::Milestone) -> Self {
        MilestoneResponse {
            id: milestone.id.0,
            project_id: milestone.project_id.0,
            title: milestone.title,
            description: milestone.description,
            sequence_order: milestone.sequence_order,
            allocated_budget: milestone
                .allocated_budget
                .as_ref()
                .map(|budget| Money::format_minor_units(budget.minor_units)),
            target_date: milestone.target_date,
            status: milestone.status,
            completed_at: milestone.completed_at,
            created_at: milestone.created_at,
            updated_at: milestone.updated_at,
        }
    }
}

impl From<MediaAttachment> for MediaResponse {
    fn from(attachment: MediaAttachment) -> Self {
        MediaResponse {
            id: attachment.id.0,
            progress_update_id: attachment.progress_update_id.0,
            file_name: attachment.file_name,
            content_type: attachment.content_type,
            file_size_bytes: attachment.file_size_bytes,
            created_at: attachment.created_at,
            download_url: format!("/api/v1/projects/media/{}/download", attachment.id.0),
        }
    }
}

impl From<UpdateWithMedia> for ProgressUpdateResponse {
    fn from(item: UpdateWithMedia) -> Self {
        ProgressUpdateResponse {
            id: item.update.id.0,
            project_id: item.update.project_id.0,
            milestone_id: item.update.milestone_id.map(|id| id.0),
            author_user_id: item.update.author_user_id.0,
            title: item.update.title,
            body: item.update.body,
            recorded_at: item.update.recorded_at,
            created_at: item.update.created_at,
            media: item.media.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<UpdatePage> for UpdatePageResponse {
    fn from(page: UpdatePage) -> Self {
        UpdatePageResponse {
            items: page.items.into_iter().map(Into::into).collect(),
            next_cursor: page.next_cursor,
        }
    }
}

#[derive(Deserialize)]
pub struct ReorderMilestonesRequest {
    /// Every milestone of the project, once, in its new order.
    pub milestone_ids: Vec<Uuid>,
}
