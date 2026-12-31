use chrono::{DateTime, Utc};
use propty_core::{
    AppError, AssetSourceType, AssetStatus, AssetType, ImportBatchId, ImportBatchStatus,
    ImportFormat, UserId, WorkspaceId,
};

use super::{check_count, check_size, check_source, validate_location, validate_name};

pub const MAX_IMPORT_FILE_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_IMPORT_FILE_NAME_CHARS: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportBatch {
    pub id: ImportBatchId,
    pub workspace_id: WorkspaceId,
    pub uploaded_by_user_id: UserId,
    pub format: ImportFormat,
    pub original_file_name: String,
    pub storage_key: String,
    pub file_size_bytes: i64,
    pub total_rows: usize,
    pub valid_count: usize,
    pub failed_count: usize,
    pub status: ImportBatchStatus,
    pub created_at: DateTime<Utc>,
    pub committed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportAssetRow {
    pub name: String,
    pub asset_type: AssetType,
    pub location: Option<String>,
    pub size: Option<f64>,
    pub bedrooms: Option<i32>,
    pub bathrooms: Option<i32>,
    pub status: AssetStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRowError {
    pub row: usize,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportPreview {
    pub rows: Vec<ImportAssetRow>,
    pub errors: Vec<ImportRowError>,
    pub total_rows: usize,
}

impl ImportPreview {
    pub fn valid_count(&self) -> usize {
        self.rows.len()
    }

    pub fn failed_count(&self) -> usize {
        self.errors.len()
    }
}

pub fn detect_format(file_name: &str, content_type: Option<&str>) -> ImportFormat {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".json")
        || content_type.is_some_and(|value| value.to_ascii_lowercase().contains("json"))
    {
        ImportFormat::Json
    } else {
        ImportFormat::Csv
    }
}

pub fn sanitize_import_file_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = base
        .trim()
        .chars()
        .map(|c| if c == '"' || c.is_control() { '_' } else { c })
        .take(MAX_IMPORT_FILE_NAME_CHARS)
        .collect();
    if name.is_empty() || name.chars().all(|c| c == '.') {
        "import.csv".into()
    } else {
        name
    }
}

pub fn check_import_file(bytes: &[u8]) -> Result<(), AppError> {
    if bytes.is_empty() {
        return Err(AppError::Validation("file must not be empty".into()));
    }
    if bytes.len() > MAX_IMPORT_FILE_BYTES {
        return Err(AppError::PayloadTooLarge("file is above 10 MiB".into()));
    }
    Ok(())
}

fn csv_error(message: &str) -> AppError {
    AppError::validation("file", message)
}

fn parse_csv_records(text: &str) -> Result<Vec<(usize, Vec<String>)>, AppError> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut closed_quote = false;
    let mut line = 1usize;
    let mut record_line = 1usize;
    let mut chars = text.chars().peekable();
    let mut first = true;

    while let Some(ch) = chars.next() {
        if first {
            first = false;
            if ch == '\u{feff}' {
                continue;
            }
        }
        if in_quotes {
            match ch {
                '"' => {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        in_quotes = false;
                        closed_quote = true;
                    }
                }
                '\n' => {
                    line += 1;
                    field.push('\n');
                }
                other => field.push(other),
            }
            continue;
        }
        match ch {
            '"' if field.is_empty() && !closed_quote => in_quotes = true,
            '"' => return Err(csv_error("malformed CSV quoting")),
            ',' => {
                record.push(std::mem::take(&mut field));
                closed_quote = false;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                record.push(std::mem::take(&mut field));
                records.push((record_line, std::mem::take(&mut record)));
                line += 1;
                record_line = line;
                closed_quote = false;
            }
            '\n' => {
                record.push(std::mem::take(&mut field));
                records.push((record_line, std::mem::take(&mut record)));
                line += 1;
                record_line = line;
                closed_quote = false;
            }
            other => {
                if closed_quote {
                    return Err(csv_error("malformed CSV quoting"));
                }
                field.push(other);
            }
        }
    }
    if in_quotes {
        return Err(csv_error("unterminated quoted CSV field"));
    }
    if !field.is_empty() || !record.is_empty() || closed_quote {
        record.push(field);
        records.push((record_line, record));
    }
    Ok(records
        .into_iter()
        .filter(|(_, fields)| fields.iter().any(|field| !field.trim().is_empty()))
        .collect())
}

fn normalize_header(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('\u{feff}')
        .to_ascii_lowercase()
        .replace([' ', '-'], "_")
}

fn column_index(headers: &[String], names: &[&str]) -> Option<usize> {
    headers
        .iter()
        .position(|header| names.contains(&header.as_str()))
}

fn row_error_text(error: AppError) -> String {
    error.parts().2
}

struct RowFields<'a> {
    name: &'a str,
    asset_type: &'a str,
    location: &'a str,
    size: &'a str,
    bedrooms: &'a str,
    bathrooms: &'a str,
    status: &'a str,
}

fn validate_row(row: usize, fields: RowFields<'_>) -> Result<ImportAssetRow, ImportRowError> {
    let RowFields {
        name,
        asset_type,
        location,
        size,
        bedrooms,
        bathrooms,
        status,
    } = fields;
    let mut errors = Vec::new();
    let name = match validate_name(name) {
        Ok(value) => Some(value),
        Err(error) => {
            errors.push(row_error_text(error));
            None
        }
    };
    let asset_type = match asset_type.trim().parse::<AssetType>() {
        Ok(value) => Some(value),
        Err(_) => {
            errors.push(format!(
                "asset_type must be one of {}",
                AssetType::ALL
                    .iter()
                    .map(|kind| kind.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            None
        }
    };
    let location = match validate_location(Some(location)) {
        Ok(value) => Some(value),
        Err(error) => {
            errors.push(row_error_text(error));
            None
        }
    };
    let size_value = if size.trim().is_empty() {
        Some(None)
    } else {
        match size.trim().parse::<f64>() {
            Ok(value) => match check_size(Some(value)) {
                Ok(()) => Some(Some(value)),
                Err(error) => {
                    errors.push(row_error_text(error));
                    None
                }
            },
            Err(_) => {
                errors.push("size must be a number".into());
                None
            }
        }
    };
    let mut parse_count = |field: &str, text: &str| -> Option<Option<i32>> {
        if text.trim().is_empty() {
            return Some(None);
        }
        match text.trim().parse::<i32>() {
            Ok(value) => match check_count(field, Some(value)) {
                Ok(()) => Some(Some(value)),
                Err(error) => {
                    errors.push(row_error_text(error));
                    None
                }
            },
            Err(_) => {
                errors.push(format!("{field} must be a whole number"));
                None
            }
        }
    };
    let bedrooms = parse_count("bedrooms", bedrooms);
    let bathrooms = parse_count("bathrooms", bathrooms);
    let status = if status.trim().is_empty() {
        Some(AssetStatus::Active)
    } else {
        match status.trim().parse::<AssetStatus>() {
            Ok(value) => Some(value),
            Err(_) => {
                errors.push(format!(
                    "status must be one of {}",
                    AssetStatus::ALL
                        .iter()
                        .map(|status| status.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                None
            }
        }
    };
    if !errors.is_empty() {
        return Err(ImportRowError {
            row,
            message: errors.join("; "),
        });
    }
    Ok(ImportAssetRow {
        name: name.expect("validated"),
        asset_type: asset_type.expect("validated"),
        location: location.expect("validated"),
        size: size_value.expect("validated"),
        bedrooms: bedrooms.expect("validated"),
        bathrooms: bathrooms.expect("validated"),
        status: status.expect("validated"),
    })
}

fn parse_csv(bytes: &[u8]) -> Result<ImportPreview, AppError> {
    let text = std::str::from_utf8(bytes).map_err(|_| csv_error("CSV must be UTF-8"))?;
    let records = parse_csv_records(text)?;
    let Some((_, header_fields)) = records.first() else {
        return Err(csv_error("import header is required"));
    };
    let headers: Vec<String> = header_fields
        .iter()
        .map(|field| normalize_header(field))
        .collect();
    let name_col = column_index(&headers, &["name", "property_name"])
        .ok_or_else(|| csv_error("import header needs a name column"))?;
    let type_col = column_index(&headers, &["asset_type", "type", "property_type"])
        .ok_or_else(|| csv_error("import header needs an asset_type column"))?;
    let location_col = column_index(&headers, &["location", "address"]);
    let size_col = column_index(&headers, &["size", "size_sqm", "area"]);
    let bedrooms_col = column_index(&headers, &["bedrooms"]);
    let bathrooms_col = column_index(&headers, &["bathrooms"]);
    let status_col = column_index(&headers, &["status"]);

    let mut rows = Vec::new();
    let mut errors = Vec::new();
    let mut total = 0usize;
    for (line, fields) in records.into_iter().skip(1) {
        total += 1;
        if fields.len() > headers.len() {
            errors.push(ImportRowError {
                row: line,
                message: "row has more columns than the header".into(),
            });
            continue;
        }
        let field = |index: Option<usize>| -> &str {
            index
                .and_then(|index| fields.get(index))
                .map(String::as_str)
                .unwrap_or("")
        };
        match validate_row(
            line,
            RowFields {
                name: field(Some(name_col)),
                asset_type: field(Some(type_col)),
                location: field(location_col),
                size: field(size_col),
                bedrooms: field(bedrooms_col),
                bathrooms: field(bathrooms_col),
                status: field(status_col),
            },
        ) {
            Ok(row) => rows.push(row),
            Err(error) => errors.push(error),
        }
    }
    Ok(ImportPreview {
        rows,
        errors,
        total_rows: total,
    })
}

fn json_value_text(value: Option<&serde_json::Value>) -> String {
    match value {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(serde_json::Value::Number(number)) => number.to_string(),
        Some(serde_json::Value::Bool(flag)) => flag.to_string(),
        Some(other) => other.to_string(),
    }
}

fn parse_json(bytes: &[u8]) -> Result<ImportPreview, AppError> {
    let text = std::str::from_utf8(bytes).map_err(|_| csv_error("JSON must be UTF-8"))?;
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| csv_error("file must be a JSON array of rows"))?;
    let array = value
        .as_array()
        .ok_or_else(|| csv_error("file must be a JSON array of rows"))?;
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    for (index, item) in array.iter().enumerate() {
        let row_number = index + 1;
        let Some(object) = item.as_object() else {
            errors.push(ImportRowError {
                row: row_number,
                message: "row must be an object".into(),
            });
            continue;
        };
        let get = |names: &[&str]| -> String {
            names
                .iter()
                .find_map(|name| object.get(*name))
                .map(|value| json_value_text(Some(value)))
                .unwrap_or_default()
        };
        let name = get(&["name", "property_name"]);
        let asset_type = get(&["asset_type", "type", "property_type"]);
        let location = get(&["location", "address"]);
        let size = get(&["size", "size_sqm", "area"]);
        let bedrooms = get(&["bedrooms"]);
        let bathrooms = get(&["bathrooms"]);
        let status = get(&["status"]);
        match validate_row(
            row_number,
            RowFields {
                name: &name,
                asset_type: &asset_type,
                location: &location,
                size: &size,
                bedrooms: &bedrooms,
                bathrooms: &bathrooms,
                status: &status,
            },
        ) {
            Ok(row) => rows.push(row),
            Err(error) => errors.push(error),
        }
    }
    Ok(ImportPreview {
        rows,
        errors,
        total_rows: array.len(),
    })
}

pub fn parse_import(format: ImportFormat, bytes: &[u8]) -> Result<ImportPreview, AppError> {
    check_import_file(bytes)?;
    check_source(AssetSourceType::ExternalDirect, None)?;
    match format {
        ImportFormat::Csv => parse_csv(bytes),
        ImportFormat::Json => parse_json(bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_handles_quotes_newlines_and_column_aliases() {
        let csv = b"Name,Type,Address,Size,bedrooms,bathrooms,status\n\"Villa, One\",residential,\"Plot 7\nLekki\",120.5,3,2,vacant\n,residential,Lekki,,,\nBad,house,Lekki,-1,x,2\n";
        let preview = parse_import(ImportFormat::Csv, csv).expect("parse");
        assert_eq!(preview.total_rows, 3);
        assert_eq!(preview.valid_count(), 1);
        assert_eq!(preview.failed_count(), 2);
        assert_eq!(preview.rows[0].name, "Villa, One");
        assert_eq!(preview.rows[0].location.as_deref(), Some("Plot 7\nLekki"));
        assert_eq!(preview.rows[0].status, AssetStatus::Vacant);
        assert_eq!(preview.errors[0].row, 4);
        assert_eq!(preview.errors[1].row, 5);
    }

    #[test]
    fn malformed_csv_and_missing_headers_are_rejected() {
        assert!(parse_import(ImportFormat::Csv, b"").is_err());
        assert!(parse_import(ImportFormat::Csv, b"name\nVilla\n").is_err());
        assert!(
            parse_import(ImportFormat::Csv, b"name,asset_type\n\"Villa,residential\n").is_err()
        );
        assert!(parse_import(ImportFormat::Csv, b"name,asset_type\nVilla,residential\n").is_ok());
    }

    #[test]
    fn json_import_validates_rows_and_counts_errors() {
        let json = br#"[{"name":"Villa","asset_type":"residential","location":"Lekki","size":120.5,"bedrooms":3},{"name":"","asset_type":"nope"}]"#;
        let preview = parse_import(ImportFormat::Json, json).expect("parse");
        assert_eq!(preview.total_rows, 2);
        assert_eq!(preview.valid_count(), 1);
        assert_eq!(preview.failed_count(), 1);
        assert_eq!(preview.errors[0].row, 2);
        assert!(preview.errors[0].message.contains("name"));
        assert!(preview.errors[0].message.contains("asset_type"));
    }

    #[test]
    fn format_detection_and_filename_and_size_rules() {
        assert_eq!(detect_format("a.CSV", None), ImportFormat::Csv);
        assert_eq!(detect_format("a.json", None), ImportFormat::Json);
        assert_eq!(
            detect_format("a.txt", Some("application/json")),
            ImportFormat::Json
        );
        assert_eq!(sanitize_import_file_name("../bad\n.csv"), "bad_.csv");
        assert_eq!(sanitize_import_file_name(""), "import.csv");
        assert!(check_import_file(b"").is_err());
        assert!(check_import_file(&vec![0u8; MAX_IMPORT_FILE_BYTES + 1]).is_err());
        assert!(check_import_file(b"a").is_ok());
    }
}
