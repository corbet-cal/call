//! The event envelope: a CloudEvents 1.0 event in the JSON event format.
//!
//! The owner's ruling (`CONVENTIONS.md`): every event a
//! family publishes is a CloudEvents 1.0 event. The standard attributes
//! carry what happened and where:
//!
//! | CloudEvents | Here | Value |
//! |---|---|---|
//! | `specversion` | (fixed) | `1.0` |
//! | `id` | [`Envelope::id`] | a UUID; receivers handle each id once |
//! | `source` | [`Envelope::source`] | `/<family>/<slot>` or `/<family>/<slot>/<adapter>` |
//! | `type` | [`Envelope::kind`] | `<family>.<noun>.<past verb>` |
//! | `subject` | [`Envelope::subject`] | the UUID of the noun the event is about |
//! | `time` | [`Envelope::at`] | RFC 3339, UTC, milliseconds |
//! | `datacontenttype` | (fixed) | `application/json` |
//! | `data` | [`Envelope::data`] | ids and state only, never other people's personal fields |
//!
//! CloudEvents has no attribute for why something happened, who did it, the
//! process run or the contract version. These travel as CloudEvents
//! EXTENSION attributes (lowercase letters and digits, as the specification
//! requires), defined by this convention:
//!
//! | Extension | Meaning |
//! |---|---|
//! | `causationid` | the `id` of the event this one reacted to |
//! | `origin` | instead of `causationid`: the outside stimulus, `<system>/<kind>/<value>` |
//! | `correlationid` | the process run: the same value on every event of one run |
//! | `actor` | `person/<uuid>`, `agent/<uuid of the person>/<agent name>`, `rule/<family>.<slot>.<rule>` or `outside/<system>/<kind>/<value>` |
//! | `contract` | the major version of the emitting family's contract (integer) |
//!
//! The names `causationid` and `correlationid` follow the usage of event
//! stores and messaging libraries; W3C Trace Context (`traceparent`) may be
//! carried beside them for tracing, but it does not name the causing event.

use super::Result;
use super::agent::Refusal;
use super::external::External;
use super::id::{AnyId, Id};
use super::party::PersonId;
use super::time::Instant;
use serde::{Deserialize, Serialize};

crate::kind!(EnvelopeKind, "envelope");
crate::kind!(Run, "run");

/// The id of an envelope (the CloudEvents `id`).
pub type EnvelopeId = Id<EnvelopeKind>;
/// The id of one run of a process (the `correlationid` extension).
pub type RunId = Id<Run>;

fn word(s: &str, min: usize, max: usize) -> bool {
    let mut b = s.bytes();
    (min..=max).contains(&s.len())
        && b.next().is_some_and(|c| c.is_ascii_lowercase())
        && b.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

/// A family prefix: 2 to 4 lowercase letters (`cal`, `cml`, `crm`, `cst`).
pub fn is_family(s: &str) -> bool {
    (2..=4).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_lowercase())
}

/// A slot letter: one of `a` to `z`.
pub fn is_slot(s: &str) -> bool {
    s.len() == 1 && s.bytes().all(|c| c.is_ascii_lowercase())
}

/// Checks `<family>.<noun>.<past verb>`, for example `cal.booking.confirmed`.
pub fn check_kind(kind: &str) -> Result<()> {
    let parts: Vec<&str> = kind.split('.').collect();
    match parts.as_slice() {
        [f, noun, verb] if is_family(f) && word(noun, 1, 32) && word(verb, 1, 32) => Ok(()),
        _ => Err(Refusal::invalid(format!(
            "event type {kind:?}: <family>.<noun>.<past verb>"
        ))),
    }
}

/// Checks `<family>.<slot>.<verb>`: an operation or a rule.
pub fn check_operation(name: &str) -> Result<()> {
    let parts: Vec<&str> = name.split('.').collect();
    match parts.as_slice() {
        [f, s, verb] if is_family(f) && is_slot(s) && word(verb, 1, 48) => Ok(()),
        _ => Err(Refusal::invalid(format!(
            "operation {name:?}: <family>.<slot>.<verb>"
        ))),
    }
}

/// Who emitted an envelope (the CloudEvents `source`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub family: String,
    pub slot: String,
    /// The adapter and product version, when an adapter emitted it.
    pub adapter: Option<String>,
}

impl Source {
    pub fn new(family: &str, slot: char, adapter: Option<&str>) -> Self {
        Source {
            family: family.to_owned(),
            slot: slot.to_string(),
            adapter: adapter.map(str::to_owned),
        }
    }

    fn parse(s: &str) -> Result<Self> {
        let bad = || Refusal::invalid(format!("source {s:?}: /<family>/<slot>[/<adapter>]"));
        let rest = s.strip_prefix('/').ok_or_else(bad)?;
        let mut parts = rest.splitn(3, '/');
        let family = parts.next().filter(|f| is_family(f)).ok_or_else(bad)?;
        let slot = parts.next().filter(|f| is_slot(f)).ok_or_else(bad)?;
        let adapter = parts.next();
        if adapter
            .is_some_and(|a| a.is_empty() || !a.bytes().all(|b| b.is_ascii_graphic() && b != b'/'))
        {
            return Err(bad());
        }
        Ok(Source {
            family: family.to_owned(),
            slot: slot.to_owned(),
            adapter: adapter.map(str::to_owned),
        })
    }

    fn text(&self) -> String {
        match &self.adapter {
            Some(a) => format!("/{}/{}/{a}", self.family, self.slot),
            None => format!("/{}/{}", self.family, self.slot),
        }
    }
}

/// Why something happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The envelope this reacted to (`causationid`).
    Event(EnvelopeId),
    /// A stimulus from outside our families: a web request, a product's
    /// webhook, a mail from a stranger (`origin`). The chain starts here.
    Outside(External),
}

/// Who did it (the `actor` extension).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Actor {
    /// A person acting directly.
    Person(PersonId),
    /// An agent acting for a person, within a grant.
    Agent { name: String, for_person: PersonId },
    /// A rule of a slot (a timer, a reaction to an event):
    /// `<family>.<slot>.<rule>`.
    Rule(String),
    /// Someone outside, known only to a product (a guest on a web page).
    Outside(External),
}

fn external_text(e: &External) -> String {
    format!("{}/{}/{}", e.system, e.kind, e.value)
}

fn parse_external(s: &str) -> Result<External> {
    let mut p = s.splitn(3, '/');
    match (p.next(), p.next(), p.next()) {
        (Some(sys), Some(kind), Some(value)) => External::new(sys, kind, value),
        _ => Err(Refusal::invalid(format!(
            "outside reference {s:?}: <system>/<kind>/<value>"
        ))),
    }
}

impl Actor {
    pub fn check(&self) -> Result<()> {
        match self {
            Actor::Person(_) => Ok(()),
            Actor::Agent { name, .. } if !name.trim().is_empty() && name.len() <= 128 => Ok(()),
            Actor::Agent { .. } => Err(Refusal::invalid("agent name: 1 to 128 characters")),
            Actor::Rule(rule) => check_operation(rule),
            Actor::Outside(e) => e.check(),
        }
    }

    /// The person on whose behalf the actor acts, if any.
    pub fn for_person(&self) -> Option<&PersonId> {
        match self {
            Actor::Person(p) | Actor::Agent { for_person: p, .. } => Some(p),
            Actor::Rule(_) | Actor::Outside(_) => None,
        }
    }

    /// A rule of a slot.
    pub fn rule(name: &str) -> Self {
        Actor::Rule(name.to_owned())
    }

    pub fn text(&self) -> String {
        match self {
            Actor::Person(p) => format!("person/{p}"),
            Actor::Agent { name, for_person } => format!("agent/{for_person}/{name}"),
            Actor::Rule(r) => format!("rule/{r}"),
            Actor::Outside(e) => format!("outside/{}", external_text(e)),
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        let bad = || Refusal::invalid(format!("actor {s:?}"));
        let (tag, rest) = s.split_once('/').ok_or_else(bad)?;
        let actor = match tag {
            "person" => Actor::Person(PersonId::parse(rest)?),
            "agent" => {
                let (p, name) = rest.split_once('/').ok_or_else(bad)?;
                Actor::Agent {
                    name: name.to_owned(),
                    for_person: PersonId::parse(p)?,
                }
            }
            "rule" => Actor::Rule(rest.to_owned()),
            "outside" => Actor::Outside(parse_external(rest)?),
            _ => return Err(bad()),
        };
        actor.check()?;
        Ok(actor)
    }
}

impl Serialize for Actor {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.text())
    }
}

impl<'de> Deserialize<'de> for Actor {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Actor::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// The envelope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Wire", into = "Wire")]
pub struct Envelope {
    pub id: EnvelopeId,
    pub at: Instant,
    pub source: Source,
    /// `<family>.<noun>.<past verb>` (the CloudEvents `type`).
    pub kind: String,
    /// The noun the event is about.
    pub subject: AnyId,
    pub cause: Cause,
    pub run: Option<RunId>,
    pub actor: Actor,
    /// The major version of the emitting family's contract.
    pub contract: u16,
    /// Ids and state, as a JSON object.
    pub data: serde_json::Value,
}

/// The CloudEvents JSON event format, with our extensions.
#[derive(Serialize, Deserialize)]
struct Wire {
    specversion: String,
    id: String,
    source: String,
    #[serde(rename = "type")]
    kind: String,
    subject: String,
    time: String,
    #[serde(default)]
    datacontenttype: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    causationid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    correlationid: Option<String>,
    actor: String,
    contract: u16,
    data: serde_json::Value,
}

impl From<Envelope> for Wire {
    fn from(e: Envelope) -> Wire {
        let (causationid, origin) = match &e.cause {
            Cause::Event(id) => (Some(id.to_string()), None),
            Cause::Outside(x) => (None, Some(external_text(x))),
        };
        Wire {
            specversion: "1.0".into(),
            id: e.id.to_string(),
            source: e.source.text(),
            kind: e.kind,
            subject: e.subject.to_string(),
            time: e.at.to_string(),
            datacontenttype: Some("application/json".into()),
            causationid,
            origin,
            correlationid: e.run.map(|r| r.to_string()),
            actor: e.actor.text(),
            contract: e.contract,
            data: e.data,
        }
    }
}

impl TryFrom<Wire> for Envelope {
    type Error = Refusal;
    fn try_from(w: Wire) -> Result<Envelope> {
        if w.specversion != "1.0" {
            return Err(Refusal::invalid("specversion must be 1.0"));
        }
        if w.datacontenttype
            .as_deref()
            .is_some_and(|t| t != "application/json")
        {
            return Err(Refusal::invalid("datacontenttype must be application/json"));
        }
        let cause = match (w.causationid, w.origin) {
            (Some(c), None) => Cause::Event(EnvelopeId::parse(&c)?),
            (None, Some(o)) => Cause::Outside(parse_external(&o)?),
            _ => {
                return Err(Refusal::invalid(
                    "exactly one of causationid and origin is required",
                ));
            }
        };
        let e = Envelope {
            id: EnvelopeId::parse(&w.id)?,
            at: Instant::parse(&w.time)?,
            source: Source::parse(&w.source)?,
            kind: w.kind,
            subject: AnyId::parse(&w.subject)?,
            cause,
            run: w.correlationid.map(|r| RunId::parse(&r)).transpose()?,
            actor: Actor::parse(&w.actor)?,
            contract: w.contract,
            data: w.data,
        };
        e.check()?;
        Ok(e)
    }
}

impl Envelope {
    /// Checks the rules a type cannot hold: the type's form and family, the
    /// actor, the data being an object, no envelope causing itself.
    pub fn check(&self) -> Result<()> {
        check_kind(&self.kind)?;
        if self.kind.split('.').next() != Some(self.source.family.as_str()) {
            return Err(Refusal::invalid(format!(
                "type {} is not of family {}",
                self.kind, self.source.family
            )));
        }
        self.actor.check()?;
        if self.cause == Cause::Event(self.id) {
            return Err(Refusal::invalid("an envelope cannot cause itself"));
        }
        if !self.data.is_object() {
            return Err(Refusal::invalid("data must be a JSON object"));
        }
        Ok(())
    }

    /// The family that emitted the envelope.
    pub fn family(&self) -> &str {
        &self.source.family
    }
}
