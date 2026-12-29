use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use propty_core::{
    AppError, MediaAttachmentId, MilestoneId, MilestoneStatus, ProgressUpdateId, ProjectId,
    WorkspaceId,
};

use crate::domain::*;
use crate::ports::*;

#[derive(Clone, Default)]
pub struct Data {
    pub projects: Vec<Project>,
    pub milestones: Vec<Milestone>,
    pub updates: Vec<ProgressUpdate>,
    pub media: Vec<MediaAttachment>,
}

/// A snapshot per transaction: `commit` writes it back, a drop discards it.
#[derive(Clone, Default)]
pub struct InMemory(pub Arc<Mutex<Data>>);

impl InMemory {
    pub fn edit(&self, change: impl FnOnce(&mut Data)) {
        change(&mut self.0.lock().unwrap());
    }

    pub fn snapshot(&self) -> Data {
        self.0.lock().unwrap().clone()
    }
}

struct Tx {
    shared: Arc<Mutex<Data>>,
    data: Data,
}

#[async_trait]
impl Transactor for InMemory {
    async fn begin(&self) -> Result<Box<dyn Transaction>, AppError> {
        let data = self.snapshot();
        Ok(Box::new(Tx {
            shared: self.0.clone(),
            data,
        }))
    }
}

#[async_trait]
impl ProjectRepository for Tx {
    async fn create_project(&mut self, project: &Project) -> Result<(), AppError> {
        self.data.projects.push(project.clone());
        Ok(())
    }

    async fn find_project(&mut self, id: ProjectId) -> Result<Option<Project>, AppError> {
        Ok(self.data.projects.iter().find(|p| p.id == id).cloned())
    }

    async fn list_workspace_projects(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<Project>, AppError> {
        Ok(self
            .data
            .projects
            .iter()
            .filter(|p| p.workspace_id == workspace)
            .cloned()
            .collect())
    }

    async fn update_project(&mut self, project: &Project) -> Result<(), AppError> {
        replace(&mut self.data.projects, |p| p.id == project.id, project)
    }

    async fn project_milestone_counts(
        &mut self,
        projects: &[ProjectId],
    ) -> Result<Vec<MilestoneCount>, AppError> {
        let mut counts = Vec::new();
        for project in projects {
            let mine: Vec<&Milestone> = self
                .data
                .milestones
                .iter()
                .filter(|m| m.project_id == *project)
                .collect();
            if mine.is_empty() {
                continue;
            }
            counts.push(MilestoneCount {
                project_id: *project,
                total: mine.len() as i64,
                completed: mine
                    .iter()
                    .filter(|m| m.status == MilestoneStatus::Completed)
                    .count() as i64,
            });
        }
        Ok(counts)
    }
}

#[async_trait]
impl MilestoneRepository for Tx {
    async fn create_milestone(&mut self, milestone: &Milestone) -> Result<(), AppError> {
        self.data.milestones.push(milestone.clone());
        Ok(())
    }

    async fn find_milestone(&mut self, id: MilestoneId) -> Result<Option<Milestone>, AppError> {
        Ok(self.data.milestones.iter().find(|m| m.id == id).cloned())
    }

    async fn list_project_milestones(
        &mut self,
        project: ProjectId,
    ) -> Result<Vec<Milestone>, AppError> {
        let mut milestones: Vec<Milestone> = self
            .data
            .milestones
            .iter()
            .filter(|m| m.project_id == project)
            .cloned()
            .collect();
        milestones.sort_by_key(|m| (m.sequence_order, m.created_at, m.id.0));
        Ok(milestones)
    }

    async fn update_milestone(&mut self, milestone: &Milestone) -> Result<(), AppError> {
        replace(
            &mut self.data.milestones,
            |m| m.id == milestone.id,
            milestone,
        )
    }

    async fn next_sequence_order(&mut self, project: ProjectId) -> Result<i32, AppError> {
        Ok(self
            .data
            .milestones
            .iter()
            .filter(|m| m.project_id == project)
            .map(|m| m.sequence_order)
            .max()
            .unwrap_or(0)
            + 1)
    }

    async fn reorder_milestones(
        &mut self,
        project: ProjectId,
        ordered: &[MilestoneId],
    ) -> Result<(), AppError> {
        for (index, id) in ordered.iter().enumerate() {
            let milestone = self
                .data
                .milestones
                .iter_mut()
                .find(|m| m.id == *id && m.project_id == project)
                .ok_or_else(|| AppError::NotFound("milestone".into()))?;
            milestone.sequence_order = index as i32 + 1;
            milestone.updated_at = chrono::Utc::now();
        }
        Ok(())
    }
}

#[async_trait]
impl UpdateRepository for Tx {
    async fn create_update(&mut self, update: &ProgressUpdate) -> Result<(), AppError> {
        self.data.updates.push(update.clone());
        Ok(())
    }

    async fn find_update(
        &mut self,
        id: ProgressUpdateId,
    ) -> Result<Option<ProgressUpdate>, AppError> {
        Ok(self.data.updates.iter().find(|u| u.id == id).cloned())
    }

    async fn list_project_updates(
        &mut self,
        project: ProjectId,
        query: &UpdateQuery,
    ) -> Result<Vec<ProgressUpdate>, AppError> {
        let mut updates: Vec<ProgressUpdate> = self
            .data
            .updates
            .iter()
            .filter(|u| u.project_id == project)
            .filter(|u| {
                query
                    .milestone_id
                    .is_none_or(|id| u.milestone_id == Some(id))
            })
            .filter(|u| match query.before {
                Some((at, id)) => (u.recorded_at, u.id.0) < (at, id.0),
                None => true,
            })
            .cloned()
            .collect();
        updates.sort_by_key(|u| std::cmp::Reverse((u.recorded_at, u.id.0)));
        updates.truncate(query.limit);
        Ok(updates)
    }
}

#[async_trait]
impl MediaRepository for Tx {
    async fn create_attachment(&mut self, media: &MediaAttachment) -> Result<(), AppError> {
        if self
            .data
            .media
            .iter()
            .any(|m| m.storage_key == media.storage_key)
        {
            return Err(AppError::Conflict(
                "a record with these values already exists".into(),
            ));
        }
        self.data.media.push(media.clone());
        Ok(())
    }

    async fn find_attachment(
        &mut self,
        id: MediaAttachmentId,
    ) -> Result<Option<MediaAttachment>, AppError> {
        Ok(self.data.media.iter().find(|m| m.id == id).cloned())
    }

    async fn attachments_for_updates(
        &mut self,
        updates: &[ProgressUpdateId],
    ) -> Result<Vec<MediaAttachment>, AppError> {
        Ok(self
            .data
            .media
            .iter()
            .filter(|m| updates.contains(&m.progress_update_id))
            .cloned()
            .collect())
    }

    async fn delete_attachment(&mut self, id: MediaAttachmentId) -> Result<(), AppError> {
        let before = self.data.media.len();
        self.data.media.retain(|m| m.id != id);
        if self.data.media.len() == before {
            return Err(AppError::NotFound("attachment".into()));
        }
        Ok(())
    }
}

#[async_trait]
impl Transaction for Tx {
    async fn commit(self: Box<Self>) -> Result<(), AppError> {
        *self.shared.lock().unwrap() = self.data;
        Ok(())
    }
}

fn replace<T: Clone>(
    items: &mut [T],
    matches: impl Fn(&T) -> bool,
    with: &T,
) -> Result<(), AppError> {
    let target = items
        .iter_mut()
        .find(|item| matches(item))
        .ok_or_else(|| AppError::NotFound("record".into()))?;
    *target = with.clone();
    Ok(())
}

/// Files in a map, behind the same port as the disk adapter.
#[derive(Clone, Default)]
pub struct MemoryStorage(pub Arc<Mutex<HashMap<String, Vec<u8>>>>);

#[async_trait]
impl StoragePort for MemoryStorage {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), AppError> {
        self.0
            .lock()
            .unwrap()
            .insert(key.to_owned(), bytes.to_vec());
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, AppError> {
        Ok(self.0.lock().unwrap().get(key).cloned())
    }

    async fn delete(&self, key: &str) -> Result<(), AppError> {
        self.0.lock().unwrap().remove(key);
        Ok(())
    }
}

/// Fails every write, to prove a failed storage write leaves no row.
#[derive(Clone, Default)]
pub struct BrokenStorage;

#[async_trait]
impl StoragePort for BrokenStorage {
    async fn put(&self, key: &str, _bytes: &[u8]) -> Result<(), AppError> {
        Err(AppError::Internal(anyhow::anyhow!(
            "the storage is broken for {key}"
        )))
    }

    async fn get(&self, _key: &str) -> Result<Option<Vec<u8>>, AppError> {
        Ok(None)
    }

    async fn delete(&self, _key: &str) -> Result<(), AppError> {
        Ok(())
    }
}

/// Stores the first file and refuses the second, so a unit of work that
/// stops halfway can be proven to leave nothing behind.
#[derive(Clone, Default)]
pub struct FlakyStorage {
    pub inner: MemoryStorage,
    puts: Arc<AtomicUsize>,
}

#[async_trait]
impl StoragePort for FlakyStorage {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), AppError> {
        if self.puts.fetch_add(1, Ordering::SeqCst) >= 1 {
            return Err(AppError::Internal(anyhow::anyhow!(
                "the storage stopped at {key}"
            )));
        }
        self.inner.put(key, bytes).await
    }

    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, AppError> {
        self.inner.get(key).await
    }

    async fn delete(&self, key: &str) -> Result<(), AppError> {
        self.inner.delete(key).await
    }
}

/// Refuses to delete: the file stays as an orphan and the caller is not blocked.
#[derive(Clone, Default)]
pub struct IndestructibleStorage(pub MemoryStorage);

#[async_trait]
impl StoragePort for IndestructibleStorage {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), AppError> {
        self.0.put(key, bytes).await
    }

    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, AppError> {
        self.0.get(key).await
    }

    async fn delete(&self, key: &str) -> Result<(), AppError> {
        Err(AppError::Internal(anyhow::anyhow!(
            "the storage kept {key}"
        )))
    }
}
