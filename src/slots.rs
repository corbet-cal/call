//! One interface per slot, `a` to `z`.
//!
//! A slot's trait says what the slot OFFERS. Its hooks are the
//! [`crate::change::Change`] variants it emits (named in each module) and the
//! plug-in traits it calls (such as [`b::PlaceProvider`]). A slot an adopted
//! product serves today gets an adapter that implements the trait over the
//! product's network interface, in the slot's own repository; nothing else
//! speaks to the product.
//!
//! Traits marked **Unstable** have a written promise and no decided
//! operations yet. They exist so that code can name the slot; they gain
//! operations, with a contract version bump, when the slot is first used.

use crate::Result;
use crate::change::Envelope;
use crate::id::*;
use crate::noun::*;
use crate::time::{Instant, Span, Zone, ZonedTime};

/// `a` agent: the interface agents use. Operations follow the shape of the
/// Model Context Protocol (named tools, JSON input and output), so one
/// adapter can serve them to any agent. No changes emitted.
pub mod a {
    use super::*;

    /// One tool an agent may call.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ToolSpec {
        pub name: String,
        pub description: String,
        /// JSON Schema of the input, as text.
        pub input_schema: String,
    }

    pub trait Agent {
        fn tools(&self) -> Result<Vec<ToolSpec>>;
        /// Calls a tool with JSON input; answers JSON. Unknown tool:
        /// `NotFound`.
        fn call(&self, tool: &str, input: &str) -> Result<String>;
    }
}

/// `b` booking: meeting types offered for booking and the bookings made.
/// Emits `booking.requested`, `.confirmed`, `.declined`, `.expired`,
/// `.cancelled`, `.rescheduled`. Calls a [`PlaceProvider`] at confirmation
/// when the meeting type's place is `Generated`.
pub mod b {
    use super::*;
    use crate::change::Party;

    /// What a guest asks for.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct BookingRequest {
        pub meeting_type: MeetingTypeId,
        pub guest: Guest,
        pub start: ZonedTime,
        /// `None`: the type's default length.
        pub length_minutes: Option<u32>,
    }

    /// Rules (contract-tested):
    /// * a length the type does not offer is `Invalid`;
    /// * a start that is not a free slot is `Conflict`;
    /// * a type that needs approval gives `Requested`, else `Confirmed`;
    /// * `Requested` and `Confirmed` hold their time (busy for the host);
    /// * a confirmed booking has its event in the type's calendar and a
    ///   place that is not `Generated`;
    /// * moves: confirm and decline only from `Requested`; cancel and
    ///   reschedule only from `Requested` or `Confirmed`; anything else is
    ///   `Conflict`.
    pub trait Bookings {
        fn meeting_types(&self, owner: &PersonId) -> Result<Vec<MeetingType>>;
        /// Free starts for the type in the window, as spans of the length.
        fn slots(
            &self,
            meeting_type: &MeetingTypeId,
            window: Span,
            length_minutes: Option<u32>,
        ) -> Result<Vec<Span>>;
        fn book(&self, request: BookingRequest) -> Result<Booking>;
        fn booking(&self, id: &BookingId) -> Result<Booking>;
        fn confirm(&self, id: &BookingId) -> Result<Booking>;
        fn decline(&self, id: &BookingId) -> Result<Booking>;
        fn cancel(&self, id: &BookingId, by: Party) -> Result<Booking>;
        fn reschedule(&self, id: &BookingId, start: ZonedTime) -> Result<Booking>;
    }

    /// The plug-in point for meeting places: another family (today the
    /// studio's meeting service) makes the link for a booking.
    pub trait PlaceProvider {
        fn place_for(&self, booking: &Booking) -> Result<Place>;
    }
}

/// `c` checks: canaries that prove the family works end to end.
/// Emits `check.failed`.
pub mod c {

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Outcome {
        Pass,
        Fail(String),
    }

    pub trait Check {
        fn name(&self) -> &str;
        fn run(&self) -> Outcome;
    }
}

/// `d` desktop: what the desktop bar shows. **Unstable.**
pub mod d {
    pub trait Desktop {}
}

/// `e` events: change events published for other systems. The sink makes
/// delivery idempotent on the envelope id.
pub mod e {
    use super::*;

    pub trait ChangeSink {
        fn publish(&self, envelope: &Envelope) -> Result<()>;
    }
}

/// `f` free/busy: working hours, busy time, finding a common free time.
/// No changes emitted (hours changes are an open point).
pub mod f {
    use super::*;

    /// Rules (contract-tested): busy time comes from busy, not cancelled
    /// events and from bookings that hold their time; a found time has the
    /// asked length, lies in the window, in every person's hours and in
    /// nobody's busy time.
    pub trait Availability {
        fn working_hours(&self, person: &PersonId) -> Result<WorkingHours>;
        fn set_working_hours(&self, hours: WorkingHours) -> Result<()>;
        fn free_busy(&self, person: &PersonId, window: Span) -> Result<FreeBusy>;
        fn find_time(
            &self,
            people: &[PersonId],
            window: Span,
            length_minutes: u32,
        ) -> Result<Vec<Span>>;
    }
}

/// `g` gateway: links that copy outside calendars into ours and ours out.
/// Emits `sync.ran`.
pub mod g {
    use super::*;

    /// A calendar on either side of a link.
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub enum CalendarRef {
        Ours(CalendarId),
        /// A provider's calendar, by provider and the name it shows.
        Outside {
            provider: String,
            name: String,
        },
    }

    /// What a copy carries besides the time.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Carries {
        pub title: bool,
        pub description: bool,
        pub location: bool,
    }

    /// One direction of copying: every event of `from` appears in `to`.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct SyncLink {
        pub from: CalendarRef,
        pub to: CalendarRef,
        pub carries: Carries,
    }

    /// Rules (contract-tested): `set_links` replaces the owner's whole list;
    /// a calendar that is the destination of one link may not be the source
    /// of another (no copy of a copy: that is how echoes start), and a link
    /// may not point at itself; both are `Invalid`.
    pub trait Gateway {
        fn links(&self, owner: &PersonId) -> Result<Vec<SyncLink>>;
        fn set_links(&self, owner: &PersonId, links: Vec<SyncLink>) -> Result<()>;
    }
}

/// `h` hooks: things happening elsewhere that create calendar events.
/// **Unstable.**
pub mod h {
    pub trait Intake {}
}

/// `i` import: calendars from files, feeds and old systems. **Unstable**
/// (today an import is a series of `create_event` calls).
pub mod i {
    pub trait Import {}
}

/// `j` journal: our own lasting record, in our format. Every envelope that
/// passes `e` is appended here; bookings are the record that matters most.
pub mod j {
    use super::*;

    /// Rules (contract-tested): appending the same envelope twice keeps one;
    /// the same id with other content is `Conflict`; `read` returns
    /// envelopes in append order after the given id.
    pub trait Journal {
        fn append(&self, envelope: &Envelope) -> Result<()>;
        fn read(&self, after: Option<&ChangeId>, limit: usize) -> Result<Vec<Envelope>>;
    }
}

/// `k` keys: the state of credentials the family holds for outside
/// calendars. Never a value.
pub mod k {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CredentialState {
        Valid,
        ExpiresAt(Instant),
        NeedsRenewal,
        Missing,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Credential {
        /// What it is for, such as the provider and account.
        pub name: String,
        pub state: CredentialState,
    }

    pub trait Keys {
        fn credentials(&self, owner: &PersonId) -> Result<Vec<Credential>>;
    }
}

/// `l` library: this crate. Its interface is [`crate::store::CalendarStore`]
/// and the nouns; no further trait.
pub mod l {}

/// `m` monitoring: health and counts of the family. **Unstable.**
pub mod m {
    pub trait Monitor {}
}

/// `n` notify: reminders reach people. Emits `reminder.due`.
pub mod n {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Due {
        pub reminder: Reminder,
        pub at: Instant,
    }

    /// Rules (contract-tested): `due` lists the reminders whose firing
    /// time lies in the window; `BeforeStart` is counted from the event's
    /// start; a reminder of an unknown event is `NotFound`.
    pub trait Notify {
        fn add_reminder(&self, reminder: Reminder) -> Result<()>;
        fn remove_reminder(&self, id: &ReminderId) -> Result<()>;
        fn due(&self, window: Span) -> Result<Vec<Due>>;
    }
}

/// `o` open feeds: read-only calendars we publish. **Unstable.**
pub mod o {
    pub trait Feeds {}
}

/// `p` plan: a declared state is applied and drift is reported.
/// Emits `plan.drift`.
pub mod p {
    use super::*;

    /// One difference between the declaration and the live state.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Drift {
        pub path: String,
        pub declared: Option<String>,
        pub live: Option<String>,
    }

    /// Rules (contract-tested): after `apply`, `drift` is empty; a second
    /// `apply` changes nothing and reports nothing.
    pub trait Plan {
        /// The declaration this plan applies (each product's applier has
        /// its own).
        type Declaration;
        fn drift(&self, declared: &Self::Declaration) -> Result<Vec<Drift>>;
        /// Applies and returns what it changed.
        fn apply(&self, declared: &Self::Declaration) -> Result<Vec<Drift>>;
    }
}

/// `q` queue: work that waits its turn. **Unstable** (the products keep
/// their own queues today).
pub mod q {
    pub trait Queue {}
}

/// `r` resources: rooms and equipment as calendar users.
pub mod r {
    use super::*;

    pub trait Resources {
        fn resources(&self) -> Result<Vec<Resource>>;
        fn add_resource(
            &self,
            name: &str,
            kind: ResourceKind,
            address: Address,
        ) -> Result<Resource>;
    }
}

/// `s` share: calendars shared with people. Emits `sharing.changed`.
pub mod s {
    use super::*;

    /// Rules (contract-tested): one grant per calendar and person (a new
    /// grant replaces the old); the owner cannot be granted (`Invalid`);
    /// revoking a grant that does not exist is `NotFound`.
    pub trait Sharing {
        fn grants(&self, calendar: &CalendarId) -> Result<Vec<Grant>>;
        fn grant(&self, grant: Grant) -> Result<()>;
        fn revoke(&self, calendar: &CalendarId, person: &PersonId) -> Result<()>;
    }
}

/// `t` tasks: to-dos with dates (iCalendar `VTODO`). **Unstable.**
pub mod t {
    pub trait Tasks {}
}

/// `u` user management: who the people are.
pub mod u {
    use super::*;

    pub trait Directory {
        fn people(&self) -> Result<Vec<Person>>;
        fn person(&self, id: &PersonId) -> Result<Person>;
    }
}

/// `v` verify: duplicates and lost invitations. **Unstable.**
pub mod v {
    pub trait Verify {}
}

/// `w` web: calendars in a browser. **Unstable.**
pub mod w {
    pub trait Web {}
}

/// `x` exchange: invitations to and from outside (iTIP).
/// Emits `invitation.sent`, `invitation.received`.
pub mod x {
    use super::*;

    /// Rules (contract-tested): an invitation needs at least one recipient;
    /// a sequence lower than one already sent for the same uid is stale
    /// (`Conflict`), as iTIP says.
    pub trait Exchange {
        fn send(&self, invitation: &Invitation) -> Result<()>;
        fn history(&self, uid: &str) -> Result<Vec<Invitation>>;
    }
}

/// `y` why: private prose in its own repository; no code.
pub mod y {}

/// `z` zones: the rules of time zones. Holidays and regional calendars come
/// later.
pub mod z {
    use super::*;

    /// Rules (contract-tested): `UTC` is known with offset 0; a well-formed
    /// but unknown zone is `NotFound`.
    pub trait Zones {
        /// Seconds east of UTC in the zone at the instant.
        fn offset(&self, zone: &Zone, at: Instant) -> Result<i32>;
    }
}
