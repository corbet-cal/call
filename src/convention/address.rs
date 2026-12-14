//! Addresses: how a party is reached.
//!
//! The owner's ruling: an e-mail address is an RFC 5322 `addr-spec`, a
//! telephone number is E.164. The text form is the plain address
//! (`a@example.org`, `+41441234567`), as JSContact's `address` and `number`
//! carry it; a `mailto:` (RFC 6068) or `tel:` (RFC 3966) URI is written only
//! where a standard member wants a URI (JSCalendar `sendTo`).
//!
//! * e-mail: an `addr-spec` in its common dot-atom form. Normalisation:
//!   surrounding blanks and a `mailto:` prefix dropped, the DOMAIN lowercased (domains are case-blind); the
//!   local part is kept exactly as given (RFC 5321 lets it be case
//!   sensitive). ASCII only (an internationalised domain arrives as
//!   `xn--`); one `@`; local part 1 to 64 characters; a domain with a dot
//!   and no empty label; at most 254 characters after the scheme.
//!   Deciding that two addresses are one person is the relationships
//!   family's job, not this type's.
//! * telephone: an E.164 number: `+` and 2 to 15 digits, the first not
//!   `0`. A `tel:` prefix, blanks, `-`, `.`, `(` and `)` in the input are
//!   dropped.
//!
//! The JSON form is always the normal plain address.

use super::Result;
use super::agent::Refusal;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Address {
    /// The `addr-spec`, without the scheme.
    Email(String),
    /// The E.164 number with its `+`, without the scheme.
    Phone(String),
}

fn strip_scheme<'a>(s: &'a str, scheme: &str) -> Option<&'a str> {
    match s.get(..scheme.len()) {
        Some(p) if p.eq_ignore_ascii_case(scheme) => Some(&s[scheme.len()..]),
        _ => None,
    }
}

impl Address {
    pub fn parse(input: &str) -> Result<Self> {
        let s = input.trim();
        if let Some(rest) = strip_scheme(s, "tel:") {
            return Self::phone(input, rest);
        }
        if s.starts_with('+') {
            return Self::phone(input, s);
        }
        let s = strip_scheme(s, "mailto:").unwrap_or(s);
        let bad = || Refusal::invalid(format!("e-mail address {input:?}: RFC 5322 addr-spec"));
        if !s.is_ascii() || s.len() > 254 || !s.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(bad());
        }
        let Some((local, domain)) = s.split_once('@') else {
            return Err(bad());
        };
        let ok = !local.is_empty()
            && local.len() <= 64
            && !local.starts_with('.')
            && !local.ends_with('.')
            && !local.contains("..")
            && !domain.contains('@')
            && domain.contains('.')
            && domain.split('.').all(|l| {
                !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        if ok {
            Ok(Address::Email(format!(
                "{local}@{}",
                domain.to_ascii_lowercase()
            )))
        } else {
            Err(bad())
        }
    }

    fn phone(input: &str, s: &str) -> Result<Self> {
        let digits: String = s
            .strip_prefix('+')
            .unwrap_or("")
            .chars()
            .filter(|c| !matches!(c, ' ' | '-' | '.' | '(' | ')'))
            .collect();
        let ok = (2..=15).contains(&digits.len())
            && digits.bytes().all(|b| b.is_ascii_digit())
            && !digits.starts_with('0');
        if ok {
            Ok(Address::Phone(format!("+{digits}")))
        } else {
            Err(Refusal::invalid(format!(
                "telephone number {input:?}: E.164, + and 2 to 15 digits"
            )))
        }
    }

    /// The plain address (the text form).
    pub fn as_str(&self) -> &str {
        match self {
            Address::Email(s) | Address::Phone(s) => s,
        }
    }

    pub fn is_email(&self) -> bool {
        matches!(self, Address::Email(_))
    }
}

/// The normal plain form.
impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Address {
    /// The URI form, for members that want one (JSCalendar `sendTo`).
    pub fn uri(&self) -> String {
        match self {
            Address::Email(s) => format!("mailto:{s}"),
            Address::Phone(s) => format!("tel:{s}"),
        }
    }
}

impl Serialize for Address {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Address {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let a = Address::parse(&s).map_err(serde::de::Error::custom)?;
        if a.to_string() == s {
            Ok(a)
        } else {
            Err(serde::de::Error::custom(format!(
                "address {s:?} is not in normal form ({a})"
            )))
        }
    }
}
