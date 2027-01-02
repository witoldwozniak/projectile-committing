//! How long, how often and how much: every limit of this program in one place. Times are in milliseconds.

use types::Time;

pub const SECOND: Time = 1000;
pub const MINUTE: Time = 60 * SECOND;
pub const HOUR: Time = 60 * MINUTE;
pub const DAY: Time = 24 * HOUR;

/// How long the computer stays awake after the last agent stopped.
pub const AWAKE_AFTER: Time = MINUTE;

/// How long a run has to be over before the user is told. An agent that goes on at once didn't stop.
pub const SETTLE: Time = 1500;
/// How long a request has to wait before the user is told. The window may answer it by itself at once.
pub const ASKED: Time = 300;
/// An event that is older isn't news anymore, such as after a night with the computer off.
pub const STALE: Time = HOUR;
/// A task that failed and its session that failed are one failure when they come within this time.
pub const SAME_FAILURE: Time = MINUTE;

/// Sounds that come within this time become one.
pub const GATHER: Time = 250;
/// The shortest time between two sounds.
pub const BETWEEN_SOUNDS: Time = 2 * SECOND;

/// From this percentage on, a limit is nearly used up.
pub const NEARLY: f64 = 90.0;
/// How long before its end a banked reset is announced, the longest first, and the names under which that is kept.
pub const BEFORE_A_RESET_ENDS: [(Time, &str); 2] = [(7 * DAY, "week"), (DAY, "day")];
pub const LIMITS_EVERY: Time = 10 * MINUTE;
/// For this long an agent that looks at the limits gets what was read last. The window reads them as often (`AGAIN` in
/// `crates/projects/src/usage.rs`).
pub const LIMITS_KEPT: Time = 5 * MINUTE;
/// After this long without an answer, they are asked for again. Each of the programs behind it has half a minute.
pub const LIMITS_TAKE: Time = 2 * MINUTE;
/// Why some couldn't be read comes right after those that could, and this much later at most.
pub const LIMITS_WHY: Time = 250;
pub const VERSIONS_EVERY: Time = 12 * HOUR;

/// How long to wait for the messages of a conversation before going on without them.
pub const LOOK: Time = 20 * SECOND;
/// How many times older messages are asked for to find one.
pub const PAGES: u32 = 20;
/// How much of a message is repeated to an agent or in a notification, in characters.
pub const QUOTE: usize = 300;
pub const BODY: usize = 200;
/// The same for the title of a conversation.
pub const TITLE: usize = 80;

/// How often every window gets a sign of life. It gives up on this program after three times as long (`windows.rs`).
pub const ALIVE: Time = 10 * SECOND;

/// How long the tracker may be out of reach before the user is told. It takes a moment to start, and is asked every second.
pub const OUT_OF_REACH: Time = 2 * SECOND;

/// How long the windows say that OpenCode's server ended and runs again.
pub const SERVER_SAID: Time = 5 * MINUTE;

/// How long the harness may take to say that it has a letter.
pub const TELL: Time = MINUTE;
/// The wait before a letter that didn't get through is sent again. It doubles each time, up to the second one.
pub const AGAIN: (Time, Time) = (SECOND, MINUTE);
/// How often a letter that the harness refuses is tried. No answer isn't a refusal: then it is tried until there is one.
pub const TRIES: u32 = 5;

/// How many letters may start an agent within [`TALK_WITHIN`] without anything from the user: between the same two
/// conversations, and from one agent to all others. More are held back until the user decides.
pub const TALK_BETWEEN_TWO: usize = 20;
pub const TALK_FROM_ONE: usize = 60;
pub const TALK_WITHIN: Time = HOUR;
/// How many letters are kept from one agent to another while they are held back. Of the rest only the number is.
pub const HELD: usize = 20;
/// How long it is taken for known when the user wrote something in a conversation.
pub const LOOKED: Time = 10 * SECOND;

/// After this time without a clear answer, the user is told that a letter may not have arrived.
pub const UNCLEAR: Time = 10 * MINUTE;
/// How long the windows are told of a letter that was given up.
pub const LOST: Time = DAY;
/// The wait before something that couldn't be saved is saved again.
pub const SAVE_AGAIN: Time = 10 * SECOND;
/// The wait before a reminder that the desktop didn't show is shown again.
pub const REMIND_AGAIN: Time = MINUTE;
/// How long a notification is remembered, to take it back or to open what it is about.
pub const REMEMBER: Time = 7 * DAY;

/// How long the user has to say that a phone is theirs. The program for phones counts the same time, and decides.
pub const PAIRING: Time = 10 * MINUTE;
/// How long the id of one that was dealt with is remembered.
pub const SETTLED: Time = 30 * DAY;
/// How much of a phone's name is shown, in characters.
pub const DEVICE: usize = 40;
/// A click on a notification this soon after it came was meant for what was there before. Windows look after their own notes.
pub const TOO_SOON: Time = 500;

/// How long a window may take to open after a click on a notification.
pub const OPENING: Time = MINUTE;
