use chrono::{DateTime, Utc};
use propty_core::{AppError, MediaAttachmentId, ProgressUpdateId};

pub const MAX_FILE_SIZE_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_FILE_NAME_CHARS: usize = 255;
/// Files that one request may store with the update it creates.
pub const MAX_FILES_PER_UPDATE: usize = 5;

/// The types a download may carry, each with a signature the bytes must
/// start with.
pub const ALLOWED_CONTENT_TYPES: [&str; 4] =
    ["image/jpeg", "image/png", "image/webp", "application/pdf"];

#[derive(Debug, Clone)]
pub struct MediaAttachment {
    pub id: MediaAttachmentId,
    pub progress_update_id: ProgressUpdateId,
    pub storage_key: String,
    pub file_name: String,
    pub content_type: String,
    pub file_size_bytes: i64,
    pub created_at: DateTime<Utc>,
}

/// The content type the first bytes announce, or `None` when they announce
/// none of the allowed types.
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

/// One request that creates an update carries at most `MAX_FILES_PER_UPDATE`.
pub fn check_file_count(count: usize) -> Result<(), AppError> {
    if count > MAX_FILES_PER_UPDATE {
        return Err(AppError::validation("files", "at most 5"));
    }
    Ok(())
}

/// A file name to show and to keep: the base name, without control
/// characters, within the length limit.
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

/// The declared type must be allowed, the bytes must carry its signature,
/// and the size must be 1 to `MAX_FILE_SIZE_BYTES`. The size is checked
/// first, so an oversized body is named as such whatever else is wrong.
pub fn check_media(content_type: &str, bytes: &[u8]) -> Result<(), AppError> {
    if bytes.is_empty() {
        return Err(AppError::Validation("file must not be empty".into()));
    }
    if bytes.len() > MAX_FILE_SIZE_BYTES {
        return Err(AppError::PayloadTooLarge("file is above 10 MiB".into()));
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

#[cfg(test)]
mod tests {
    use super::*;

    const JPEG: [u8; 4] = [0xFF, 0xD8, 0xFF, 0xE0];
    const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    const WEBP: [u8; 12] = [
        b'R', b'I', b'F', b'F', 0x10, 0x00, 0x00, 0x00, b'W', b'E', b'B', b'P',
    ];
    const PDF: [u8; 8] = *b"%PDF-1.7";

    fn code(result: Result<(), AppError>) -> (u16, String) {
        match result {
            Ok(()) => (200, "ok".into()),
            Err(error) => {
                let (status, code, _) = error.parts();
                (status, code.to_owned())
            }
        }
    }

    #[test]
    fn the_signature_names_the_type() {
        assert_eq!(sniff_content_type(&JPEG), Some("image/jpeg"));
        assert_eq!(sniff_content_type(&PNG), Some("image/png"));
        assert_eq!(sniff_content_type(&WEBP), Some("image/webp"));
        assert_eq!(sniff_content_type(&PDF), Some("application/pdf"));
        assert_eq!(
            sniff_content_type(&[JPEG.as_slice(), b"rest"].concat()),
            Some("image/jpeg")
        );
        assert_eq!(
            sniff_content_type(&[0xFF, 0xD8]),
            None,
            "a cut-off signature"
        );
        assert_eq!(sniff_content_type(&[]), None);
        assert_eq!(sniff_content_type(b"<html>"), None);
        assert_eq!(
            sniff_content_type(b"GIF89a"),
            None,
            "allowed later, not now"
        );
        assert_eq!(sniff_content_type(&[0xFF; 64]), None);
    }

    #[test]
    fn media_passes_only_with_an_allowed_type_its_signature_and_a_size_in_range() {
        let ok = |kind: &str, bytes: &[u8]| code(check_media(kind, bytes));

        assert_eq!(ok("image/jpeg", &JPEG), (200, "ok".into()));
        assert_eq!(ok("image/png", &PNG), (200, "ok".into()));
        assert_eq!(ok("image/webp", &WEBP), (200, "ok".into()));
        assert_eq!(ok("application/pdf", &PDF), (200, "ok".into()));
        assert_eq!(
            ok("IMAGE/JPEG", &JPEG),
            (400, "bad_request".into()),
            "case matters"
        );
        assert_eq!(
            ok("image/jpeg ", &JPEG),
            (400, "bad_request".into()),
            "no trimming"
        );
        assert_eq!(ok("image/svg+xml", b"<svg/>"), (400, "bad_request".into()));
        assert_eq!(ok("text/html", b"<html>"), (400, "bad_request".into()));
        assert_eq!(
            ok("application/octet-stream", &JPEG),
            (400, "bad_request".into())
        );
        assert_eq!(ok("", &JPEG), (400, "bad_request".into()));
        assert_eq!(
            ok("image/png", &JPEG),
            (400, "bad_request".into()),
            "bytes that are not what the type says"
        );
        assert_eq!(ok("image/jpeg", &PNG), (400, "bad_request".into()));
        assert_eq!(
            ok("application/pdf", b"%PDF"),
            (400, "bad_request".into()),
            "a short signature is not one"
        );

        let mut biggest = PNG.to_vec();
        biggest.resize(MAX_FILE_SIZE_BYTES, 0);
        assert_eq!(
            ok("image/png", &biggest),
            (200, "ok".into()),
            "exactly the limit"
        );
        biggest.push(0);
        assert_eq!(
            ok("image/png", &biggest),
            (413, "payload_too_large".into()),
            "one byte over"
        );
        let mut huge = PNG.to_vec();
        huge.resize(MAX_FILE_SIZE_BYTES + 5_000_000, 0);
        assert_eq!(ok("image/png", &huge), (413, "payload_too_large".into()));
        assert_eq!(ok("image/png", &[]), (400, "bad_request".into()), "empty");
    }

    #[test]
    fn one_request_carries_at_most_five_files() {
        for count in 0..=MAX_FILES_PER_UPDATE {
            check_file_count(count).expect("within the limit");
        }
        let error = check_file_count(MAX_FILES_PER_UPDATE + 1).expect_err("over the limit");
        assert_eq!(
            error.parts(),
            (400, "bad_request", "files must be at most 5".into())
        );
    }

    #[test]
    fn the_size_is_checked_before_the_bytes_are_looked_at() {
        // A body over the limit is refused as too large even when its type
        // or signature is wrong, so the message names the size.
        let mut bytes = vec![0u8; MAX_FILE_SIZE_BYTES + 1];
        bytes[..PNG.len()].copy_from_slice(&PNG);
        let error = check_media("text/html", &bytes).expect_err("too large");
        assert_eq!(error.parts().0, 413, "{error}");
    }

    #[test]
    fn file_names_keep_their_base_name_and_lose_what_a_header_cannot_carry() {
        assert_eq!(sanitize_file_name("site.jpg"), "site.jpg");
        assert_eq!(sanitize_file_name("  photo 1.png  "), "photo 1.png");
        assert_eq!(sanitize_file_name(r"C:\Users\ada\site.jpg"), "site.jpg");
        assert_eq!(
            sanitize_file_name("folder/a\\b"),
            "b",
            "a backslash is a separator too"
        );
        assert_eq!(sanitize_file_name("/tmp/../../../etc/passwd"), "passwd");
        assert_eq!(
            sanitize_file_name("../../.."),
            "upload",
            "dots alone are not a name"
        );
        assert_eq!(sanitize_file_name("a\"b\r\n\u{7f}.png"), "a_b___.png");
        assert_eq!(
            sanitize_file_name("rapport d'é.pdf"),
            "rapport d'é.pdf",
            "non-ASCII stays in the stored name"
        );
        assert_eq!(sanitize_file_name(""), "upload");
        assert_eq!(sanitize_file_name("   "), "upload");
        assert_eq!(sanitize_file_name("/"), "upload");
        assert_eq!(sanitize_file_name("\u{0}"), "_");
        let long = sanitize_file_name(&format!("{}.png", "a".repeat(1000)));
        assert_eq!(long.chars().count(), MAX_FILE_NAME_CHARS);
        assert!(!long.ends_with(".png"), "cut from the end: {long}");
        assert_eq!(
            sanitize_file_name(&"é".repeat(MAX_FILE_NAME_CHARS))
                .chars()
                .count(),
            MAX_FILE_NAME_CHARS
        );
        assert_eq!(
            sanitize_file_name(&"é".repeat(MAX_FILE_NAME_CHARS + 5))
                .chars()
                .count(),
            MAX_FILE_NAME_CHARS
        );
    }
}
