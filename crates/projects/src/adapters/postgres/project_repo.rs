use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{AppError, Money, ProjectId, UserId, WorkspaceId};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{PgTx, db_error, money, project_status};
use crate::domain::Project;
use crate::ports::outbound::{MilestoneCount, ProjectRepository};

#[derive(FromRow)]
struct ProjectRow {
    id: Uuid,
    workspace_id: Uuid,
    name: String,
    description: String,
    location: Option<String>,
    planned_budget_amount: String,
    currency: String,
    status: String,
    start_date: NaiveDate,
    target_completion_date: NaiveDate,
    created_by: Uuid,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<ProjectRow> for Project {
    type Error = AppError;

    fn try_from(row: ProjectRow) -> Result<Self, Self::Error> {
        Ok(Project {
            id: ProjectId(row.id),
            workspace_id: WorkspaceId(row.workspace_id),
            name: row.name,
            description: row.description,
            location: row.location,
            planned_budget: money(&row.planned_budget_amount, &row.currency)?,
            status: project_status(&row.status)?,
            start_date: row.start_date,
            target_completion_date: row.target_completion_date,
            created_by: UserId(row.created_by),
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[async_trait]
impl ProjectRepository for PgTx {
    async fn create_project(&mut self, project: &Project) -> Result<(), AppError> {
        sqlx::query(
            "insert into projects (id, workspace_id, name, description, location, planned_budget_amount, currency, status, start_date, target_completion_date, created_by, created_at, updated_at)
             values ($1, $2, $3, $4, $5, $6::numeric(15,2), $7, $8::project_status, $9, $10, $11, $12, $13)",
        )
        .bind(project.id.0)
        .bind(project.workspace_id.0)
        .bind(&project.name)
        .bind(&project.description)
        .bind(project.location.as_deref())
        .bind(Money::format_minor_units(project.planned_budget.minor_units))
        .bind(project.planned_budget.currency.as_str())
        .bind(project.status.as_str())
        .bind(project.start_date)
        .bind(project.target_completion_date)
        .bind(project.created_by.0)
        .bind(project.created_at)
        .bind(project.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn find_project(&mut self, id: ProjectId) -> Result<Option<Project>, AppError> {
        sqlx::query_as::<_, ProjectRow>("select id, workspace_id, name, description, location, planned_budget_amount::text, currency, status::text, start_date, target_completion_date, created_by, created_at, updated_at from projects where id = $1")
            .bind(id.0)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_error)?
            .map(TryInto::try_into)
            .transpose()
    }

    async fn list_workspace_projects(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<Project>, AppError> {
        let rows: Vec<ProjectRow> = sqlx::query_as(
            "select id, workspace_id, name, description, location, planned_budget_amount::text, currency, status::text, start_date, target_completion_date, created_by, created_at, updated_at from projects where workspace_id = $1 order by created_at, name, id",
        )
        .bind(workspace.0)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn update_project(&mut self, project: &Project) -> Result<(), AppError> {
        let result = sqlx::query(
            "update projects set name = $2, description = $3, location = $4, planned_budget_amount = $5::numeric(15,2), currency = $6, status = $7::project_status, start_date = $8, target_completion_date = $9
             where id = $1",
        )
        .bind(project.id.0)
        .bind(&project.name)
        .bind(&project.description)
        .bind(project.location.as_deref())
        .bind(Money::format_minor_units(project.planned_budget.minor_units))
        .bind(project.planned_budget.currency.as_str())
        .bind(project.status.as_str())
        .bind(project.start_date)
        .bind(project.target_completion_date)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if result.rows_affected() == 0 {
            return Err(AppError::NotFound("project".into()));
        }
        Ok(())
    }

    async fn project_milestone_counts(
        &mut self,
        projects: &[ProjectId],
    ) -> Result<Vec<MilestoneCount>, AppError> {
        if projects.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<Uuid> = projects.iter().map(|id| id.0).collect();
        #[derive(FromRow)]
        struct CountRow {
            project_id: Uuid,
            total: i64,
            completed: i64,
        }
        let rows: Vec<CountRow> = sqlx::query_as(
            "select project_id, count(*) as total, count(*) filter (where status = 'completed') as completed
             from milestones where project_id = any($1) group by project_id",
        )
        .bind(&ids)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(rows
            .into_iter()
            .map(|row| MilestoneCount {
                project_id: ProjectId(row.project_id),
                total: row.total,
                completed: row.completed,
            })
            .collect())
    }
}
