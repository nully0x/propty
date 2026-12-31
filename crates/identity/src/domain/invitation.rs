use chrono::{DateTime, Utc};
use propty_core::{AppError, InvitationId, Role, ScopeType, UserId, WorkspaceId};

use crate::domain::workspace::Scope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvitationStatus {
    Pending,
    Accepted,
    Revoked,
}

#[derive(Debug, Clone)]
pub struct Invitation {
    pub id: InvitationId,
    pub workspace_id: WorkspaceId,
    pub email: String,
    pub role: Role,
    pub scope: Scope,
    pub invited_by: UserId,
    pub token_hash: String,
    pub status: InvitationStatus,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteRefusal {
    Forbidden,
    InvalidScope,
}

/// The scopes in which `caller` may invite `target`, or `None` when the
/// caller may not invite that role at all.
pub fn allowed_scopes(caller: Role, target: Role) -> Option<&'static [ScopeType]> {
    use Role::*;
    match (caller, target) {
        (WorkspaceAdmin, Developer) => Some(&[ScopeType::Project]),
        (WorkspaceAdmin, Client) => Some(&[ScopeType::Project, ScopeType::Asset]),
        (WorkspaceAdmin, PropertyManager | Tenant) => Some(&[ScopeType::Asset]),
        (Developer, Client) | (Client, Developer) => Some(&[ScopeType::Project]),
        (Client, PropertyManager | Tenant) | (PropertyManager, Tenant) => Some(&[ScopeType::Asset]),
        _ => None,
    }
}

/// Whether `caller` may invite anyone at all.
pub fn may_invite(caller: Role) -> bool {
    Role::ALL
        .into_iter()
        .any(|target| allowed_scopes(caller, target).is_some())
}

/// The invitation matrix: which role a caller may invite, in which scope.
pub fn check_invitation(caller: Role, target: Role, scope: ScopeType) -> Result<(), InviteRefusal> {
    match allowed_scopes(caller, target) {
        Some(scopes) if scopes.contains(&scope) => Ok(()),
        Some(_) => Err(InviteRefusal::InvalidScope),
        None => Err(InviteRefusal::Forbidden),
    }
}

/// A role and scope that can be put on an invitation or a membership.
pub fn check_scope(role: Role, scope: Scope) -> Result<(), AppError> {
    if scope.scope_type == ScopeType::Workspace && scope.scope_id.is_some() {
        return Err(AppError::validation(
            "scope_id",
            "absent for a workspace scope",
        ));
    }
    if scope.scope_type != ScopeType::Workspace && scope.scope_id.is_none() {
        return Err(AppError::validation(
            "scope_id",
            "present for a project or asset scope",
        ));
    }
    let allowed: &[ScopeType] = match role {
        Role::WorkspaceAdmin => &[ScopeType::Workspace],
        Role::Developer => &[ScopeType::Project],
        Role::Client => &[ScopeType::Project, ScopeType::Asset],
        Role::PropertyManager | Role::Tenant => &[ScopeType::Asset],
    };
    if allowed.contains(&scope.scope_type) {
        return Ok(());
    }
    let need = match role {
        Role::WorkspaceAdmin => "a workspace scope",
        Role::Developer => "a project scope",
        Role::Client => "a project or asset scope",
        Role::PropertyManager | Role::Tenant => "an asset scope",
    };
    Err(AppError::Validation(format!(
        "a {} needs {need}",
        role.as_str()
    )))
}

/// Only a pending invitation that has not expired can be accepted or used.
pub fn check_acceptable(invitation: &Invitation, now: DateTime<Utc>) -> Result<(), AppError> {
    if invitation.status == InvitationStatus::Pending && invitation.expires_at > now {
        Ok(())
    } else {
        Err(AppError::NotFound("invitation".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use propty_core::ScopeId;
    use uuid::Uuid;

    const WS: ScopeType = ScopeType::Workspace;
    const PROJ: ScopeType = ScopeType::Project;
    const ASSET: ScopeType = ScopeType::Asset;

    fn refusal(result: Result<(), AppError>) -> String {
        result
            .err()
            .map(|error| error.parts().2)
            .unwrap_or_else(|| "ok".into())
    }

    #[test]
    fn invitation_matrix_matches_the_handoff_cell_by_cell() {
        use InviteRefusal::*;
        use Role::*;
        for caller in Role::ALL {
            for target in Role::ALL {
                for scope in ScopeType::ALL {
                    let expected = match (caller, target, scope) {
                        (WorkspaceAdmin, Developer, PROJ)
                        | (WorkspaceAdmin, Client, PROJ | ASSET)
                        | (WorkspaceAdmin, PropertyManager | Tenant, ASSET)
                        | (Developer, Client, PROJ)
                        | (Client, Developer, PROJ)
                        | (Client, PropertyManager | Tenant, ASSET)
                        | (PropertyManager, Tenant, ASSET) => Ok(()),
                        (WorkspaceAdmin, Developer, WS | ASSET)
                        | (WorkspaceAdmin, Client, WS)
                        | (WorkspaceAdmin, PropertyManager | Tenant, WS | PROJ)
                        | (Developer, Client, WS | ASSET)
                        | (Client, Developer, WS | ASSET)
                        | (Client, PropertyManager | Tenant, WS | PROJ)
                        | (PropertyManager, Tenant, WS | PROJ) => Err(InvalidScope),
                        _ => Err(Forbidden),
                    };
                    assert_eq!(
                        check_invitation(caller, target, scope),
                        expected,
                        "{caller:?} inviting {target:?} at {scope:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn scope_rules_follow_the_role() {
        let asset = Scope::asset(ScopeId(Uuid::new_v4()));
        let project = Scope::project(ScopeId(Uuid::new_v4()));
        check_scope(Role::Tenant, asset).expect("a valid scope");
        check_scope(Role::Client, asset).expect("a valid scope");
        check_scope(Role::Client, project).expect("a valid scope");
        check_scope(Role::Developer, project).expect("a valid scope");
        check_scope(Role::WorkspaceAdmin, Scope::workspace()).expect("a valid scope");

        let tenant_at_workspace = check_scope(Role::Tenant, Scope::workspace()).unwrap_err();
        assert!(
            matches!(&tenant_at_workspace, AppError::Validation(m) if m.contains("asset")),
            "{tenant_at_workspace}"
        );
        let developer_at_asset = check_scope(Role::Developer, asset).unwrap_err();
        assert!(
            matches!(&developer_at_asset, AppError::Validation(m) if m.contains("project")),
            "{developer_at_asset}"
        );
        let admin_at_project = check_scope(Role::WorkspaceAdmin, project).unwrap_err();
        assert!(
            matches!(&admin_at_project, AppError::Validation(m) if m.contains("workspace")),
            "{admin_at_project}"
        );

        let asset_without_id = check_scope(
            Role::Client,
            Scope {
                scope_type: ASSET,
                scope_id: None,
            },
        )
        .unwrap_err();
        assert!(
            matches!(&asset_without_id, AppError::Validation(m) if m.contains("scope_id")),
            "{asset_without_id}"
        );

        let workspace_with_id = check_scope(
            Role::Client,
            Scope {
                scope_type: WS,
                scope_id: Some(ScopeId(Uuid::new_v4())),
            },
        )
        .unwrap_err();
        assert!(
            matches!(&workspace_with_id, AppError::Validation(m) if m.contains("scope_id")),
            "{workspace_with_id}"
        );
    }

    #[test]
    fn only_a_pending_unexpired_invitation_is_acceptable() {
        let now = Utc::now();
        let mut invitation = Invitation {
            id: InvitationId(Uuid::new_v4()),
            workspace_id: WorkspaceId(Uuid::new_v4()),
            email: "a@b.c".into(),
            role: Role::Client,
            scope: Scope::workspace(),
            invited_by: UserId(Uuid::new_v4()),
            token_hash: "hash".into(),
            status: InvitationStatus::Pending,
            expires_at: now + chrono::Duration::hours(1),
            created_at: now,
        };
        check_acceptable(&invitation, now).expect("acceptable");

        invitation.expires_at = now;
        assert_eq!(
            refusal(check_acceptable(&invitation, now)),
            "invitation not found",
            "expired"
        );

        invitation.expires_at = now + chrono::Duration::hours(1);
        invitation.status = InvitationStatus::Accepted;
        assert_eq!(
            refusal(check_acceptable(&invitation, now)),
            "invitation not found",
            "accepted"
        );

        invitation.status = InvitationStatus::Revoked;
        assert_eq!(
            refusal(check_acceptable(&invitation, now)),
            "invitation not found",
            "revoked"
        );
    }
}
