use chrono::{DateTime, Utc};
use propty_core::{AppError, UserId};

#[derive(Debug, Clone)]
pub struct User {
    pub id: UserId,
    pub email: String,
    pub password_hash: String,
    pub full_name: String,
    pub created_at: DateTime<Utc>,
}

/// The part of a user that may leave the domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserProfile {
    pub id: UserId,
    pub email: String,
    pub full_name: String,
    pub created_at: DateTime<Utc>,
}

impl From<User> for UserProfile {
    fn from(user: User) -> Self {
        UserProfile {
            id: user.id,
            email: user.email,
            full_name: user.full_name,
            created_at: user.created_at,
        }
    }
}

pub fn validate_email(raw: &str) -> Result<String, AppError> {
    let email = raw.trim().to_lowercase();
    let shape = matches!(
        email.split_once('@'),
        Some((local, domain))
            if !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
    );
    let spaced = email.chars().any(char::is_whitespace);
    if !(3..=254).contains(&email.len()) || !shape || spaced {
        return Err(AppError::validation("email", "a valid address"));
    }
    Ok(email)
}

pub fn validate_password(raw: &str) -> Result<(), AppError> {
    if !(8..=256).contains(&raw.chars().count()) {
        return Err(AppError::validation("password", "8 to 256 characters"));
    }
    Ok(())
}

pub fn validate_full_name(raw: &str) -> Result<String, AppError> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(AppError::validation("full_name", "1 to 100 characters"));
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_is_trimmed_lowercased_and_must_have_a_shape() {
        assert_eq!(
            validate_email("  Person@Example.COM ").expect("valid"),
            "person@example.com"
        );
        for bad in ["", "no-at", "a@b", "@b.c", "a@.c", "a@b.", "a b@c.d"] {
            assert!(validate_email(bad).is_err(), "{bad:?}");
        }
        assert!(validate_email(&format!("{}@x.y", "a".repeat(260))).is_err());
    }

    #[test]
    fn password_needs_8_to_256_characters() {
        assert!(validate_password("1234567").is_err());
        assert!(validate_password("12345678").is_ok());
        assert!(validate_password(&"a".repeat(257)).is_err());
    }

    #[test]
    fn full_name_is_trimmed_and_bounded() {
        assert_eq!(
            validate_full_name("  Ada Lovelace ").expect("valid"),
            "Ada Lovelace"
        );
        assert!(validate_full_name("   ").is_err());
        assert!(validate_full_name(&"a".repeat(101)).is_err());
    }

    #[test]
    fn a_profile_never_carries_the_password_hash() {
        let user = User {
            id: UserId(uuid::Uuid::new_v4()),
            email: "ada@example.com".into(),
            password_hash: "secret".into(),
            full_name: "Ada".into(),
            created_at: Utc::now(),
        };
        let profile: UserProfile = user.into();
        let rendered = format!("{profile:?}");
        assert!(!rendered.contains("secret"), "{rendered}");
        assert_eq!(profile.email, "ada@example.com");
    }
}
