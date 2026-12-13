use std::fmt;

use crate::account::{
    Email, ValueError,
    values::{bounded, text},
};
use crate::registry::FieldKind;

text!(EntityName, "name", 1, 120);
text!(Alias, "alias", 1, 120);
text!(CategoryName, "category name", 1, 64);
text!(FieldLabel, "field label", 1, 64);
text!(KeyName, "key name", 1, 64);
text!(SourceName, "source name", 1, 64);
text!(Reason, "reason", 1, 500);
text!(Evidence, "evidence", 0, 2000);
text!(Description, "description", 0, 4000);

fn slug(field: &'static str, raw: &str) -> Result<String, ValueError> {
    let slug = raw.trim();
    let mut chars = slug.chars();
    let starts_with_letter = chars.next().is_some_and(|first| first.is_ascii_lowercase());
    let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !starts_with_letter || !rest_ok || slug.len() > 48 {
        return Err(ValueError::new(
            field,
            "must be 1 to 48 lowercase latin letters, digits or underscores, starting with a letter",
        ));
    }
    Ok(slug.to_owned())
}

macro_rules! slug {
    ($name:ident, $field:literal) => {
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn parse(raw: &str) -> Result<Self, ValueError> {
                slug($field, raw).map(Self)
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

slug!(CategorySlug, "slug");
slug!(FieldKey, "field key");

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Confidence(f32);

impl Confidence {
    pub const CERTAIN: Self = Self(1.0);

    pub fn parse(raw: f32) -> Result<Self, ValueError> {
        if raw.is_finite() && (0.0..=1.0).contains(&raw) {
            Ok(Self(raw))
        } else {
            Err(ValueError::new("confidence", "must be between 0 and 1"))
        }
    }

    pub fn value(self) -> f32 {
        self.0
    }
}

pub fn normalize_fact(
    kind: FieldKind,
    options: &[String],
    raw: &str,
) -> Result<String, ValueError> {
    let value = bounded("value", raw, 1, 500)?;
    let invalid = |reason: &str| ValueError::new("value", reason.to_owned());
    match kind {
        FieldKind::Text => Ok(value),
        FieldKind::Url => {
            let lower = value.to_ascii_lowercase();
            let scheme = lower.starts_with("https://") || lower.starts_with("http://");
            if !scheme || value.chars().any(char::is_whitespace) || value.len() < 10 {
                return Err(invalid("must be an http or https link"));
            }
            Ok(value)
        }
        FieldKind::Email => Email::parse(&value)
            .map(|email| email.as_str().to_owned())
            .map_err(|_| invalid("is not an email address")),
        FieldKind::Phone => {
            let digits: String = value.chars().filter(char::is_ascii_digit).collect();
            let allowed = value
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '+' | ' ' | '-' | '(' | ')'));
            if !allowed || !(7..=15).contains(&digits.len()) {
                return Err(invalid("must be a phone number of 7 to 15 digits"));
            }
            Ok(format!("+{digits}"))
        }
        FieldKind::Handle => {
            let handle = value.trim_start_matches('@');
            let ok = !handle.is_empty()
                && handle.len() <= 64
                && handle
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
            if !ok {
                return Err(invalid("must be a handle of latin letters, digits, _ . -"));
            }
            Ok(handle.to_owned())
        }
        FieldKind::Date => {
            let parts: Vec<&str> = value.split('-').collect();
            let numbers: Option<Vec<u32>> = parts.iter().map(|part| part.parse().ok()).collect();
            let ok = match (parts.as_slice(), numbers.as_deref()) {
                ([year, month, day], Some([_, m, d])) => {
                    year.len() == 4
                        && month.len() == 2
                        && day.len() == 2
                        && (1..=12).contains(m)
                        && (1..=31).contains(d)
                }
                _ => false,
            };
            if !ok {
                return Err(invalid("must be a date as YYYY-MM-DD"));
            }
            Ok(value)
        }
        FieldKind::Country => {
            let code = value.to_ascii_uppercase();
            if code.len() != 2 || !code.chars().all(|c| c.is_ascii_uppercase()) {
                return Err(invalid("must be an ISO 3166-1 alpha-2 country code"));
            }
            Ok(code)
        }
        FieldKind::Choice => options
            .iter()
            .find(|option| option.as_str() == value)
            .cloned()
            .ok_or_else(|| invalid("is not one of the field options")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slug_is_lowercase_and_starts_with_a_letter() {
        assert_eq!(
            CategorySlug::parse(" darknet_market ").unwrap().as_str(),
            "darknet_market"
        );
        assert!(CategorySlug::parse("Exchange").is_err());
        assert!(CategorySlug::parse("1inch").is_err());
        assert!(CategorySlug::parse("").is_err());
        assert!(FieldKey::parse("x-handle").is_err());
    }

    #[test]
    fn confidence_stays_within_zero_and_one() {
        assert!(Confidence::parse(0.0).is_ok());
        assert!(Confidence::parse(1.0).is_ok());
        assert!(Confidence::parse(1.01).is_err());
        assert!(Confidence::parse(f32::NAN).is_err());
    }

    #[test]
    fn facts_come_out_in_one_spelling() {
        assert_eq!(
            normalize_fact(FieldKind::Handle, &[], "@vitalik.eth").unwrap(),
            "vitalik.eth"
        );
        assert_eq!(normalize_fact(FieldKind::Country, &[], "ru").unwrap(), "RU");
        assert_eq!(
            normalize_fact(FieldKind::Phone, &[], "+7 (900) 123-45-67").unwrap(),
            "+79001234567"
        );
        assert_eq!(
            normalize_fact(FieldKind::Email, &[], " A@B.io ").unwrap(),
            "a@b.io"
        );
        assert_eq!(
            normalize_fact(FieldKind::Date, &[], "1994-01-31").unwrap(),
            "1994-01-31"
        );
    }

    #[test]
    fn broken_facts_are_turned_away() {
        assert!(normalize_fact(FieldKind::Url, &[], "javascript:alert(1)").is_err());
        assert!(normalize_fact(FieldKind::Date, &[], "1994-13-01").is_err());
        assert!(normalize_fact(FieldKind::Handle, &[], "a b").is_err());
        assert!(normalize_fact(FieldKind::Choice, &["ceo".to_owned()], "cto").is_err());
        assert!(normalize_fact(FieldKind::Text, &[], "   ").is_err());
    }
}
