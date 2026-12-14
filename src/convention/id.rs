//! Our ids: UUIDs per RFC 9562.
//!
//! The owner's ruling (`CONVENTIONS.md`): every id we mint is a version 7 UUID (48 bits of Unix time
//! in milliseconds, then random bits), written in the RFC 9562 text form,
//! 36 lowercase characters `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`. Input is
//! read case-insensitively and printed lowercase. Any RFC 9562 UUID (variant
//! `10`, versions 1 to 8) is accepted from another family; the nil and the
//! max UUID are not ids. Nothing may read meaning out of an id (version 7
//! carries its minting time; no code may depend on that).
//!
//! The kind of a noun is NOT in the text: the field that holds an id says
//! what it points at. In Rust, [`Id<K>`] keeps the kind as a type so a
//! booking id cannot be passed where an event id is wanted.
//!
//! A product's id is never one of ours: it is an
//! [`External`](super::external::External).
//!
//! The form sits behind [`AnyId`]: a later ruling changes its `mint`,
//! `parse` and `Display` and nothing else.

use super::Result;
use super::agent::Refusal;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// An id of any kind: one UUID.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AnyId(u128);

impl AnyId {
    /// Mints a version 7 UUID from the clock and the operating system's
    /// random source.
    pub fn mint() -> Result<Self> {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Refusal::unavailable("the clock is before 1970"))?
            .as_millis();
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes)
            .map_err(|e| Refusal::unavailable(format!("no random source: {e}")))?;
        let random = u128::from_be_bytes(bytes);
        let mut v = (ms & 0xffff_ffff_ffff) << 80;
        v |= 0x7 << 76; // version 7
        v |= (random >> 64 & 0xfff) << 64; // rand_a, 12 bits
        v |= 0b10 << 62; // variant
        v |= random & ((1 << 62) - 1); // rand_b, 62 bits
        Ok(AnyId(v))
    }

    /// Reads the RFC 9562 text form (hex digits in either case).
    pub fn parse(text: &str) -> Result<Self> {
        let bad = |why: &str| {
            Refusal::invalid(format!(
                "id {text:?}: {why}; an RFC 9562 UUID, 8-4-4-4-12 hex digits"
            ))
        };
        let b = text.as_bytes();
        if b.len() != 36 {
            return Err(bad("36 characters"));
        }
        let mut v = 0u128;
        for (i, &c) in b.iter().enumerate() {
            if matches!(i, 8 | 13 | 18 | 23) {
                if c != b'-' {
                    return Err(bad("hyphens at 9, 14, 19, 24"));
                }
                continue;
            }
            let d = (c as char).to_digit(16).ok_or_else(|| bad("hex digits"))?;
            v = v << 4 | u128::from(d);
        }
        if v == 0 || v == u128::MAX {
            return Err(bad("the nil and the max UUID are not ids"));
        }
        if v >> 62 & 0b11 != 0b10 {
            return Err(bad("variant must be the RFC 9562 variant"));
        }
        if !(1..=8).contains(&(v >> 76 & 0xf)) {
            return Err(bad("version 1 to 8"));
        }
        Ok(AnyId(v))
    }

    /// The UUID version (7 for the ids we mint).
    pub fn version(self) -> u8 {
        (self.0 >> 76 & 0xf) as u8
    }

    /// For tests only: a valid version 7 id with chosen low bits.
    pub fn for_test(n: u64) -> Self {
        AnyId(0x0190_0000_0000_7000_8000_0000_0000_0000 | u128::from(n))
    }
}

impl fmt::Display for AnyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let h = format!("{:032x}", self.0);
        write!(
            f,
            "{}-{}-{}-{}-{}",
            &h[..8],
            &h[8..12],
            &h[12..16],
            &h[16..20],
            &h[20..]
        )
    }
}

impl fmt::Debug for AnyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Serialize for AnyId {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for AnyId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        AnyId::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// A kind of noun, known at compile time (never written into the id).
pub trait Kind {
    /// A name for messages and documentation.
    const NAME: &'static str;
}

/// An id of one known kind.
pub struct Id<K> {
    id: AnyId,
    kind: PhantomData<fn() -> K>,
}

impl<K> Id<K> {
    pub fn mint() -> Result<Self> {
        Ok(Self::from(AnyId::mint()?))
    }
    pub fn parse(text: &str) -> Result<Self> {
        Ok(Self::from(AnyId::parse(text)?))
    }
    pub fn any(&self) -> AnyId {
        self.id
    }
}

impl<K> From<AnyId> for Id<K> {
    fn from(id: AnyId) -> Self {
        Id {
            id,
            kind: PhantomData,
        }
    }
}

impl<K> From<Id<K>> for AnyId {
    fn from(id: Id<K>) -> AnyId {
        id.id
    }
}

impl<K> Clone for Id<K> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K> Copy for Id<K> {}
impl<K> PartialEq for Id<K> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl<K> Eq for Id<K> {}
impl<K> PartialOrd for Id<K> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl<K> Ord for Id<K> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.id.cmp(&other.id)
    }
}
impl<K> Hash for Id<K> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state)
    }
}
impl<K> fmt::Debug for Id<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.id, f)
    }
}
impl<K> fmt::Display for Id<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.id, f)
    }
}
impl<K> Serialize for Id<K> {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        self.id.serialize(s)
    }
}
impl<'de, K> Deserialize<'de> for Id<K> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Ok(Self::from(AnyId::deserialize(d)?))
    }
}

/// Declares a kind of id: `kind!(Booking, "booking");`.
#[macro_export]
macro_rules! kind {
    ($name:ident, $text:literal) => {
        #[derive(Debug)]
        pub enum $name {}
        impl $crate::convention::id::Kind for $name {
            const NAME: &'static str = $text;
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minted_ids_are_version_7_and_round_trip() {
        let a = AnyId::mint().unwrap();
        let b = AnyId::mint().unwrap();
        assert_ne!(a, b);
        assert_eq!(a.version(), 7);
        let text = a.to_string();
        assert_eq!(text.len(), 36);
        assert_eq!(text, text.to_lowercase());
        assert_eq!(AnyId::parse(&text).unwrap(), a);
        assert_eq!(AnyId::parse(&text.to_uppercase()).unwrap(), a);
    }
}
