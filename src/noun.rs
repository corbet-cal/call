//! The nouns of the calendar family.
//!
//! Each noun names the standard that carries it. JSON member names follow
//! JSCalendar (RFC 8984) and JMAP for Calendars wherever they have one;
//! the rest are ours and camelCase like them.
//!
//! The calendar has no Person noun: a person belongs to the relationships
//! family. Nouns hold a [`PersonId`] (our members, hosts, owners) or a
//! [`Party`] (anyone who takes part). Party fields are other people's
//! personal data: they are never copied into change events, and
//! [`crate::store::PersonalData::erase`] removes them by person or address
//! (an erased party reads as `None`).

use crate::Result;
use crate::convention::address::Address;
use crate::convention::agent::Refusal;
use crate::convention::id::AnyId;
use crate::convention::party::Party;
use crate::id::*;
use crate::time::{Date, Instant, LocalTime, Span, Weekday, When, Zone};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A calendar: a named collection of events owned by one person.
/// CalDAV: a calendar collection; JMAP: `Calendar`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    pub id: CalendarId,
    pub owner: PersonId,
    pub name: String,
}

/// JSCalendar `status` of an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventStatus {
    Tentative,
    Confirmed,
    Cancelled,
}

/// JSCalendar `freeBusyStatus`: whether the event makes its owner busy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FreeBusyStatus {
    Busy,
    Free,
}

/// JSCalendar `participationStatus` (iCalendar `PARTSTAT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ParticipationStatus {
    NeedsAction,
    Accepted,
    Declined,
    Tentative,
    Delegated,
}

/// JSCalendar participant `kind` (iCalendar `CUTYPE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParticipantKind {
    Individual,
    Group,
    Location,
    Resource,
}

/// Where scheduling messages for a participant go. JSON: the JSCalendar
/// `sendTo` map, `{"imip": "mailto:..."}` or `{"other": "tel:..."}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    try_from = "BTreeMap<String, String>",
    into = "BTreeMap<String, String>"
)]
pub struct SendTo(pub Address);

impl From<SendTo> for BTreeMap<String, String> {
    fn from(s: SendTo) -> Self {
        let key = if s.0.is_email() { "imip" } else { "other" };
        BTreeMap::from([(key.to_owned(), s.0.uri())])
    }
}

impl TryFrom<BTreeMap<String, String>> for SendTo {
    type Error = Refusal;
    fn try_from(m: BTreeMap<String, String>) -> Result<Self> {
        let mut it = m.into_iter();
        let bad = || Refusal::invalid("sendTo holds one URI: imip for mailto:, other for tel:");
        match (it.next(), it.next()) {
            (Some((k, uri)), None) => {
                let a = Address::parse(&uri)?;
                let scheme_ok = if a.is_email() {
                    k == "imip" && uri.starts_with("mailto:")
                } else {
                    k == "other" && uri.starts_with("tel:")
                };
                if scheme_ok && a.uri() == uri {
                    Ok(SendTo(a))
                } else {
                    Err(bad())
                }
            }
            _ => Err(bad()),
        }
    }
}

/// One participant of an event (JSCalendar `Participant`, iCalendar
/// `ATTENDEE`). The address is what the standard schedules by; the party
/// says who it is to us. For an unresolved party both carry the same
/// address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Participant {
    pub party: Party,
    pub send_to: SendTo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ParticipantKind>,
    pub participation_status: ParticipationStatus,
}

/// JSCalendar `frequency`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Frequency {
    Yearly,
    Monthly,
    Weekly,
    Daily,
    Hourly,
    Minutely,
    Secondly,
}

/// JSCalendar `NDay`: a weekday, optionally its n-th in the period.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NDay {
    pub day: Weekday,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nth_of_period: Option<i32>,
}

/// A JSCalendar `RecurrenceRule` (RFC 8984 section 4.3.3), the members
/// used in practice. Kept as data: expanding it is the store's job, not
/// this crate's. `until` is a JSCalendar `LocalDateTime` text.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecurrenceRule {
    pub frequency: Frequency,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by_day: Vec<NDay>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by_month_day: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by_month: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
}

/// An entry in a calendar (iCalendar `VEVENT`, JSCalendar `Event`, JMAP
/// `CalendarEvent`).
///
/// Invariants: `uid` is non-empty and unique within its calendar;
/// `sequence` only grows (iTIP); `when` is valid by construction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEvent {
    pub id: CalendarEventId,
    /// JMAP `calendarIds` holds a set; ours is one calendar.
    pub calendar: CalendarId,
    /// iCalendar `UID` / JSCalendar `uid`: the standards' id across
    /// systems, not ours. Invitations and copies are matched on it.
    pub uid: String,
    pub sequence: u32,
    pub title: String,
    #[serde(flatten)]
    pub when: When,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub status: EventStatus,
    pub free_busy_status: FreeBusyStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organizer: Option<Participant>,
    #[serde(default)]
    pub participants: Vec<Participant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recurrence_rules: Vec<RecurrenceRule>,
}

/// What a caller gives to create an event; the store assigns the id, the
/// sequence (0) and, if absent, the uid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub title: String,
    #[serde(flatten)]
    pub when: When,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub status: EventStatus,
    pub free_busy_status: FreeBusyStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organizer: Option<Participant>,
    #[serde(default)]
    pub participants: Vec<Participant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recurrence_rules: Vec<RecurrenceRule>,
}

impl NewEvent {
    /// A plain busy, confirmed event with only a title and a time.
    pub fn simple(title: &str, when: When) -> Self {
        NewEvent {
            uid: None,
            title: title.to_owned(),
            when,
            location: None,
            description: None,
            status: EventStatus::Confirmed,
            free_busy_status: FreeBusyStatus::Busy,
            organizer: None,
            participants: Vec::new(),
            recurrence_rules: Vec::new(),
        }
    }
}

/// Busy time of one person in a window (iCalendar `VFREEBUSY`).
/// Invariant: `busy` is sorted, merged and inside `window`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreeBusy {
    pub owner: PersonId,
    pub window: Span,
    pub busy: Vec<Span>,
}

/// A recurring weekly window of work (iCalendar `VAVAILABILITY`, RFC 7953,
/// an `AVAILABLE` component with a weekly rule). Invariant: `from < to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyWindow {
    pub day: Weekday,
    pub from: LocalTime,
    pub to: LocalTime,
}

/// A window of one day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayWindow {
    pub from: LocalTime,
    pub to: LocalTime,
}

/// The windows of one date that replace the weekly ones; empty = not
/// working that day.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DateOverride {
    pub date: Date,
    pub windows: Vec<DayWindow>,
}

/// When a person can be booked, in a zone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkingHours {
    pub owner: PersonId,
    pub time_zone: Zone,
    pub weekly: Vec<WeeklyWindow>,
    pub overrides: Vec<DateOverride>,
}

/// Where a meeting happens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// Nothing given.
    Unset,
    /// A place in the world, as text (JSCalendar `locations`).
    Address(String),
    /// A fixed link (JSCalendar `virtualLocations`).
    Link(String),
    /// A meeting session another family opened for this booking: its id
    /// in that family and the link to join.
    Session { session: AnyId, link: String },
    /// Made per booking by a [`crate::slots::b::PlaceProvider`] at
    /// confirmation. A confirmed booking never keeps this value.
    Generated,
}

/// The lengths a meeting type offers, in minutes. Invariant: every length
/// is 1 to 1440, no length twice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "LengthsWire")]
pub struct Lengths {
    default: u32,
    others: Vec<u32>,
}

#[derive(Deserialize)]
struct LengthsWire {
    default: u32,
    #[serde(default)]
    others: Vec<u32>,
}

impl TryFrom<LengthsWire> for Lengths {
    type Error = Refusal;
    fn try_from(w: LengthsWire) -> Result<Self> {
        Lengths::new(w.default, &w.others)
    }
}

impl Lengths {
    pub fn new(default: u32, others: &[u32]) -> Result<Self> {
        let mut all = vec![default];
        for &m in others {
            if all.contains(&m) {
                return Err(Refusal::invalid(format!("length {m} given twice")));
            }
            all.push(m);
        }
        if all.iter().any(|&m| m == 0 || m > 1440) {
            return Err(Refusal::invalid("a length is 1 to 1440 minutes"));
        }
        Ok(Lengths {
            default,
            others: others.to_vec(),
        })
    }
    pub fn single(minutes: u32) -> Result<Self> {
        Self::new(minutes, &[])
    }
    pub fn default_minutes(&self) -> u32 {
        self.default
    }
    pub fn offers(&self, minutes: u32) -> bool {
        self.default == minutes || self.others.contains(&minutes)
    }
}

/// A kind of meeting a person offers for booking. No standard carries it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingType {
    pub id: MeetingTypeId,
    pub owner: PersonId,
    pub title: String,
    pub lengths: Lengths,
    pub place: Place,
    /// The host confirms each booking.
    pub needs_approval: bool,
    /// The guest pays before the booking is confirmed (the price is the
    /// money family's).
    pub needs_payment: bool,
    /// The calendar a confirmed booking is written into.
    pub calendar: CalendarId,
}

/// A personal booking link for a known party, so that a booking can be
/// traced to what offered it (a mail, an agent's reply). No standard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub id: OfferId,
    pub meeting_type: MeetingTypeId,
    /// Personal; `None` after erasure.
    pub party: Option<Party>,
    pub expires: Instant,
    /// The booking made through it; an offer is used once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_by: Option<BookingId>,
}

/// Where a booking stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BookingStatus {
    /// Waits for the host or for payment; holds its time.
    Requested,
    /// Holds its time; its event is in the host's calendar.
    Confirmed,
    Declined,
    /// A request nobody answered in time (the core's timer).
    Expired,
    Cancelled,
}

impl BookingStatus {
    /// Whether the booking holds its time.
    pub fn holds_time(self) -> bool {
        matches!(self, BookingStatus::Requested | BookingStatus::Confirmed)
    }
}

/// A guest's booking of a meeting type. Not a standard noun; the event it
/// produces is a `VEVENT`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Booking {
    pub id: BookingId,
    pub meeting_type: MeetingTypeId,
    pub host: PersonId,
    /// Personal; `None` after erasure.
    pub guest: Option<Party>,
    /// The zone the guest booked in (shown to them in it).
    pub booked_in_zone: Zone,
    pub start: Instant,
    /// One of the meeting type's lengths.
    pub length_minutes: u32,
    pub status: BookingStatus,
    pub place: Place,
    /// The event in the host's calendar, once confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<CalendarEventId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<OfferId>,
    /// The money family's id of the payment, once one is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payment: Option<AnyId>,
}

impl Booking {
    pub fn span(&self) -> Span {
        Span::new(
            self.start,
            self.start.plus_minutes(i64::from(self.length_minutes)),
        )
        .expect("lengths are at least one minute")
    }
}

/// The iTIP method of a scheduling message (RFC 5546).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Method {
    Publish,
    Request,
    Reply,
    Add,
    Cancel,
    Refresh,
    Counter,
    DeclineCounter,
}

/// A scheduling message about one event (iTIP, RFC 5546), carried by a mail
/// of the mail family (iMIP, RFC 6047).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    pub id: InvitationId,
    pub method: Method,
    /// The event's iCalendar `UID`.
    pub uid: String,
    /// The event's `SEQUENCE` at the time of the message.
    pub sequence: u32,
    pub from: Address,
    pub to: Vec<Address>,
    /// For `reply`: the sender's answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<ParticipationStatus>,
    /// The mail that carried it: its RFC 5322 `Message-Id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_by: Option<crate::convention::external::External>,
}

/// When a reminder fires (iCalendar `VALARM` `TRIGGER`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trigger {
    /// Minutes before the event starts.
    BeforeStart(u32),
    /// At a fixed instant.
    At(Instant),
}

/// A reminder of an event (iCalendar `VALARM`, JSCalendar `alerts`). It is
/// delivered by the mail family's send operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub id: ReminderId,
    pub event: CalendarEventId,
    pub trigger: Trigger,
    /// Personal; `None` after erasure.
    pub to: Option<Party>,
}

/// What a person may do with a calendar shared to them (JMAP calendar
/// `shareWith` rights; CalDAV ACL privileges).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    /// See busy times only.
    FreeBusy,
    Read,
    /// Read and change events.
    Write,
    /// Write and share further.
    Manage,
}

/// One person's access to one calendar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Share {
    pub calendar: CalendarId,
    pub person: PersonId,
    pub access: Access,
}
