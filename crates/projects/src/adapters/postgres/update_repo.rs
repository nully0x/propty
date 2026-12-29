use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{AppError, MilestoneId, ProgressUpdateId, ProjectId, UserId};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{PgTx, db_error};
use crate::domain::{ProgressUpdate, UpdateQuery};
use crate::ports::outbound::UpdateRepository;

#[derive(FromRow)]
struct UpdateRow {
    id: Uuid,
    project_id: Uuid,
    milestone_id: Option<Uuid>,
    author_user_id: Uuid,
    title: String,
    body: String,
    recorded_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<UpdateRow> for ProgressUpdate {
    fn from(row: UpdateRow) -> Self {
        ProgressUpdate {
            id: ProgressUpdateId(row.id),
            project_id: ProjectId(row.project_id),
            milestone_id: row.milestone_id.map(MilestoneId),
            author_user_id: UserId(row.author_user_id),
            title: row.title,
            body: row.body,
            recorded_at: row.recorded_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[async_trait]
impl UpdateRepository for PgTx {
    async fn create_update(&mut self, update: &ProgressUpdate) -> Result<(), AppError> {
        sqlx::query(
            "insert into progress_updates (id, project_id, milestone_id, author_user_id, title, body, recorded_at, created_at, updated_at)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(update.id.0)
        .bind(update.project_id.0)
        .bind(update.milestone_id.map(|id| id.0))
        .bind(update.author_user_id.0)
        .bind(&update.title)
        .bind(&update.body)
        .bind(update.recorded_at)
        .bind(update.created_at)
        .bind(update.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn find_update(
        &mut self,
        id: ProgressUpdateId,
    ) -> Result<Option<ProgressUpdate>, AppError> {
        Ok(sqlx::query_as::<_, UpdateRow>(
            "select id, project_id, milestone_id, author_user_id, title, body, recorded_at, created_at, updated_at from progress_updates where id = $1",
        )
        .bind(id.0)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .map(ProgressUpdate::from))
    }

    async fn list_project_updates(
        &mut self,
        project: ProjectId,
        query: &UpdateQuery,
    ) -> Result<Vec<ProgressUpdate>, AppError> {
        // Keyset paging: the rows that sort after the cursor row, in the
        // feed's own order, so a backdated update never shifts a page.
        let rows: Vec<UpdateRow> = sqlx::query_as(
            "select id, project_id, milestone_id, author_user_id, title, body, recorded_at, created_at, updated_at from progress_updates
             where project_id = $1
               and ($2::uuid is null or milestone_id = $2)
               and ($3::timestamptz is null or (recorded_at, id) < ($3, $4::uuid))
             order by recorded_at desc, id desc
             limit $5",
        )
        .bind(project.0)
        .bind(query.milestone_id.map(|id| id.0))
        .bind(query.before.map(|key| key.0))
        .bind(query.before.map(|key| key.1.0))
        .bind(query.limit as i64)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(rows.into_iter().map(ProgressUpdate::from).collect())
    }
}
