//! Every limit of the overview.

use types::Time;

pub const MINUTE: Time = 60_000;

/// How long Home has to be in front before a model is asked, in seconds. Who only passes by costs nothing.
pub const SETTLES: f64 = 3.0;
/// How long to wait until the harness has told the limits of the subscriptions, in seconds. Not every harness knows any.
pub const LIMITS_TOLD: f64 = 20.0;
/// How often another window is looked at that asks a model right now, in seconds.
pub const OTHER_WINDOW: f64 = 5.0;
/// The shortest time between two questions about the same project. The user's click doesn't wait for it.
pub const AT_MOST_EVERY: Time = 15 * MINUTE;
/// How many questions are asked by itself within an hour, over all projects.
pub const AN_HOUR: usize = 30;
/// How long before a report the reply that made it can have begun.
pub const REPLY: Time = 24 * 60 * MINUTE;
/// After this time no answer comes any more: the window that asked was closed. The adapter gives up earlier.
pub const ANSWERS: Time = 3 * MINUTE;
/// From this percentage on, a limit is nearly used up. The program that tells the user of it takes the same.
pub const NEARLY: f64 = 90.0;

/// How many reports a model reads at once, the newest ones.
pub const REPORTS: usize = 5;
/// How much it reads of each part of a report, in characters. Agents write them, and one could be endless.
pub const PART: usize = 1_500;
/// How much of what it writes is shown, in characters.
pub const STATEMENT: usize = 400;
/// How much of what a provider says about a failure is shown, in characters.
pub const FAILURE: usize = 200;
