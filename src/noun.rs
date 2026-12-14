//! The nouns of the calendar family.
//!
//! Each noun names the standard that carries it. Where a standard carries a
//! concept, the noun maps onto it without loss; fields we are not sure of are
//! left out on purpose (the design document lists them as open points).

use crate::id::*;
use crate::time::{Date, Instant, LocalTime, Span, Weekday, When, Zone, ZonedTime};
use crate::{Error, Result};

/// A calendar user address: an e-mail address, the form iCalendar writes as
/// `mailto:` in `ORGANIZER` and `ATTENDEE` (RFC 5545 `CAL-ADDRESS`).
/// Stored without the `mailto:` prefix, compared as given.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Address(String);

impl Address {
    pub fn parse(s: &str) -> Result<Self> {
        let s = s.strip_prefix("mailto:").unwrap_or(s);
        match s.split_once('@') {
            Some((local, domain))
                if !local.is_empty()
                    && !domain.is_empty()
                    && !domain.contains('@')
                    && !s.contains(char::is_whitespace) =>
            {
                Ok(Address(s.to_owned()))
            }
            _ => Err(Error::Invalid(format!("calendar address {s:?}"))),
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A person who owns calendars. JMAP: a `Principal` of type `individual`;
/// iCalendar: the `ORGANIZER` or `ATTENDEE` address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub id: PersonId,
    pub name: String,
    pub address: Address,
    /// The zone the person lives in; the default for their hours and views.
    pub zone: Zone,
}

/// A calendar: a named collection of events owned by one person.
/// CalDAV: a calendar collection; JMAP: `Calendar`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calendar {
    pub id: CalendarId,
    pub owner: PersonId,
    pub name: String,
}

/// iCalendar `STATUS` of an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventStatus {
    Tentative,
    Confirmed,
    Cancelled,
}

/// iCalendar `TRANSP`: whether the event makes its owner busy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Transparency {
    Busy,
    Free,
}

/// iCalendar `PARTSTAT` for events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PartStat {
    NeedsAction,
    Accepted,
    Declined,
    Tentative,
    Delegated,
}

/// iCalendar `CUTYPE`: what kind of calendar user takes part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UserKind {
    Individual,
    Group,
    Room,
    Resource,
    Unknown,
}

/// One participant of an event (iCalendar `ATTENDEE`, JMAP `Participant`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Participant {
    pub address: Address,
    pub name: Option<String>,
    pub kind: UserKind,
    pub status: PartStat,
}

/// An RFC 5545 `RRULE` value, kept verbatim so nothing is lost on the way
/// through. Expanding it is not this crate's job (open point).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RecurrenceRule(pub String);

/// An event in a calendar (iCalendar `VEVENT`, JMAP `CalendarEvent`).
///
/// Invariants: `uid` is non-empty and unique within its calendar;
/// `sequence` only grows (iTIP); `when` is valid by construction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub id: EventId,
    pub calendar: CalendarId,
    /// iCalendar `UID`: the id the standards use across systems. It is not
    /// our id; invitations and copies are matched on it.
    pub uid: String,
    /// iCalendar `SEQUENCE`.
    pub sequence: u32,
    pub title: String,
    pub when: When,
    pub location: Option<String>,
    pub description: Option<String>,
    pub status: EventStatus,
    pub transparency: Transparency,
    pub organizer: Option<Address>,
    pub participants: Vec<Participant>,
    pub recurrence: Option<RecurrenceRule>,
}

/// What a caller gives to create an event; the store assigns the id, the
/// sequence (0) and, if absent, the uid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewEvent {
    pub uid: Option<String>,
    pub title: String,
    pub when: When,
    pub location: Option<String>,
    pub description: Option<String>,
    pub status: EventStatus,
    pub transparency: Transparency,
    pub organizer: Option<Address>,
    pub participants: Vec<Participant>,
    pub recurrence: Option<RecurrenceRule>,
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
            transparency: Transparency::Busy,
            organizer: None,
            participants: Vec::new(),
            recurrence: None,
        }
    }
}

/// Busy time of one person in a window (iCalendar `VFREEBUSY`).
/// Invariant: `busy` is sorted, merged and inside `window`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreeBusy {
    pub owner: PersonId,
    pub window: Span,
    pub busy: Vec<Span>,
}

/// A recurring weekly window of work (iCalendar `VAVAILABILITY`, RFC 7953,
/// an `AVAILABLE` component with a weekly rule). Invariant: `from < to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WeeklyWindow {
    pub day: Weekday,
    pub from: LocalTime,
    pub to: LocalTime,
}

/// The windows of one date that replace the weekly ones; empty = not
/// working that day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateOverride {
    pub date: Date,
    pub windows: Vec<(LocalTime, LocalTime)>,
}

/// When a person can be booked, in their zone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkingHours {
    pub owner: PersonId,
    pub zone: Zone,
    pub weekly: Vec<WeeklyWindow>,
    pub overrides: Vec<DateOverride>,
}

/// Where a meeting happens (iCalendar `LOCATION`, or a link: JMAP
/// `virtualLocations`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// Nothing given.
    Unset,
    /// A place in the world, as text.
    Address(String),
    /// A fixed link.
    Link(String),
    /// A link made per booking by a place provider at confirmation
    /// (today: the meeting service of the studio family). A confirmed
    /// booking never keeps this value: it becomes a `Link`.
    Generated,
}

/// The lengths a meeting type offers, in minutes. Invariant: every length
/// is 1 to 1440, no length twice, the default is one of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lengths {
    default: u32,
    others: Vec<u32>,
}

impl Lengths {
    pub fn new(default: u32, others: &[u32]) -> Result<Self> {
        let mut all = vec![default];
        for &m in others {
            if all.contains(&m) {
                return Err(Error::Invalid(format!("length {m} given twice")));
            }
            all.push(m);
        }
        if all.iter().any(|&m| m == 0 || m > 1440) {
            return Err(Error::Invalid("a length is 1 to 1440 minutes".into()));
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
    pub fn all(&self) -> Vec<u32> {
        let mut v = vec![self.default];
        v.extend(&self.others);
        v
    }
}

/// A kind of meeting a person offers for booking. No standard carries it;
/// it is the booking world's own noun (calrs: event type).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingType {
    pub id: MeetingTypeId,
    pub owner: PersonId,
    pub title: String,
    pub lengths: Lengths,
    pub place: Place,
    /// The host must confirm each booking (else it is confirmed at once).
    pub needs_approval: bool,
    /// The calendar a confirmed booking is written into.
    pub calendar: CalendarId,
}

/// The person who books from outside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guest {
    pub name: String,
    pub address: Address,
    pub zone: Zone,
}

/// Where a booking stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BookingStatus {
    /// Waits for the host; holds its time.
    Requested,
    /// Holds its time; its event is in the host's calendar.
    Confirmed,
    Declined,
    /// A request nobody answered in time.
    Expired,
    Cancelled,
}

impl BookingStatus {
    /// Whether the booking holds its time.
    pub fn holds_time(self) -> bool {
        matches!(self, BookingStatus::Requested | BookingStatus::Confirmed)
    }
}

/// A booking of a meeting type by a guest. Not a standard noun; the event it
/// produces is an iCalendar `VEVENT`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Booking {
    pub id: BookingId,
    pub meeting_type: MeetingTypeId,
    pub host: PersonId,
    pub guest: Guest,
    pub start: ZonedTime,
    /// One of the meeting type's lengths.
    pub length_minutes: u32,
    pub status: BookingStatus,
    pub place: Place,
    /// The event in the host's calendar, once confirmed.
    pub event: Option<EventId>,
}

impl Booking {
    pub fn span(&self) -> Span {
        let start = self.start.at;
        Span::new(start, start.plus(i64::from(self.length_minutes) * 60))
            .expect("lengths are at least one minute")
    }
}

/// The iTIP method of a scheduling message (RFC 5546).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// A scheduling message about one event, to or from other calendar users
/// (iTIP, RFC 5546; carried by mail per iMIP, RFC 6047).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invitation {
    pub id: InvitationId,
    pub method: Method,
    /// The event's iCalendar `UID`.
    pub uid: String,
    /// The event's `SEQUENCE` at the time of the message.
    pub sequence: u32,
    pub from: Address,
    pub to: Vec<Address>,
    /// For `Reply`: the sender's answer.
    pub reply: Option<PartStat>,
}

/// When a reminder fires (iCalendar `VALARM` `TRIGGER`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trigger {
    /// Seconds before the event starts.
    BeforeStart(u32),
    /// At a fixed instant.
    At(Instant),
}

/// How a reminder reaches the person (iCalendar `ACTION`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReminderAction {
    Display,
    Email,
}

/// A reminder of an event (iCalendar `VALARM`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reminder {
    pub id: ReminderId,
    pub event: EventId,
    pub trigger: Trigger,
    pub action: ReminderAction,
    pub to: Address,
}

/// iCalendar `CUTYPE` `ROOM` or `RESOURCE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    Room,
    Equipment,
}

/// A room or a piece of equipment: a calendar user that can be invited
/// and booked (JMAP `Principal` of type `location` or `resource`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub id: ResourceId,
    pub name: String,
    pub kind: ResourceKind,
    pub address: Address,
}

/// What a person may do with a calendar shared to them (JMAP calendar
/// `shareWith` rights; CalDAV ACL privileges).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub calendar: CalendarId,
    pub person: PersonId,
    pub access: Access,
}
