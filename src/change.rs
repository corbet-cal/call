//! The calendar's events: what its slots publish for the rest of the
//! system, as the `data` of house envelopes
//! ([`crate::convention::envelope::Envelope`]).
//!
//! Types are `cal.<noun>.<past verb>`. Payloads carry ids and state only:
//! no names, addresses or free text of other people. A receiver that needs
//! a guest's address reads the booking through an authorised operation.

use crate::convention::agent::Context;
use crate::convention::envelope::{Actor, Envelope, EnvelopeId, Source};
use crate::convention::external::External;
use crate::convention::id::AnyId;
use crate::id::*;
use crate::noun::{Access, Booking, BookingStatus, CalendarEvent, Method, Offer};
use crate::time::{Instant, Span};
use serde::Serialize;

/// The state of a booking as events carry it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BookingState {
    pub booking: BookingId,
    pub meeting_type: MeetingTypeId,
    pub host: PersonId,
    /// The guest's person id when the guest is a known person; else
    /// absent (read the booking, with a grant, for the party).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guest_person: Option<PersonId>,
    pub status: BookingStatus,
    pub start: Instant,
    pub end: Instant,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<CalendarEventId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer: Option<OfferId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment: Option<AnyId>,
    /// The session another family opened, when the place is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<AnyId>,
}

impl BookingState {
    pub fn of(b: &Booking) -> Self {
        let span = b.span();
        BookingState {
            booking: b.id,
            meeting_type: b.meeting_type,
            host: b.host,
            guest_person: b.guest.as_ref().and_then(|g| g.person().copied()),
            status: b.status,
            start: span.start(),
            end: span.end(),
            event: b.event,
            offer: b.offer,
            payment: b.payment,
            session: match &b.place {
                crate::noun::Place::Session { session, .. } => Some(*session),
                _ => None,
            },
        }
    }
}

/// What happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    // l, the calendar store
    EventCreated(CalendarEvent),
    EventUpdated(CalendarEvent),
    EventDeleted {
        event: CalendarEventId,
        calendar: CalendarId,
    },
    // b
    OfferCreated(Offer),
    BookingRequested(BookingState),
    BookingConfirmed(BookingState),
    BookingDeclined(BookingState),
    /// Emitted by the core's timer; the stand-in has no such timer.
    BookingExpired(BookingState),
    BookingCancelled(BookingState),
    BookingRescheduled {
        state: BookingState,
        previous: Span,
    },
    // x
    InvitationSent {
        invitation: InvitationId,
        method: Method,
        uid: String,
        sequence: u32,
        carried_by: Option<External>,
    },
    InvitationReceived {
        invitation: InvitationId,
        method: Method,
        uid: String,
        sequence: u32,
        carried_by: Option<External>,
    },
    // n
    ReminderDue {
        reminder: ReminderId,
        event: CalendarEventId,
        at: Instant,
    },
    // g: one run of the declared links of one owner
    SyncRan {
        owner: PersonId,
        ok: bool,
        copied: u32,
    },
    // s
    ShareChanged {
        calendar: CalendarId,
        person: PersonId,
        access: Option<Access>,
    },
    // a
    ApprovalRequested {
        approval: ApprovalId,
        operation: String,
        for_person: PersonId,
    },
    ApprovalDecided {
        approval: ApprovalId,
        given: bool,
    },
    // l, personal data
    PersonalErased {
        erasure: AnyId,
        bookings: u32,
        offers: u32,
        events: u32,
        reminders: u32,
    },
}

impl Change {
    /// The CloudEvents `type`.
    pub fn kind(&self) -> &'static str {
        match self {
            Change::EventCreated(_) => "cal.calendar_event.created",
            Change::EventUpdated(_) => "cal.calendar_event.updated",
            Change::EventDeleted { .. } => "cal.calendar_event.deleted",
            Change::OfferCreated(_) => "cal.offer.created",
            Change::BookingRequested(_) => "cal.booking.requested",
            Change::BookingConfirmed(_) => "cal.booking.confirmed",
            Change::BookingDeclined(_) => "cal.booking.declined",
            Change::BookingExpired(_) => "cal.booking.expired",
            Change::BookingCancelled(_) => "cal.booking.cancelled",
            Change::BookingRescheduled { .. } => "cal.booking.rescheduled",
            Change::InvitationSent { .. } => "cal.invitation.sent",
            Change::InvitationReceived { .. } => "cal.invitation.received",
            Change::ReminderDue { .. } => "cal.reminder.due",
            Change::SyncRan { .. } => "cal.sync.ran",
            Change::ShareChanged { .. } => "cal.share.changed",
            Change::ApprovalRequested { .. } => "cal.approval.requested",
            Change::ApprovalDecided { given: true, .. } => "cal.approval.given",
            Change::ApprovalDecided { given: false, .. } => "cal.approval.refused",
            Change::PersonalErased { .. } => "cal.personal.erased",
        }
    }

    /// The slot that emits it.
    pub fn slot(&self) -> char {
        match self {
            Change::EventCreated(_)
            | Change::EventUpdated(_)
            | Change::EventDeleted { .. }
            | Change::PersonalErased { .. } => 'l',
            Change::OfferCreated(_)
            | Change::BookingRequested(_)
            | Change::BookingConfirmed(_)
            | Change::BookingDeclined(_)
            | Change::BookingExpired(_)
            | Change::BookingCancelled(_)
            | Change::BookingRescheduled { .. } => 'b',
            Change::InvitationSent { .. } | Change::InvitationReceived { .. } => 'x',
            Change::ReminderDue { .. } => 'n',
            Change::SyncRan { .. } => 'g',
            Change::ShareChanged { .. } => 's',
            Change::ApprovalRequested { .. } | Change::ApprovalDecided { .. } => 'a',
        }
    }

    /// The noun the event is about.
    pub fn subject(&self) -> AnyId {
        match self {
            Change::EventCreated(e) | Change::EventUpdated(e) => e.id.any(),
            Change::EventDeleted { event, .. } => event.any(),
            Change::OfferCreated(o) => o.id.any(),
            Change::BookingRequested(s)
            | Change::BookingConfirmed(s)
            | Change::BookingDeclined(s)
            | Change::BookingExpired(s)
            | Change::BookingCancelled(s)
            | Change::BookingRescheduled { state: s, .. } => s.booking.any(),
            Change::InvitationSent { invitation, .. }
            | Change::InvitationReceived { invitation, .. } => invitation.any(),
            Change::ReminderDue { reminder, .. } => reminder.any(),
            Change::SyncRan { owner, .. } => owner.any(),
            Change::ShareChanged { calendar, .. } => calendar.any(),
            Change::ApprovalRequested { approval, .. }
            | Change::ApprovalDecided { approval, .. } => approval.any(),
            Change::PersonalErased { erasure, .. } => *erasure,
        }
    }

    /// The payload: ids and state only.
    pub fn data(&self) -> serde_json::Value {
        use serde_json::json;
        match self {
            Change::EventCreated(e) | Change::EventUpdated(e) => json!({
                "event": e.id, "calendar": e.calendar, "sequence": e.sequence,
                "status": e.status, "freeBusyStatus": e.free_busy_status,
            }),
            Change::EventDeleted { event, calendar } => {
                json!({ "event": event, "calendar": calendar })
            }
            Change::OfferCreated(o) => json!({
                "offer": o.id, "meetingType": o.meeting_type, "expires": o.expires,
                "partyPerson": o.party.as_ref().and_then(|p| p.person()),
            }),
            Change::BookingRequested(s)
            | Change::BookingConfirmed(s)
            | Change::BookingDeclined(s)
            | Change::BookingExpired(s)
            | Change::BookingCancelled(s) => serde_json::to_value(s).expect("plain data"),
            Change::BookingRescheduled { state, previous } => {
                let mut v = serde_json::to_value(state).expect("plain data");
                v["previous"] = serde_json::to_value(previous).expect("plain data");
                v
            }
            Change::InvitationSent {
                invitation,
                method,
                uid,
                sequence,
                carried_by,
            }
            | Change::InvitationReceived {
                invitation,
                method,
                uid,
                sequence,
                carried_by,
            } => json!({
                "invitation": invitation, "method": method, "uid": uid,
                "sequence": sequence, "carriedBy": carried_by,
            }),
            Change::ReminderDue {
                reminder,
                event,
                at,
            } => {
                json!({ "reminder": reminder, "event": event, "at": at })
            }
            Change::SyncRan { owner, ok, copied } => {
                json!({ "owner": owner, "ok": ok, "copied": copied })
            }
            Change::ShareChanged {
                calendar,
                person,
                access,
            } => json!({ "calendar": calendar, "person": person, "access": access }),
            Change::ApprovalRequested {
                approval,
                operation,
                for_person,
            } => json!({ "approval": approval, "operation": operation, "for": for_person }),
            Change::ApprovalDecided { approval, given } => {
                json!({ "approval": approval, "given": given })
            }
            Change::PersonalErased {
                erasure,
                bookings,
                offers,
                events,
                reminders,
            } => json!({
                "erasure": erasure, "bookings": bookings, "offers": offers,
                "events": events, "reminders": reminders,
            }),
        }
    }

    /// The envelope of this change, made in a call's context.
    pub fn envelope(
        &self,
        cx: &Context,
        at: Instant,
        adapter: Option<&str>,
    ) -> crate::Result<Envelope> {
        self.envelope_with(cx.actor.clone(), cx.cause.clone(), cx.run, at, adapter)
    }

    pub fn envelope_with(
        &self,
        actor: Actor,
        cause: crate::convention::envelope::Cause,
        run: Option<RunId>,
        at: Instant,
        adapter: Option<&str>,
    ) -> crate::Result<Envelope> {
        let e = Envelope {
            id: EnvelopeId::mint()?,
            at,
            source: Source::new("cal", self.slot(), adapter),
            kind: self.kind().to_owned(),
            subject: self.subject(),
            cause,
            run,
            actor,
            contract: crate::CONTRACT_MAJOR,
            data: self.data(),
        };
        e.check()?;
        Ok(e)
    }
}
