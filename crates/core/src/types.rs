use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Developer,
    Client,
    PropertyManager,
    Tenant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeType {
    Workspace,
    Property,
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
            Role::Developer => "developer",
            Role::Client => "client",
            Role::PropertyManager => "property_manager",
            Role::Tenant => "tenant",
        }
    }

    pub const ALL: [Role; 4] = [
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
            ScopeType::Property => "property",
        }
    }

    pub const ALL: [ScopeType; 2] = [ScopeType::Workspace, ScopeType::Property];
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

#[derive(Debug, PartialEq, Eq)]
pub enum MoneyError {
    MixedCurrencies,
    Overflow,
}

impl Money {
    pub fn new(minor_units: i64, currency: Currency) -> Self {
        Money {
            minor_units,
            currency,
        }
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
}
