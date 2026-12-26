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
        (Developer, Client) | (Client, Developer) => Some(&[ScopeType::Workspace]),
        (Client, PropertyManager) => Some(&[ScopeType::Workspace, ScopeType::Property]),
        (Client, Tenant) | (PropertyManager, Tenant) => Some(&[ScopeType::Property]),
        _ => None,
    }
}

/// Whether `caller` may invite anyone at all.
pub fn may_invite(caller: Role) -> bool {
    use Role::*;
    [Client, Developer, PropertyManager, Tenant]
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
    match scope {
        Scope {
            scope_type: ScopeType::Property,
            scope_id: None,
        } => Err(AppError::validation(
            "scope_id",
            "present for a property scope",
        )),
        Scope {
            scope_type: ScopeType::Workspace,
            scope_id: Some(_),
        } => Err(AppError::validation(
            "scope_id",
            "absent for a workspace scope",
        )),
        Scope {
            scope_type: ScopeType::Workspace,
            ..
        } if role == Role::Tenant => Err(AppError::Validation(
            "a tenant needs a property scope".into(),
        )),
        _ => Ok(()),
    }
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
    const PROP: ScopeType = ScopeType::Property;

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
                    // The handoff's matrix, written out.
                    let expected = match (caller, target, scope) {
                        (Developer, Client, WS) => Ok(()),
                        (Developer, Client, PROP) => Err(InvalidScope),
                        (Client, Developer, WS) => Ok(()),
                        (Client, Developer, PROP) => Err(InvalidScope),
                        (Client, PropertyManager, WS | PROP) => Ok(()),
                        (Client, Tenant, PROP) => Ok(()),
                        (Client, Tenant, WS) => Err(InvalidScope),
                        (PropertyManager, Tenant, PROP) => Ok(()),
                        (PropertyManager, Tenant, WS) => Err(InvalidScope),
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
        let property = Scope::property(ScopeId(Uuid::new_v4()));
        check_scope(Role::Tenant, property).expect("a valid scope");
        check_scope(Role::Client, Scope::workspace()).expect("a valid scope");
        check_scope(Role::Client, property).expect("a valid scope");

        let tenant_at_workspace = check_scope(Role::Tenant, Scope::workspace()).unwrap_err();
        assert!(
            matches!(&tenant_at_workspace, AppError::Validation(m) if m.contains("property")),
            "{tenant_at_workspace}"
        );

        let property_without_id = check_scope(
            Role::Client,
            Scope {
                scope_type: PROP,
                scope_id: None,
            },
        )
        .unwrap_err();
        assert!(
            matches!(&property_without_id, AppError::Validation(m) if m.contains("scope_id")),
            "{property_without_id}"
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
