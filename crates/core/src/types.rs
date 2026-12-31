use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    WorkspaceAdmin,
    Developer,
    Client,
    PropertyManager,
    Tenant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeType {
    Workspace,
    Project,
    Asset,
}

#[derive(Debug, PartialEq, Eq)]
pub struct UnknownValue(String);

impl fmt::Display for UnknownValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown value {:?}", self.0)
    }
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::WorkspaceAdmin => "workspace_admin",
            Role::Developer => "developer",
            Role::Client => "client",
            Role::PropertyManager => "property_manager",
            Role::Tenant => "tenant",
        }
    }

    pub const ALL: [Role; 5] = [
        Role::WorkspaceAdmin,
        Role::Developer,
        Role::Client,
        Role::PropertyManager,
        Role::Tenant,
    ];
}

impl ScopeType {
    pub fn as_str(self) -> &'static str {
        match self {
            ScopeType::Workspace => "workspace",
            ScopeType::Project => "project",
            ScopeType::Asset => "asset",
        }
    }

    pub const ALL: [ScopeType; 3] = [ScopeType::Workspace, ScopeType::Project, ScopeType::Asset];
}

impl FromStr for Role {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Role::ALL
            .into_iter()
            .find(|role| role.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

impl FromStr for ScopeType {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        ScopeType::ALL
            .into_iter()
            .find(|scope| scope.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

/// An ISO 4217 currency code, three uppercase letters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Currency([u8; 3]);

impl Currency {
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("the constructor admits ASCII letters only")
    }
}

impl Currency {
    pub const SUPPORTED: [&'static str; 7] = ["NGN", "USD", "GBP", "EUR", "GHS", "KES", "ZAR"];

    pub fn is_supported(&self) -> bool {
        Self::SUPPORTED.contains(&self.as_str())
    }

    pub fn supported_list() -> String {
        Self::SUPPORTED.join(", ")
    }
}

impl FromStr for Currency {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let bytes = value.as_bytes();
        let valid = bytes.len() == 3 && bytes.iter().all(u8::is_ascii_uppercase);
        if valid {
            let code = [bytes[0], bytes[1], bytes[2]];
            return Ok(Currency(code));
        }
        Err(UnknownValue(value.to_owned()))
    }
}

/// An amount in the currency's minor unit (kobo, cents), so money is never
/// a floating-point number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Money {
    pub minor_units: i64,
    pub currency: Currency,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStatus {
    Planning,
    InProgress,
    OnHold,
    Completed,
    Archived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MilestoneStatus {
    NotStarted,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionStatus {
    Pending,
    Verified,
    Disputed,
    Voided,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionDirection {
    PaymentIn,
    ExpenseOut,
    RentPayment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerScopeType {
    Project,
    Asset,
}

impl ProjectStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ProjectStatus::Planning => "planning",
            ProjectStatus::InProgress => "in_progress",
            ProjectStatus::OnHold => "on_hold",
            ProjectStatus::Completed => "completed",
            ProjectStatus::Archived => "archived",
        }
    }

    pub const ALL: [ProjectStatus; 5] = [
        ProjectStatus::Planning,
        ProjectStatus::InProgress,
        ProjectStatus::OnHold,
        ProjectStatus::Completed,
        ProjectStatus::Archived,
    ];

    /// A completed or archived project is a read-only record.
    pub fn is_locked(self) -> bool {
        matches!(self, ProjectStatus::Completed | ProjectStatus::Archived)
    }
}

impl MilestoneStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            MilestoneStatus::NotStarted => "not_started",
            MilestoneStatus::InProgress => "in_progress",
            MilestoneStatus::Completed => "completed",
        }
    }

    pub const ALL: [MilestoneStatus; 3] = [
        MilestoneStatus::NotStarted,
        MilestoneStatus::InProgress,
        MilestoneStatus::Completed,
    ];
}

impl FromStr for ProjectStatus {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        ProjectStatus::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

impl FromStr for MilestoneStatus {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        MilestoneStatus::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

impl TransactionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TransactionStatus::Pending => "pending",
            TransactionStatus::Verified => "verified",
            TransactionStatus::Disputed => "disputed",
            TransactionStatus::Voided => "voided",
        }
    }

    pub const ALL: [TransactionStatus; 4] = [
        TransactionStatus::Pending,
        TransactionStatus::Verified,
        TransactionStatus::Disputed,
        TransactionStatus::Voided,
    ];

    /// Verified and voided entries can never change again.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            TransactionStatus::Verified | TransactionStatus::Voided
        )
    }
}

impl TransactionDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            TransactionDirection::PaymentIn => "payment_in",
            TransactionDirection::ExpenseOut => "expense_out",
            TransactionDirection::RentPayment => "rent_payment",
        }
    }

    pub const ALL: [TransactionDirection; 3] = [
        TransactionDirection::PaymentIn,
        TransactionDirection::ExpenseOut,
        TransactionDirection::RentPayment,
    ];
}

impl LedgerScopeType {
    pub fn as_str(self) -> &'static str {
        match self {
            LedgerScopeType::Project => "project",
            LedgerScopeType::Asset => "asset",
        }
    }

    pub const ALL: [LedgerScopeType; 2] = [LedgerScopeType::Project, LedgerScopeType::Asset];
}

impl FromStr for TransactionStatus {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        TransactionStatus::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

impl FromStr for TransactionDirection {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        TransactionDirection::ALL
            .into_iter()
            .find(|direction| direction.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

impl FromStr for LedgerScopeType {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        LedgerScopeType::ALL
            .into_iter()
            .find(|scope| scope.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum MoneyError {
    MixedCurrencies,
    Overflow,
    InvalidAmount,
    OutOfRange,
}

impl Money {
    /// The most a numeric(15,2) column holds, in minor units.
    pub const MAX_MINOR_UNITS: i64 = 999_999_999_999_999;

    pub fn new(minor_units: i64, currency: Currency) -> Self {
        Money {
            minor_units,
            currency,
        }
    }

    pub fn is_negative(&self) -> bool {
        self.minor_units < 0
    }

    /// Minor units from a decimal string such as `"1234"`, `"1234.5"`,
    /// or `"-1234.50"`. The whole part is required. No exponent, no
    /// separators, at most two fraction digits, and at most thirteen
    /// integer digits.
    pub fn parse_minor_units(text: &str) -> Result<i64, MoneyError> {
        let text = text.trim();
        let (negative, digits) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (whole, fraction) = match digits.split_once('.') {
            Some((whole, fraction)) if !fraction.is_empty() => (whole, fraction),
            Some(_) => return Err(MoneyError::InvalidAmount),
            None => (digits, ""),
        };
        let valid = !whole.is_empty();
        if !valid
            || fraction.len() > 2
            || !whole
                .bytes()
                .chain(fraction.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return Err(MoneyError::InvalidAmount);
        }
        if whole.len() > 13 {
            return Err(MoneyError::OutOfRange);
        }

        let mut minor_units: i64 = 0;
        for digit in whole.bytes().chain(fraction.bytes()) {
            minor_units = minor_units * 10 + i64::from(digit - b'0');
        }
        // One fraction digit is tens of minor units; none is a whole amount.
        for _ in fraction.len()..2 {
            minor_units *= 10;
        }
        Ok(if negative { -minor_units } else { minor_units })
    }

    /// The decimal string of `minor_units`, always with two fraction
    /// digits, the inverse of `parse_minor_units`.
    pub fn format_minor_units(minor_units: i64) -> String {
        let sign = if minor_units < 0 { "-" } else { "" };
        let absolute = minor_units.unsigned_abs();
        format!("{sign}{}.{:02}", absolute / 100, absolute % 100)
    }

    /// `None` when the currencies differ or the sum overflows.
    pub fn checked_add(&self, other: &Money) -> Option<Money> {
        self.combine(other, i64::checked_add)
    }

    pub fn checked_sub(&self, other: &Money) -> Option<Money> {
        self.combine(other, i64::checked_sub)
    }

    fn combine(&self, other: &Money, op: fn(i64, i64) -> Option<i64>) -> Option<Money> {
        if self.currency != other.currency {
            return None;
        }
        op(self.minor_units, other.minor_units).map(|minor_units| Money {
            minor_units,
            currency: self.currency.clone(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetType {
    Residential,
    Commercial,
    MixedUse,
    Land,
    Unit,
}

impl AssetType {
    pub fn as_str(self) -> &'static str {
        match self {
            AssetType::Residential => "residential",
            AssetType::Commercial => "commercial",
            AssetType::MixedUse => "mixed_use",
            AssetType::Land => "land",
            AssetType::Unit => "unit",
        }
    }

    pub const ALL: [AssetType; 5] = [
        AssetType::Residential,
        AssetType::Commercial,
        AssetType::MixedUse,
        AssetType::Land,
        AssetType::Unit,
    ];
}

impl FromStr for AssetType {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetStatus {
    Active,
    Vacant,
    Occupied,
    Maintenance,
    Archived,
}

impl AssetStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            AssetStatus::Active => "active",
            AssetStatus::Vacant => "vacant",
            AssetStatus::Occupied => "occupied",
            AssetStatus::Maintenance => "maintenance",
            AssetStatus::Archived => "archived",
        }
    }

    pub const ALL: [AssetStatus; 5] = [
        AssetStatus::Active,
        AssetStatus::Vacant,
        AssetStatus::Occupied,
        AssetStatus::Maintenance,
        AssetStatus::Archived,
    ];
}

impl FromStr for AssetStatus {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetSourceType {
    ProjectHandover,
    ExternalDirect,
}

impl AssetSourceType {
    pub fn as_str(self) -> &'static str {
        match self {
            AssetSourceType::ProjectHandover => "project_handover",
            AssetSourceType::ExternalDirect => "external_direct",
        }
    }

    pub const ALL: [AssetSourceType; 2] = [
        AssetSourceType::ProjectHandover,
        AssetSourceType::ExternalDirect,
    ];
}

impl FromStr for AssetSourceType {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|source| source.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentCategory {
    Blueprint,
    Warranty,
    Manual,
    TitleDeed,
    ComplianceCert,
    HandoverReport,
    Other,
}

impl DocumentCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            DocumentCategory::Blueprint => "blueprint",
            DocumentCategory::Warranty => "warranty",
            DocumentCategory::Manual => "manual",
            DocumentCategory::TitleDeed => "title_deed",
            DocumentCategory::ComplianceCert => "compliance_cert",
            DocumentCategory::HandoverReport => "handover_report",
            DocumentCategory::Other => "other",
        }
    }

    pub const ALL: [DocumentCategory; 7] = [
        DocumentCategory::Blueprint,
        DocumentCategory::Warranty,
        DocumentCategory::Manual,
        DocumentCategory::TitleDeed,
        DocumentCategory::ComplianceCert,
        DocumentCategory::HandoverReport,
        DocumentCategory::Other,
    ];

    pub fn is_operational(self) -> bool {
        matches!(
            self,
            DocumentCategory::Manual
                | DocumentCategory::Warranty
                | DocumentCategory::ComplianceCert
        )
    }
}

impl FromStr for DocumentCategory {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|category| category.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportFormat {
    Csv,
    Json,
}

impl ImportFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            ImportFormat::Csv => "csv",
            ImportFormat::Json => "json",
        }
    }

    pub const ALL: [ImportFormat; 2] = [ImportFormat::Csv, ImportFormat::Json];
}

impl FromStr for ImportFormat {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|format| format.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportBatchStatus {
    Previewed,
    Committed,
    Failed,
}

impl ImportBatchStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ImportBatchStatus::Previewed => "previewed",
            ImportBatchStatus::Committed => "committed",
            ImportBatchStatus::Failed => "failed",
        }
    }

    pub const ALL: [ImportBatchStatus; 3] = [
        ImportBatchStatus::Previewed,
        ImportBatchStatus::Committed,
        ImportBatchStatus::Failed,
    ];
}

impl FromStr for ImportBatchStatus {
    type Err = UnknownValue;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or_else(|| UnknownValue(value.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_round_trip_through_their_wire_names() {
        for role in Role::ALL {
            assert_eq!(role.as_str().parse::<Role>(), Ok(role));
        }
        assert!("owner".parse::<Role>().is_err());
        assert!("DEVELOPER".parse::<Role>().is_err());
    }

    #[test]
    fn scope_types_round_trip_through_their_wire_names() {
        for scope in ScopeType::ALL {
            assert_eq!(scope.as_str().parse::<ScopeType>(), Ok(scope));
        }
        assert!("building".parse::<ScopeType>().is_err());
    }

    #[test]
    fn currency_is_three_uppercase_letters() {
        assert_eq!("NGN".parse::<Currency>().expect("valid").as_str(), "NGN");
        for bad in ["ngn", "NG", "NGXX", "N1G", ""] {
            assert!(bad.parse::<Currency>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn project_and_milestone_statuses_round_trip_through_their_wire_names() {
        for status in ProjectStatus::ALL {
            assert_eq!(status.as_str().parse::<ProjectStatus>(), Ok(status));
        }
        for status in MilestoneStatus::ALL {
            assert_eq!(status.as_str().parse::<MilestoneStatus>(), Ok(status));
        }
        assert_eq!(ProjectStatus::InProgress.as_str(), "in_progress");
        assert_eq!(MilestoneStatus::NotStarted.as_str(), "not_started");
        assert!("IN_PROGRESS".parse::<ProjectStatus>().is_err());
        assert!("done".parse::<MilestoneStatus>().is_err());
        assert!("".parse::<ProjectStatus>().is_err());
    }

    #[test]
    fn only_completed_and_archived_projects_are_locked() {
        for status in [
            ProjectStatus::Planning,
            ProjectStatus::InProgress,
            ProjectStatus::OnHold,
        ] {
            assert!(!status.is_locked(), "{status:?}");
        }
        for status in [ProjectStatus::Completed, ProjectStatus::Archived] {
            assert!(status.is_locked(), "{status:?}");
        }
    }

    #[test]
    fn minor_units_parse_from_a_decimal_string() {
        let cases = [
            ("0", 0),
            (" 12 ", 1200),
            ("1234.5", 123450),
            ("1234.50", 123450),
            ("0.99", 99),
            ("-0.05", -5),
            ("-0", 0),
            ("9999999999999.99", Money::MAX_MINOR_UNITS),
        ];
        for (text, want) in cases {
            assert_eq!(Money::parse_minor_units(text), Ok(want), "{text:?}");
        }
    }

    #[test]
    fn minor_units_refuse_every_other_shape() {
        let invalid = [
            "",
            "  ",
            "-",
            "+1",
            "1,000",
            "1 000",
            "1.234",
            "1..2",
            ".",
            "1.",
            ".99",
            "-.5",
            "1e3",
            "0x10",
            "１２",
            "12\u{a0}34",
            "NaN",
            "1-2",
            "--1",
            "1.2.3",
        ];
        for text in invalid {
            assert_eq!(
                Money::parse_minor_units(text),
                Err(MoneyError::InvalidAmount),
                "{text:?}"
            );
        }
        assert_eq!(
            Money::parse_minor_units("10000000000000.00"),
            Err(MoneyError::OutOfRange),
            "fourteen integer digits overflow the column"
        );
        assert_eq!(
            Money::parse_minor_units("-10000000000000.00"),
            Err(MoneyError::OutOfRange)
        );
    }

    #[test]
    fn minor_units_format_with_two_fraction_digits_and_round_trip() {
        let cases = [
            (0, "0.00"),
            (1200, "12.00"),
            (123450, "1234.50"),
            (99, "0.99"),
            (-5, "-0.05"),
        ];
        for (minor_units, want) in cases {
            assert_eq!(
                Money::format_minor_units(minor_units),
                want,
                "{minor_units}"
            );
        }
        for minor_units in [
            -Money::MAX_MINOR_UNITS,
            -1,
            0,
            1,
            Money::MAX_MINOR_UNITS,
            9_876_543_210_987,
        ] {
            let text = Money::format_minor_units(minor_units);
            assert_eq!(Money::parse_minor_units(&text), Ok(minor_units), "{text}");
        }
    }

    #[test]
    fn money_knows_when_it_is_negative() {
        let ngn = "NGN".parse::<Currency>().expect("valid");
        assert!(!Money::new(0, ngn.clone()).is_negative());
        assert!(!Money::new(1, ngn.clone()).is_negative());
        assert!(Money::new(-1, ngn).is_negative());
    }

    #[test]
    fn money_adds_and_subtracts_only_in_one_currency_without_overflow() {
        let ngn = "NGN".parse::<Currency>().expect("valid");
        let usd = "USD".parse::<Currency>().expect("valid");
        let sum = Money::new(1_500, ngn.clone()).checked_add(&Money::new(250, ngn.clone()));
        assert_eq!(sum, Some(Money::new(1_750, ngn.clone())));
        let difference =
            Money::new(1_500, ngn.clone()).checked_sub(&Money::new(2_500, ngn.clone()));
        assert_eq!(difference, Some(Money::new(-1_000, ngn.clone())));
        assert_eq!(
            Money::new(1, ngn).checked_add(&Money::new(1, usd)),
            None,
            "mixed currencies"
        );
        assert_eq!(
            Money::new(i64::MAX, "XAF".parse().unwrap())
                .checked_add(&Money::new(1, "XAF".parse().unwrap())),
            None
        );
    }

    #[test]
    fn ledger_enums_round_trip_through_their_wire_names() {
        for status in TransactionStatus::ALL {
            assert_eq!(status.as_str().parse::<TransactionStatus>(), Ok(status));
        }
        for direction in TransactionDirection::ALL {
            assert_eq!(
                direction.as_str().parse::<TransactionDirection>(),
                Ok(direction)
            );
        }
        for scope in LedgerScopeType::ALL {
            assert_eq!(scope.as_str().parse::<LedgerScopeType>(), Ok(scope));
        }
        assert_eq!(TransactionStatus::Pending.as_str(), "pending");
        assert_eq!(TransactionDirection::PaymentIn.as_str(), "payment_in");
        assert_eq!(LedgerScopeType::Project.as_str(), "project");
        assert!("PAID".parse::<TransactionStatus>().is_err());
        assert!("credit".parse::<TransactionDirection>().is_err());
        assert!("".parse::<LedgerScopeType>().is_err());
    }

    #[test]
    fn only_verified_and_voided_transactions_are_terminal() {
        assert!(!TransactionStatus::Pending.is_terminal());
        assert!(!TransactionStatus::Disputed.is_terminal());
        assert!(TransactionStatus::Verified.is_terminal());
        assert!(TransactionStatus::Voided.is_terminal());
    }
}
