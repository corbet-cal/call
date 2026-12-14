//! The central calendar: calendars and their events (letter `l`).
//!
//! Every slot that reads or writes events does it through this interface.
//! Today a mail server with calendars stands behind it (over JMAP for
//! calendars or CalDAV); the in-memory stand-in implements it for tests.
//!
//! Rules every implementation keeps (the contract tests check them):
//! * `create` assigns our id, sequence 0 and, if absent, a uid; a uid is
//!   unique within its calendar (a second one is a `Conflict`).
//! * `update` takes the event as last read: if its `sequence` is not the
//!   stored one the update is a `Conflict` (someone changed it meanwhile);
//!   otherwise it is stored with `sequence + 1`.
//! * `events` returns every event whose time overlaps the window.
//! * Each successful write emits `event.created`, `event.updated` or
//!   `event.deleted`.

use crate::Result;
use crate::id::{CalendarId, EventId, PersonId};
use crate::noun::{Calendar, Event, NewEvent};
use crate::time::Span;

pub trait CalendarStore {
    fn calendars(&self, owner: &PersonId) -> Result<Vec<Calendar>>;
    fn create_calendar(&self, owner: &PersonId, name: &str) -> Result<Calendar>;
    fn event(&self, id: &EventId) -> Result<Event>;
    fn events(&self, calendar: &CalendarId, window: Span) -> Result<Vec<Event>>;
    fn create_event(&self, calendar: &CalendarId, new: NewEvent) -> Result<Event>;
    fn update_event(&self, event: Event) -> Result<Event>;
    fn delete_event(&self, id: &EventId) -> Result<()>;
}
