use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{AppError, MilestoneId, Money, ProjectId};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{PgTx, db_error, milestone_status, money};
use crate::domain::Milestone;
use crate::ports::outbound::MilestoneRepository;

// The budget's currency is the project's, so every read joins projects.

#[derive(FromRow)]
struct MilestoneRow {
    id: Uuid,
    project_id: Uuid,
    title: String,
    description: String,
    sequence_order: i32,
    allocated_budget_amount: Option<String>,
    target_date: Option<NaiveDate>,
    status: String,
    completed_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    currency: String,
}

impl TryFrom<MilestoneRow> for Milestone {
    type Error = AppError;

    fn try_from(row: MilestoneRow) -> Result<Self, Self::Error> {
        Ok(Milestone {
            id: MilestoneId(row.id),
            project_id: ProjectId(row.project_id),
            title: row.title,
            description: row.description,
            sequence_order: row.sequence_order,
            allocated_budget: row
                .allocated_budget_amount
                .as_deref()
                .map(|amount| money(amount, &row.currency))
                .transpose()?,
            target_date: row.target_date,
            status: milestone_status(&row.status)?,
            completed_at: row.completed_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

fn budget_text(budget: &Money) -> String {
    Money::format_minor_units(budget.minor_units)
}

#[async_trait]
impl MilestoneRepository for PgTx {
    async fn create_milestone(&mut self, milestone: &Milestone) -> Result<(), AppError> {
        sqlx::query(
            "insert into milestones (id, project_id, title, description, sequence_order, allocated_budget_amount, target_date, status, completed_at, created_at, updated_at)
             values ($1, $2, $3, $4, $5, $6::numeric(15,2), $7, $8::milestone_status, $9, $10, $11)",
        )
        .bind(milestone.id.0)
        .bind(milestone.project_id.0)
        .bind(&milestone.title)
        .bind(&milestone.description)
        .bind(milestone.sequence_order)
        .bind(milestone.allocated_budget.as_ref().map(budget_text))
        .bind(milestone.target_date)
        .bind(milestone.status.as_str())
        .bind(milestone.completed_at)
        .bind(milestone.created_at)
        .bind(milestone.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn find_milestone(&mut self, id: MilestoneId) -> Result<Option<Milestone>, AppError> {
        sqlx::query_as::<_, MilestoneRow>(
            "select m.id, m.project_id, m.title, m.description, m.sequence_order, m.allocated_budget_amount::text, m.target_date, m.status::text, m.completed_at, m.created_at, m.updated_at, p.currency from milestones m join projects p on p.id = m.project_id where m.id = $1",
        )
        .bind(id.0)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .map(TryInto::try_into)
        .transpose()
    }

    async fn list_project_milestones(
        &mut self,
        project: ProjectId,
    ) -> Result<Vec<Milestone>, AppError> {
        let rows: Vec<MilestoneRow> = sqlx::query_as(
            "select m.id, m.project_id, m.title, m.description, m.sequence_order, m.allocated_budget_amount::text, m.target_date, m.status::text, m.completed_at, m.created_at, m.updated_at, p.currency from milestones m join projects p on p.id = m.project_id
             where m.project_id = $1 order by m.sequence_order, m.created_at, m.id",
        )
        .bind(project.0)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn update_milestone(&mut self, milestone: &Milestone) -> Result<(), AppError> {
        let result = sqlx::query(
            "update milestones set title = $2, description = $3, sequence_order = $4, allocated_budget_amount = $5::numeric(15,2), target_date = $6, status = $7::milestone_status, completed_at = $8
             where id = $1",
        )
        .bind(milestone.id.0)
        .bind(&milestone.title)
        .bind(&milestone.description)
        .bind(milestone.sequence_order)
        .bind(milestone.allocated_budget.as_ref().map(budget_text))
        .bind(milestone.target_date)
        .bind(milestone.status.as_str())
        .bind(milestone.completed_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if result.rows_affected() == 0 {
            return Err(AppError::NotFound("milestone".into()));
        }
        Ok(())
    }

    async fn next_sequence_order(&mut self, project: ProjectId) -> Result<i32, AppError> {
        let last: i32 = sqlx::query_scalar(
            "select coalesce(max(sequence_order), 0) from milestones where project_id = $1",
        )
        .bind(project.0)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(last.saturating_add(1))
    }

    async fn reorder_milestones(
        &mut self,
        project: ProjectId,
        ordered: &[MilestoneId],
    ) -> Result<(), AppError> {
        let ids: Vec<Uuid> = ordered.iter().map(|id| id.0).collect();
        let positions: Vec<i32> = (1..=ordered.len() as i32).collect();
        // One statement for the whole list: each id gets the position it was given.
        sqlx::query(
            "update milestones m set sequence_order = o.position
             from unnest($1::uuid[], $2::int[]) as o(id, position)
             where m.id = o.id and m.project_id = $3",
        )
        .bind(&ids)
        .bind(&positions)
        .bind(project.0)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(())
    }
}
