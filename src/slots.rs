//! One module per slot, `a` to `z`: the operations each slot offers, the
//! events it emits and the operations of other families it calls.
//!
//! The measure for every operation is "a useful primitive": small, useful
//! alone, combinable, self-describing, safe to repeat (every changing call
//! takes a [`Context`] with an idempotency key), refusing explicitly (the
//! one [`Refusal`](crate::convention::agent::Refusal) shape) and, when
//! consequential, previewable (through slot `a`, or `p`'s `drift`).
//!
//! A slot with only a promise (see [`crate::Slot::promise`]) has no module
//! content: its operations are written when something first needs them.
//! The traits here that OTHER families implement are marked "implemented
//! by": [`b::PlaceProvider`] (studio), [`b::Payments`] (money),
//! [`x::MailSend`] (mail).

use crate::Result;
use crate::convention::agent::Context;
use crate::convention::envelope::Envelope;
use crate::convention::external::External;
use crate::convention::id::AnyId;
use crate::convention::party::Party;
use crate::id::*;
use crate::noun::*;
use crate::time::{Instant, Span, Zone};
use serde::{Deserialize, Serialize};
use std::future::Future;

/// `a` agent: the family's operations for agents (and people), as an MCP
/// tool manifest. Emits `cal.approval.requested`, `.given`, `.refused`.
///
/// Rules (contract-tested): the manifest is well formed; an unknown
/// operation is `not_found`; a caller not acting for the grant's person is
/// `not_allowed`; an ungranted `send-outside` or `spend` returns
/// `needs_approval` with an approval id and acts only when that person
/// gives the approval in a call of their own; `preview` changes nothing;
/// a repeated call with the same key acts once.
pub mod a {
    use super::*;
    use crate::convention::agent::{ApprovalId, Grant, Manifest, Preview};

    pub trait Agent: Send + Sync {
        fn manifest(&self) -> impl Future<Output = Result<Manifest>> + Send;
        fn preview(
            &self,
            cx: &Context,
            grant: &Grant,
            operation: &str,
            input: &serde_json::Value,
        ) -> impl Future<Output = Result<Preview>> + Send;
        fn call(
            &self,
            cx: &Context,
            grant: &Grant,
            operation: &str,
            input: &serde_json::Value,
        ) -> impl Future<Output = Result<serde_json::Value>> + Send;
        /// The person the approval names gives (`true`) or refuses it. A
        /// given approval runs the parked call and returns its output;
        /// a refused one returns `null`.
        fn decide(
            &self,
            cx: &Context,
            approval: &ApprovalId,
            give: bool,
        ) -> impl Future<Output = Result<serde_json::Value>> + Send;
    }
}

/// `b` booking: meeting types, offers and bookings.
/// Emits `cal.offer.created`, `cal.booking.requested`, `.confirmed`,
/// `.declined`, `.expired`, `.cancelled`, `.rescheduled`.
/// Calls [`PlaceProvider`] at confirmation when the place is `generated`.
pub mod b {
    use super::*;

    /// What a guest asks for.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct BookingRequest {
        pub meeting_type: MeetingTypeId,
        pub guest: Party,
        pub start: Instant,
        pub booked_in_zone: Zone,
        /// `None`: the type's default length.
        #[serde(default)]
        pub length_minutes: Option<u32>,
        /// The offer the guest came through, if any.
        #[serde(default)]
        pub offer: Option<OfferId>,
    }

    /// Rules (contract-tested):
    /// * a length the type does not offer is `invalid`;
    /// * a start that is not free is `conflict`;
    /// * a type that needs approval or payment gives `requested`, else
    ///   `confirmed`;
    /// * `requested` and `confirmed` hold their time;
    /// * a confirmed booking has its event in the type's calendar and a
    ///   place that is not `generated`;
    /// * an offer is of the booked type, not expired and used once
    ///   (`conflict`);
    /// * confirm and decline only from `requested`; cancel and reschedule
    ///   only from `requested` or `confirmed`; else `conflict`;
    /// * the same idempotency key with the same request gives the same
    ///   booking and one event.
    pub trait Bookings: Send + Sync {
        fn meeting_types(
            &self,
            owner: &PersonId,
        ) -> impl Future<Output = Result<Vec<MeetingType>>> + Send;
        /// Free starts for the type in the window, as spans of the length.
        fn slots(
            &self,
            meeting_type: &MeetingTypeId,
            window: Span,
            length_minutes: Option<u32>,
        ) -> impl Future<Output = Result<Vec<Span>>> + Send;
        fn offer(
            &self,
            cx: &Context,
            meeting_type: &MeetingTypeId,
            party: Party,
            expires: Instant,
        ) -> impl Future<Output = Result<Offer>> + Send;
        fn book(
            &self,
            cx: &Context,
            request: BookingRequest,
        ) -> impl Future<Output = Result<Booking>> + Send;
        fn booking(&self, id: &BookingId) -> impl Future<Output = Result<Booking>> + Send;
        fn confirm(
            &self,
            cx: &Context,
            id: &BookingId,
        ) -> impl Future<Output = Result<Booking>> + Send;
        fn decline(
            &self,
            cx: &Context,
            id: &BookingId,
        ) -> impl Future<Output = Result<Booking>> + Send;
        fn cancel(
            &self,
            cx: &Context,
            id: &BookingId,
        ) -> impl Future<Output = Result<Booking>> + Send;
        fn reschedule(
            &self,
            cx: &Context,
            id: &BookingId,
            start: Instant,
        ) -> impl Future<Output = Result<Booking>> + Send;
    }

    /// What the booking slot hands a place provider: ids, the window and
    /// the parties, nothing else of the booking.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct PlaceRequest {
        pub booking: BookingId,
        pub window: Span,
        pub host: PersonId,
        pub guest: Party,
    }

    /// What a place provider answers.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PlaceGrant {
        /// The provider family's id of the session.
        pub session: AnyId,
        pub link: String,
    }

    /// The plug-in point for meeting places. IMPLEMENTED BY the studio
    /// family (its published operation, called synchronously because the
    /// booking needs the link before it is confirmed). Safe to repeat: the
    /// same key gives the same session.
    pub trait PlaceProvider: Send + Sync {
        fn open_session(
            &self,
            cx: &Context,
            request: PlaceRequest,
        ) -> impl Future<Output = Result<PlaceGrant>> + Send;
    }

    /// What the booking slot asks of payment.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct PaymentRequest {
        pub booking: BookingId,
        pub meeting_type: MeetingTypeId,
        pub payer: Party,
    }

    /// Asking for a payment. IMPLEMENTED BY the money family, which knows
    /// the price and emits its own events (a captured payment is what the
    /// paid-booking reaction waits for). Safe to repeat: the same key gives
    /// the same payment.
    pub trait Payments: Send + Sync {
        fn request_payment(
            &self,
            cx: &Context,
            request: PaymentRequest,
        ) -> impl Future<Output = Result<AnyId>> + Send;
    }
}

/// `c` checks: canaries that prove the family works end to end.
pub mod c {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Outcome {
        Pass,
        Fail(String),
    }

    pub trait Check: Send + Sync {
        fn name(&self) -> &str;
        fn run(&self) -> impl Future<Output = Outcome> + Send;
    }
}

/// `e` events: the family's outbox. Every envelope a slot emits passes
/// here once; delivery to other families (signed webhooks, a log) is the
/// outbox's adapter.
pub mod e {
    use super::*;

    /// Rules (contract-tested): publishing the same envelope twice keeps
    /// one; the same id with other content is `conflict`.
    pub trait Outbox: Send + Sync {
        fn publish(&self, envelope: &Envelope) -> impl Future<Output = Result<()>> + Send;
    }
}

/// `f` free/busy: working hours, busy time, finding a common free time.
pub mod f {
    use super::*;

    /// Rules (contract-tested): busy time comes from busy, not cancelled
    /// events and from bookings that hold their time; a found time has the
    /// asked length, lies in the window, in every person's hours and in
    /// nobody's busy time.
    pub trait Availability: Send + Sync {
        fn working_hours(
            &self,
            person: &PersonId,
        ) -> impl Future<Output = Result<WorkingHours>> + Send;
        fn set_working_hours(
            &self,
            cx: &Context,
            hours: WorkingHours,
        ) -> impl Future<Output = Result<()>> + Send;
        fn free_busy(
            &self,
            person: &PersonId,
            window: Span,
        ) -> impl Future<Output = Result<FreeBusy>> + Send;
        fn find_time(
            &self,
            people: &[PersonId],
            window: Span,
            length_minutes: u32,
        ) -> impl Future<Output = Result<Vec<Span>>> + Send;
    }
}

/// `g` gateway: connections to outside calendar accounts and the pairs of
/// calendars they keep the same, both ways. Emits `cal.sync.ran`.
///
/// Nothing runs until the person confirms what a connection would do: a
/// connection is proposed from discovery, `confirm` shows a [`Preview`] and
/// only `execute` of that preview makes it live. Stop removes nothing
/// anywhere; it only stops runs. Resume goes through a preview too.
///
/// `person` is the contract's [`PersonId`]. A sign-in knows the directory
/// (LLDAP) user name; the person is the [`Member`](super::u::Member) of slot `u`
/// whose `account` is `External { system: "directory", kind: "user",
/// value: <user name> }`. No other mapping is kept: the gateway never
/// stores the user name.
///
/// Rules (contract-tested, `contract::gateway`):
/// * a connection is unique per (person, provider, login), a pair per
///   (connection, ours) and per `theirs` (`conflict`); our calendar is the
///   person's own (`invalid`);
/// * nothing runs before `execute`: until then a connection stays
///   `proposed`, its pairs `proposed`, and `run` is a `conflict`;
/// * a pair is `live` only under a live connection; `stop` and `stop_all`
///   stop the connection (proposed ones too) and every live and held pair,
///   void every preview of it, run nothing more, and remove no
///   calendar and no event; stopping a stopped connection changes nothing;
/// * `resume` of a stopped connection, or of one with held pairs, returns
///   a preview, and the pairs go live only when it is executed;
/// * a declared pair cannot be ticked (`not_allowed`); a tick off puts the
///   pair `off`; a tick both puts an `off` pair back to its connection's
///   state;
/// * a run that would remove more events on our side than the person's
///   [`Limit`] puts that pair in `held` and executes none of its operations;
/// * every executed operation is one [`Activity`] row, in order.
pub mod g {
    use super::*;

    /// Whose service a connection is to.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Provider {
        Icloud,
        Fastmail,
        Caldav,
        Google,
        Microsoft,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum ConnectionState {
        Proposed,
        Live,
        Stopped,
    }

    /// An account at an outside provider.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Connection {
        pub id: ConnectionId,
        pub person: PersonId,
        pub provider: Provider,
        /// The login at the provider (unique per person and provider).
        pub login: String,
        pub state: ConnectionState,
        /// Where the secret is kept; never the secret itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub credential: Option<External>,
    }

    /// What the person chose for a pair.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Direction {
        /// New things flow both ways.
        Both,
        Off,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Origin {
        /// Computed from discovery, not yet chosen.
        Proposed,
        /// Chosen by the person.
        Ticked,
        /// Set by a declaration; the person cannot change it.
        Declared,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum PairState {
        Proposed,
        Live,
        Stopped,
        /// A run wanted to remove more than the limit allows and waits for
        /// the person (`resume`).
        Held,
        Off,
    }

    /// One of our calendars kept the same as one of theirs.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Pair {
        pub id: PairId,
        pub connection: ConnectionId,
        pub ours: CalendarId,
        pub theirs: External,
        pub direction: Direction,
        pub origin: Origin,
        pub state: PairState,
        /// Why, for a declared pair; shown to the person.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub why: Option<String>,
    }

    /// Which way an operation travels.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Flow {
        /// To us.
        In,
        /// To them.
        Out,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Op {
        Add,
        Change,
        Remove,
        /// Both sides changed. In a [`Planned`] the flow is the way the
        /// winning copy travels; the other side loses and its text goes
        /// into `detail`.
        Conflict,
        /// Only in an [`Activity`]: an item the run could not copy.
        Error,
    }

    /// One operation a run would do, from the engine's plan.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Planned {
        pub pair: PairId,
        pub uid: String,
        pub flow: Flow,
        pub op: Op,
        pub title: String,
        pub detail: String,
    }

    /// What `confirm` or `resume` would do, shown before it does anything.
    /// Per direction: the operations with the flow `in` and with `out`;
    /// the losers are the `conflict` operations.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Preview {
        pub id: PreviewId,
        pub connection: ConnectionId,
        pub operations: Vec<Planned>,
    }

    /// One row of what went through: the traffic.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Activity {
        pub id: ActivityId,
        pub at: Instant,
        pub run: RunId,
        pub pair: PairId,
        pub uid: String,
        pub flow: Flow,
        pub op: Op,
        pub title: String,
        pub detail: String,
    }

    /// The person's own bound on removals on our side in one run.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Limit {
        /// More removals than this in one run, for one pair, hold the pair.
        pub removals: u32,
    }

    impl Default for Limit {
        fn default() -> Self {
            Limit { removals: 10 }
        }
    }

    /// A calendar of theirs found by discovery, with the calendar of ours
    /// it is to be kept the same as (existing, the person's own; matching
    /// by name or creating an empty one is the caller's step).
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Candidate {
        pub ours: CalendarId,
        pub theirs: External,
    }

    pub trait Gateway: Send + Sync {
        fn connections(
            &self,
            person: &PersonId,
        ) -> impl Future<Output = Result<Vec<Connection>>> + Send;
        fn pairs(&self, person: &PersonId) -> impl Future<Output = Result<Vec<Pair>>> + Send;
        /// A new connection, `proposed`, with one proposed pair (direction
        /// `both`) per candidate. Runs nothing.
        fn propose(
            &self,
            cx: &Context,
            person: &PersonId,
            provider: Provider,
            login: &str,
            credential: Option<External>,
            candidates: Vec<Candidate>,
        ) -> impl Future<Output = Result<Connection>> + Send;
        /// What the first run would do; the connection stays `proposed`.
        fn confirm(
            &self,
            cx: &Context,
            connection: &ConnectionId,
        ) -> impl Future<Output = Result<Preview>> + Send;
        /// Does what the preview shows (once): the connection goes `live`,
        /// its proposed pairs go `live`. Returns the rows of the run.
        fn execute(
            &self,
            cx: &Context,
            preview: &PreviewId,
        ) -> impl Future<Output = Result<Vec<Activity>>> + Send;
        fn stop(
            &self,
            cx: &Context,
            connection: &ConnectionId,
        ) -> impl Future<Output = Result<Connection>> + Send;
        /// Stops every connection of the person.
        fn stop_all(
            &self,
            cx: &Context,
            person: &PersonId,
        ) -> impl Future<Output = Result<Vec<Connection>>> + Send;
        /// What returning to `live` would do; nothing changes until
        /// `execute`.
        fn resume(
            &self,
            cx: &Context,
            connection: &ConnectionId,
        ) -> impl Future<Output = Result<Preview>> + Send;
        fn tick(
            &self,
            cx: &Context,
            pair: &PairId,
            direction: Direction,
        ) -> impl Future<Output = Result<Pair>> + Send;
        /// One run of a live connection (timer, tick): executes its plan
        /// for live pairs and holds a pair beyond the person's limit.
        fn run(
            &self,
            cx: &Context,
            connection: &ConnectionId,
        ) -> impl Future<Output = Result<Vec<Activity>>> + Send;
        /// The person's rows after the given one (all if none), oldest
        /// first.
        fn activity(
            &self,
            person: &PersonId,
            after: Option<&ActivityId>,
            limit: usize,
        ) -> impl Future<Output = Result<Vec<Activity>>> + Send;
        fn limit(&self, person: &PersonId) -> impl Future<Output = Result<Limit>> + Send;
        fn set_limit(
            &self,
            cx: &Context,
            person: &PersonId,
            limit: Limit,
        ) -> impl Future<Output = Result<()>> + Send;
    }
}

/// `h` hooks: where other families' envelopes arrive. A receiver names the
/// event types it accepts and handles each envelope id once.
pub mod h {
    use super::*;

    /// What a receiver did with an envelope.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Receipt {
        /// Acted on it (possibly emitting envelopes caused by it).
        Handled,
        /// This id was handled before; nothing done.
        AlreadySeen,
        /// Not a type this receiver accepts; nothing done.
        Ignored,
    }

    /// Rules (contract-tested): an envelope that fails the convention's
    /// check is `invalid`; a second delivery of an id is `already_seen` and
    /// acts nothing; a type not accepted is `ignored`.
    pub trait Intake: Send + Sync {
        /// The CloudEvents types accepted (`cfi.payment.captured`, ...).
        fn accepts(&self) -> Vec<String>;
        fn receive(&self, envelope: &Envelope) -> impl Future<Output = Result<Receipt>> + Send;
    }
}

/// `j` journal: our own lasting record of the family's envelopes. It holds
/// no personal fields (envelopes never carry them), so erasure never
/// rewrites it.
pub mod j {
    use super::*;

    /// Rules (contract-tested): appending the same envelope twice keeps one;
    /// the same id with other content is `conflict`; `read` returns
    /// envelopes in append order after the given id.
    pub trait Journal: Send + Sync {
        fn append(&self, envelope: &Envelope) -> impl Future<Output = Result<()>> + Send;
        fn read(
            &self,
            after: Option<&EnvelopeId>,
            limit: usize,
        ) -> impl Future<Output = Result<Vec<Envelope>>> + Send;
    }
}

/// `k` keys: the state of credentials the family holds for outside
/// calendars. Never a value.
pub mod k {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum CredentialState {
        Valid,
        ExpiresAt(Instant),
        NeedsRenewal,
        Missing,
    }

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Credential {
        /// The account at the provider it is for.
        pub account: External,
        pub state: CredentialState,
    }

    pub trait Keys: Send + Sync {
        fn credentials(
            &self,
            owner: &PersonId,
        ) -> impl Future<Output = Result<Vec<Credential>>> + Send;
    }
}

/// `n` notify: reminders reach people. At a reminder's time the slot emits
/// `cal.reminder.due` (caused by whatever added the reminder); delivery
/// goes through the mail family's send operation. There is no "what is
/// due" query to poll.
pub mod n {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NewReminder {
        pub event: CalendarEventId,
        pub trigger: Trigger,
        pub to: Party,
    }

    /// Rules (contract-tested): a reminder of an unknown event is
    /// `not_found`; `before_start` is counted from the event's start; a
    /// removed reminder never fires; each reminder fires once.
    pub trait Reminders: Send + Sync {
        fn add_reminder(
            &self,
            cx: &Context,
            reminder: NewReminder,
        ) -> impl Future<Output = Result<Reminder>> + Send;
        fn remove_reminder(
            &self,
            cx: &Context,
            id: &ReminderId,
        ) -> impl Future<Output = Result<()>> + Send;
    }
}

/// `p` plan: a declared state is applied and drift is reported. `drift` is
/// the preview of `apply`.
pub mod p {
    use super::*;

    /// One difference between the declaration and the live state.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Drift {
        pub path: String,
        pub declared: Option<String>,
        pub live: Option<String>,
    }

    /// Rules (contract-tested): after `apply`, `drift` is empty; a second
    /// `apply` changes nothing and reports nothing.
    pub trait Plan: Send + Sync {
        /// The declaration this plan applies (each product's applier has
        /// its own).
        type Declaration: Sync;
        fn drift(
            &self,
            declared: &Self::Declaration,
        ) -> impl Future<Output = Result<Vec<Drift>>> + Send;
        /// Applies and returns what it changed.
        fn apply(
            &self,
            cx: &Context,
            declared: &Self::Declaration,
        ) -> impl Future<Output = Result<Vec<Drift>>> + Send;
    }
}

/// `s` share: calendars shared with people. Emits `cal.share.changed`.
pub mod s {
    use super::*;

    /// Rules (contract-tested): one share per calendar and person (a new
    /// one replaces the old); the owner cannot be given one (`invalid`);
    /// removing a share that does not exist is `not_found`.
    pub trait Sharing: Send + Sync {
        fn shares(&self, calendar: &CalendarId) -> impl Future<Output = Result<Vec<Share>>> + Send;
        fn share(&self, cx: &Context, share: Share) -> impl Future<Output = Result<()>> + Send;
        fn unshare(
            &self,
            cx: &Context,
            calendar: &CalendarId,
            person: &PersonId,
        ) -> impl Future<Output = Result<()>> + Send;
    }
}

/// `u` users: which of OUR MEMBERS take part in the calendar family. The
/// directory decides membership; the relationships family owns the person.
pub mod u {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Member {
        pub person: PersonId,
        /// The directory account.
        pub account: External,
        /// The member's calendar address (organizer of their events).
        pub address: crate::convention::address::Address,
    }

    pub trait Members: Send + Sync {
        fn members(&self) -> impl Future<Output = Result<Vec<Member>>> + Send;
    }
}

/// `x` exchange: invitations to and from outside (iTIP). Sends through the
/// mail family; emits `cal.invitation.sent` with the carrying mail's id.
/// Incoming invitations arrive through `h` from the mail family's events.
pub mod x {
    use super::*;

    /// A mail the calendar asks the mail family to send.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Mail {
        pub to: Vec<Party>,
        pub subject: String,
        pub text: String,
        /// An iCalendar object for a `text/calendar` part (iMIP).
        #[serde(default)]
        pub calendar: Option<String>,
    }

    /// Sending a mail. IMPLEMENTED BY the mail family. Answers the sent
    /// mail's RFC 5322 `Message-Id` as an external id. Safe to repeat: the
    /// same key sends once.
    pub trait MailSend: Send + Sync {
        fn send_mail(
            &self,
            cx: &Context,
            mail: Mail,
        ) -> impl Future<Output = Result<External>> + Send;
    }

    /// What `send` is given; the slot assigns the id and records the mail.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Outgoing {
        pub method: Method,
        pub event: CalendarEventId,
        pub to: Vec<Party>,
    }

    /// Rules (contract-tested): an invitation needs a recipient; a sequence
    /// lower than one already sent for the uid is `conflict` (iTIP); a sent
    /// invitation records the carrying mail; the same key sends once.
    pub trait Exchange: Send + Sync {
        fn send(
            &self,
            cx: &Context,
            outgoing: Outgoing,
        ) -> impl Future<Output = Result<Invitation>> + Send;
        fn history(&self, uid: &str) -> impl Future<Output = Result<Vec<Invitation>>> + Send;
    }
}

/// `z` zones: the rules of time zones. Holidays and regional calendars come
/// later.
pub mod z {
    use super::*;

    /// Rules (contract-tested): `UTC` is known with offset 0; a well-formed
    /// but unknown zone is `not_found`.
    pub trait Zones: Send + Sync {
        /// Seconds east of UTC in the zone at the instant.
        fn offset(&self, zone: &Zone, at: Instant) -> impl Future<Output = Result<i32>> + Send;
    }
}
