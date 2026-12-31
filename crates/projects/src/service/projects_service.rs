use std::sync::Arc;

use anyhow::anyhow;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{
    AppError, MediaAttachmentId, MilestoneId, MilestoneStatus, Money, ProgressUpdateId, ProjectId,
    ProjectStatus, Role, UserId, WorkspaceId,
};
use uuid::Uuid;

use crate::domain::*;
use crate::ports::*;

fn require_project_access(access: &ProjectAccess) -> Result<(), AppError> {
    if access.admin
        || access
            .roles
            .iter()
            .any(|role| matches!(role, Role::Developer | Role::Client))
    {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

fn require_report_access(access: &ProjectAccess) -> Result<(), AppError> {
    if access.roles.contains(&Role::Developer) {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

pub struct ProjectsService {
    transactor: Arc<dyn Transactor>,
    access: Arc<dyn WorkspaceAccessPort>,
    storage: Arc<dyn StoragePort>,
}

impl ProjectsService {
    pub fn new(
        transactor: Arc<dyn Transactor>,
        access: Arc<dyn WorkspaceAccessPort>,
        storage: Arc<dyn StoragePort>,
    ) -> Self {
        ProjectsService {
            transactor,
            access,
            storage,
        }
    }

    async fn project_access_of(
        access: &dyn WorkspaceAccessPort,
        tx: &mut dyn Transaction,
        caller: UserId,
        project: ProjectId,
    ) -> Result<(Project, ProjectAccess), AppError> {
        let project = tx
            .find_project(project)
            .await?
            .ok_or_else(|| AppError::NotFound("project".into()))?;
        let access = access
            .project_access(project.workspace_id, project.id, caller)
            .await?
            .ok_or_else(|| AppError::NotFound("workspace".into()))?;
        Ok((project, access))
    }

    /// The milestone as part of `project`; any other milestone is missing.
    async fn milestone_of(
        tx: &mut dyn Transaction,
        project: ProjectId,
        milestone: MilestoneId,
    ) -> Result<Milestone, AppError> {
        tx.find_milestone(milestone)
            .await?
            .filter(|milestone| milestone.project_id == project)
            .ok_or_else(|| AppError::NotFound("milestone".into()))
    }

    /// The update as part of `project`; any other update is missing.
    async fn update_of(
        tx: &mut dyn Transaction,
        project: ProjectId,
        update: ProgressUpdateId,
    ) -> Result<ProgressUpdate, AppError> {
        tx.find_update(update)
            .await?
            .filter(|update| update.project_id == project)
            .ok_or_else(|| AppError::NotFound("progress update".into()))
    }

    async fn summary(
        tx: &mut dyn Transaction,
        project: Project,
    ) -> Result<ProjectSummary, AppError> {
        let counts = tx.project_milestone_counts(&[project.id]).await?;
        let (total, completed) = counts
            .first()
            .map(|count| (count.total, count.completed))
            .unwrap_or((0, 0));
        Ok(ProjectSummary {
            project,
            milestones_total: total as usize,
            milestones_completed: completed as usize,
        })
    }

    /// The attachment and the project its update belongs to.
    async fn attachment_project(
        tx: &mut dyn Transaction,
        media: MediaAttachmentId,
    ) -> Result<(MediaAttachment, Project), AppError> {
        let attachment = tx
            .find_attachment(media)
            .await?
            .ok_or_else(|| AppError::NotFound("attachment".into()))?;
        let update_id = attachment.progress_update_id;
        let project_id = tx
            .find_update(update_id)
            .await?
            .ok_or_else(|| anyhow!("attachment {} refers to a missing update", attachment.id.0))?
            .project_id;
        let project = tx
            .find_project(project_id)
            .await?
            .ok_or_else(|| anyhow!("update {} refers to a missing project", update_id.0))?;
        Ok((attachment, project))
    }
}

#[async_trait]
impl ProjectsUseCases for ProjectsService {
    async fn create_project(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
        request: CreateProject,
    ) -> Result<Project, AppError> {
        let mut tx = self.transactor.begin().await?;
        match self.access.workspace_access(workspace, caller).await? {
            None => return Err(AppError::NotFound("workspace".into())),
            Some(WorkspaceAccess::Admin) => {}
            Some(WorkspaceAccess::Scoped { .. }) => return Err(AppError::Forbidden),
        }
        let name = validate_project_name(&request.name)?;
        let description = validate_project_description(&request.description)?;
        let location = validate_location(request.location.as_deref())?;
        check_dates(request.start_date, request.target_completion_date)?;
        check_budget(&request.planned_budget)?;
        check_currency(&request.planned_budget.currency)?;

        let now = Utc::now();
        let project = Project {
            id: ProjectId(Uuid::new_v4()),
            workspace_id: workspace,
            name,
            description,
            location,
            planned_budget: request.planned_budget,
            status: ProjectStatus::Planning,
            start_date: request.start_date,
            target_completion_date: request.target_completion_date,
            created_by: caller,
            created_at: now,
            updated_at: now,
        };
        tx.create_project(&project).await?;
        tx.commit().await?;
        Ok(project)
    }

    async fn list_projects(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
    ) -> Result<Vec<ProjectSummary>, AppError> {
        let mut tx = self.transactor.begin().await?;
        let access = self
            .access
            .workspace_access(workspace, caller)
            .await?
            .ok_or_else(|| AppError::NotFound("workspace".into()))?;
        let projects = tx.list_workspace_projects(workspace).await?;
        let projects = match access {
            WorkspaceAccess::Admin => projects,
            WorkspaceAccess::Scoped { roles, project_ids } => {
                if !roles
                    .iter()
                    .any(|role| matches!(role, Role::Developer | Role::Client))
                {
                    return Err(AppError::Forbidden);
                }
                projects
                    .into_iter()
                    .filter(|project| project_ids.contains(&project.id))
                    .collect()
            }
        };
        let ids: Vec<ProjectId> = projects.iter().map(|project| project.id).collect();
        let counts = tx.project_milestone_counts(&ids).await?;
        let summaries = projects
            .into_iter()
            .map(|project| {
                let (total, completed) = counts
                    .iter()
                    .find(|count| count.project_id == project.id)
                    .map(|count| (count.total, count.completed))
                    .unwrap_or((0, 0));
                ProjectSummary {
                    project,
                    milestones_total: total as usize,
                    milestones_completed: completed as usize,
                }
            })
            .collect();
        tx.commit().await?;
        Ok(summaries)
    }

    async fn get_project(
        &self,
        caller: UserId,
        project: ProjectId,
    ) -> Result<ProjectSummary, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (project, access) =
            ProjectsService::project_access_of(self.access.as_ref(), &mut *tx, caller, project)
                .await?;
        require_project_access(&access)?;
        let summary = ProjectsService::summary(&mut *tx, project).await?;
        tx.commit().await?;
        Ok(summary)
    }

    async fn update_project(
        &self,
        caller: UserId,
        project: ProjectId,
        request: UpdateProject,
    ) -> Result<ProjectSummary, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (project, access) =
            ProjectsService::project_access_of(self.access.as_ref(), &mut *tx, caller, project)
                .await?;
        require_project_access(&access)?;
        let name = request
            .name
            .as_deref()
            .map(validate_project_name)
            .transpose()?;
        let description = request
            .description
            .as_deref()
            .map(validate_project_description)
            .transpose()?;
        let location = match &request.location {
            Some(raw) => Some(validate_location(raw.as_deref())?),
            None => None,
        };
        if let Some(minor_units) = request.planned_budget {
            check_budget(&Money::new(
                minor_units,
                project.planned_budget.currency.clone(),
            ))?;
        }
        if let Some(currency) = &request.currency {
            check_currency(currency)?;
            if *currency != project.planned_budget.currency {
                return Err(AppError::Validation(
                    "currency cannot be changed after the project is created".into(),
                ));
            }
        }

        let touches_content = name.is_some()
            || description.is_some()
            || location.is_some()
            || request.planned_budget.is_some()
            || request.start_date.is_some()
            || request.target_completion_date.is_some();
        if touches_content {
            check_open(project.status)?;
        }

        let mut next = project.clone();
        if let Some(name) = name {
            next.name = name;
        }
        if let Some(description) = description {
            next.description = description;
        }
        if let Some(location) = location {
            next.location = location;
        }
        if let Some(minor_units) = request.planned_budget {
            next.planned_budget.minor_units = minor_units;
        }
        if let Some(start_date) = request.start_date {
            next.start_date = start_date;
        }
        if let Some(target) = request.target_completion_date {
            next.target_completion_date = target;
        }
        if let Some(status) = request.status {
            next.status = status;
        }
        check_dates(next.start_date, next.target_completion_date)?;

        next.updated_at = Utc::now();
        tx.update_project(&next).await?;
        let summary = ProjectsService::summary(&mut *tx, next).await?;
        tx.commit().await?;
        Ok(summary)
    }

    async fn create_milestone(
        &self,
        caller: UserId,
        project: ProjectId,
        request: CreateMilestone,
    ) -> Result<Milestone, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (project, access) =
            ProjectsService::project_access_of(self.access.as_ref(), &mut *tx, caller, project)
                .await?;
        require_report_access(&access)?;
        let title = validate_milestone_title(&request.title)?;
        let description = validate_milestone_description(&request.description)?;
        if let Some(order) = request.sequence_order {
            check_sequence_order(order)?;
        }
        check_open(project.status)?;

        let sequence_order = match request.sequence_order {
            Some(order) => order,
            None => tx.next_sequence_order(project.id).await?,
        };
        let allocated_budget = request
            .allocated_budget
            .map(|minor_units| Money::new(minor_units, project.planned_budget.currency.clone()));
        if let Some(budget) = &allocated_budget {
            check_allocated_budget(budget, &project.planned_budget)?;
        }

        let now = Utc::now();
        let milestone = Milestone {
            id: MilestoneId(Uuid::new_v4()),
            project_id: project.id,
            title,
            description,
            sequence_order,
            allocated_budget,
            target_date: request.target_date,
            status: MilestoneStatus::NotStarted,
            completed_at: None,
            created_at: now,
            updated_at: now,
        };
        tx.create_milestone(&milestone).await?;
        tx.commit().await?;
        Ok(milestone)
    }

    async fn list_milestones(
        &self,
        caller: UserId,
        project: ProjectId,
    ) -> Result<Vec<Milestone>, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (_, access) =
            ProjectsService::project_access_of(self.access.as_ref(), &mut *tx, caller, project)
                .await?;
        require_project_access(&access)?;
        let milestones = tx.list_project_milestones(project).await?;
        tx.commit().await?;
        Ok(milestones)
    }

    async fn update_milestone(
        &self,
        caller: UserId,
        project: ProjectId,
        milestone: MilestoneId,
        request: UpdateMilestone,
    ) -> Result<Milestone, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (project, access) =
            ProjectsService::project_access_of(self.access.as_ref(), &mut *tx, caller, project)
                .await?;
        require_report_access(&access)?;
        let title = request
            .title
            .as_deref()
            .map(validate_milestone_title)
            .transpose()?;
        let description = request
            .description
            .as_deref()
            .map(validate_milestone_description)
            .transpose()?;
        if let Some(order) = request.sequence_order {
            check_sequence_order(order)?;
        }
        check_open(project.status)?;
        let milestone = ProjectsService::milestone_of(&mut *tx, project.id, milestone).await?;

        let mut next = milestone.clone();
        if let Some(title) = title {
            next.title = title;
        }
        if let Some(description) = description {
            next.description = description;
        }
        if let Some(order) = request.sequence_order {
            next.sequence_order = order;
        }
        if let Some(minor_units) = request.allocated_budget {
            next.allocated_budget = minor_units.map(|minor_units| {
                Money::new(minor_units, project.planned_budget.currency.clone())
            });
        }
        if let Some(target_date) = request.target_date {
            next.target_date = target_date;
        }
        if let Some(budget) = &next.allocated_budget {
            check_allocated_budget(budget, &project.planned_budget)?;
        }

        let now = Utc::now();
        match request.status {
            Some(status) => apply_status(&mut next, status, now),
            None => next.updated_at = now,
        }
        tx.update_milestone(&next).await?;
        tx.commit().await?;
        Ok(next)
    }

    async fn create_progress_update(
        &self,
        caller: UserId,
        project: ProjectId,
        request: CreateProgressUpdate,
    ) -> Result<UpdateWithMedia, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (project, access) =
            ProjectsService::project_access_of(self.access.as_ref(), &mut *tx, caller, project)
                .await?;
        require_report_access(&access)?;
        let title = validate_update_title(&request.title)?;
        let body = validate_body(&request.body)?;
        let now = Utc::now();
        // Every store holds microseconds; the cursor compares the stored
        // value, so the stamp is cut to that precision here, once.
        let recorded_at = request.recorded_at.unwrap_or(now);
        let recorded_at = DateTime::from_timestamp_micros(recorded_at.timestamp_micros())
            .expect("a timestamp fits back into its own microseconds");
        check_recorded_at(recorded_at, now)?;
        // Every file is checked before anything is written, so one bad file
        // refuses the whole request.
        check_file_count(request.files.len())?;
        let files = request
            .files
            .into_iter()
            .map(validated_upload)
            .collect::<Result<Vec<MediaUpload>, AppError>>()?;
        check_open(project.status)?;
        if let Some(milestone) = request.milestone_id {
            ProjectsService::milestone_of(&mut *tx, project.id, milestone).await?;
        }

        let update = ProgressUpdate {
            id: ProgressUpdateId(Uuid::new_v4()),
            project_id: project.id,
            milestone_id: request.milestone_id,
            author_user_id: caller,
            title,
            body,
            recorded_at,
            created_at: now,
            updated_at: now,
        };
        tx.create_update(&update).await?;
        let media = store_files(&mut *tx, self.storage.as_ref(), update.id, files, now).await?;
        if let Err(error) = tx.commit().await {
            discard(self.storage.as_ref(), &media).await;
            return Err(error);
        }
        Ok(UpdateWithMedia { update, media })
    }

    async fn list_progress_updates(
        &self,
        caller: UserId,
        project: ProjectId,
        milestone: Option<MilestoneId>,
        limit: Option<usize>,
        cursor: Option<String>,
    ) -> Result<UpdatePage, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (project, access) =
            ProjectsService::project_access_of(self.access.as_ref(), &mut *tx, caller, project)
                .await?;
        require_project_access(&access)?;
        if let Some(milestone) = milestone {
            ProjectsService::milestone_of(&mut *tx, project.id, milestone).await?;
        }
        let limit = limit.unwrap_or(DEFAULT_PAGE_SIZE);
        check_page_size(limit)?;
        let before = cursor.as_deref().map(decode_cursor).transpose()?;
        // One row more than the page tells whether a page follows.
        let query = UpdateQuery {
            milestone_id: milestone,
            before,
            limit: limit + 1,
        };
        let rows = tx.list_project_updates(project.id, &query).await?;
        let has_more = rows.len() > limit;
        let rows: Vec<ProgressUpdate> = rows.into_iter().take(limit).collect();
        let ids: Vec<ProgressUpdateId> = rows.iter().map(|update| update.id).collect();
        let media = tx.attachments_for_updates(&ids).await?;
        let items: Vec<UpdateWithMedia> = rows
            .into_iter()
            .map(|update| {
                let media = media
                    .iter()
                    .filter(|attachment| attachment.progress_update_id == update.id)
                    .cloned()
                    .collect();
                UpdateWithMedia { update, media }
            })
            .collect();
        let next_cursor = has_more.then(|| {
            let last = items.last().expect("a full page has a last row");
            encode_cursor((last.update.recorded_at, last.update.id))
        });
        tx.commit().await?;
        Ok(UpdatePage { items, next_cursor })
    }

    async fn reorder_milestones(
        &self,
        caller: UserId,
        project: ProjectId,
        order: Vec<MilestoneId>,
    ) -> Result<Vec<Milestone>, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (project, access) =
            ProjectsService::project_access_of(self.access.as_ref(), &mut *tx, caller, project)
                .await?;
        require_report_access(&access)?;
        check_open(project.status)?;
        let milestones = tx.list_project_milestones(project.id).await?;
        check_complete_order(&milestones, &order)?;
        tx.reorder_milestones(project.id, &order).await?;
        let reordered = tx.list_project_milestones(project.id).await?;
        tx.commit().await?;
        Ok(reordered)
    }

    async fn attach_media(
        &self,
        caller: UserId,
        project: ProjectId,
        update: ProgressUpdateId,
        file: MediaUpload,
    ) -> Result<MediaAttachment, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (project, access) =
            ProjectsService::project_access_of(self.access.as_ref(), &mut *tx, caller, project)
                .await?;
        require_report_access(&access)?;
        let file = validated_upload(file)?;
        check_open(project.status)?;
        ProjectsService::update_of(&mut *tx, project.id, update).await?;

        let media = store_files(
            &mut *tx,
            self.storage.as_ref(),
            update,
            vec![file],
            Utc::now(),
        )
        .await?;
        if let Err(error) = tx.commit().await {
            discard(self.storage.as_ref(), &media).await;
            return Err(error);
        }
        Ok(media
            .into_iter()
            .next()
            .expect("one file in, one attachment out"))
    }

    async fn download_media(
        &self,
        caller: UserId,
        media: MediaAttachmentId,
    ) -> Result<MediaDownload, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (attachment, project) = ProjectsService::attachment_project(&mut *tx, media).await?;
        let (_, access) =
            ProjectsService::project_access_of(self.access.as_ref(), &mut *tx, caller, project.id)
                .await?;
        require_project_access(&access)?;
        let Some(bytes) = self.storage.get(&attachment.storage_key).await? else {
            return Err(AppError::Internal(anyhow!(
                "attachment {} has no file at {}",
                attachment.id.0,
                attachment.storage_key
            )));
        };
        tx.commit().await?;
        Ok(MediaDownload { attachment, bytes })
    }

    async fn delete_media(&self, caller: UserId, media: MediaAttachmentId) -> Result<(), AppError> {
        let mut tx = self.transactor.begin().await?;
        let (attachment, project) = ProjectsService::attachment_project(&mut *tx, media).await?;
        let (_, access) =
            ProjectsService::project_access_of(self.access.as_ref(), &mut *tx, caller, project.id)
                .await?;
        require_report_access(&access)?;
        check_open(project.status)?;
        tx.delete_attachment(attachment.id).await?;
        tx.commit().await?;
        // The row is gone. A file that stays is an orphan, and an orphan is never shown.
        if let Err(error) = self.storage.delete(&attachment.storage_key).await {
            tracing::warn!(key = %attachment.storage_key, error = ?error, "an orphaned upload stayed in the storage");
        }
        Ok(())
    }
}

/// A file as it is stored: the name is made safe and the bytes are checked
/// against the type they claim.
fn validated_upload(mut file: MediaUpload) -> Result<MediaUpload, AppError> {
    check_media(&file.content_type, &file.bytes)?;
    file.file_name = sanitize_file_name(&file.file_name);
    Ok(file)
}

/// Writes every row and every object of `files` for `update`. A write that
/// fails removes the objects written before it and returns the error; the
/// caller then drops the transaction, which rolls the rows back.
async fn store_files(
    tx: &mut dyn Transaction,
    storage: &dyn StoragePort,
    update: ProgressUpdateId,
    files: Vec<MediaUpload>,
    now: DateTime<Utc>,
) -> Result<Vec<MediaAttachment>, AppError> {
    let mut stored = Vec::with_capacity(files.len());
    for file in files {
        let id = MediaAttachmentId(Uuid::new_v4());
        let attachment = MediaAttachment {
            id,
            progress_update_id: update,
            storage_key: id.0.to_string(),
            file_name: file.file_name,
            content_type: file.content_type,
            file_size_bytes: file.bytes.len() as i64,
            created_at: now,
        };
        tx.create_attachment(&attachment).await?;
        if let Err(error) = storage.put(&attachment.storage_key, &file.bytes).await {
            discard(storage, &stored).await;
            return Err(error);
        }
        stored.push(attachment);
    }
    Ok(stored)
}

/// Removes the objects of a unit of work that will not commit.
async fn discard(storage: &dyn StoragePort, media: &[MediaAttachment]) {
    for attachment in media {
        if let Err(error) = storage.delete(&attachment.storage_key).await {
            tracing::warn!(key = %attachment.storage_key, error = ?error, "an orphaned upload stayed in the storage");
        }
    }
}

#[async_trait]
impl ProjectDirectory for ProjectsService {
    async fn project_workspace(&self, project: ProjectId) -> Result<Option<WorkspaceId>, AppError> {
        let mut tx = self.transactor.begin().await?;
        let found = tx
            .find_project(project)
            .await?
            .map(|project| project.workspace_id);
        tx.commit().await?;
        Ok(found)
    }

    async fn milestone_in_project(
        &self,
        project: ProjectId,
        milestone: MilestoneId,
    ) -> Result<bool, AppError> {
        let mut tx = self.transactor.begin().await?;
        let found = tx
            .find_milestone(milestone)
            .await?
            .is_some_and(|milestone| milestone.project_id == project);
        tx.commit().await?;
        Ok(found)
    }

    async fn project_header(&self, project: ProjectId) -> Result<Option<ProjectHeader>, AppError> {
        let mut tx = self.transactor.begin().await?;
        let found = tx
            .find_project(project)
            .await?
            .map(|project| ProjectHeader {
                name: project.name,
                location: project.location,
                status: project.status,
                planned_budget: project.planned_budget,
            });
        tx.commit().await?;
        Ok(found)
    }

    async fn project_milestones(
        &self,
        project: ProjectId,
    ) -> Result<Vec<ProjectMilestone>, AppError> {
        let mut tx = self.transactor.begin().await?;
        let found = tx
            .list_project_milestones(project)
            .await?
            .into_iter()
            .map(|milestone| ProjectMilestone {
                id: milestone.id,
                title: milestone.title,
                sequence_order: milestone.sequence_order,
                allocated_budget: milestone.allocated_budget,
            })
            .collect();
        tx.commit().await?;
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::in_memory::{
        BrokenStorage, FlakyStorage, InMemory, IndestructibleStorage, MemoryStorage,
    };
    use chrono::Duration;
    use propty_core::Currency;

    type Roles = HashMap<(WorkspaceId, UserId), Vec<Role>>;

    #[derive(Clone, Default)]
    struct TestAccess(Arc<Mutex<Roles>>);

    impl TestAccess {
        fn grant(&self, workspace: WorkspaceId, user: UserId, role: Role) {
            self.0
                .lock()
                .unwrap()
                .entry((workspace, user))
                .or_default()
                .push(role);
        }
    }

    #[async_trait]
    impl WorkspaceAccessPort for TestAccess {
        async fn workspace_access(
            &self,
            workspace: WorkspaceId,
            user: UserId,
        ) -> Result<Option<WorkspaceAccess>, AppError> {
            let roles = self
                .0
                .lock()
                .unwrap()
                .get(&(workspace, user))
                .cloned()
                .unwrap_or_default();
            if roles.is_empty() {
                return Ok(None);
            }
            if roles.contains(&Role::WorkspaceAdmin) {
                return Ok(Some(WorkspaceAccess::Admin));
            }
            Ok(Some(WorkspaceAccess::Scoped {
                roles,
                project_ids: Vec::new(),
            }))
        }

        async fn project_access(
            &self,
            workspace: WorkspaceId,
            _project: ProjectId,
            user: UserId,
        ) -> Result<Option<ProjectAccess>, AppError> {
            let roles = self
                .0
                .lock()
                .unwrap()
                .get(&(workspace, user))
                .cloned()
                .unwrap_or_default();
            if roles.is_empty() {
                return Ok(None);
            }
            if roles.contains(&Role::WorkspaceAdmin) {
                let owner_role =
                    if roles.contains(&Role::Client) && !roles.contains(&Role::Developer) {
                        Role::Client
                    } else {
                        Role::Developer
                    };
                return Ok(Some(ProjectAccess {
                    admin: true,
                    roles: vec![owner_role],
                }));
            }
            Ok(Some(ProjectAccess {
                admin: false,
                roles,
            }))
        }
    }

    struct World {
        service: ProjectsService,
        store: InMemory,
        storage: MemoryStorage,
        access: TestAccess,
        workspace: WorkspaceId,
        developer: UserId,
    }

    fn world() -> World {
        let store = InMemory::default();
        let storage = MemoryStorage::default();
        let access = TestAccess::default();
        let workspace = WorkspaceId(Uuid::new_v4());
        let developer = UserId(Uuid::new_v4());
        access.grant(workspace, developer, Role::WorkspaceAdmin);
        let service = ProjectsService::new(
            Arc::new(store.clone()),
            Arc::new(access.clone()),
            Arc::new(storage.clone()),
        );
        World {
            service,
            store,
            storage,
            access,
            workspace,
            developer,
        }
    }

    /// A user who holds `role` in the workspace.
    fn member(world: &World, role: Role) -> UserId {
        let user = UserId(Uuid::new_v4());
        world.access.grant(world.workspace, user, role);
        user
    }

    /// The precision every store holds.
    fn micros(at: DateTime<Utc>) -> DateTime<Utc> {
        DateTime::from_timestamp_micros(at.timestamp_micros()).expect("a timestamp")
    }

    /// Closes the project to new work.
    async fn lock(world: &World, project: ProjectId, status: ProjectStatus) {
        world
            .service
            .update_project(
                world.developer,
                project,
                UpdateProject {
                    status: Some(status),
                    ..empty_patch()
                },
            )
            .await
            .expect("the project closes");
    }

    fn date(month: u32) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, month, 15).expect("a date")
    }

    fn ngn() -> Currency {
        "NGN".parse().expect("a currency")
    }

    fn create_project() -> CreateProject {
        CreateProject {
            name: "Lekki Villa".into(),
            description: "A duplex".into(),
            location: Some("Plot 7, Lekki".into()),
            planned_budget: Money::new(125_000_000, ngn()),
            start_date: date(1),
            target_completion_date: date(12),
        }
    }

    fn create_milestone() -> CreateMilestone {
        CreateMilestone {
            title: "Foundation".into(),
            description: String::new(),
            sequence_order: None,
            allocated_budget: None,
            target_date: None,
        }
    }

    fn create_update() -> CreateProgressUpdate {
        CreateProgressUpdate {
            title: "Week 1".into(),
            body: "Cleared the site.".into(),
            milestone_id: None,
            recorded_at: None,
            files: Vec::new(),
        }
    }

    fn upload(file_name: &str, content_type: &str, bytes: &[u8]) -> MediaUpload {
        MediaUpload {
            file_name: file_name.into(),
            content_type: content_type.into(),
            bytes: bytes.to_vec(),
        }
    }

    fn objects(storage: &MemoryStorage) -> Vec<String> {
        let mut keys: Vec<String> = storage.0.lock().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    }

    fn png() -> Vec<u8> {
        [
            &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..],
            &[0u8; 64][..],
        ]
        .concat()
    }

    fn png_upload() -> MediaUpload {
        MediaUpload {
            file_name: "site.png".into(),
            content_type: "image/png".into(),
            bytes: png(),
        }
    }

    fn code<T>(result: Result<T, AppError>) -> String {
        match result {
            Ok(_) => "ok".into(),
            Err(error) => error.parts().1.to_owned(),
        }
    }

    fn message<T>(result: Result<T, AppError>) -> String {
        match result {
            Ok(_) => String::new(),
            Err(error) => error.parts().2,
        }
    }

    fn empty_patch() -> UpdateProject {
        UpdateProject {
            name: None,
            description: None,
            location: None,
            planned_budget: None,
            currency: None,
            start_date: None,
            target_completion_date: None,
            status: None,
        }
    }

    fn empty_milestone_patch() -> UpdateMilestone {
        UpdateMilestone {
            title: None,
            description: None,
            sequence_order: None,
            allocated_budget: None,
            target_date: None,
            status: None,
        }
    }

    async fn seed_project(world: &World, status: ProjectStatus) -> Project {
        let project = world
            .service
            .create_project(world.developer, world.workspace, create_project())
            .await
            .expect("the developer creates a project");
        world
            .service
            .update_project(
                world.developer,
                project.id,
                UpdateProject {
                    status: Some(status),
                    ..empty_patch()
                },
            )
            .await
            .expect("the status changes")
            .project
    }

    async fn seed_milestone(world: &World, project: ProjectId, title: &str) -> Milestone {
        world
            .service
            .create_milestone(
                world.developer,
                project,
                CreateMilestone {
                    title: title.into(),
                    ..create_milestone()
                },
            )
            .await
            .expect("a milestone")
    }

    async fn seed_update(
        world: &World,
        project: ProjectId,
        milestone: Option<MilestoneId>,
        title: &str,
        recorded_at: DateTime<Utc>,
    ) -> ProgressUpdate {
        world
            .service
            .create_progress_update(
                world.developer,
                project,
                CreateProgressUpdate {
                    title: title.into(),
                    milestone_id: milestone,
                    recorded_at: Some(recorded_at),
                    ..create_update()
                },
            )
            .await
            .expect("an update")
            .update
    }

    #[tokio::test]
    async fn create_project_validates_then_stores_it_for_the_developer() {
        let world = world();
        let project = world
            .service
            .create_project(world.developer, world.workspace, create_project())
            .await
            .expect("created");

        assert_eq!(project.workspace_id, world.workspace);
        assert_eq!(project.name, "Lekki Villa");
        assert_eq!(project.status, ProjectStatus::Planning);
        assert_eq!(project.planned_budget, Money::new(125_000_000, ngn()));
        assert_eq!(project.created_by, world.developer);
        assert_eq!(project.start_date, date(1));
        assert_eq!(project.target_completion_date, date(12));
        assert_eq!(project.created_at, project.updated_at);

        let stored = world.store.snapshot().projects;
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].id, project.id);

        let mut bad = create_project();
        bad.name = " ".into();
        assert_eq!(
            message(
                world
                    .service
                    .create_project(world.developer, world.workspace, bad)
                    .await
            ),
            "name must be 1 to 120 characters"
        );
        let mut bad = create_project();
        bad.target_completion_date = date(1) - Duration::days(1);
        assert_eq!(
            message(
                world
                    .service
                    .create_project(world.developer, world.workspace, bad)
                    .await
            ),
            "target_completion_date must be on or after start_date"
        );
        let mut bad = create_project();
        bad.planned_budget = Money::new(-1, ngn());
        assert_eq!(
            message(
                world
                    .service
                    .create_project(world.developer, world.workspace, bad)
                    .await
            ),
            "planned_budget must be zero or more"
        );
        assert_eq!(
            world.store.snapshot().projects.len(),
            1,
            "a refused project is not stored"
        );
    }

    #[tokio::test]
    async fn a_client_creates_edits_and_closes_a_project_but_does_not_report() {
        let world = world();
        let client = member(&world, Role::Client);
        world
            .access
            .grant(world.workspace, client, Role::WorkspaceAdmin);
        let s = &world.service;
        let project = s
            .create_project(client, world.workspace, create_project())
            .await
            .expect("a client creates a project");
        assert_eq!(project.created_by, client);
        assert_eq!(project.workspace_id, world.workspace);

        let updated = s
            .update_project(
                client,
                project.id,
                UpdateProject {
                    planned_budget: Some(90_000_000),
                    start_date: Some(date(2)),
                    target_completion_date: Some(date(11)),
                    status: Some(ProjectStatus::InProgress),
                    ..empty_patch()
                },
            )
            .await
            .expect("a client edits the project");
        assert_eq!(
            updated.project.planned_budget,
            Money::new(90_000_000, ngn())
        );
        assert_eq!(updated.project.start_date, date(2));
        assert_eq!(updated.project.target_completion_date, date(11));
        assert_eq!(updated.project.status, ProjectStatus::InProgress);

        assert_eq!(
            code(
                s.create_milestone(client, project.id, create_milestone())
                    .await
            ),
            "forbidden"
        );
        assert_eq!(
            code(
                s.create_progress_update(client, project.id, create_update())
                    .await
            ),
            "forbidden"
        );

        let completed = s
            .update_project(
                client,
                project.id,
                UpdateProject {
                    status: Some(ProjectStatus::Completed),
                    ..empty_patch()
                },
            )
            .await
            .expect("a client can complete the project");
        assert_eq!(completed.project.status, ProjectStatus::Completed);
        let archived = s
            .update_project(
                client,
                project.id,
                UpdateProject {
                    status: Some(ProjectStatus::Archived),
                    ..empty_patch()
                },
            )
            .await
            .expect("a client can archive the project");
        assert_eq!(archived.project.status, ProjectStatus::Archived);
    }

    #[tokio::test]
    async fn the_role_table_governs_every_use_case() {
        struct Expected {
            create_project: &'static str,
            list_projects: &'static str,
            get_project: &'static str,
            update_project: &'static str,
            create_milestone: &'static str,
            list_milestones: &'static str,
            update_milestone: &'static str,
            create_update: &'static str,
            list_updates: &'static str,
            attach_media: &'static str,
            download_media: &'static str,
            reorder_milestones: &'static str,
            delete_media: &'static str,
        }

        let all = |verdict: &'static str| Expected {
            create_project: verdict,
            list_projects: verdict,
            get_project: verdict,
            update_project: verdict,
            create_milestone: verdict,
            list_milestones: verdict,
            update_milestone: verdict,
            create_update: verdict,
            list_updates: verdict,
            attach_media: verdict,
            download_media: verdict,
            reorder_milestones: verdict,
            delete_media: verdict,
        };
        let reads = "ok";
        let developer = Expected {
            create_project: "forbidden",
            ..all("ok")
        };
        let client = Expected {
            create_project: "forbidden",
            list_projects: reads,
            get_project: reads,
            update_project: "ok",
            create_milestone: "forbidden",
            list_milestones: reads,
            update_milestone: "forbidden",
            create_update: "forbidden",
            list_updates: reads,
            attach_media: "forbidden",
            download_media: reads,
            reorder_milestones: "forbidden",
            delete_media: "forbidden",
        };

        let cases = [
            (Role::WorkspaceAdmin, all("ok"), "a workspace owner"),
            (Role::Developer, developer, "a project developer"),
            (Role::Client, client, "a project client"),
            (
                Role::PropertyManager,
                all("forbidden"),
                "a property manager",
            ),
            (Role::Tenant, all("forbidden"), "a tenant"),
            (Role::Developer, all("not_found"), "a non-member"),
        ];

        for (role, expected, label) in cases {
            let world = world();
            let project = seed_project(&world, ProjectStatus::InProgress).await;
            let milestone = seed_milestone(&world, project.id, "Foundation").await;
            let update =
                seed_update(&world, project.id, Some(milestone.id), "Week 1", Utc::now()).await;
            let media = world
                .service
                .attach_media(world.developer, project.id, update.id, png_upload())
                .await
                .expect("the developer uploads a photo");
            let caller = if label == "a non-member" {
                UserId(Uuid::new_v4())
            } else {
                member(&world, role)
            };
            let s = &world.service;

            assert_eq!(
                code(
                    s.create_project(caller, world.workspace, create_project())
                        .await
                ),
                expected.create_project,
                "{label}: create_project"
            );
            assert_eq!(
                code(s.list_projects(caller, world.workspace).await),
                expected.list_projects,
                "{label}: list_projects"
            );
            assert_eq!(
                code(s.get_project(caller, project.id).await),
                expected.get_project,
                "{label}: get_project"
            );
            assert_eq!(
                code(s.update_project(caller, project.id, empty_patch()).await),
                expected.update_project,
                "{label}: update_project"
            );
            assert_eq!(
                code(
                    s.create_milestone(caller, project.id, create_milestone())
                        .await
                ),
                expected.create_milestone,
                "{label}: create_milestone"
            );
            assert_eq!(
                code(s.list_milestones(caller, project.id).await),
                expected.list_milestones,
                "{label}: list_milestones"
            );
            assert_eq!(
                code(
                    s.update_milestone(caller, project.id, milestone.id, empty_milestone_patch())
                        .await
                ),
                expected.update_milestone,
                "{label}: update_milestone"
            );
            assert_eq!(
                code(
                    s.create_progress_update(caller, project.id, create_update())
                        .await
                ),
                expected.create_update,
                "{label}: create_update"
            );
            assert_eq!(
                code(
                    s.list_progress_updates(caller, project.id, None, None, None)
                        .await
                ),
                expected.list_updates,
                "{label}: list_updates"
            );
            assert_eq!(
                code(
                    s.attach_media(caller, project.id, update.id, png_upload())
                        .await
                ),
                expected.attach_media,
                "{label}: attach_media"
            );
            assert_eq!(
                code(s.download_media(caller, media.id).await),
                expected.download_media,
                "{label}: download_media"
            );
            // The developer's create call above may have added a milestone, so the
            // order is whatever the project holds now.
            let order: Vec<MilestoneId> = s
                .list_milestones(world.developer, project.id)
                .await
                .expect("the developer lists")
                .into_iter()
                .map(|m| m.id)
                .collect();
            assert_eq!(
                code(s.reorder_milestones(caller, project.id, order).await),
                expected.reorder_milestones,
                "{label}: reorder_milestones"
            );
            assert_eq!(
                code(s.delete_media(caller, media.id).await),
                expected.delete_media,
                "{label}: delete_media"
            );
        }

        let world = world();
        let project = seed_project(&world, ProjectStatus::InProgress).await;
        let outsider = UserId(Uuid::new_v4());
        for (label, result) in [
            (
                "get",
                world
                    .service
                    .get_project(outsider, project.id)
                    .await
                    .map(|_| ()),
            ),
            (
                "list",
                world
                    .service
                    .list_projects(outsider, world.workspace)
                    .await
                    .map(|_| ()),
            ),
        ] {
            assert_eq!(
                message(result),
                "workspace not found",
                "{label} hides the workspace"
            );
        }
        assert_eq!(
            message(
                world
                    .service
                    .download_media(outsider, MediaAttachmentId(Uuid::new_v4()))
                    .await
            ),
            "attachment not found",
            "an unknown attachment is missing before any workspace is known"
        );
        assert_eq!(
            message(
                world
                    .service
                    .get_project(world.developer, ProjectId(Uuid::new_v4()))
                    .await
            ),
            "project not found"
        );
        assert_eq!(
            message(
                world
                    .service
                    .create_project(outsider, world.workspace, create_project())
                    .await
            ),
            "workspace not found",
            "a workspace the caller is not in is not found"
        );
    }

    #[tokio::test]
    async fn a_client_can_create_and_edit_but_reporting_writes_are_refused_before_validation() {
        let world = world();
        let project = seed_project(&world, ProjectStatus::InProgress).await;
        let milestone = seed_milestone(&world, project.id, "Foundation").await;
        let update = seed_update(&world, project.id, None, "Week 1", Utc::now()).await;
        let media = world
            .service
            .attach_media(world.developer, project.id, update.id, png_upload())
            .await
            .expect("a file to try to delete");
        let client = member(&world, Role::Client);
        world
            .access
            .grant(world.workspace, client, Role::WorkspaceAdmin);
        let s = &world.service;

        let mut bad_project = create_project();
        bad_project.name = " ".into();
        assert_eq!(
            message(s.create_project(client, world.workspace, bad_project).await),
            "name must be 1 to 120 characters",
            "a client is authorized for project creation, so validation runs"
        );
        let mut bad_project_patch = empty_patch();
        bad_project_patch.name = Some(String::new());
        let error = s
            .update_project(client, project.id, bad_project_patch)
            .await
            .expect_err("an invalid project update is refused");
        assert_eq!(
            error.parts(),
            (
                400,
                "bad_request",
                "name must be 1 to 120 characters".into()
            )
        );

        let mut bad_milestone = create_milestone();
        bad_milestone.title = " ".into();
        let mut bad_milestone_patch = empty_milestone_patch();
        bad_milestone_patch.title = Some(String::new());
        let mut bad_update = create_update();
        bad_update.title = " ".into();
        let bad_upload = upload("fake.png", "image/png", b"<html>");

        let cases: [(&str, Result<(), AppError>); 6] = [
            (
                "create milestone",
                s.create_milestone(client, project.id, bad_milestone)
                    .await
                    .map(|_| ()),
            ),
            (
                "update milestone",
                s.update_milestone(client, project.id, milestone.id, bad_milestone_patch)
                    .await
                    .map(|_| ()),
            ),
            (
                "create update",
                s.create_progress_update(client, project.id, bad_update)
                    .await
                    .map(|_| ()),
            ),
            (
                "attach media",
                s.attach_media(client, project.id, update.id, bad_upload)
                    .await
                    .map(|_| ()),
            ),
            (
                "reorder",
                s.reorder_milestones(client, project.id, vec![])
                    .await
                    .map(|_| ()),
            ),
            ("delete media", s.delete_media(client, media.id).await),
        ];
        for (label, result) in cases {
            assert_eq!(code(result), "forbidden", "{label}");
        }
        assert_eq!(world.store.snapshot().media.len(), 1, "nothing was deleted");

        let outsider = UserId(Uuid::new_v4());
        let mut bad_project = create_project();
        bad_project.name = " ".into();
        let error = s
            .create_project(outsider, world.workspace, bad_project)
            .await
            .expect_err("a non-member");
        assert_eq!(
            error.parts(),
            (404, "not_found", "workspace not found".into())
        );
    }

    #[tokio::test]
    async fn a_reader_who_is_not_allowed_is_refused_before_the_query_is_checked() {
        let world = world();
        let project = seed_project(&world, ProjectStatus::InProgress).await;
        let manager = member(&world, Role::PropertyManager);
        let tenant = member(&world, Role::Tenant);
        let outsider = UserId(Uuid::new_v4());
        let s = &world.service;

        assert_eq!(
            code(
                s.list_progress_updates(manager, project.id, None, Some(0), None)
                    .await
            ),
            "forbidden"
        );
        assert_eq!(
            code(
                s.list_progress_updates(tenant, project.id, None, None, Some("bad".into()))
                    .await
            ),
            "forbidden"
        );
        assert_eq!(
            code(
                s.list_progress_updates(outsider, project.id, None, Some(0), None)
                    .await
            ),
            "not_found"
        );
        let client = member(&world, Role::Client);
        let error = s
            .list_progress_updates(client, project.id, None, Some(0), None)
            .await
            .expect_err("a client may read, so the query is checked");
        assert_eq!(
            error.parts(),
            (400, "bad_request", "limit must be 1 to 100".into())
        );
    }

    #[tokio::test]
    async fn a_client_owner_creates_a_project_with_the_client_operating_role() {
        let world = world();
        let both = UserId(Uuid::new_v4());
        world
            .access
            .grant(world.workspace, both, Role::WorkspaceAdmin);
        world.access.grant(world.workspace, both, Role::Client);
        let project = world
            .service
            .create_project(both, world.workspace, create_project())
            .await
            .expect("the workspace owner creates a project");
        assert_eq!(project.created_by, both);
    }

    #[tokio::test]
    async fn a_locked_project_takes_no_new_work_until_it_is_reopened() {
        for (locked, complaint) in [
            (ProjectStatus::Completed, "project is completed"),
            (ProjectStatus::Archived, "project is archived"),
        ] {
            let world = world();
            let project = seed_project(&world, ProjectStatus::InProgress).await;
            let milestone = seed_milestone(&world, project.id, "Foundation").await;
            let update = seed_update(&world, project.id, None, "Week 1", Utc::now()).await;
            lock(&world, project.id, locked).await;
            let s = &world.service;

            assert_eq!(
                message(
                    s.create_milestone(world.developer, project.id, create_milestone())
                        .await
                ),
                complaint
            );
            assert_eq!(
                message(
                    s.update_milestone(
                        world.developer,
                        project.id,
                        milestone.id,
                        empty_milestone_patch()
                    )
                    .await
                ),
                complaint
            );
            assert_eq!(
                message(
                    s.create_progress_update(world.developer, project.id, create_update())
                        .await
                ),
                complaint
            );
            assert_eq!(
                message(
                    s.attach_media(world.developer, project.id, update.id, png_upload())
                        .await
                ),
                complaint
            );

            let mut patch = empty_patch();
            patch.name = Some("Renamed".into());
            assert_eq!(
                message(s.update_project(world.developer, project.id, patch).await),
                complaint
            );
            let mut patch = empty_patch();
            patch.status = Some(ProjectStatus::InProgress);
            patch.location = Some(None);
            assert_eq!(
                message(s.update_project(world.developer, project.id, patch).await),
                complaint,
                "a reopen and an edit go in two requests"
            );

            assert_eq!(
                s.list_milestones(world.developer, project.id)
                    .await
                    .expect("reads stay open")
                    .len(),
                1
            );
            assert_eq!(
                s.list_progress_updates(world.developer, project.id, None, None, None)
                    .await
                    .expect("the feed stays open")
                    .items
                    .len(),
                1
            );

            let reopened = s
                .update_project(
                    world.developer,
                    project.id,
                    UpdateProject {
                        status: Some(ProjectStatus::InProgress),
                        ..empty_patch()
                    },
                )
                .await
                .expect("the explicit transition reopens it");
            assert_eq!(reopened.project.status, ProjectStatus::InProgress);
            assert_eq!(
                code(
                    s.create_milestone(world.developer, project.id, create_milestone())
                        .await
                ),
                "ok",
                "open again"
            );
        }
    }

    #[tokio::test]
    async fn milestones_take_the_next_position_unless_one_is_given() {
        let world = world();
        let project = seed_project(&world, ProjectStatus::Planning).await;
        let s = &world.service;
        let first = s
            .create_milestone(world.developer, project.id, create_milestone())
            .await
            .expect("first");
        let second = s
            .create_milestone(world.developer, project.id, create_milestone())
            .await
            .expect("second");
        let third = s
            .create_milestone(
                world.developer,
                project.id,
                CreateMilestone {
                    sequence_order: Some(1),
                    ..create_milestone()
                },
            )
            .await
            .expect("third, placed first");
        assert_eq!(
            (
                first.sequence_order,
                second.sequence_order,
                third.sequence_order
            ),
            (1, 2, 1)
        );
        assert_eq!(
            (first.status, first.completed_at),
            (MilestoneStatus::NotStarted, None)
        );

        let ordered = s
            .list_milestones(world.developer, project.id)
            .await
            .expect("ordered");
        let ids: Vec<MilestoneId> = ordered.iter().map(|m| m.id).collect();
        assert_eq!(
            ids,
            vec![first.id, third.id, second.id],
            "by position, then age"
        );

        for (request, complaint) in [
            (
                CreateMilestone {
                    sequence_order: Some(0),
                    ..create_milestone()
                },
                "sequence_order must be 1 or more",
            ),
            (
                CreateMilestone {
                    allocated_budget: Some(-5),
                    ..create_milestone()
                },
                "allocated_budget must be zero or more",
            ),
            (
                CreateMilestone {
                    title: " ".into(),
                    ..create_milestone()
                },
                "title must be 1 to 120 characters",
            ),
        ] {
            let error = s
                .create_milestone(world.developer, project.id, request)
                .await
                .expect_err(complaint);
            assert_eq!(error.parts(), (400, "bad_request", complaint.into()));
        }
        assert_eq!(
            world.store.snapshot().milestones.len(),
            3,
            "nothing refused was stored"
        );
    }

    #[tokio::test]
    async fn completing_a_milestone_stamps_the_time_and_reopening_clears_it() {
        let world = world();
        let project = seed_project(&world, ProjectStatus::InProgress).await;
        let milestone = seed_milestone(&world, project.id, "Foundation").await;
        let s = &world.service;
        let complete = || UpdateMilestone {
            status: Some(MilestoneStatus::Completed),
            ..empty_milestone_patch()
        };

        let done = s
            .update_milestone(world.developer, project.id, milestone.id, complete())
            .await
            .expect("complete");
        assert_eq!(done.status, MilestoneStatus::Completed);
        let stamped = done.completed_at.expect("stamped");
        assert!(stamped >= milestone.created_at);

        let again = s
            .update_milestone(world.developer, project.id, milestone.id, complete())
            .await
            .expect("complete again");
        assert_eq!(again.completed_at, Some(stamped), "the first stamp stays");

        let patched = s
            .update_project(
                world.developer,
                project.id,
                UpdateProject {
                    status: Some(ProjectStatus::OnHold),
                    ..empty_patch()
                },
            )
            .await
            .expect("a status change");
        assert_eq!(
            (patched.milestones_total, patched.milestones_completed),
            (1, 1),
            "the response keeps the counts"
        );

        let summary = s
            .get_project(world.developer, project.id)
            .await
            .expect("summary");
        assert_eq!(
            (summary.milestones_total, summary.milestones_completed),
            (1, 1)
        );
        let listed = s
            .list_projects(world.developer, world.workspace)
            .await
            .expect("list");
        assert_eq!(
            (listed[0].milestones_total, listed[0].milestones_completed),
            (1, 1)
        );

        let reopened = s
            .update_milestone(
                world.developer,
                project.id,
                milestone.id,
                UpdateMilestone {
                    status: Some(MilestoneStatus::InProgress),
                    allocated_budget: Some(Some(50_000_000)),
                    target_date: Some(Some(date(6))),
                    ..empty_milestone_patch()
                },
            )
            .await
            .expect("reopen with a budget");
        assert_eq!(
            (reopened.status, reopened.completed_at),
            (MilestoneStatus::InProgress, None)
        );
        assert_eq!(
            reopened.allocated_budget,
            Some(Money::new(50_000_000, ngn())),
            "the project's currency"
        );
        assert_eq!(reopened.target_date, Some(date(6)));
        assert_eq!(reopened.title, "Foundation", "untouched fields stay");

        let cleared = s
            .update_milestone(
                world.developer,
                project.id,
                milestone.id,
                UpdateMilestone {
                    allocated_budget: Some(None),
                    target_date: Some(None),
                    ..empty_milestone_patch()
                },
            )
            .await
            .expect("clear");
        assert_eq!(
            (cleared.allocated_budget, cleared.target_date),
            (None, None)
        );
        assert_eq!(cleared.status, MilestoneStatus::InProgress);

        let error = s
            .update_milestone(
                world.developer,
                project.id,
                milestone.id,
                UpdateMilestone {
                    allocated_budget: Some(Some(-1)),
                    ..empty_milestone_patch()
                },
            )
            .await
            .expect_err("a negative budget");
        assert_eq!(
            error.parts(),
            (
                400,
                "bad_request",
                "allocated_budget must be zero or more".into()
            )
        );
    }

    #[tokio::test]
    async fn the_project_currency_is_immutable_and_supported_only() {
        let world = world();
        let project = seed_project(&world, ProjectStatus::Planning).await;
        let s = &world.service;
        let usd: Currency = "USD".parse().expect("a currency");

        let mut patch = empty_patch();
        patch.currency = Some(usd.clone());
        let error = s
            .update_project(world.developer, project.id, patch)
            .await
            .expect_err("currency is immutable");
        assert_eq!(
            error.parts(),
            (
                400,
                "bad_request",
                "currency cannot be changed after the project is created".into()
            )
        );
        let mut same = empty_patch();
        same.currency = Some(project.planned_budget.currency.clone());
        s.update_project(world.developer, project.id, same)
            .await
            .expect("sending the current currency is a no-op");

        let mut created = create_project();
        created.planned_budget = Money::new(100, "XAF".parse().expect("a currency"));
        let error = s
            .create_project(world.developer, world.workspace, created)
            .await
            .expect_err("unsupported currency");
        assert!(
            error.parts().2.contains("currency must be one of"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn an_update_keeps_its_place_and_its_milestone_in_this_project() {
        let world = world();
        let project = seed_project(&world, ProjectStatus::InProgress).await;
        let other = seed_project(&world, ProjectStatus::InProgress).await;
        let milestone = seed_milestone(&world, project.id, "Foundation").await;
        let foreign = seed_milestone(&world, other.id, "Theirs").await;
        let s = &world.service;
        let now = Utc::now();

        let mut request = create_update();
        request.milestone_id = Some(foreign.id);
        assert_eq!(
            message(
                s.create_progress_update(world.developer, project.id, request)
                    .await
            ),
            "milestone not found"
        );
        assert_eq!(
            message(
                s.update_milestone(
                    world.developer,
                    project.id,
                    foreign.id,
                    empty_milestone_patch()
                )
                .await
            ),
            "milestone not found"
        );
        assert_eq!(
            message(
                s.list_progress_updates(world.developer, project.id, Some(foreign.id), None, None)
                    .await
            ),
            "milestone not found"
        );
        assert_eq!(
            message(
                s.update_milestone(
                    world.developer,
                    project.id,
                    MilestoneId(Uuid::new_v4()),
                    empty_milestone_patch()
                )
                .await
            ),
            "milestone not found"
        );

        let mut request = create_update();
        request.recorded_at = Some(now + Duration::minutes(5));
        assert_eq!(
            message(
                s.create_progress_update(world.developer, project.id, request)
                    .await
            ),
            "recorded_at must not be in the future"
        );
        let mut request = create_update();
        request.body = "  ".into();
        assert_eq!(
            message(
                s.create_progress_update(world.developer, project.id, request)
                    .await
            ),
            "body must be 1 to 10000 characters"
        );
        let mut request = create_update();
        request.title = "".into();
        assert_eq!(
            message(
                s.create_progress_update(world.developer, project.id, request)
                    .await
            ),
            "title must be 1 to 160 characters"
        );

        let stamped = s
            .create_progress_update(world.developer, project.id, create_update())
            .await
            .expect("now")
            .update;
        assert!(
            stamped.recorded_at <= Utc::now() && stamped.recorded_at >= now,
            "{}",
            stamped.recorded_at
        );
        assert_eq!(stamped.author_user_id, world.developer);
        assert_eq!(stamped.milestone_id, None);
        let linked = s
            .create_progress_update(
                world.developer,
                project.id,
                CreateProgressUpdate {
                    milestone_id: Some(milestone.id),
                    recorded_at: Some(now - Duration::days(2)),
                    ..create_update()
                },
            )
            .await
            .expect("backdated")
            .update;
        assert_eq!(linked.milestone_id, Some(milestone.id));
        assert_eq!(
            linked.recorded_at,
            micros(now - Duration::days(2)),
            "a site visit can be backdated"
        );
        assert_eq!(world.store.snapshot().updates.len(), 2);
    }

    #[tokio::test]
    async fn the_feed_is_newest_first_filtered_and_paged_by_cursor() {
        let world = world();
        let project = seed_project(&world, ProjectStatus::InProgress).await;
        let foundation = seed_milestone(&world, project.id, "Foundation").await;
        let framing = seed_milestone(&world, project.id, "Framing").await;
        let t0 = Utc::now() - Duration::days(10);

        let a = seed_update(
            &world,
            project.id,
            Some(foundation.id),
            "a",
            t0 + Duration::days(1),
        )
        .await;
        let b = seed_update(
            &world,
            project.id,
            Some(framing.id),
            "b",
            t0 + Duration::days(2),
        )
        .await;
        let c = seed_update(
            &world,
            project.id,
            Some(foundation.id),
            "c",
            t0 + Duration::days(3),
        )
        .await;
        let d = seed_update(
            &world,
            project.id,
            Some(framing.id),
            "d",
            t0 + Duration::days(3),
        )
        .await;
        let e = seed_update(
            &world,
            project.id,
            Some(foundation.id),
            "e",
            t0 + Duration::days(4),
        )
        .await;
        let s = &world.service;

        let page = s
            .list_progress_updates(world.developer, project.id, None, None, None)
            .await
            .expect("the feed");
        let ids: Vec<ProgressUpdateId> = page.items.iter().map(|i| i.update.id).collect();
        assert_eq!(page.next_cursor, None);
        // c and d share a recorded_at, so the larger id sorts first.
        let (tie_first, tie_second) = if c.id.0 > d.id.0 {
            (c.id, d.id)
        } else {
            (d.id, c.id)
        };
        assert_eq!(
            ids,
            vec![e.id, tie_first, tie_second, b.id, a.id],
            "newest first, a tie on recorded_at breaks on the id, descending"
        );
        assert!(page.items.iter().all(|item| item.media.is_empty()));

        let page = s
            .list_progress_updates(world.developer, project.id, None, Some(2), None)
            .await
            .expect("page one");
        let ids: Vec<ProgressUpdateId> = page.items.iter().map(|i| i.update.id).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[0], e.id);
        let cursor = page.next_cursor.clone().expect("more pages");
        let page = s
            .list_progress_updates(
                world.developer,
                project.id,
                None,
                Some(2),
                Some(cursor.clone()),
            )
            .await
            .expect("page two");
        let ids: Vec<ProgressUpdateId> = page.items.iter().map(|i| i.update.id).collect();
        assert_eq!(ids.len(), 2);
        let next = page.next_cursor.clone().expect("one more");
        assert_ne!(next, cursor, "the cursor moves");
        let page = s
            .list_progress_updates(world.developer, project.id, None, Some(2), Some(next))
            .await
            .expect("page three");
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].update.id, a.id);
        assert_eq!(page.next_cursor, None, "the last page");

        let page = s
            .list_progress_updates(world.developer, project.id, None, Some(5), None)
            .await
            .expect("exactly one page");
        assert_eq!(
            page.next_cursor, None,
            "five rows fill the page and nothing follows"
        );

        let page = s
            .list_progress_updates(world.developer, project.id, Some(foundation.id), None, None)
            .await
            .expect("filtered");
        let ids: Vec<ProgressUpdateId> = page.items.iter().map(|i| i.update.id).collect();
        assert_eq!(ids, vec![e.id, c.id, a.id]);

        for (limit, cursor, complaint) in [
            (Some(0), None, "limit must be 1 to 100"),
            (Some(101), None, "limit must be 1 to 100"),
            (
                None,
                Some("not-a-cursor".into()),
                "cursor must be one the feed issued",
            ),
        ] {
            let error = s
                .list_progress_updates(world.developer, project.id, None, limit, cursor)
                .await
                .expect_err(complaint);
            assert_eq!(error.parts(), (400, "bad_request", complaint.into()));
        }
    }

    #[tokio::test]
    async fn media_is_validated_stored_with_its_update_and_served_again() {
        let world = world();
        let project = seed_project(&world, ProjectStatus::InProgress).await;
        let update = seed_update(&world, project.id, None, "Week 1", Utc::now()).await;
        let s = &world.service;

        let stored = s
            .attach_media(world.developer, project.id, update.id, png_upload())
            .await
            .expect("upload");
        assert_eq!(stored.progress_update_id, update.id);
        assert_eq!(stored.file_name, "site.png");
        assert_eq!(stored.content_type, "image/png");
        assert_eq!(stored.file_size_bytes, png().len() as i64);
        assert_eq!(
            stored.storage_key,
            stored.id.0.to_string(),
            "the key is the id, never the name"
        );
        assert_eq!(
            world.storage.0.lock().unwrap().get(&stored.storage_key),
            Some(&png()),
            "the bytes are in the storage"
        );

        let page = s
            .list_progress_updates(world.developer, project.id, None, None, None)
            .await
            .expect("feed");
        assert_eq!(page.items[0].media.len(), 1);
        assert_eq!(page.items[0].media[0].id, stored.id);

        let download = s
            .download_media(world.developer, stored.id)
            .await
            .expect("download");
        assert_eq!(download.bytes, png());
        assert_eq!(download.attachment.file_name, "site.png");

        for (file, complaint) in [
            (
                MediaUpload {
                    file_name: "fake.png".into(),
                    content_type: "image/png".into(),
                    bytes: b"<html>".to_vec(),
                },
                "file must be the bytes of image/png",
            ),
            (
                MediaUpload {
                    file_name: "site.svg".into(),
                    content_type: "image/svg+xml".into(),
                    bytes: b"<svg/>".to_vec(),
                },
                "content_type must be one of image/jpeg, image/png, image/webp, application/pdf",
            ),
            (
                MediaUpload {
                    file_name: "empty.jpg".into(),
                    content_type: "image/jpeg".into(),
                    bytes: Vec::new(),
                },
                "file must not be empty",
            ),
        ] {
            let error = s
                .attach_media(world.developer, project.id, update.id, file)
                .await
                .expect_err(complaint);
            assert_eq!(error.parts(), (400, "bad_request", complaint.into()));
        }
        let big = png()[..1]
            .iter()
            .copied()
            .chain(std::iter::repeat_n(0, MAX_FILE_SIZE_BYTES))
            .collect();
        let error = s
            .attach_media(
                world.developer,
                project.id,
                update.id,
                MediaUpload {
                    file_name: "big.png".into(),
                    content_type: "image/png".into(),
                    bytes: big,
                },
            )
            .await
            .expect_err("too large");
        assert_eq!(
            error.parts(),
            (413, "payload_too_large", "file is above 10 MiB".into())
        );
        assert_eq!(
            world.store.snapshot().media.len(),
            1,
            "nothing else was stored"
        );
        assert_eq!(
            world.storage.0.lock().unwrap().len(),
            1,
            "nothing else was written"
        );

        let error = s
            .attach_media(
                world.developer,
                project.id,
                ProgressUpdateId(Uuid::new_v4()),
                png_upload(),
            )
            .await
            .expect_err("an unknown update");
        assert_eq!(
            error.parts(),
            (404, "not_found", "progress update not found".into())
        );
        let other = seed_project(&world, ProjectStatus::InProgress).await;
        let theirs = seed_update(&world, other.id, None, "Theirs", Utc::now()).await;
        let error = s
            .attach_media(world.developer, project.id, theirs.id, png_upload())
            .await
            .expect_err("an update of another project");
        assert_eq!(
            error.parts(),
            (404, "not_found", "progress update not found".into())
        );

        let error = s
            .download_media(world.developer, MediaAttachmentId(Uuid::new_v4()))
            .await
            .expect_err("unknown");
        assert_eq!(
            error.parts(),
            (404, "not_found", "attachment not found".into())
        );
    }

    #[tokio::test]
    async fn a_failed_storage_write_leaves_no_attachment_row() {
        let store = InMemory::default();
        let access = TestAccess::default();
        let workspace = WorkspaceId(Uuid::new_v4());
        let developer = UserId(Uuid::new_v4());
        access.grant(workspace, developer, Role::WorkspaceAdmin);
        let service = ProjectsService::new(
            Arc::new(store.clone()),
            Arc::new(access.clone()),
            Arc::new(BrokenStorage),
        );
        let project = service
            .create_project(developer, workspace, create_project())
            .await
            .expect("create");
        let update = service
            .create_progress_update(developer, project.id, create_update())
            .await
            .expect("update");

        let error = service
            .attach_media(developer, project.id, update.update.id, png_upload())
            .await
            .expect_err("the storage is broken");
        assert_eq!(
            error.parts(),
            (500, "internal_error", "internal server error".into()),
            "{error}"
        );
        assert!(store.snapshot().media.is_empty(), "the row rolled back");
    }

    #[tokio::test]
    async fn update_project_changes_only_the_given_fields_and_keeps_the_dates_in_order() {
        let world = world();
        let project = seed_project(&world, ProjectStatus::Planning).await;
        let s = &world.service;

        let untouched = s
            .update_project(world.developer, project.id, empty_patch())
            .await
            .expect("a no-op");
        assert_eq!(untouched.project.name, project.name);
        assert_eq!(untouched.project.status, ProjectStatus::Planning);

        let mut patch = empty_patch();
        patch.name = Some("  Lekki Villas  ".into());
        patch.description = Some("Two duplexes".into());
        let changed = s
            .update_project(world.developer, project.id, patch)
            .await
            .expect("rename");
        assert_eq!(changed.project.name, "Lekki Villas");
        assert_eq!(changed.project.description, "Two duplexes");
        assert_eq!(changed.project.location, project.location, "untouched");
        assert_eq!(
            changed.project.planned_budget, project.planned_budget,
            "untouched"
        );
        assert_eq!(changed.project.created_at, project.created_at);
        assert!(changed.project.updated_at >= project.updated_at);

        let mut patch = empty_patch();
        patch.location = Some(None);
        assert_eq!(
            s.update_project(world.developer, project.id, patch)
                .await
                .expect("clear")
                .project
                .location,
            None
        );
        let mut patch = empty_patch();
        patch.location = Some(Some("  ".into()));
        assert_eq!(
            s.update_project(world.developer, project.id, patch)
                .await
                .expect("blank clears")
                .project
                .location,
            None
        );
        let mut patch = empty_patch();
        patch.location = Some(Some("Ikoyi".into()));
        assert_eq!(
            s.update_project(world.developer, project.id, patch)
                .await
                .expect("set")
                .project
                .location
                .as_deref(),
            Some("Ikoyi")
        );

        let mut patch = empty_patch();
        patch.start_date = Some(date(12) + Duration::days(1));
        let error = s
            .update_project(world.developer, project.id, patch)
            .await
            .expect_err("after the target");
        assert_eq!(
            error.parts(),
            (
                400,
                "bad_request",
                "target_completion_date must be on or after start_date".into()
            )
        );
        let mut patch = empty_patch();
        patch.target_completion_date = Some(date(1));
        patch.start_date = Some(date(1));
        assert_eq!(
            code(s.update_project(world.developer, project.id, patch).await),
            "ok",
            "the same day"
        );
        let mut patch = empty_patch();
        patch.name = Some(String::new());
        assert_eq!(
            message(s.update_project(world.developer, project.id, patch).await),
            "name must be 1 to 120 characters"
        );
        let mut patch = empty_patch();
        patch.planned_budget = Some(-1);
        assert_eq!(
            message(s.update_project(world.developer, project.id, patch).await),
            "planned_budget must be zero or more"
        );
        let mut patch = empty_patch();
        patch.status = Some(ProjectStatus::OnHold);
        assert_eq!(
            s.update_project(world.developer, project.id, patch)
                .await
                .expect("status")
                .project
                .status,
            ProjectStatus::OnHold
        );
    }

    #[tokio::test]
    async fn a_projects_list_and_detail_carry_the_milestone_progress() {
        let world = world();
        let first = seed_project(&world, ProjectStatus::InProgress).await;
        let second = seed_project(&world, ProjectStatus::InProgress).await;
        for title in ["A", "B", "C"] {
            seed_milestone(&world, first.id, title).await;
        }
        let b = seed_milestone(&world, second.id, "B").await;
        world
            .service
            .update_milestone(
                world.developer,
                second.id,
                b.id,
                UpdateMilestone {
                    status: Some(MilestoneStatus::Completed),
                    ..empty_milestone_patch()
                },
            )
            .await
            .expect("complete");

        let listed = world
            .service
            .list_projects(world.developer, world.workspace)
            .await
            .expect("list");
        let by_id = |id: ProjectId| listed.iter().find(|p| p.project.id == id).expect("listed");
        assert_eq!(listed.len(), 2);
        assert_eq!(
            (
                by_id(first.id).milestones_total,
                by_id(first.id).milestones_completed
            ),
            (3, 0)
        );
        assert_eq!(
            (
                by_id(second.id).milestones_total,
                by_id(second.id).milestones_completed
            ),
            (1, 1)
        );
        assert_eq!(by_id(first.id).project.name, "Lekki Villa");

        let detail = world
            .service
            .get_project(world.developer, second.id)
            .await
            .expect("detail");
        assert_eq!(
            (detail.milestones_total, detail.milestones_completed),
            (1, 1)
        );
        assert_eq!(detail.project.id, second.id);

        let empty = world
            .service
            .list_projects(member(&world, Role::Client), WorkspaceId(Uuid::new_v4()))
            .await;
        assert_eq!(
            code(empty),
            "not_found",
            "a workspace nobody is in is not found"
        );
    }

    fn nothing_was_stored(store: &InMemory, storage: &MemoryStorage, context: &str) {
        let data = store.snapshot();
        assert!(data.updates.is_empty(), "{context}: an update was stored");
        assert!(data.media.is_empty(), "{context}: an attachment was stored");
        assert!(
            objects(storage).is_empty(),
            "{context}: an object was written"
        );
    }

    #[tokio::test]
    async fn an_update_is_created_with_its_files_in_one_unit_of_work() {
        let fresh = world();
        let world = world();
        let project = seed_project(&world, ProjectStatus::InProgress).await;
        let s = &world.service;

        let created = s
            .create_progress_update(
                world.developer,
                project.id,
                CreateProgressUpdate {
                    title: "Week 5".into(),
                    body: "Ring beam poured.".into(),
                    files: vec![
                        upload("site.png", "image/png", &png()),
                        upload("plan.pdf", "application/pdf", b"%PDF-1.7 plan"),
                    ],
                    ..create_update()
                },
            )
            .await
            .expect("created with its files");
        assert_eq!(created.update.title, "Week 5");
        assert_eq!(created.media.len(), 2);
        assert_eq!(
            created
                .media
                .iter()
                .map(|m| m.file_name.as_str())
                .collect::<Vec<_>>(),
            ["site.png", "plan.pdf"]
        );
        assert!(
            created
                .media
                .iter()
                .all(|m| m.progress_update_id == created.update.id)
        );
        let keys: Vec<String> = created
            .media
            .iter()
            .map(|m| m.storage_key.clone())
            .collect();
        assert_eq!(
            keys,
            created
                .media
                .iter()
                .map(|m| m.id.0.to_string())
                .collect::<Vec<_>>(),
            "the key is the id, never the name"
        );
        let mut stored_keys = keys.clone();
        stored_keys.sort();
        assert_eq!(
            objects(&world.storage),
            stored_keys,
            "every object is stored"
        );
        assert_eq!(world.store.snapshot().media.len(), 2);
        let page = s
            .list_progress_updates(world.developer, project.id, None, None, None)
            .await
            .expect("the feed");
        assert_eq!(page.items[0].media.len(), 2);

        // A request with one bad file is refused whole: no update, no row, no object.
        let fresh_project = seed_project(&fresh, ProjectStatus::InProgress).await;
        let mut too_big = png();
        too_big.resize(MAX_FILE_SIZE_BYTES + 1, 0);
        let cases: Vec<(Vec<MediaUpload>, u16, &str)> = vec![
            (
                vec![
                    upload("site.png", "image/png", &png()),
                    upload("fake.png", "image/png", b"<html>"),
                ],
                400,
                "file must be the bytes of image/png",
            ),
            (
                vec![upload("x.svg", "image/svg+xml", b"<svg/>")],
                400,
                "content_type must be one of image/jpeg, image/png, image/webp, application/pdf",
            ),
            (
                vec![upload("big.png", "image/png", &too_big)],
                413,
                "file is above 10 MiB",
            ),
            (
                (0..=MAX_FILES_PER_UPDATE)
                    .map(|_| upload("site.png", "image/png", &png()))
                    .collect(),
                400,
                "files must be at most 5",
            ),
        ];
        for (index, (files, status, message)) in cases.into_iter().enumerate() {
            let error = fresh
                .service
                .create_progress_update(
                    fresh.developer,
                    fresh_project.id,
                    CreateProgressUpdate {
                        files,
                        ..create_update()
                    },
                )
                .await
                .expect_err("refused");
            assert_eq!(
                error.parts(),
                (status, error.parts().1, message.into()),
                "case {index}: {error}"
            );
            nothing_was_stored(&fresh.store, &fresh.storage, &format!("case {index}"));
        }

        // A storage that stops at the second file leaves nothing: the first object goes again.
        let store = InMemory::default();
        let access = TestAccess::default();
        let storage = FlakyStorage::default();
        let workspace = WorkspaceId(Uuid::new_v4());
        let developer = UserId(Uuid::new_v4());
        access.grant(workspace, developer, Role::WorkspaceAdmin);
        let service = ProjectsService::new(
            Arc::new(store.clone()),
            Arc::new(access),
            Arc::new(storage.clone()),
        );
        let project = service
            .create_project(developer, workspace, create_project())
            .await
            .expect("create");
        let error = service
            .create_progress_update(
                developer,
                project.id,
                CreateProgressUpdate {
                    files: vec![
                        upload("a.png", "image/png", &png()),
                        upload("b.png", "image/png", &png()),
                    ],
                    ..create_update()
                },
            )
            .await
            .expect_err("the storage stopped");
        assert_eq!(error.parts().0, 500, "{error}");
        assert!(
            store.snapshot().updates.is_empty(),
            "the update rolled back"
        );
        assert!(store.snapshot().media.is_empty(), "the rows rolled back");
        assert!(
            objects(&storage.inner).is_empty(),
            "the first object was removed again: {:?}",
            objects(&storage.inner)
        );
    }

    #[tokio::test]
    async fn milestones_take_a_new_order_as_one_list() {
        let world = world();
        let project = seed_project(&world, ProjectStatus::InProgress).await;
        let a = seed_milestone(&world, project.id, "A").await;
        let b = seed_milestone(&world, project.id, "B").await;
        let c = seed_milestone(&world, project.id, "C").await;
        let s = &world.service;

        for (label, order) in [
            ("one left out", vec![a.id, b.id]),
            ("a duplicate", vec![a.id, a.id, c.id]),
            (
                "a milestone of another project",
                vec![a.id, b.id, MilestoneId(Uuid::new_v4())],
            ),
        ] {
            let error = s
                .reorder_milestones(world.developer, project.id, order)
                .await
                .expect_err(label);
            assert_eq!(
                error.parts(),
                (
                    400,
                    "bad_request",
                    "milestone_ids must be every milestone of the project, once".into()
                ),
                "{label}"
            );
        }
        let listed = s
            .list_milestones(world.developer, project.id)
            .await
            .expect("unchanged");
        assert_eq!(listed[0].id, a.id, "a refused order changes nothing");

        let reordered = s
            .reorder_milestones(world.developer, project.id, vec![c.id, a.id, b.id])
            .await
            .expect("reorder");
        let ids: Vec<MilestoneId> = reordered.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec![c.id, a.id, b.id]);
        assert_eq!(
            reordered
                .iter()
                .map(|m| m.sequence_order)
                .collect::<Vec<_>>(),
            [1, 2, 3]
        );
        let listed = s
            .list_milestones(world.developer, project.id)
            .await
            .expect("ordered");
        assert_eq!(
            listed.iter().map(|m| m.id).collect::<Vec<_>>(),
            vec![c.id, a.id, b.id]
        );
        let fourth = s
            .create_milestone(world.developer, project.id, create_milestone())
            .await
            .expect("a new milestone");
        assert_eq!(
            fourth.sequence_order, 4,
            "after the last position of the new order"
        );
        assert_eq!(c.title, "C", "a reorder moves, it does not edit");

        lock(&world, project.id, ProjectStatus::Archived).await;
        let error = s
            .reorder_milestones(
                world.developer,
                project.id,
                vec![c.id, a.id, b.id, fourth.id],
            )
            .await
            .expect_err("archived");
        assert_eq!(
            error.parts(),
            (409, "conflict", "project is archived".into())
        );
    }

    #[tokio::test]
    async fn an_attachment_is_deleted_with_its_file() {
        let world = world();
        let project = seed_project(&world, ProjectStatus::InProgress).await;
        let update = seed_update(&world, project.id, None, "Week 1", Utc::now()).await;
        let stored = world
            .service
            .attach_media(world.developer, project.id, update.id, png_upload())
            .await
            .expect("upload");
        let s = &world.service;

        let error = s
            .delete_media(world.developer, MediaAttachmentId(Uuid::new_v4()))
            .await
            .expect_err("unknown");
        assert_eq!(
            error.parts(),
            (404, "not_found", "attachment not found".into())
        );

        lock(&world, project.id, ProjectStatus::Completed).await;
        let error = s
            .delete_media(world.developer, stored.id)
            .await
            .expect_err("a completed project is read-only");
        assert_eq!(
            error.parts(),
            (409, "conflict", "project is completed".into())
        );
        assert_eq!(world.store.snapshot().media.len(), 1, "still there");

        s.update_project(
            world.developer,
            project.id,
            UpdateProject {
                status: Some(ProjectStatus::InProgress),
                ..empty_patch()
            },
        )
        .await
        .expect("reopen");
        s.delete_media(world.developer, stored.id)
            .await
            .expect("delete");
        assert!(world.store.snapshot().media.is_empty(), "the row is gone");
        assert_eq!(
            objects(&world.storage),
            Vec::<String>::new(),
            "the file is gone"
        );
        assert_eq!(world.store.snapshot().updates.len(), 1, "the update stays");
        let error = s
            .download_media(world.developer, stored.id)
            .await
            .expect_err("gone");
        assert_eq!(
            error.parts(),
            (404, "not_found", "attachment not found".into())
        );
        let error = s
            .delete_media(world.developer, stored.id)
            .await
            .expect_err("twice");
        assert_eq!(
            error.parts(),
            (404, "not_found", "attachment not found".into())
        );

        // A file the storage cannot remove stays as an orphan; the row is gone and the caller is not blocked.
        let store = InMemory::default();
        let access = TestAccess::default();
        let storage = IndestructibleStorage::default();
        let workspace = WorkspaceId(Uuid::new_v4());
        let developer = UserId(Uuid::new_v4());
        access.grant(workspace, developer, Role::WorkspaceAdmin);
        let service = ProjectsService::new(
            Arc::new(store.clone()),
            Arc::new(access),
            Arc::new(storage.clone()),
        );
        let project = service
            .create_project(developer, workspace, create_project())
            .await
            .expect("create");
        let update = service
            .create_progress_update(developer, project.id, create_update())
            .await
            .expect("update");
        let stored = service
            .attach_media(developer, project.id, update.update.id, png_upload())
            .await
            .expect("upload");
        service
            .delete_media(developer, stored.id)
            .await
            .expect("the delete succeeds");
        assert!(store.snapshot().media.is_empty(), "the row is gone");
        assert_eq!(
            objects(&storage.0),
            vec![stored.storage_key],
            "the orphan stays in the storage"
        );
    }
}
