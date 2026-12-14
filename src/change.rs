//! The hooks: change events a slot emits for the rest of the system.
//!
//! A change event says that something happened, after it happened. It is
//! published through slot `e` ([`crate::slots::e::ChangeSink`]) and kept in
//! slot `j` ([`crate::slots::j::Journal`]). Other families consume these,
//! never a product's own webhooks.

use crate::Slot;
use crate::id::{CalendarId, ChangeId, EventId, PersonId};
use crate::noun::{Access, Booking, Event, Invitation, Reminder};
use crate::time::{Instant, Span};

/// Who caused a booking to move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Party {
    Host,
    Guest,
    /// A rule or a timer, not a person.
    System,
}

/// What happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    // Emitted by the calendar store (letter l, today the mail server).
    EventCreated {
        event: Event,
    },
    EventUpdated {
        event: Event,
    },
    EventDeleted {
        event: EventId,
        calendar: CalendarId,
    },

    // Emitted by booking (b).
    BookingRequested {
        booking: Booking,
    },
    BookingConfirmed {
        booking: Booking,
    },
    BookingDeclined {
        booking: Booking,
    },
    BookingExpired {
        booking: Booking,
    },
    BookingCancelled {
        booking: Booking,
        by: Party,
    },
    BookingRescheduled {
        booking: Booking,
        previous: Span,
    },

    // Emitted by exchange (x).
    InvitationSent {
        invitation: Invitation,
    },
    InvitationReceived {
        invitation: Invitation,
    },

    // Emitted by notify (n).
    ReminderDue {
        reminder: Reminder,
        at: Instant,
    },

    // Emitted by the gateway (g): one run of one declared link.
    SyncRan {
        link: String,
        ok: bool,
        events_copied: u32,
    },

    // Emitted by sharing (s); `access: None` = revoked.
    SharingChanged {
        calendar: CalendarId,
        person: PersonId,
        access: Option<Access>,
    },

    // Emitted by plan (p) and checks (c).
    DriftFound {
        items: u32,
    },
    CheckFailed {
        check: String,
        reason: String,
    },
}

impl Change {
    /// The stable name of the change, `<noun>.<verb>`.
    pub fn name(&self) -> &'static str {
        match self {
            Change::EventCreated { .. } => "event.created",
            Change::EventUpdated { .. } => "event.updated",
            Change::EventDeleted { .. } => "event.deleted",
            Change::BookingRequested { .. } => "booking.requested",
            Change::BookingConfirmed { .. } => "booking.confirmed",
            Change::BookingDeclined { .. } => "booking.declined",
            Change::BookingExpired { .. } => "booking.expired",
            Change::BookingCancelled { .. } => "booking.cancelled",
            Change::BookingRescheduled { .. } => "booking.rescheduled",
            Change::InvitationSent { .. } => "invitation.sent",
            Change::InvitationReceived { .. } => "invitation.received",
            Change::ReminderDue { .. } => "reminder.due",
            Change::SyncRan { .. } => "sync.ran",
            Change::SharingChanged { .. } => "sharing.changed",
            Change::DriftFound { .. } => "plan.drift",
            Change::CheckFailed { .. } => "check.failed",
        }
    }

    /// The slot that emits this change.
    pub fn source(&self) -> Slot {
        match self {
            Change::EventCreated { .. }
            | Change::EventUpdated { .. }
            | Change::EventDeleted { .. } => Slot::L,
            Change::BookingRequested { .. }
            | Change::BookingConfirmed { .. }
            | Change::BookingDeclined { .. }
            | Change::BookingExpired { .. }
            | Change::BookingCancelled { .. }
            | Change::BookingRescheduled { .. } => Slot::B,
            Change::InvitationSent { .. } | Change::InvitationReceived { .. } => Slot::X,
            Change::ReminderDue { .. } => Slot::N,
            Change::SyncRan { .. } => Slot::G,
            Change::SharingChanged { .. } => Slot::S,
            Change::DriftFound { .. } => Slot::P,
            Change::CheckFailed { .. } => Slot::C,
        }
    }
}

/// A change with its delivery facts. `id` is unique per change and makes
/// delivery idempotent: a consumer that sees an id twice ignores the second.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    pub id: ChangeId,
    /// The contract major version the payload follows.
    pub version: u16,
    pub at: Instant,
    pub change: Change,
}
