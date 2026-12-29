use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{AppError, MilestoneId, MilestoneStatus, Money, ProjectId};

#[derive(Debug, Clone)]
pub struct Milestone {
    pub id: MilestoneId,
    pub project_id: ProjectId,
    pub title: String,
    pub description: String,
    pub sequence_order: i32,
    pub allocated_budget: Option<Money>,
    pub target_date: Option<NaiveDate>,
    pub status: MilestoneStatus,
    pub completed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub fn validate_title(raw: &str) -> Result<String, AppError> {
    let title = raw.trim();
    let count = title.chars().count();
    if count == 0 || count > 120 {
        return Err(AppError::validation("title", "1 to 120 characters"));
    }
    Ok(title.to_owned())
}

pub fn validate_description(raw: &str) -> Result<String, AppError> {
    let description = raw.trim();
    if description.chars().count() > 2000 {
        return Err(AppError::validation(
            "description",
            "at most 2000 characters",
        ));
    }
    Ok(description.to_owned())
}

pub fn check_sequence_order(order: i32) -> Result<(), AppError> {
    if order < 1 {
        return Err(AppError::validation("sequence_order", "1 or more"));
    }
    Ok(())
}

/// The budget is zero or more and in the project's currency.
pub fn check_allocated_budget(budget: &Money, project: &Money) -> Result<(), AppError> {
    if budget.is_negative() {
        return Err(AppError::validation("allocated_budget", "zero or more"));
    }
    if budget.currency != project.currency {
        return Err(AppError::Validation(format!(
            "allocated_budget must be in {}, the currency of the project",
            project.currency.as_str()
        )));
    }
    Ok(())
}

/// The new order is the whole list: every milestone once, nothing else.
pub fn check_complete_order(
    milestones: &[Milestone],
    order: &[MilestoneId],
) -> Result<(), AppError> {
    let complete = order.len() == milestones.len()
        && milestones
            .iter()
            .all(|milestone| order.iter().filter(|id| **id == milestone.id).count() == 1);
    if !complete {
        return Err(AppError::validation(
            "milestone_ids",
            "every milestone of the project, once",
        ));
    }
    Ok(())
}

/// Moves a milestone to `next` and keeps `completed_at` in step: set when
/// it is completed, cleared when it stops being completed.
pub fn apply_status(milestone: &mut Milestone, next: MilestoneStatus, now: DateTime<Utc>) {
    milestone.status = next;
    match next {
        MilestoneStatus::Completed => {
            if milestone.completed_at.is_none() {
                milestone.completed_at = Some(now);
            }
        }
        _ => milestone.completed_at = None,
    }
    milestone.updated_at = now;
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn money(minor_units: i64, code: &str) -> Money {
        Money::new(minor_units, code.parse().expect("a currency"))
    }

    fn code(result: Result<(), AppError>) -> (u16, String) {
        match result {
            Ok(()) => (200, "ok".into()),
            Err(error) => {
                let (status, _, message) = error.parts();
                (status, message)
            }
        }
    }

    fn milestone(status: MilestoneStatus, completed_at: Option<DateTime<Utc>>) -> Milestone {
        Milestone {
            id: MilestoneId(uuid::Uuid::new_v4()),
            project_id: ProjectId(uuid::Uuid::new_v4()),
            title: "Foundation".into(),
            description: String::new(),
            sequence_order: 1,
            allocated_budget: None,
            target_date: None,
            status,
            completed_at,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn title_and_description_follow_the_project_rules() {
        assert_eq!(
            validate_title("  Foundation ").expect("valid"),
            "Foundation"
        );
        assert!(
            validate_title("")
                .expect_err("blank")
                .parts()
                .2
                .starts_with("title must be 1 to 120 characters")
        );
        assert!(validate_title(&"a".repeat(121)).is_err());
        assert_eq!(validate_description("  ").expect("valid"), "");
        assert!(validate_description(&"a".repeat(2001)).is_err());
        assert!(
            validate_description(&"a".repeat(2001))
                .expect_err("too long")
                .parts()
                .2
                .starts_with("description must be at most 2000 characters")
        );
    }

    #[test]
    fn sequence_order_is_one_or_more() {
        assert_eq!(code(check_sequence_order(1)), (200, "ok".into()));
        assert_eq!(code(check_sequence_order(i32::MAX)), (200, "ok".into()));
        for order in [0, -1, i32::MIN] {
            assert_eq!(
                code(check_sequence_order(order)),
                (400, "sequence_order must be 1 or more".into()),
                "{order}"
            );
        }
    }

    #[test]
    fn allocated_budget_is_zero_or_more_in_the_project_currency() {
        let project = money(0, "NGN");
        assert_eq!(
            code(check_allocated_budget(&money(0, "NGN"), &project)),
            (200, "ok".into())
        );
        assert_eq!(
            code(check_allocated_budget(&money(-1, "NGN"), &project)),
            (400, "allocated_budget must be zero or more".into())
        );
        let (status, message) = code(check_allocated_budget(&money(5, "USD"), &project));
        assert_eq!(status, 400, "{message}");
        assert_eq!(
            message,
            "allocated_budget must be in NGN, the currency of the project"
        );
    }

    #[test]
    fn a_new_order_lists_every_milestone_once_and_nothing_else() {
        let one = milestone(MilestoneStatus::NotStarted, None);
        let mut two = one.clone();
        two.id = MilestoneId(uuid::Uuid::new_v4());
        let mut three = one.clone();
        three.id = MilestoneId(uuid::Uuid::new_v4());
        let all = [one.clone(), two.clone(), three.clone()];

        check_complete_order(&all, &[three.id, one.id, two.id]).expect("a full new order");
        check_complete_order(&all, &[one.id, two.id, three.id]).expect("the same order");
        check_complete_order(&[], &[]).expect("nothing to order");

        let complaint = "milestone_ids must be every milestone of the project, once";
        for (label, order) in [
            ("one left out", vec![one.id, two.id]),
            ("a duplicate", vec![one.id, one.id, three.id]),
            (
                "a milestone of another project",
                vec![one.id, two.id, MilestoneId(uuid::Uuid::new_v4())],
            ),
            (
                "one left out and one duplicated",
                vec![one.id, one.id, two.id, three.id],
            ),
            ("empty for a project with milestones", vec![]),
        ] {
            let error = check_complete_order(&all, &order).expect_err(label);
            assert_eq!(
                error.parts(),
                (400, "bad_request", complaint.into()),
                "{label}: {error}"
            );
        }
    }

    #[test]
    fn completing_stamps_the_time_once_and_leaving_clears_it() {
        let t0 = Utc::now();
        let t1 = t0 + Duration::hours(1);
        let t2 = t0 + Duration::hours(2);

        let mut m = milestone(MilestoneStatus::NotStarted, None);
        apply_status(&mut m, MilestoneStatus::InProgress, t0);
        assert_eq!(
            (m.status, m.completed_at),
            (MilestoneStatus::InProgress, None)
        );

        apply_status(&mut m, MilestoneStatus::Completed, t1);
        assert_eq!(
            (m.status, m.completed_at),
            (MilestoneStatus::Completed, Some(t1))
        );

        apply_status(&mut m, MilestoneStatus::Completed, t2);
        assert_eq!(
            m.completed_at,
            Some(t1),
            "a second completion keeps the first stamp"
        );

        apply_status(&mut m, MilestoneStatus::InProgress, t2);
        assert_eq!(
            (m.status, m.completed_at),
            (MilestoneStatus::InProgress, None)
        );
        assert!(m.updated_at >= t0);
    }
}
