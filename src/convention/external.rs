//! Ids of products and the adapter's durable id map.
//!
//! A product's id (a booking service's uid, an iCalendar `UID`, an RFC 5322
//! `Message-Id`, a directory user name, a payment provider's charge id) is
//! never one of ours. It is an [`External`]: the system, the kind of thing
//! in that system and the value as the system writes it. An adapter keeps
//! the pairs of our id and the product's id in an [`IdMap`] that survives
//! restarts.

use super::Result;
use super::agent::Refusal;
use super::id::AnyId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Mutex;

/// A product's id. `system` and `kind` are `[a-z0-9][a-z0-9._-]{0,63}`;
/// `value` is 1 to 1024 characters, kept exactly.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct External {
    pub system: String,
    pub kind: String,
    pub value: String,
}

fn check_word(what: &str, s: &str) -> Result<()> {
    let mut b = s.bytes();
    let ok = s.len() <= 64
        && b.next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && b.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c));
    if ok {
        Ok(())
    } else {
        Err(Refusal::invalid(format!(
            "external {what} {s:?}: [a-z0-9][a-z0-9._-]{{0,63}}"
        )))
    }
}

impl External {
    pub fn new(system: &str, kind: &str, value: &str) -> Result<Self> {
        let e = External {
            system: system.to_owned(),
            kind: kind.to_owned(),
            value: value.to_owned(),
        };
        e.check()?;
        Ok(e)
    }

    pub fn check(&self) -> Result<()> {
        check_word("system", &self.system)?;
        check_word("kind", &self.kind)?;
        if self.value.is_empty() || self.value.chars().count() > 1024 {
            return Err(Refusal::invalid("external value: 1 to 1024 characters"));
        }
        Ok(())
    }
}

/// The durable map between our ids and a product's ids, one per adapter.
///
/// Rules (the contract test [`id_map`] checks them):
/// * `bind` is safe to repeat: binding the same pair again changes nothing;
/// * a product's id is bound to at most one of ours (`conflict` otherwise);
/// * one of our ids has at most one product id per system and kind
///   (`conflict` otherwise);
/// * the map survives a restart of the adapter (an in-memory map is for
///   tests only).
pub trait IdMap: Send + Sync {
    fn bind(&self, ours: &AnyId, theirs: &External) -> impl Future<Output = Result<()>> + Send;
    fn ours(&self, theirs: &External) -> impl Future<Output = Result<Option<AnyId>>> + Send;
    fn theirs(
        &self,
        ours: &AnyId,
        system: &str,
        kind: &str,
    ) -> impl Future<Output = Result<Option<External>>> + Send;
}

/// An id map in memory, for tests only.
#[derive(Default)]
pub struct MemoryIdMap {
    pairs: Mutex<BTreeMap<External, AnyId>>,
}

impl IdMap for MemoryIdMap {
    async fn bind(&self, ours: &AnyId, theirs: &External) -> Result<()> {
        theirs.check()?;
        let mut pairs = self.pairs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(bound) = pairs.get(theirs) {
            return if bound == ours {
                Ok(())
            } else {
                Err(Refusal::conflict(format!(
                    "{}/{} {} is bound to {bound}",
                    theirs.system, theirs.kind, theirs.value
                )))
            };
        }
        if pairs
            .iter()
            .any(|(e, o)| o == ours && e.system == theirs.system && e.kind == theirs.kind)
        {
            return Err(Refusal::conflict(format!(
                "{ours} already has a {}/{} id",
                theirs.system, theirs.kind
            )));
        }
        pairs.insert(theirs.clone(), *ours);
        Ok(())
    }

    async fn ours(&self, theirs: &External) -> Result<Option<AnyId>> {
        let pairs = self.pairs.lock().unwrap_or_else(|e| e.into_inner());
        Ok(pairs.get(theirs).cloned())
    }

    async fn theirs(&self, ours: &AnyId, system: &str, kind: &str) -> Result<Option<External>> {
        let pairs = self.pairs.lock().unwrap_or_else(|e| e.into_inner());
        Ok(pairs
            .iter()
            .find(|(e, o)| *o == ours && e.system == system && e.kind == kind)
            .map(|(e, _)| e.clone()))
    }
}

/// The contract test of an id map.
pub async fn id_map<M: IdMap>(m: &M) {
    let ours = AnyId::mint().expect("mint");
    let other = AnyId::mint().expect("mint");
    let theirs = External::new("calrs", "booking", "uid-1").expect("external");
    m.bind(&ours, &theirs).await.expect("bind");
    m.bind(&ours, &theirs)
        .await
        .expect("bind is safe to repeat");
    assert_eq!(m.ours(&theirs).await.expect("ours"), Some(ours));
    assert_eq!(
        m.theirs(&ours, "calrs", "booking").await.expect("theirs"),
        Some(theirs.clone())
    );
    assert_eq!(
        m.bind(&other, &theirs).await.map_err(|r| r.code),
        Err(super::agent::Code::Conflict),
        "a product id maps to one of ours"
    );
    let second = External::new("calrs", "booking", "uid-2").expect("external");
    assert_eq!(
        m.bind(&ours, &second).await.map_err(|r| r.code),
        Err(super::agent::Code::Conflict),
        "one product id per system and kind"
    );
    let unknown = External::new("calrs", "booking", "uid-3").expect("external");
    assert_eq!(m.ours(&unknown).await.expect("ours"), None);
}
