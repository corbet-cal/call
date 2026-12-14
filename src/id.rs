//! Our own ids.
//!
//! Every noun carries an id of ours, never a product's id. An adapter keeps
//! the mapping between our id and the product's. An id is opaque: nothing
//! may read meaning out of it. Form: 1 to 64 characters out of `a-z`, `0-9`,
//! `_`; lowercase, so ids compare the same everywhere.

use crate::{Error, Result};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// The kinds of id; they only exist as type parameters.
pub mod kind {
    pub enum Person {}
    pub enum Calendar {}
    pub enum Event {}
    pub enum MeetingType {}
    pub enum Booking {}
    pub enum Invitation {}
    pub enum Reminder {}
    pub enum Resource {}
    pub enum Change {}
}

/// An id of one kind of noun.
pub struct Id<K> {
    value: String,
    kind: PhantomData<fn() -> K>,
}

impl<K> Id<K> {
    /// Accepts a string in the id form.
    pub fn parse(s: &str) -> Result<Self> {
        let ok = !s.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if ok {
            Ok(Id {
                value: s.to_owned(),
                kind: PhantomData,
            })
        } else {
            Err(Error::Invalid(format!("id {s:?}: 1 to 64 of a-z 0-9 _")))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.value
    }
}

impl<K> Clone for Id<K> {
    fn clone(&self) -> Self {
        Id {
            value: self.value.clone(),
            kind: PhantomData,
        }
    }
}
impl<K> PartialEq for Id<K> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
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
        self.value.cmp(&other.value)
    }
}
impl<K> Hash for Id<K> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.value.hash(state)
    }
}
impl<K> fmt::Debug for Id<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Id({})", self.value)
    }
}
impl<K> fmt::Display for Id<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.value)
    }
}

pub type PersonId = Id<kind::Person>;
pub type CalendarId = Id<kind::Calendar>;
pub type EventId = Id<kind::Event>;
pub type MeetingTypeId = Id<kind::MeetingType>;
pub type BookingId = Id<kind::Booking>;
pub type InvitationId = Id<kind::Invitation>;
pub type ReminderId = Id<kind::Reminder>;
pub type ResourceId = Id<kind::Resource>;
pub type ChangeId = Id<kind::Change>;
