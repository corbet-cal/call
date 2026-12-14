//! The calendar family's contract.
//!
//! This crate is the shared library of the calendar family. It holds:
//!
//! * the family's nouns ([`noun`], [`time`], [`id`]): what a person,
//!   calendar, event, booking and the rest ARE, in our own form;
//! * the central calendar interface ([`store::CalendarStore`]) every slot
//!   reads and writes events through;
//! * one interface per slot `a` to `z` ([`slots`]), each a Rust trait that
//!   says what the slot offers to the rest of the system;
//! * the hooks: the change events a slot emits ([`change`]);
//! * an in-memory stand-in that implements every decided interface
//!   ([`memory`]);
//! * contract tests, generic over the interfaces, that every implementation
//!   must pass ([`contract`]).
//!
//! The rule of the family: nothing outside a slot's own adapter ever speaks
//! to the product behind it. Other code speaks these nouns, these traits and
//! these events, so a product can be replaced without breaking what is built
//! on it.

pub mod change;
pub mod contract;
pub mod error;
pub mod id;
pub mod memory;
pub mod noun;
pub mod slots;
pub mod store;
pub mod time;

pub use error::{Error, Result};

/// The version of the contract. Events carry its major part; an
/// implementation states the version it passes the contract tests for.
pub const CONTRACT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// How settled a slot's interface is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stability {
    /// Operations are written down and tested; they may still change
    /// before 1.0, with a version bump.
    Draft,
    /// Only the promise is written down; no operations are decided yet.
    Unstable,
    /// The letter carries no trait (the library itself, the private why).
    NoInterface,
}

/// The 26 slots of the family, one per letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Slot {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
}

impl Slot {
    /// Every slot, in letter order.
    pub const ALL: [Slot; 26] = [
        Slot::A,
        Slot::B,
        Slot::C,
        Slot::D,
        Slot::E,
        Slot::F,
        Slot::G,
        Slot::H,
        Slot::I,
        Slot::J,
        Slot::K,
        Slot::L,
        Slot::M,
        Slot::N,
        Slot::O,
        Slot::P,
        Slot::Q,
        Slot::R,
        Slot::S,
        Slot::T,
        Slot::U,
        Slot::V,
        Slot::W,
        Slot::X,
        Slot::Y,
        Slot::Z,
    ];

    /// The slot's letter.
    pub fn letter(self) -> char {
        (b'a' + self as u8) as char
    }

    /// The slot's piece name: the family prefix and the letter.
    pub fn piece(self) -> String {
        format!("cal{}", self.letter())
    }

    /// What the slot promises to the rest of the system, in one sentence.
    pub fn promise(self) -> &'static str {
        match self {
            Slot::A => "Agents can read and act on calendars and bookings through named tools.",
            Slot::B => {
                "People outside can book a meeting type at a free time; bookings move through requested, confirmed, declined, expired, cancelled."
            }
            Slot::C => "Checks and canaries prove end to end that the family works.",
            Slot::D => "The desktop bar shows what is next.",
            Slot::E => {
                "Every change that matters to another system is published as a change event."
            }
            Slot::F => "Working hours, free and busy time, and finding a common free time.",
            Slot::G => "Outside calendars are copied into ours and ours out, by declared links.",
            Slot::H => "Things happening elsewhere can create calendar events.",
            Slot::I => "Calendars from files, feeds and old systems come in.",
            Slot::J => "Our own lasting record of the changes that matter, in our format.",
            Slot::K => {
                "The state of the credentials the family holds for outside calendars, never their values."
            }
            Slot::L => "The nouns, the central calendar interface and the contract itself.",
            Slot::M => "Health and counts of the family, for alerts.",
            Slot::N => "Reminders and agendas reach people at the right time.",
            Slot::O => "Read-only calendars we publish to others.",
            Slot::P => "A declared state is applied and drift from it is reported.",
            Slot::Q => "Work that waits its turn is retried until done.",
            Slot::R => "Rooms and equipment are calendar users that can be booked.",
            Slot::S => "Calendars are shared with people at a level of access.",
            Slot::T => "To-dos with dates.",
            Slot::U => "Who the people are and which calendars they get.",
            Slot::V => "Duplicates and lost invitations are found.",
            Slot::W => "People see and edit calendars in a browser.",
            Slot::X => "Invitations go to and come from outside, by the iTIP rules.",
            Slot::Y => "The concepts and the reasons; private prose, not code.",
            Slot::Z => "Time zones, holidays and regional calendars.",
        }
    }

    /// How settled the slot's interface is.
    pub fn stability(self) -> Stability {
        match self {
            Slot::L | Slot::Y => Stability::NoInterface,
            Slot::D
            | Slot::H
            | Slot::I
            | Slot::M
            | Slot::O
            | Slot::Q
            | Slot::T
            | Slot::V
            | Slot::W => Stability::Unstable,
            _ => Stability::Draft,
        }
    }
}
