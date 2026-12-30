use std::str::FromStr;

use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{
    AppError, LedgerScopeType, MilestoneId, Money, Role, ScopeId, TransactionDirection,
    TransactionEventId, TransactionId, TransactionStatus, UserId, WorkspaceId,
};

use crate::domain::proof::{ProofAttachment, check_proof_metadata};

pub const DEFAULT_PAGE_SIZE: usize = 20;
pub const MAX_PAGE_SIZE: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionEventType {
    Created,
    Verified,
    Disputed,
    Resubmitted,
    Voided,
}

impl TransactionEventType {
    pub fn as_str(self) -> &'static str {
        match self {
            TransactionEventType::Created => "created",
            TransactionEventType::Verified => "verified",
            TransactionEventType::Disputed => "disputed",
            TransactionEventType::Resubmitted => "resubmitted",
            TransactionEventType::Voided => "voided",
        }
    }

    pub const ALL: [TransactionEventType; 5] = [
        TransactionEventType::Created,
        TransactionEventType::Verified,
        TransactionEventType::Disputed,
        TransactionEventType::Resubmitted,
        TransactionEventType::Voided,
    ];
}

impl FromStr for TransactionEventType {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        TransactionEventType::ALL
            .into_iter()
            .find(|kind| kind.as_str() == value)
            .ok_or(())
    }
}

#[derive(Debug, Clone)]
pub struct Transaction {
    pub id: TransactionId,
    pub workspace_id: WorkspaceId,
    pub scope_type: LedgerScopeType,
    pub scope_id: ScopeId,
    pub milestone_id: Option<MilestoneId>,
    pub amount: Money,
    pub direction: TransactionDirection,
    pub payment_reference: String,
    pub description: String,
    pub paid_at: NaiveDate,
    pub proof: Option<ProofAttachment>,
    pub status: TransactionStatus,
    pub created_by_user_id: UserId,
    pub created_by_role: Role,
    pub acknowledged_by_user_id: Option<UserId>,
    pub acknowledged_by_role: Option<Role>,
    pub acknowledged_at: Option<DateTime<Utc>>,
    pub dispute_reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct TransactionEvent {
    pub id: TransactionEventId,
    pub transaction_id: TransactionId,
    pub event_type: TransactionEventType,
    pub actor_user_id: UserId,
    pub actor_role: Role,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct ResubmitChanges {
    pub amount: Option<Money>,
    pub payment_reference: Option<String>,
    pub description: Option<String>,
    pub paid_at: Option<NaiveDate>,
}

pub fn validate_amount(amount: &Money) -> Result<(), AppError> {
    if amount.minor_units <= 0 {
        return Err(AppError::Validation(
            "amount must be greater than zero".into(),
        ));
    }
    Ok(())
}

pub fn validate_reference(raw: &str) -> Result<String, AppError> {
    let reference = raw.trim();
    let count = reference.chars().count();
    if count == 0 || count > 255 {
        return Err(AppError::validation(
            "payment_reference",
            "1 to 255 characters",
        ));
    }
    Ok(reference.to_owned())
}

pub fn validate_description(raw: &str) -> Result<String, AppError> {
    Ok(raw.trim().to_owned())
}

pub fn validate_dispute_reason(raw: &str) -> Result<String, AppError> {
    let reason = raw.trim();
    if reason.is_empty() {
        return Err(AppError::Validation(
            "dispute_reason must not be empty".into(),
        ));
    }
    Ok(reason.to_owned())
}

pub fn check_ledger_role(role: Role) -> Result<(), AppError> {
    match role {
        Role::Developer | Role::Client => Ok(()),
        _ => Err(AppError::Conflict(
            "only a developer or a client can hold a ledger entry".into(),
        )),
    }
}

/// The role on the other side of a ledger entry.
pub fn counterparty_role(creator: Role) -> Option<Role> {
    match creator {
        Role::Developer => Some(Role::Client),
        Role::Client => Some(Role::Developer),
        _ => None,
    }
}

fn require_pending(tx: &Transaction) -> Result<(), AppError> {
    if tx.status != TransactionStatus::Pending {
        return Err(AppError::Conflict(format!(
            "transaction is {}",
            tx.status.as_str()
        )));
    }
    Ok(())
}

fn require_disputed(tx: &Transaction) -> Result<(), AppError> {
    if tx.status != TransactionStatus::Disputed {
        return Err(AppError::Conflict(format!(
            "transaction is {}",
            tx.status.as_str()
        )));
    }
    Ok(())
}

fn counterparty_for(tx: &Transaction) -> Result<Role, AppError> {
    counterparty_role(tx.created_by_role)
        .ok_or_else(|| AppError::Conflict("transaction has no counterparty role".into()))
}

/// PENDING -> VERIFIED by the counterparty. Stamps acknowledgement and
/// returns the role the actor acted with.
pub fn verify(
    tx: &mut Transaction,
    actor: UserId,
    actor_roles: &[Role],
    now: DateTime<Utc>,
) -> Result<Role, AppError> {
    require_pending(tx)?;
    if actor == tx.created_by_user_id {
        return Err(AppError::Conflict(
            "the creator cannot verify their own transaction".into(),
        ));
    }
    let required = counterparty_for(tx)?;
    if !actor_roles.contains(&required) {
        return Err(AppError::Conflict(
            "only the counterparty can verify a pending transaction".into(),
        ));
    }
    tx.status = TransactionStatus::Verified;
    tx.acknowledged_by_user_id = Some(actor);
    tx.acknowledged_by_role = Some(required);
    tx.acknowledged_at = Some(now);
    tx.updated_at = now;
    Ok(required)
}

/// PENDING -> DISPUTED by the counterparty with a non-empty reason.
pub fn dispute(
    tx: &mut Transaction,
    actor: UserId,
    actor_roles: &[Role],
    reason: &str,
    now: DateTime<Utc>,
) -> Result<Role, AppError> {
    require_pending(tx)?;
    if actor == tx.created_by_user_id {
        return Err(AppError::Conflict(
            "the creator cannot dispute their own transaction".into(),
        ));
    }
    let required = counterparty_for(tx)?;
    if !actor_roles.contains(&required) {
        return Err(AppError::Conflict(
            "only the counterparty can dispute a pending transaction".into(),
        ));
    }
    let reason = validate_dispute_reason(reason)?;
    tx.status = TransactionStatus::Disputed;
    tx.dispute_reason = Some(reason);
    tx.updated_at = now;
    Ok(required)
}

/// PENDING -> VOIDED by the creator.
pub fn void(tx: &mut Transaction, actor: UserId, now: DateTime<Utc>) -> Result<Role, AppError> {
    require_pending(tx)?;
    if actor != tx.created_by_user_id {
        return Err(AppError::Conflict(
            "only the creator can void a pending transaction".into(),
        ));
    }
    tx.status = TransactionStatus::Voided;
    tx.updated_at = now;
    Ok(tx.created_by_role)
}

/// DISPUTED -> PENDING by the creator, with the changed fields and an
/// optional replacement proof.
pub fn resubmit(
    tx: &mut Transaction,
    actor: UserId,
    changes: ResubmitChanges,
    proof: Option<ProofAttachment>,
    now: DateTime<Utc>,
) -> Result<Role, AppError> {
    require_disputed(tx)?;
    if actor != tx.created_by_user_id {
        return Err(AppError::Conflict(
            "only the creator can resubmit a disputed transaction".into(),
        ));
    }
    if let Some(amount) = &changes.amount {
        validate_amount(amount)?;
    }
    let reference = changes
        .payment_reference
        .as_deref()
        .map(validate_reference)
        .transpose()?;
    let description = changes
        .description
        .as_deref()
        .map(validate_description)
        .transpose()?;
    if let Some(proof) = &proof {
        check_proof_metadata(proof)?;
    }

    if let Some(amount) = changes.amount {
        tx.amount = Money::new(amount.minor_units, tx.amount.currency.clone());
    }
    if let Some(reference) = reference {
        tx.payment_reference = reference;
    }
    if let Some(description) = description {
        tx.description = description;
    }
    if let Some(paid_at) = changes.paid_at {
        tx.paid_at = paid_at;
    }
    if let Some(proof) = proof {
        tx.proof = Some(proof);
    }
    tx.status = TransactionStatus::Pending;
    tx.dispute_reason = None;
    tx.acknowledged_by_user_id = None;
    tx.acknowledged_by_role = None;
    tx.acknowledged_at = None;
    tx.updated_at = now;
    Ok(tx.created_by_role)
}

pub fn check_page_size(limit: usize) -> Result<(), AppError> {
    if !(1..=MAX_PAGE_SIZE).contains(&limit) {
        return Err(AppError::validation("limit", "1 to 100"));
    }
    Ok(())
}

/// Opaque to the client: the sort key of the last row of a page.
pub fn encode_cursor(key: (DateTime<Utc>, TransactionId)) -> String {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    let mut bytes = [0u8; 24];
    bytes[..8].copy_from_slice(&key.0.timestamp_micros().to_be_bytes());
    bytes[8..].copy_from_slice(key.1.0.as_bytes());
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn decode_cursor(cursor: &str) -> Result<(DateTime<Utc>, TransactionId), AppError> {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    let invalid = || AppError::validation("cursor", "one the feed issued");
    let bytes = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| invalid())?;
    let bytes: [u8; 24] = bytes.try_into().map_err(|_| invalid())?;
    let (stamp, id) = bytes.split_at(8);
    let micros = i64::from_be_bytes(stamp.try_into().expect("the first eight bytes"));
    let created_at = DateTime::from_timestamp_micros(micros).ok_or_else(invalid)?;
    let id = uuid::Uuid::from_bytes(id.try_into().expect("the last sixteen bytes"));
    Ok((created_at, TransactionId(id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use propty_core::Money;

    fn ngn(minor_units: i64) -> Money {
        Money::new(minor_units, "NGN".parse().expect("a currency"))
    }

    fn date() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 3, 1).expect("a date")
    }

    fn transaction(creator: Role) -> Transaction {
        let now = Utc::now();
        Transaction {
            id: TransactionId(uuid::Uuid::new_v4()),
            workspace_id: WorkspaceId(uuid::Uuid::new_v4()),
            scope_type: LedgerScopeType::Project,
            scope_id: ScopeId(uuid::Uuid::new_v4()),
            milestone_id: None,
            amount: ngn(50_000_000),
            direction: TransactionDirection::PaymentIn,
            payment_reference: "BANK-001".into(),
            description: "First payment".into(),
            paid_at: date(),
            proof: None,
            status: TransactionStatus::Pending,
            created_by_user_id: UserId(uuid::Uuid::new_v4()),
            created_by_role: creator,
            acknowledged_by_user_id: None,
            acknowledged_by_role: None,
            acknowledged_at: None,
            dispute_reason: None,
            created_at: now,
            updated_at: now,
        }
    }

    fn code<T>(result: Result<T, AppError>) -> (u16, &'static str, String) {
        match result {
            Ok(_) => (200, "ok", String::new()),
            Err(error) => {
                let (status, code, message) = error.parts();
                (status, code, message)
            }
        }
    }

    #[test]
    fn amount_is_strictly_positive_and_reference_is_bounded() {
        assert!(validate_amount(&ngn(1)).is_ok());
        for bad in [0, -1, i64::MIN] {
            assert_eq!(
                code(validate_amount(&ngn(bad))),
                (
                    400,
                    "bad_request",
                    "amount must be greater than zero".into()
                )
            );
        }
        assert_eq!(
            validate_reference("  BANK-1 ").expect("valid"),
            "BANK-1".to_owned()
        );
        for bad in ["", "   ", &"a".repeat(256)] {
            assert!(validate_reference(bad).is_err(), "{bad:?}");
        }
        assert_eq!(validate_description("  rent  ").expect("valid"), "rent");
        assert!(validate_dispute_reason(" ").is_err());
        assert_eq!(
            validate_dispute_reason("  wrong amount ").expect("valid"),
            "wrong amount"
        );
    }

    #[test]
    fn counterparty_is_the_other_ledger_role() {
        assert_eq!(counterparty_role(Role::Developer), Some(Role::Client));
        assert_eq!(counterparty_role(Role::Client), Some(Role::Developer));
        assert_eq!(counterparty_role(Role::PropertyManager), None);
        assert_eq!(counterparty_role(Role::Tenant), None);
    }

    #[test]
    fn pending_is_verified_by_the_counterparty_not_the_creator() {
        let mut tx = transaction(Role::Client);
        let creator = tx.created_by_user_id;
        let developer = UserId(uuid::Uuid::new_v4());
        let now = Utc::now();

        // The creator cannot verify even when they also hold the other role.
        assert_eq!(
            code(verify(
                &mut tx,
                creator,
                &[Role::Client, Role::Developer],
                now
            ))
            .0,
            409
        );
        assert_eq!(tx.status, TransactionStatus::Pending);

        // A different user with the creator's role is not the counterparty.
        let other_client = UserId(uuid::Uuid::new_v4());
        assert_eq!(
            code(verify(&mut tx, other_client, &[Role::Client], now)).0,
            409
        );
        assert_eq!(tx.status, TransactionStatus::Pending);

        let role = verify(&mut tx, developer, &[Role::Developer], now).expect("verified");
        assert_eq!(role, Role::Developer);
        assert_eq!(tx.status, TransactionStatus::Verified);
        assert_eq!(tx.acknowledged_by_user_id, Some(developer));
        assert_eq!(tx.acknowledged_by_role, Some(Role::Developer));
        assert_eq!(tx.acknowledged_at, Some(now));
    }

    #[test]
    fn dispute_needs_the_counterparty_and_a_non_empty_reason() {
        let mut tx = transaction(Role::Developer);
        let creator = tx.created_by_user_id;
        let client = UserId(uuid::Uuid::new_v4());
        let now = Utc::now();

        assert_eq!(
            code(dispute(
                &mut tx,
                creator,
                &[Role::Developer, Role::Client],
                "late",
                now
            ))
            .0,
            409
        );
        assert_eq!(
            code(dispute(&mut tx, client, &[Role::Client], "  ", now)).0,
            400
        );
        assert_eq!(tx.status, TransactionStatus::Pending);

        let role =
            dispute(&mut tx, client, &[Role::Client], " wrong reference ", now).expect("disputed");
        assert_eq!(role, Role::Client);
        assert_eq!(tx.status, TransactionStatus::Disputed);
        assert_eq!(tx.dispute_reason.as_deref(), Some("wrong reference"));
        assert!(tx.acknowledged_by_user_id.is_none());
    }

    #[test]
    fn only_the_creator_voids_a_pending_entry() {
        let mut tx = transaction(Role::Developer);
        let creator = tx.created_by_user_id;
        let other = UserId(uuid::Uuid::new_v4());
        let now = Utc::now();

        assert_eq!(code(void(&mut tx, other, now)).0, 409);
        assert_eq!(tx.status, TransactionStatus::Pending);
        let role = void(&mut tx, creator, now).expect("voided");
        assert_eq!(role, Role::Developer);
        assert_eq!(tx.status, TransactionStatus::Voided);
    }

    #[test]
    fn resubmit_is_for_the_creator_of_a_disputed_entry_and_clears_the_dispute() {
        let mut tx = transaction(Role::Client);
        let creator = tx.created_by_user_id;
        let developer = UserId(uuid::Uuid::new_v4());
        let now = Utc::now();
        dispute(&mut tx, developer, &[Role::Developer], "bad amount", now).expect("disputed");

        let changes = ResubmitChanges {
            amount: Some(ngn(60_000_000)),
            payment_reference: Some("BANK-002".into()),
            description: Some("Revised".into()),
            paid_at: Some(date()),
        };
        assert_eq!(
            code(resubmit(&mut tx, developer, changes.clone(), None, now)).0,
            409
        );
        assert_eq!(tx.status, TransactionStatus::Disputed);

        let role = resubmit(&mut tx, creator, changes, None, now).expect("resubmitted");
        assert_eq!(role, Role::Client);
        assert_eq!(tx.status, TransactionStatus::Pending);
        assert_eq!(tx.amount, ngn(60_000_000));
        assert_eq!(tx.payment_reference, "BANK-002");
        assert_eq!(tx.dispute_reason, None);
        assert!(tx.acknowledged_by_user_id.is_none());
    }

    #[test]
    fn resubmit_refuses_bad_fields_and_keeps_the_proof_when_none_is_sent() {
        let mut tx = transaction(Role::Client);
        let creator = tx.created_by_user_id;
        let developer = UserId(uuid::Uuid::new_v4());
        let now = Utc::now();
        tx.proof = Some(ProofAttachment {
            storage_key: "key-1".into(),
            file_name: "receipt.png".into(),
            content_type: "image/png".into(),
            file_size_bytes: 10,
        });
        dispute(&mut tx, developer, &[Role::Developer], "bad", now).expect("disputed");

        let bad = ResubmitChanges {
            amount: Some(ngn(0)),
            ..Default::default()
        };
        assert_eq!(code(resubmit(&mut tx, creator, bad, None, now)).0, 400);
        let bad = ResubmitChanges {
            payment_reference: Some(" ".into()),
            ..Default::default()
        };
        assert_eq!(code(resubmit(&mut tx, creator, bad, None, now)).0, 400);
        assert_eq!(tx.status, TransactionStatus::Disputed);

        resubmit(&mut tx, creator, ResubmitChanges::default(), None, now).expect("no changes");
        assert_eq!(tx.status, TransactionStatus::Pending);
        assert_eq!(
            tx.proof.as_ref().map(|p| p.storage_key.as_str()),
            Some("key-1")
        );
    }

    #[test]
    fn verified_and_voided_entries_are_terminal() {
        let now = Utc::now();
        for terminal in [TransactionStatus::Verified, TransactionStatus::Voided] {
            let mut tx = transaction(Role::Client);
            tx.status = terminal;
            tx.dispute_reason = None;
            if terminal == TransactionStatus::Verified {
                tx.acknowledged_by_user_id = Some(UserId(uuid::Uuid::new_v4()));
                tx.acknowledged_by_role = Some(Role::Developer);
                tx.acknowledged_at = Some(now);
            }
            let creator = tx.created_by_user_id;
            let developer = UserId(uuid::Uuid::new_v4());
            assert_eq!(
                code(verify(&mut tx, developer, &[Role::Developer], now)).0,
                409
            );
            assert_eq!(
                code(dispute(&mut tx, developer, &[Role::Developer], "no", now)).0,
                409
            );
            assert_eq!(code(void(&mut tx, creator, now)).0, 409);
            assert_eq!(
                code(resubmit(
                    &mut tx,
                    creator,
                    ResubmitChanges::default(),
                    None,
                    now
                ))
                .0,
                409
            );
            assert_eq!(tx.status, terminal);
        }
    }

    #[test]
    fn a_cursor_round_trips_and_refuses_garbage() {
        let at = DateTime::from_timestamp_micros(1_767_225_600_123_456).expect("a date");
        let id = TransactionId(
            uuid::Uuid::parse_str("018f3d2a-7c1e-4b1e-9f3a-2b6f1e0c9d11").expect("uuid"),
        );
        let cursor = encode_cursor((at, id));
        assert_eq!(decode_cursor(&cursor).expect("valid"), (at, id));
        for bad in ["", "x", "1:2", "../../x", "null"] {
            assert!(decode_cursor(bad).is_err(), "{bad:?}");
        }
        assert!(check_page_size(20).is_ok());
        assert!(check_page_size(0).is_err());
        assert!(check_page_size(101).is_err());
    }

    #[test]
    fn event_kinds_round_trip() {
        for kind in TransactionEventType::ALL {
            assert_eq!(kind.as_str().parse::<TransactionEventType>(), Ok(kind));
        }
        assert!("changed".parse::<TransactionEventType>().is_err());
    }
}
