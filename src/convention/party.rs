//! Parties: who takes part.
//!
//! The person record belongs to the relationships family (the ruled
//! standard for the record: JSContact, RFC 9553, served by JMAP for
//! Contacts, RFC 9610; vCard and CardDAV only inside a border adapter). Every other
//! family holds a [`PersonId`] only: the same UUID the relationships family
//! puts into the card's `uid` as `urn:uuid:<id>`.
//!
//! Someone not (yet) known as a person is an unresolved party: the address
//! and, if given, the name as given. No standard has a "maybe a person"
//! reference, so this small shape is ours; its member names follow
//! JSContact (`name`, and `address` as in its `EmailAddress`). Only the
//! relationships family turns a party into a person.

use super::address::Address;
use super::id::Id;
use serde::{Deserialize, Serialize};

crate::kind!(Person, "person");

/// The id of a person, minted by the relationships family.
pub type PersonId = Id<Person>;

/// Anyone who takes part.
///
/// JSON: `{"person": "<uuid>"}` or
/// `{"unresolved": {"address": "a@example.org", "name": "..."}}` (`name`
/// optional).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Party {
    Person(PersonId),
    Unresolved {
        address: Address,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
}

impl Party {
    pub fn person(&self) -> Option<&PersonId> {
        match self {
            Party::Person(p) => Some(p),
            Party::Unresolved { .. } => None,
        }
    }

    /// The address of an unresolved party.
    pub fn address(&self) -> Option<&Address> {
        match self {
            Party::Person(_) => None,
            Party::Unresolved { address, .. } => Some(address),
        }
    }
}
