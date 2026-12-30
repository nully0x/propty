pub mod csv_exporter;
pub mod pdf_exporter;

use async_trait::async_trait;
use propty_core::AppError;

use crate::domain::AuditPack;
use crate::ports::outbound::{AuditExportPort, AuditFormat, ExportedAudit};

pub struct AuditExporter;

#[async_trait]
impl AuditExportPort for AuditExporter {
    async fn export(
        &self,
        format: AuditFormat,
        pack: &AuditPack,
    ) -> Result<ExportedAudit, AppError> {
        Ok(match format {
            AuditFormat::Csv => csv_exporter::render(pack),
            AuditFormat::Pdf => pdf_exporter::render(pack),
        })
    }
}

pub(crate) fn filename(pack: &AuditPack, extension: &str) -> String {
    let slug = slug_for(&pack.project_name);
    let date = pack.generated_at.format("%Y-%m-%d");
    format!("propty-audit-{slug}-{date}.{extension}")
}

fn slug_for(name: &str) -> String {
    let groups: Vec<String> = name
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|group| !group.is_empty())
        .map(str::to_owned)
        .collect();
    if groups.is_empty() {
        return "project".into();
    }
    let slug: String = groups.join("-").chars().take(40).collect();
    slug.trim_end_matches('-').to_owned()
}

#[cfg(test)]
pub(crate) fn sample_pack() -> crate::domain::AuditPack {
    use chrono::{NaiveDate, Utc};
    use propty_core::{
        Currency, LedgerScopeType, MilestoneId, Money, ProjectStatus, Role, ScopeId,
        TransactionDirection, TransactionId, TransactionStatus, UserId, WorkspaceId,
    };
    use uuid::Uuid;

    use crate::domain::{
        AuditPack, AuditTransaction, BudgetSummary, MilestoneBudgetBreakdown, Transaction,
        TransactionEvent, TransactionEventType,
    };

    let currency: Currency = "NGN".parse().expect("currency");
    let money = |minor| Money::new(minor, currency.clone());
    let now = Utc::now();
    let transaction = Transaction {
        id: TransactionId(Uuid::new_v4()),
        workspace_id: WorkspaceId(Uuid::new_v4()),
        scope_type: LedgerScopeType::Project,
        scope_id: ScopeId(Uuid::new_v4()),
        milestone_id: Some(MilestoneId(Uuid::new_v4())),
        amount: money(65_000_000),
        direction: TransactionDirection::PaymentIn,
        payment_reference: "BANK-REF-2".into(),
        description: "First, \"corrected\" transfer".into(),
        paid_at: NaiveDate::from_ymd_opt(2026, 3, 2).expect("date"),
        proof: None,
        status: TransactionStatus::Verified,
        created_by_user_id: UserId(Uuid::new_v4()),
        created_by_role: Role::Client,
        acknowledged_by_user_id: Some(UserId(Uuid::new_v4())),
        acknowledged_by_role: Some(Role::Developer),
        acknowledged_at: Some(now),
        dispute_reason: None,
        created_at: now,
        updated_at: now,
    };
    let milestone_id = transaction.milestone_id.expect("milestone");
    let transaction_id = transaction.id;
    let event = |kind| TransactionEvent {
        id: propty_core::TransactionEventId(Uuid::new_v4()),
        transaction_id,
        event_type: kind,
        actor_user_id: UserId(Uuid::new_v4()),
        actor_role: Role::Client,
        note: None,
        created_at: now,
    };
    AuditPack {
        project_name: "Lekki Villa".into(),
        project_location: Some("Plot 7, Lekki".into()),
        project_status: ProjectStatus::InProgress,
        generated_at: now,
        requested_by: "E2E Developer".into(),
        summary: BudgetSummary {
            currency: currency.clone(),
            planned_budget: money(100_000_000),
            verified_paid: money(65_000_000),
            pending_amount: money(0),
            disputed_amount: money(0),
            remaining_budget: money(35_000_000),
            percent_funded: 65.0,
            verified_count: 1,
            pending_count: 0,
            disputed_count: 0,
            voided_count: 0,
        },
        milestones: vec![MilestoneBudgetBreakdown {
            milestone_id,
            title: "Foundation".into(),
            sequence_order: 1,
            allocated_budget: Some(money(50_000_000)),
            verified_paid: money(65_000_000),
            pending_amount: money(0),
            disputed_amount: money(0),
            remaining_budget: Some(money(-15_000_000)),
        }],
        transactions: vec![AuditTransaction {
            transaction,
            events: vec![
                event(TransactionEventType::Created),
                event(TransactionEventType::Verified),
            ],
            created_by_name: "E2E Client".into(),
            acknowledged_by_name: Some("E2E Developer".into()),
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_name_becomes_a_short_slug() {
        assert_eq!(slug_for("Lekki Villa!"), "lekki-villa");
        assert_eq!(slug_for("  ---  "), "project");
        assert_eq!(slug_for(&"a".repeat(80)), "a".repeat(40));
    }
}
