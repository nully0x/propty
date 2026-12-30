use std::collections::HashMap;

use chrono::{DateTime, Utc};
use propty_core::{AppError, Currency, MilestoneId, Money, ProjectStatus, TransactionStatus};

use crate::domain::{Transaction, TransactionEvent};

#[derive(Debug, Clone, PartialEq)]
pub struct BudgetSummary {
    pub currency: Currency,
    pub planned_budget: Money,
    pub verified_paid: Money,
    pub pending_amount: Money,
    pub disputed_amount: Money,
    pub remaining_budget: Money,
    pub percent_funded: f64,
    pub verified_count: usize,
    pub pending_count: usize,
    pub disputed_count: usize,
    pub voided_count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MilestoneBudgetBreakdown {
    pub milestone_id: MilestoneId,
    pub title: String,
    pub sequence_order: i32,
    pub allocated_budget: Option<Money>,
    pub verified_paid: Money,
    pub pending_amount: Money,
    pub disputed_amount: Money,
    pub remaining_budget: Option<Money>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectBudget {
    pub summary: BudgetSummary,
    pub milestones: Vec<MilestoneBudgetBreakdown>,
}

/// The project-side inputs of a rollup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedMilestone {
    pub id: MilestoneId,
    pub title: String,
    pub sequence_order: i32,
    pub allocated_budget: Option<Money>,
}

/// One grouped row of the ledger, already summed by the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerTotal {
    pub milestone_id: Option<MilestoneId>,
    pub status: TransactionStatus,
    pub total: Money,
    pub count: i64,
}

#[derive(Debug, Clone)]
pub struct AuditTransaction {
    pub transaction: Transaction,
    pub events: Vec<TransactionEvent>,
    pub created_by_name: String,
    pub acknowledged_by_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AuditPack {
    pub project_name: String,
    pub project_location: Option<String>,
    pub project_status: ProjectStatus,
    pub generated_at: DateTime<Utc>,
    pub requested_by: String,
    pub summary: BudgetSummary,
    pub milestones: Vec<MilestoneBudgetBreakdown>,
    pub transactions: Vec<AuditTransaction>,
}

fn add(left: &Money, right: &Money) -> Result<Money, AppError> {
    left.checked_add(right)
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("ledger total overflow")))
}

fn sub(left: &Money, right: &Money) -> Result<Money, AppError> {
    left.checked_sub(right)
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("ledger total overflow")))
}

/// The single rollup rule: only VERIFIED reduces remaining budget, while
/// pending and disputed surface separately and voided affects no sum.
pub fn summarize(
    currency: &Currency,
    planned_budget: Money,
    milestones: &[PlannedMilestone],
    totals: &[LedgerTotal],
) -> Result<ProjectBudget, AppError> {
    if &planned_budget.currency != currency {
        return Err(AppError::Conflict(format!(
            "planned budget is in {}, not {}",
            planned_budget.currency.as_str(),
            currency.as_str()
        )));
    }
    let zero = || Money::new(0, currency.clone());
    let mut verified = zero();
    let mut pending = zero();
    let mut disputed = zero();
    let mut verified_count = 0i64;
    let mut pending_count = 0i64;
    let mut disputed_count = 0i64;
    let mut voided_count = 0i64;
    let mut per_milestone: HashMap<MilestoneId, (Money, Money, Money)> = HashMap::new();

    for row in totals {
        if row.total.currency != *currency {
            return Err(AppError::Conflict(format!(
                "transactions in {} do not match the project currency {}",
                row.total.currency.as_str(),
                currency.as_str()
            )));
        }
        if row.count < 0 {
            return Err(AppError::Internal(anyhow::anyhow!(
                "a ledger count cannot be negative"
            )));
        }
        match row.status {
            TransactionStatus::Verified => {
                verified = add(&verified, &row.total)?;
                verified_count += row.count;
            }
            TransactionStatus::Pending => {
                pending = add(&pending, &row.total)?;
                pending_count += row.count;
            }
            TransactionStatus::Disputed => {
                disputed = add(&disputed, &row.total)?;
                disputed_count += row.count;
            }
            TransactionStatus::Voided => {
                voided_count += row.count;
            }
        }
        if row.status != TransactionStatus::Voided
            && let Some(milestone) = row.milestone_id
        {
            let entry = per_milestone
                .entry(milestone)
                .or_insert_with(|| (zero(), zero(), zero()));
            match row.status {
                TransactionStatus::Verified => entry.0 = add(&entry.0, &row.total)?,
                TransactionStatus::Pending => entry.1 = add(&entry.1, &row.total)?,
                TransactionStatus::Disputed => entry.2 = add(&entry.2, &row.total)?,
                TransactionStatus::Voided => {}
            }
        }
    }
    let remaining_budget = sub(&planned_budget, &verified)?;
    let percent_funded = if planned_budget.minor_units <= 0 {
        0.0
    } else {
        (verified.minor_units as f64 / planned_budget.minor_units as f64) * 100.0
    };
    let summary = BudgetSummary {
        currency: currency.clone(),
        planned_budget: planned_budget.clone(),
        verified_paid: verified,
        pending_amount: pending,
        disputed_amount: disputed,
        remaining_budget,
        percent_funded,
        verified_count: usize::try_from(verified_count)
            .map_err(|_| AppError::Internal(anyhow::anyhow!("ledger count overflow")))?,
        pending_count: usize::try_from(pending_count)
            .map_err(|_| AppError::Internal(anyhow::anyhow!("ledger count overflow")))?,
        disputed_count: usize::try_from(disputed_count)
            .map_err(|_| AppError::Internal(anyhow::anyhow!("ledger count overflow")))?,
        voided_count: usize::try_from(voided_count)
            .map_err(|_| AppError::Internal(anyhow::anyhow!("ledger count overflow")))?,
    };

    let mut ordered: Vec<&PlannedMilestone> = milestones.iter().collect();
    ordered.sort_by_key(|milestone| milestone.sequence_order);
    let mut breakdowns = Vec::with_capacity(ordered.len());
    for milestone in ordered {
        if let Some(allocated) = &milestone.allocated_budget
            && allocated.currency != *currency
        {
            return Err(AppError::Conflict(format!(
                "milestone {} is allocated in {}, not {}",
                milestone.title,
                allocated.currency.as_str(),
                currency.as_str()
            )));
        }
        let (verified_paid, pending_amount, disputed_amount) = per_milestone
            .get(&milestone.id)
            .cloned()
            .unwrap_or_else(|| (zero(), zero(), zero()));
        let remaining_budget = milestone
            .allocated_budget
            .as_ref()
            .map(|allocated| sub(allocated, &verified_paid))
            .transpose()?;
        breakdowns.push(MilestoneBudgetBreakdown {
            milestone_id: milestone.id,
            title: milestone.title.clone(),
            sequence_order: milestone.sequence_order,
            allocated_budget: milestone.allocated_budget.clone(),
            verified_paid,
            pending_amount,
            disputed_amount,
            remaining_budget,
        });
    }
    Ok(ProjectBudget {
        summary,
        milestones: breakdowns,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use propty_core::MilestoneId;
    use uuid::Uuid;

    fn ngn(minor_units: i64) -> Money {
        Money::new(minor_units, "NGN".parse().expect("a currency"))
    }

    fn milestone(id: MilestoneId, order: i32, allocated: Option<Money>) -> PlannedMilestone {
        PlannedMilestone {
            id,
            title: format!("Milestone {order}"),
            sequence_order: order,
            allocated_budget: allocated,
        }
    }

    fn total(
        milestone: Option<MilestoneId>,
        status: TransactionStatus,
        minor_units: i64,
        count: i64,
    ) -> LedgerTotal {
        LedgerTotal {
            milestone_id: milestone,
            status,
            total: ngn(minor_units),
            count,
        }
    }

    #[test]
    fn exact_minor_unit_sums_have_no_float_drift() {
        let a = LedgerTotal {
            milestone_id: None,
            status: TransactionStatus::Verified,
            total: Money::new(1, "NGN".parse().expect("currency")),
            count: 1,
        };
        let b = LedgerTotal {
            milestone_id: None,
            status: TransactionStatus::Verified,
            total: Money::new(2, "NGN".parse().expect("currency")),
            count: 1,
        };
        let budget = summarize(
            &"NGN".parse().expect("currency"),
            ngn(10_000_000_000_000_000 / 100),
            &[],
            &[a, b],
        )
        .expect("summary");
        assert_eq!(budget.summary.verified_paid, ngn(3));
        assert_eq!(
            budget.summary.remaining_budget,
            ngn(100_000_000_000_000 - 3)
        );
        assert_eq!(budget.summary.verified_count, 2);
    }

    #[test]
    fn pending_and_disputed_never_enter_verified_or_remaining() {
        let plan = milestone(MilestoneId(Uuid::new_v4()), 1, Some(ngn(500_000)));
        let budget = summarize(
            &"NGN".parse().expect("currency"),
            ngn(1_000_000),
            std::slice::from_ref(&plan),
            &[
                total(Some(plan.id), TransactionStatus::Verified, 300_000, 1),
                total(Some(plan.id), TransactionStatus::Pending, 200_000, 2),
                total(Some(plan.id), TransactionStatus::Disputed, 50_000, 1),
            ],
        )
        .expect("summary");
        assert_eq!(budget.summary.verified_paid, ngn(300_000));
        assert_eq!(budget.summary.pending_amount, ngn(200_000));
        assert_eq!(budget.summary.disputed_amount, ngn(50_000));
        assert_eq!(budget.summary.remaining_budget, ngn(700_000));
        assert_eq!(budget.summary.verified_count, 1);
        assert_eq!(budget.summary.pending_count, 2);
        assert_eq!(budget.summary.disputed_count, 1);
        assert_eq!(budget.summary.voided_count, 0);
        assert_eq!(budget.summary.percent_funded, 30.0);
        let breakdown = &budget.milestones[0];
        assert_eq!(breakdown.verified_paid, ngn(300_000));
        assert_eq!(breakdown.pending_amount, ngn(200_000));
        assert_eq!(breakdown.disputed_amount, ngn(50_000));
        assert_eq!(breakdown.remaining_budget, Some(ngn(200_000)));
    }

    #[test]
    fn voided_is_excluded_from_sums_but_counted() {
        let plan = milestone(MilestoneId(Uuid::new_v4()), 1, Some(ngn(100_000)));
        let budget = summarize(
            &"NGN".parse().expect("currency"),
            ngn(100_000),
            std::slice::from_ref(&plan),
            &[
                total(Some(plan.id), TransactionStatus::Verified, 10_000, 1),
                total(Some(plan.id), TransactionStatus::Voided, 90_000, 3),
                total(None, TransactionStatus::Voided, 5_000, 1),
            ],
        )
        .expect("summary");
        assert_eq!(budget.summary.verified_paid, ngn(10_000));
        assert_eq!(budget.summary.remaining_budget, ngn(90_000));
        assert_eq!(budget.summary.pending_amount, ngn(0));
        assert_eq!(budget.summary.disputed_amount, ngn(0));
        assert_eq!(budget.summary.voided_count, 4);
        assert_eq!(budget.milestones[0].verified_paid, ngn(10_000));
        assert_eq!(budget.milestones[0].pending_amount, ngn(0));
        assert_eq!(budget.milestones[0].remaining_budget, Some(ngn(90_000)));
    }

    #[test]
    fn zero_budget_division_is_safe_and_overrun_is_negative() {
        let currency: Currency = "NGN".parse().expect("currency");
        let budget = summarize(&currency, ngn(0), &[], &[]).expect("zero budget");
        assert_eq!(budget.summary.percent_funded, 0.0);
        assert_eq!(budget.summary.remaining_budget, ngn(0));

        let budget = summarize(
            &currency,
            ngn(100),
            &[],
            &[total(None, TransactionStatus::Verified, 150, 1)],
        )
        .expect("overrun");
        assert_eq!(budget.summary.remaining_budget, ngn(-50));
        assert_eq!(budget.summary.percent_funded, 150.0);
        let budget = summarize(
            &currency,
            ngn(100),
            &[],
            &[total(None, TransactionStatus::Verified, 100, 1)],
        )
        .expect("full");
        assert_eq!(budget.summary.percent_funded, 100.0);
    }

    #[test]
    fn a_currency_mismatch_is_rejected_with_conflict() {
        let currency: Currency = "NGN".parse().expect("currency");
        let mut usd_row = total(None, TransactionStatus::Pending, 100, 1);
        usd_row.total = Money::new(100, "USD".parse().expect("currency"));
        let error = summarize(&currency, ngn(1_000), &[], &[usd_row]).expect_err("mixed");
        assert_eq!(error.parts().0, 409, "{error}");
        assert!(error.parts().2.contains("USD"), "{error}");
        assert!(error.parts().2.contains("NGN"), "{error}");

        let bad_milestone = milestone(
            MilestoneId(Uuid::new_v4()),
            1,
            Some(Money::new(10, "USD".parse().expect("currency"))),
        );
        let error = summarize(&currency, ngn(1_000), &[bad_milestone], &[])
            .expect_err("milestone currency");
        assert_eq!(error.parts().0, 409, "{error}");
    }

    #[test]
    fn milestones_are_ordered_and_unallocated_has_no_remaining() {
        let currency: Currency = "NGN".parse().expect("currency");
        let third = milestone(MilestoneId(Uuid::new_v4()), 3, Some(ngn(300_000)));
        let first = milestone(MilestoneId(Uuid::new_v4()), 1, None);
        let second = milestone(MilestoneId(Uuid::new_v4()), 2, Some(ngn(100_000)));
        let budget = summarize(
            &currency,
            ngn(500_000),
            &[third.clone(), first.clone(), second.clone()],
            &[
                total(Some(first.id), TransactionStatus::Pending, 40_000, 1),
                total(Some(second.id), TransactionStatus::Verified, 120_000, 1),
                total(None, TransactionStatus::Verified, 10_000, 1),
            ],
        )
        .expect("summary");
        let ids: Vec<MilestoneId> = budget.milestones.iter().map(|m| m.milestone_id).collect();
        assert_eq!(ids, vec![first.id, second.id, third.id]);
        assert_eq!(budget.milestones[0].allocated_budget, None);
        assert_eq!(budget.milestones[0].remaining_budget, None);
        assert_eq!(budget.milestones[0].pending_amount, ngn(40_000));
        assert_eq!(budget.milestones[1].remaining_budget, Some(ngn(-20_000)));
        assert_eq!(budget.milestones[2].verified_paid, ngn(0));
        assert_eq!(
            budget.summary.verified_paid,
            ngn(130_000),
            "unassigned counts overall"
        );
        assert_eq!(budget.summary.remaining_budget, ngn(370_000));
    }
}
