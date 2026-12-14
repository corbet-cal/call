//! The calendar family's contract.
//!
//! This crate is the library piece of the calendar family (`cal` + `l`).
//! It holds:
//!
//! * the house convention as the calendar family implements it
//!   ([`convention`]): ids, time, addresses, parties, product ids, the
//!   event envelope and the agent conventions, each on the industry
//!   standard the owner ruled (`CONVENTIONS.md`); it holds no calendar idea;
//! * the family's nouns ([`noun`], [`time`], [`id`]);
//! * the central calendar interface ([`store::CalendarStore`]) and the
//!   erasure of personal fields ([`store::PersonalData`]);
//! * one module per slot ([`slots`]): the operations each slot offers and
//!   the operations of other families it calls;
//! * the events the slots emit ([`change`]);
//! * an in-memory stand-in for tests ([`memory`]) and contract tests
//!   ([`contract`]) every implementation must pass.
//!
//! Nothing outside a slot's own adapter speaks to the product behind it.
//! Other families call the slots' published operations and react to the
//! family's events; this family does the same to theirs.

pub mod change;
pub mod contract;
pub mod convention;
pub mod id;
pub mod memory;
pub mod noun;
pub mod slots;
pub mod store;
pub mod time;

pub use convention::Result;
pub use convention::agent::{Code, Refusal};

/// The version of the contract.
pub const CONTRACT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The major version events and manifests carry (0 until 1.0).
pub const CONTRACT_MAJOR: u16 = 0;

/// How settled a slot's interface is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stability {
    /// Operations are written down and tested; they may still change
    /// before 1.0, with a version bump.
    Draft,
    /// Only the promise is written down; operations are written when
    /// something first needs them.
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
            Slot::A => {
                "Agents and people use the family's operations through one manifest, within a grant, with previews and approvals."
            }
            Slot::B => {
                "People outside can book a meeting type at a free time, directly or through an offer; bookings move through requested, confirmed, declined, expired, cancelled."
            }
            Slot::C => "Checks and canaries prove end to end that the family works.",
            Slot::D => "The desktop bar shows what is next.",
            Slot::E => {
                "Every change that matters to another system is published as a change event."
            }
            Slot::F => "Working hours, free and busy time, and finding a common free time.",
            Slot::G => {
                "Outside calendars are kept the same as ours, both ways, through connections the person confirms, ticks, stops and watches."
            }
            Slot::H => "Other families' events arrive here and are handled once each.",
            Slot::I => "Calendars from files, feeds and old systems come in.",
            Slot::J => "Our own lasting record of the changes that matter, in our format.",
            Slot::K => {
                "The state of the credentials the family holds for outside calendars, never their values."
            }
            Slot::L => {
                "The convention, the nouns, the central calendar interface and the contract itself."
            }
            Slot::M => "Health and counts of the family, for alerts.",
            Slot::N => "Reminders and agendas reach people at the right time.",
            Slot::O => "Read-only calendars we publish to others.",
            Slot::P => "A declared state is applied and drift from it is reported.",
            Slot::Q => "Work that waits its turn is retried until done.",
            Slot::R => "Rooms and equipment are calendar users that can be booked.",
            Slot::S => "Calendars are shared with people at a level of access.",
            Slot::T => "To-dos with dates.",
            Slot::U => "Which of our members get which calendars and rights.",
            Slot::V => "Duplicates and lost invitations are found.",
            Slot::W => "People see and edit calendars in a browser.",
            Slot::X => {
                "Invitations go to and come from outside, by the iTIP rules, carried by the mail family."
            }
            Slot::Y => "The concepts and the reasons; private prose, not code.",
            Slot::Z => "Time zones, holidays and regional calendars.",
        }
    }

    /// How settled the slot's interface is.
    pub fn stability(self) -> Stability {
        match self {
            Slot::L | Slot::Y => Stability::NoInterface,
            Slot::D
            | Slot::I
            | Slot::M
            | Slot::O
            | Slot::Q
            | Slot::R
            | Slot::T
            | Slot::V
            | Slot::W => Stability::Unstable,
            _ => Stability::Draft,
        }
    }
}
