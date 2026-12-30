use propty_core::AppError;

pub const MAX_FILE_SIZE_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_FILE_NAME_CHARS: usize = 255;
pub const ALLOWED_CONTENT_TYPES: [&str; 4] =
    ["image/jpeg", "image/png", "image/webp", "application/pdf"];

/// The proof metadata stored with a transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofAttachment {
    pub storage_key: String,
    pub file_name: String,
    pub content_type: String,
    pub file_size_bytes: i64,
}

/// A proof file after its type, bytes, name, and size are checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofContent {
    pub file_name: String,
    pub content_type: String,
    pub file_size_bytes: i64,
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
/// and the size must be 1 to `MAX_FILE_SIZE_BYTES`.
pub fn validate_proof(
    file_name: &str,
    content_type: &str,
    bytes: &[u8],
) -> Result<ProofContent, AppError> {
    if bytes.is_empty() {
        return Err(AppError::Validation("proof must not be empty".into()));
    }
    if bytes.len() > MAX_FILE_SIZE_BYTES {
        return Err(AppError::PayloadTooLarge("proof is above 10 MiB".into()));
    }
    if !ALLOWED_CONTENT_TYPES.contains(&content_type) {
        return Err(AppError::validation(
            "proof_content_type",
            "one of image/jpeg, image/png, image/webp, application/pdf",
        ));
    }
    if sniff_content_type(bytes) != Some(content_type) {
        return Err(AppError::validation(
            "proof",
            &format!("the bytes of {content_type}"),
        ));
    }
    Ok(ProofContent {
        file_name: sanitize_file_name(file_name),
        content_type: content_type.to_owned(),
        file_size_bytes: bytes.len() as i64,
    })
}

/// The metadata a stored proof must carry.
pub fn check_proof_metadata(proof: &ProofAttachment) -> Result<(), AppError> {
    if !ALLOWED_CONTENT_TYPES.contains(&proof.content_type.as_str()) {
        return Err(AppError::validation(
            "proof_content_type",
            "one of image/jpeg, image/png, image/webp, application/pdf",
        ));
    }
    if !(1..=MAX_FILE_SIZE_BYTES as i64).contains(&proof.file_size_bytes) {
        return Err(AppError::validation(
            "proof_file_size_bytes",
            "between 1 and 10485760",
        ));
    }
    if proof.file_name.is_empty() || proof.file_name.chars().count() > MAX_FILE_NAME_CHARS {
        return Err(AppError::validation(
            "proof_file_name",
            "1 to 255 characters",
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

    #[test]
    fn the_signature_names_the_type() {
        assert_eq!(sniff_content_type(&JPEG), Some("image/jpeg"));
        assert_eq!(sniff_content_type(&PNG), Some("image/png"));
        assert_eq!(sniff_content_type(&WEBP), Some("image/webp"));
        assert_eq!(sniff_content_type(&PDF), Some("application/pdf"));
        assert_eq!(sniff_content_type(&[]), None);
        assert_eq!(sniff_content_type(b"<html>"), None);
        assert_eq!(sniff_content_type(b"GIF89a"), None);
    }

    #[test]
    fn proofs_pass_only_with_an_allowed_type_its_signature_and_a_size_in_range() {
        let ok = |kind: &str, bytes: &[u8]| {
            validate_proof("receipt.pdf", kind, bytes).map(|p| p.file_size_bytes as usize)
        };
        assert_eq!(ok("image/jpeg", &JPEG).expect("jpeg"), JPEG.len());
        assert_eq!(ok("image/png", &PNG).expect("png"), PNG.len());
        assert_eq!(ok("image/webp", &WEBP).expect("webp"), WEBP.len());
        assert_eq!(ok("application/pdf", &PDF).expect("pdf"), PDF.len());
        assert!(ok("image/svg+xml", b"<svg/>").is_err());
        assert!(ok("text/html", b"<html>").is_err());
        assert!(ok("image/png", &JPEG).is_err());
        assert!(ok("application/pdf", b"%PDF").is_err());
        assert_eq!(
            validate_proof("receipt.pdf", "image/png", &[] as &[u8])
                .expect_err("empty")
                .parts(),
            (400, "bad_request", "proof must not be empty".into())
        );
        let mut biggest = PNG.to_vec();
        biggest.resize(MAX_FILE_SIZE_BYTES, 0);
        assert!(validate_proof("receipt.png", "image/png", &biggest).is_ok());
        biggest.push(0);
        assert_eq!(
            validate_proof("receipt.png", "image/png", &biggest)
                .expect_err("over")
                .parts(),
            (413, "payload_too_large", "proof is above 10 MiB".into())
        );
    }

    #[test]
    fn file_names_keep_their_base_name_and_lose_what_a_header_cannot_carry() {
        assert_eq!(sanitize_file_name("receipt.pdf"), "receipt.pdf");
        assert_eq!(sanitize_file_name("  bank slip.png  "), "bank slip.png");
        assert_eq!(
            sanitize_file_name(r"C:\Users\ada\receipt.png"),
            "receipt.png"
        );
        assert_eq!(sanitize_file_name("../../receipt"), "receipt");
        assert_eq!(sanitize_file_name("../../.."), "upload");
        assert_eq!(sanitize_file_name("a\"b\\c\r\n.png"), "c__.png");
        assert_eq!(sanitize_file_name(""), "upload");
        let long = sanitize_file_name(&format!("{}.pdf", "a".repeat(1000)));
        assert_eq!(long.chars().count(), MAX_FILE_NAME_CHARS);
    }

    #[test]
    fn stored_metadata_must_be_a_known_type_and_size() {
        let good = ProofAttachment {
            storage_key: "key".into(),
            file_name: "receipt.png".into(),
            content_type: "image/png".into(),
            file_size_bytes: 10,
        };
        assert!(check_proof_metadata(&good).is_ok());
        let mut bad = good.clone();
        bad.content_type = "image/svg+xml".into();
        assert!(check_proof_metadata(&bad).is_err());
        let mut bad = good.clone();
        bad.file_size_bytes = 0;
        assert!(check_proof_metadata(&bad).is_err());
        let mut bad = good;
        bad.file_size_bytes = MAX_FILE_SIZE_BYTES as i64 + 1;
        assert!(check_proof_metadata(&bad).is_err());
    }
}
