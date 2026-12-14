//! The calendar's kinds of id. Every id is the house id form
//! ([`crate::convention::id`]); the kind lives only in the Rust type.

use crate::convention::id::Id;

pub use crate::convention::agent::ApprovalId;
pub use crate::convention::envelope::{EnvelopeId, RunId};
pub use crate::convention::id::AnyId;
pub use crate::convention::party::PersonId;

/// The kinds, as types only.
pub mod kind {
    crate::kind!(Calendar, "calendar");
    crate::kind!(CalendarEvent, "calendar_event");
    crate::kind!(MeetingType, "meeting_type");
    crate::kind!(Booking, "booking");
    crate::kind!(Offer, "offer");
    crate::kind!(Invitation, "invitation");
    crate::kind!(Reminder, "reminder");
}

pub type CalendarId = Id<kind::Calendar>;
pub type CalendarEventId = Id<kind::CalendarEvent>;
pub type MeetingTypeId = Id<kind::MeetingType>;
pub type BookingId = Id<kind::Booking>;
pub type OfferId = Id<kind::Offer>;
pub type InvitationId = Id<kind::Invitation>;
pub type ReminderId = Id<kind::Reminder>;
