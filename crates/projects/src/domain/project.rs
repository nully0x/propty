use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{AppError, Currency, Money, ProjectId, ProjectStatus, UserId, WorkspaceId};

#[derive(Debug, Clone)]
pub struct Project {
    pub id: ProjectId,
    pub workspace_id: WorkspaceId,
    pub name: String,
    pub description: String,
    pub location: Option<String>,
    pub planned_budget: Money,
    pub status: ProjectStatus,
    pub start_date: NaiveDate,
    pub target_completion_date: NaiveDate,
    pub created_by: UserId,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub fn validate_name(raw: &str) -> Result<String, AppError> {
    let name = raw.trim();
    let count = name.chars().count();
    if count == 0 || count > 120 {
        return Err(AppError::validation("name", "1 to 120 characters"));
    }
    Ok(name.to_owned())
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

/// `None` for absent or blank text.
pub fn validate_location(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let location = raw.trim();
    if location.is_empty() {
        return Ok(None);
    }
    if location.chars().count() > 200 {
        return Err(AppError::validation("location", "at most 200 characters"));
    }
    Ok(Some(location.to_owned()))
}

pub fn check_dates(start: NaiveDate, target: NaiveDate) -> Result<(), AppError> {
    if target < start {
        return Err(AppError::validation(
            "target_completion_date",
            "on or after start_date",
        ));
    }
    Ok(())
}

pub fn check_budget(budget: &Money) -> Result<(), AppError> {
    if budget.is_negative() {
        return Err(AppError::validation("planned_budget", "zero or more"));
    }
    Ok(())
}

pub fn check_currency(currency: &Currency) -> Result<(), AppError> {
    if currency.is_supported() {
        Ok(())
    } else {
        Err(AppError::validation(
            "currency",
            &format!("one of {}", Currency::supported_list()),
        ))
    }
}

/// A completed or archived project takes no new work.
pub fn check_open(status: ProjectStatus) -> Result<(), AppError> {
    match status {
        ProjectStatus::Completed => Err(AppError::Conflict("project is completed".into())),
        ProjectStatus::Archived => Err(AppError::Conflict("project is archived".into())),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 1, day).expect("a date")
    }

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

    #[test]
    fn currency_is_limited_to_the_supported_two_decimal_codes() {
        for code in Currency::SUPPORTED {
            assert!(check_currency(&code.parse().unwrap()).is_ok(), "{code}");
        }
        let error = check_currency(&"XAF".parse().unwrap()).unwrap_err();
        assert_eq!(
            error.parts(),
            (
                400,
                "bad_request",
                format!("currency must be one of {}", Currency::supported_list())
            )
        );
    }

    #[test]
    fn name_is_trimmed_and_bounded_by_characters_not_bytes() {
        assert_eq!(
            validate_name("  Lekki Villa ").expect("valid"),
            "Lekki Villa"
        );
        for bad in ["", "   ", "\u{2003}"] {
            let error = validate_name(bad).expect_err("blank");
            assert_eq!(
                error.parts(),
                (
                    400,
                    "bad_request",
                    "name must be 1 to 120 characters".into()
                ),
                "{bad:?}"
            );
        }
        assert!(validate_name(&"a".repeat(120)).is_ok());
        assert!(validate_name(&"a".repeat(121)).is_err());
        assert!(
            validate_name(&"é".repeat(120)).is_ok(),
            "120 characters are 240 bytes"
        );
        assert!(validate_name(&"é".repeat(121)).is_err());
        assert!(
            validate_name(&format!("{} ", "a".repeat(120))).is_ok(),
            "the trim comes first"
        );
    }

    #[test]
    fn description_is_bounded_and_location_is_blank_to_none() {
        assert_eq!(validate_description("  ").expect("valid"), "");
        assert_eq!(
            validate_description(" Ground works ").expect("valid"),
            "Ground works"
        );
        assert!(validate_description(&"a".repeat(2000)).is_ok());
        let error = validate_description(&"a".repeat(2001)).expect_err("too long");
        assert_eq!(
            error.parts(),
            (
                400,
                "bad_request",
                "description must be at most 2000 characters".into()
            )
        );

        assert_eq!(validate_location(None).expect("valid"), None);
        assert_eq!(validate_location(Some("   ")).expect("valid"), None);
        assert_eq!(
            validate_location(Some(" Plot 7, Lekki ")).expect("valid"),
            Some("Plot 7, Lekki".into())
        );
        assert!(validate_location(Some(&"a".repeat(200))).is_ok());
        let error = validate_location(Some(&"a".repeat(201))).expect_err("too long");
        assert_eq!(
            error.parts(),
            (
                400,
                "bad_request",
                "location must be at most 200 characters".into()
            )
        );
    }

    #[test]
    fn target_completion_cannot_precede_the_start() {
        assert_eq!(code(check_dates(date(15), date(15))), (200, "ok".into()));
        assert_eq!(code(check_dates(date(15), date(16))), (200, "ok".into()));
        assert_eq!(
            code(check_dates(date(16), date(15))),
            (
                400,
                "target_completion_date must be on or after start_date".into()
            )
        );
    }

    #[test]
    fn planned_budget_is_zero_or_more() {
        assert_eq!(code(check_budget(&money(0, "NGN"))), (200, "ok".into()));
        assert_eq!(code(check_budget(&money(1, "NGN"))), (200, "ok".into()));
        assert_eq!(
            code(check_budget(&money(-1, "NGN"))),
            (400, "planned_budget must be zero or more".into())
        );
    }

    #[test]
    fn a_completed_or_archived_project_is_closed_to_new_work() {
        for status in [
            ProjectStatus::Planning,
            ProjectStatus::InProgress,
            ProjectStatus::OnHold,
        ] {
            assert_eq!(code(check_open(status)), (200, "ok".into()), "{status:?}");
        }
        assert_eq!(
            code(check_open(ProjectStatus::Completed)),
            (409, "project is completed".into())
        );
        assert_eq!(
            code(check_open(ProjectStatus::Archived)),
            (409, "project is archived".into())
        );
    }
}
