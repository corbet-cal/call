//! The central calendar: calendars and their events (letter `l`).
//!
//! Every slot that reads or writes events does it through this interface.
//! Today a mail server with calendars stands behind it (JMAP for Calendars
//! or CalDAV; the same product serves mail, so its adapter shares the mail
//! family's connection); the in-memory stand-in implements it for tests.
//!
//! Rules every implementation keeps (the contract tests check them):
//! * `create_event` assigns our id, sequence 0 and, if absent, a uid; a uid
//!   is unique within its calendar (a second one is a `conflict`).
//! * `update_event` takes the event as last read: if its `sequence` is not
//!   the stored one the update is a `conflict`; otherwise it is stored
//!   with `sequence + 1`. Calendar and uid are fixed (`invalid`).
//! * `events` returns every event whose time overlaps the window.
//! * Each write emits `cal.calendar_event.created`, `.updated` or
//!   `.deleted`; a repeated call with the same idempotency key acts once.

use crate::Result;
use crate::convention::agent::Context;
use crate::convention::id::AnyId;
use crate::convention::party::Party;
use crate::id::{BookingId, CalendarEventId, CalendarId, OfferId, PersonId, ReminderId};
use crate::noun::{Calendar, CalendarEvent, NewEvent};
use crate::time::Span;
use serde::{Deserialize, Serialize};
use std::future::Future;

pub trait CalendarStore: Send + Sync {
    fn calendars(&self, owner: &PersonId) -> impl Future<Output = Result<Vec<Calendar>>> + Send;
    fn create_calendar(
        &self,
        cx: &Context,
        owner: &PersonId,
        name: &str,
    ) -> impl Future<Output = Result<Calendar>> + Send;
    fn event(&self, id: &CalendarEventId) -> impl Future<Output = Result<CalendarEvent>> + Send;
    fn events(
        &self,
        calendar: &CalendarId,
        window: Span,
    ) -> impl Future<Output = Result<Vec<CalendarEvent>>> + Send;
    fn create_event(
        &self,
        cx: &Context,
        calendar: &CalendarId,
        new: NewEvent,
    ) -> impl Future<Output = Result<CalendarEvent>> + Send;
    fn update_event(
        &self,
        cx: &Context,
        event: CalendarEvent,
    ) -> impl Future<Output = Result<CalendarEvent>> + Send;
    fn delete_event(
        &self,
        cx: &Context,
        id: &CalendarEventId,
    ) -> impl Future<Output = Result<()>> + Send;
}

/// What an erasure removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Erasure {
    pub erasure: AnyId,
    pub bookings: Vec<BookingId>,
    pub offers: Vec<OfferId>,
    pub events: Vec<CalendarEventId>,
    pub reminders: Vec<ReminderId>,
}

/// Other people's personal fields, kept apart from the change record.
///
/// Rules (contract-tested): `erase` removes every party that is the given
/// person or has the given address (bookings, offers, reminders: the party
/// reads as `None`; events: the participant is removed); ids and state
/// stay; change events never held the fields, so the journal needs no
/// rewrite; a second erasure finds nothing. Emits `cal.personal.erased`
/// with counts only.
pub trait PersonalData: Send + Sync {
    fn erase(&self, cx: &Context, whom: &Party) -> impl Future<Output = Result<Erasure>> + Send;
}
