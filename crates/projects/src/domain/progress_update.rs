use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use propty_core::{AppError, MilestoneId, ProgressUpdateId, ProjectId, UserId};
use uuid::Uuid;

pub const DEFAULT_PAGE_SIZE: usize = 20;
pub const MAX_PAGE_SIZE: usize = 100;

#[derive(Debug, Clone)]
pub struct ProgressUpdate {
    pub id: ProgressUpdateId,
    pub project_id: ProjectId,
    pub milestone_id: Option<MilestoneId>,
    pub author_user_id: UserId,
    pub title: String,
    pub body: String,
    pub recorded_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// The rows a page asks for, after the cursor is decoded.
#[derive(Debug, Clone, Copy)]
pub struct UpdateQuery {
    pub milestone_id: Option<MilestoneId>,
    /// The last row of the page before: rows sort after it.
    pub before: Option<(DateTime<Utc>, ProgressUpdateId)>,
    pub limit: usize,
}

pub fn validate_title(raw: &str) -> Result<String, AppError> {
    let title = raw.trim();
    let count = title.chars().count();
    if count == 0 || count > 160 {
        return Err(AppError::validation("title", "1 to 160 characters"));
    }
    Ok(title.to_owned())
}

pub fn validate_body(raw: &str) -> Result<String, AppError> {
    let body = raw.trim();
    let count = body.chars().count();
    if count == 0 || count > 10_000 {
        return Err(AppError::validation("body", "1 to 10000 characters"));
    }
    Ok(body.to_owned())
}

/// A site visit can be backdated, never postdated.
pub fn check_recorded_at(recorded_at: DateTime<Utc>, now: DateTime<Utc>) -> Result<(), AppError> {
    if recorded_at > now {
        return Err(AppError::Validation(
            "recorded_at must not be in the future".into(),
        ));
    }
    Ok(())
}

pub fn check_page_size(limit: usize) -> Result<(), AppError> {
    if !(1..=MAX_PAGE_SIZE).contains(&limit) {
        return Err(AppError::validation("limit", "1 to 100"));
    }
    Ok(())
}

/// Opaque to the client: the sort key of the last row of a page.
pub fn encode_cursor(key: (DateTime<Utc>, ProgressUpdateId)) -> String {
    let mut bytes = [0u8; 24];
    bytes[..8].copy_from_slice(&key.0.timestamp_micros().to_be_bytes());
    bytes[8..].copy_from_slice(key.1.0.as_bytes());
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn decode_cursor(cursor: &str) -> Result<(DateTime<Utc>, ProgressUpdateId), AppError> {
    let invalid = || AppError::validation("cursor", "one the feed issued");
    let bytes = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| invalid())?;
    let bytes: [u8; 24] = bytes.try_into().map_err(|_| invalid())?;
    let (stamp, id) = bytes.split_at(8);
    let micros = i64::from_be_bytes(stamp.try_into().expect("the first eight bytes"));
    let recorded_at = DateTime::from_timestamp_micros(micros).ok_or_else(invalid)?;
    let id = Uuid::from_bytes(id.try_into().expect("the last sixteen bytes"));
    Ok((recorded_at, ProgressUpdateId(id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use uuid::Uuid;

    fn code<T>(result: Result<T, AppError>) -> (u16, String) {
        match result {
            Ok(_) => (200, "ok".into()),
            Err(error) => {
                let (status, _, message) = error.parts();
                (status, message)
            }
        }
    }

    #[test]
    fn title_and_body_are_bounded() {
        assert_eq!(validate_title("  Week 12 ").expect("valid"), "Week 12");
        assert_eq!(
            validate_title(" ").expect_err("blank").parts(),
            (
                400,
                "bad_request",
                "title must be 1 to 160 characters".into()
            )
        );
        assert!(validate_title(&"a".repeat(160)).is_ok());
        assert!(validate_title(&"a".repeat(161)).is_err());

        assert_eq!(
            validate_body("  Poured the slab. ").expect("valid"),
            "Poured the slab."
        );
        assert_eq!(
            validate_body("\n\t").expect_err("blank").parts(),
            (
                400,
                "bad_request",
                "body must be 1 to 10000 characters".into()
            )
        );
        assert!(validate_body(&"a".repeat(10_000)).is_ok());
        assert!(validate_body(&"a".repeat(10_001)).is_err());
    }

    #[test]
    fn recorded_at_may_be_in_the_past_but_not_in_the_future() {
        let now = Utc::now();
        assert_eq!(
            code(check_recorded_at(now - Duration::days(3), now)),
            (200, "ok".into())
        );
        assert_eq!(code(check_recorded_at(now, now)), (200, "ok".into()));
        assert_eq!(
            code(check_recorded_at(now + Duration::seconds(1), now)),
            (400, "recorded_at must not be in the future".into())
        );
    }

    #[test]
    fn page_size_is_one_to_one_hundred() {
        assert_eq!(code(check_page_size(1)), (200, "ok".into()));
        assert_eq!(code(check_page_size(100)), (200, "ok".into()));
        for limit in [0, 101, usize::MAX] {
            assert_eq!(
                code(check_page_size(limit)),
                (400, "limit must be 1 to 100".into()),
                "{limit}"
            );
        }
    }

    #[test]
    fn a_cursor_round_trips_the_sort_key_and_refuses_everything_else() {
        let at = DateTime::from_timestamp_micros(1_767_225_600_123_456).expect("a date");
        let id = ProgressUpdateId(
            Uuid::parse_str("018f3d2a-7c1e-4b1e-9f3a-2b6f1e0c9d11").expect("uuid"),
        );
        let cursor = encode_cursor((at, id));
        assert_eq!(
            decode_cursor(&cursor).expect("round trip"),
            (at, id),
            "{cursor}"
        );
        assert!(
            !cursor.contains("018f3d2a"),
            "opaque means the id is not spelled out: {cursor}"
        );

        for bad in [
            "",
            " ",
            "1767225600123456",
            "1767225600123456:",
            ":018f3d2a-7c1e-4b1e-9f3a-2b6f1e0c9d11",
            "1767225600123456:not-a-uuid",
            "x:018f3d2a-7c1e-4b1e-9f3a-2b6f1e0c9d11",
            "99999999999999999999:018f3d2a-7c1e-4b1e-9f3a-2b6f1e0c9d11",
            "-1:018f3d2a-7c1e-4b1e-9f3a-2b6f1e0c9d11:extra",
            "1:2:3",
            "../../etc/passwd",
            "null",
            "%00",
        ] {
            assert_eq!(
                code(decode_cursor(bad)),
                (400, "cursor must be one the feed issued".into()),
                "{bad:?}"
            );
        }
    }
}
