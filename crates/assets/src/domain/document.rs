use chrono::{DateTime, Duration, NaiveDate, Utc};
use propty_core::{AppError, AssetDocumentId, AssetId, DocumentCategory, UserId};

pub const MAX_FILE_SIZE_BYTES: usize = 25 * 1024 * 1024;
pub const MAX_FILE_NAME_CHARS: usize = 255;
pub const MAX_TITLE_CHARS: usize = 160;
pub const EXPIRY_WARNING_DAYS: i64 = 30;
pub const ALLOWED_CONTENT_TYPES: [&str; 4] =
    ["application/pdf", "image/jpeg", "image/png", "image/webp"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetDocument {
    pub id: AssetDocumentId,
    pub asset_id: AssetId,
    pub title: String,
    pub category: DocumentCategory,
    pub expires_at: Option<NaiveDate>,
    pub visible_to_tenant: bool,
    pub storage_key: String,
    pub file_name: String,
    pub content_type: String,
    pub file_size_bytes: i64,
    pub uploaded_by_user_id: UserId,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub fn validate_title(raw: &str) -> Result<String, AppError> {
    let title = raw.trim();
    let count = title.chars().count();
    if count == 0 || count > MAX_TITLE_CHARS {
        return Err(AppError::validation(
            "title",
            &format!("1 to {MAX_TITLE_CHARS} characters"),
        ));
    }
    Ok(title.to_owned())
}

pub fn sniff_content_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.starts_with(b"%PDF-") {
        return Some("application/pdf");
    }
    None
}

pub fn sanitize_file_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut name: String = base
        .trim()
        .chars()
        .map(|c| if c == '"' || c.is_control() { '_' } else { c })
        .collect();
    let blank = name.is_empty() || name.chars().all(|c| c == '.');
    if blank {
        name = "upload".into();
    }
    name.chars().take(MAX_FILE_NAME_CHARS).collect()
}

pub fn check_document_file(content_type: &str, bytes: &[u8]) -> Result<(), AppError> {
    if bytes.is_empty() {
        return Err(AppError::Validation("file must not be empty".into()));
    }
    if bytes.len() > MAX_FILE_SIZE_BYTES {
        return Err(AppError::PayloadTooLarge("file is above 25 MiB".into()));
    }
    if !ALLOWED_CONTENT_TYPES.contains(&content_type) {
        return Err(AppError::validation(
            "content_type",
            "one of image/jpeg, image/png, image/webp, application/pdf",
        ));
    }
    if sniff_content_type(bytes) != Some(content_type) {
        return Err(AppError::validation(
            "file",
            &format!("the bytes of {content_type}"),
        ));
    }
    Ok(())
}

pub fn expiry_warning(expires_at: Option<NaiveDate>, today: NaiveDate) -> bool {
    expires_at.is_some_and(|date| date <= today + Duration::days(EXPIRY_WARNING_DAYS))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    const PDF: [u8; 8] = *b"%PDF-1.7";

    #[test]
    fn titles_and_file_names_are_safe() {
        assert_eq!(validate_title("  Deed  ").expect("title"), "Deed");
        assert!(validate_title(" ").is_err());
        assert!(validate_title(&"a".repeat(MAX_TITLE_CHARS + 1)).is_err());
        assert_eq!(sanitize_file_name(r"C:\x\a.pdf"), "a.pdf");
        assert_eq!(sanitize_file_name("a\"b\r\n.pdf"), "a_b__.pdf");
        assert_eq!(sanitize_file_name("   "), "upload");
    }

    #[test]
    fn documents_accept_only_allowed_signed_files_up_to_25_mib() {
        check_document_file("application/pdf", &PDF).expect("pdf");
        check_document_file("image/png", &PNG).expect("png");
        assert_eq!(
            check_document_file("text/html", b"<html>")
                .unwrap_err()
                .parts()
                .1,
            "bad_request"
        );
        assert_eq!(
            check_document_file("image/png", &PDF)
                .unwrap_err()
                .parts()
                .1,
            "bad_request"
        );
        assert_eq!(
            check_document_file("application/pdf", &[])
                .unwrap_err()
                .parts()
                .1,
            "bad_request"
        );
        let mut biggest = PNG.to_vec();
        biggest.resize(MAX_FILE_SIZE_BYTES, 0);
        check_document_file("image/png", &biggest).expect("at the limit");
        biggest.push(0);
        assert_eq!(
            check_document_file("image/png", &biggest)
                .unwrap_err()
                .parts()
                .0,
            413
        );
    }

    #[test]
    fn expiry_warning_covers_expired_and_next_30_days() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        assert!(!expiry_warning(None, today));
        assert!(expiry_warning(Some(today - Duration::days(1)), today));
        assert!(expiry_warning(Some(today + Duration::days(30)), today));
        assert!(!expiry_warning(Some(today + Duration::days(31)), today));
    }
}
