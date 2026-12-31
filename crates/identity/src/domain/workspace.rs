use chrono::{DateTime, Utc};
use propty_core::{AppError, MembershipId, Role, ScopeId, ScopeType, UserId, WorkspaceId};

/// Where a role applies: the workspace, one project, or one asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scope {
    pub scope_type: ScopeType,
    pub scope_id: Option<ScopeId>,
}

impl Scope {
    pub fn workspace() -> Self {
        Scope {
            scope_type: ScopeType::Workspace,
            scope_id: None,
        }
    }

    pub fn project(id: ScopeId) -> Self {
        Scope {
            scope_type: ScopeType::Project,
            scope_id: Some(id),
        }
    }

    pub fn asset(id: ScopeId) -> Self {
        Scope {
            scope_type: ScopeType::Asset,
            scope_id: Some(id),
        }
    }

    /// A workspace membership covers every scope in it; a project or asset
    /// membership covers only that exact scope.
    pub fn covers(self, target: Scope) -> bool {
        self.scope_type == ScopeType::Workspace || self == target
    }
}

#[derive(Debug, Clone)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    pub slug: String,
    pub created_by: UserId,
    pub owner_role: Role,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct Membership {
    pub id: MembershipId,
    pub workspace_id: WorkspaceId,
    pub user_id: UserId,
    pub role: Role,
    pub scope: Scope,
    pub invited_by: Option<UserId>,
    pub created_at: DateTime<Utc>,
}

pub fn validate_workspace_name(raw: &str) -> Result<String, AppError> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(AppError::validation(
            "workspace_name",
            "1 to 100 characters",
        ));
    }
    Ok(name.to_owned())
}

/// A workspace slug from its name and a short unique suffix.
pub fn slug_for(name: &str, suffix: &str) -> String {
    let groups: Vec<String> = name
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|group| !group.is_empty())
        .map(str::to_owned)
        .collect();
    let base = if groups.is_empty() {
        "workspace".to_owned()
    } else {
        groups.join("-").chars().take(40).collect::<String>()
    };
    format!("{}-{suffix}", base.trim_end_matches('-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workspace_scope_covers_everything_and_a_resource_scope_itself() {
        let a = Scope::project(ScopeId(uuid::Uuid::new_v4()));
        let b = Scope::asset(ScopeId(uuid::Uuid::new_v4()));
        assert!(Scope::workspace().covers(a));
        assert!(Scope::workspace().covers(Scope::workspace()));
        assert!(a.covers(a));
        assert!(!a.covers(b));
        assert!(!a.covers(Scope::workspace()));
    }

    #[test]
    fn workspace_name_is_trimmed_and_bounded() {
        assert_eq!(
            validate_workspace_name(" Acme Homes ").expect("valid"),
            "Acme Homes"
        );
        assert!(validate_workspace_name("").is_err());
        assert!(validate_workspace_name(&"a".repeat(101)).is_err());
    }

    #[test]
    fn slug_is_the_name_plus_a_suffix_with_a_fallback() {
        assert_eq!(slug_for("Acme Homes!", "a1b2"), "acme-homes-a1b2");
        assert_eq!(slug_for("  ---  ", "a1b2"), "workspace-a1b2");
        assert_eq!(slug_for("Élan Group", "a1b2"), "lan-group-a1b2");
        let long = "a".repeat(80);
        assert_eq!(slug_for(&long, "a1b2"), format!("{}-a1b2", "a".repeat(40)));
    }
}
