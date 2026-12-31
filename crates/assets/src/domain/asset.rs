use chrono::{DateTime, Utc};
use propty_core::{
    AppError, AssetId, AssetSourceType, AssetStatus, AssetType, ImportBatchId, ProjectId, UserId,
    WorkspaceId,
};

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub id: AssetId,
    pub workspace_id: WorkspaceId,
    pub source_type: AssetSourceType,
    pub source_project_id: Option<ProjectId>,
    pub name: String,
    pub asset_type: AssetType,
    pub location: Option<String>,
    pub size: Option<f64>,
    pub bedrooms: Option<i32>,
    pub bathrooms: Option<i32>,
    pub status: AssetStatus,
    pub import_batch_id: Option<ImportBatchId>,
    pub created_by_user_id: UserId,
    pub handed_over_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub const MAX_NAME_CHARS: usize = 120;
pub const MAX_LOCATION_CHARS: usize = 200;

pub fn validate_name(raw: &str) -> Result<String, AppError> {
    let name = raw.trim();
    let count = name.chars().count();
    if count == 0 || count > MAX_NAME_CHARS {
        return Err(AppError::validation(
            "name",
            &format!("1 to {MAX_NAME_CHARS} characters"),
        ));
    }
    Ok(name.to_owned())
}

pub fn validate_location(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let location = raw.trim();
    if location.is_empty() {
        return Ok(None);
    }
    if location.chars().count() > MAX_LOCATION_CHARS {
        return Err(AppError::validation(
            "location",
            &format!("at most {MAX_LOCATION_CHARS} characters"),
        ));
    }
    Ok(Some(location.to_owned()))
}

pub fn check_size(size: Option<f64>) -> Result<(), AppError> {
    if size.is_some_and(|value| !value.is_finite() || value < 0.0) {
        return Err(AppError::validation("size", "a finite number zero or more"));
    }
    Ok(())
}

pub fn check_count(field: &str, value: Option<i32>) -> Result<(), AppError> {
    if value.is_some_and(|count| count < 0) {
        return Err(AppError::validation(field, "zero or more"));
    }
    Ok(())
}

pub fn check_source(
    source_type: AssetSourceType,
    source_project_id: Option<ProjectId>,
) -> Result<(), AppError> {
    match (source_type, source_project_id) {
        (AssetSourceType::ProjectHandover, Some(_)) | (AssetSourceType::ExternalDirect, None) => {
            Ok(())
        }
        (AssetSourceType::ProjectHandover, None) => Err(AppError::Validation(
            "a project handover needs a source project".into(),
        )),
        (AssetSourceType::ExternalDirect, Some(_)) => Err(AppError::Validation(
            "an external asset cannot have a source project".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_fields_are_bounded_and_finite() {
        assert_eq!(validate_name("  Villa  ").expect("valid"), "Villa");
        assert!(validate_name(" ").is_err());
        assert!(validate_name(&"a".repeat(121)).is_err());
        assert_eq!(
            validate_location(Some("  Lekki  ")).expect("valid"),
            Some("Lekki".into())
        );
        assert_eq!(validate_location(Some("  ")).expect("valid"), None);
        assert!(validate_location(Some(&"a".repeat(201))).is_err());
        assert!(check_size(Some(120.5)).is_ok());
        assert!(check_size(Some(f64::NAN)).is_err());
        assert!(check_size(Some(-1.0)).is_err());
        assert!(check_count("bedrooms", Some(0)).is_ok());
        assert!(check_count("bedrooms", Some(-1)).is_err());
    }

    #[test]
    fn source_type_and_project_must_agree() {
        let project = ProjectId(uuid::Uuid::new_v4());
        check_source(AssetSourceType::ProjectHandover, Some(project)).expect("handover");
        check_source(AssetSourceType::ExternalDirect, None).expect("external");
        assert!(check_source(AssetSourceType::ProjectHandover, None).is_err());
        assert!(check_source(AssetSourceType::ExternalDirect, Some(project)).is_err());
    }
}
