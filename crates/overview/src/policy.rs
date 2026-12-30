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
/// The same after the first failure in a row, the second, and every later one.
pub const AFTER_FAILURES: [Time; 3] = [15 * MINUTE, 60 * MINUTE, 4 * 60 * MINUTE];
/// How many questions are asked by itself within an hour, over all projects.
pub const AN_HOUR: usize = 12;
/// How many reports the harness is asked about at once.
pub const LOOKED_UP: usize = 5;
/// How long a project keeps its turn while the harness is asked with which model its reports were written, in seconds.
pub const KEEPS_TURN: f64 = 3.0;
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
/// The same of the name of a model.
pub const NAME: usize = 60;

/// Parts of words that together say in a sentence that nothing waits. Such a statement isn't shown beside something that
/// does. It is a help and finds only what somebody thought of, in English and Polish.
pub const NOTHING_WAITS: [&[&str]; 14] = [
    &["nothing", "wait"],
    &["nothing", "needs you"],
    &["nothing", "needed from you"],
    &["n't have to do"],
    &["n't need to do"],
    &["nothing", "to do"],
    &["nobody", "wait"],
    &["no one", "wait"],
    &["not", "waiting"],
    &["n't", "waiting"],
    &["no ", "action"],
    &["nic", "czeka"],
    &["nie", "czeka"],
    &["nic", "zrobi"],
];

/// What agents write under what waits for the user when nothing does, although it should be empty then. Only the whole text
/// counts, in small letters and without the signs around it.
pub const NOTHING: [&str; 24] = [
    "nothing",
    "nothing needs you",
    "nothing needed",
    "nothing waits",
    "nothing waits for you",
    "nothing waits for the user",
    "nothing is waiting",
    "nothing at the moment",
    "nothing right now",
    "nothing for now",
    "none",
    "none at the moment",
    "none right now",
    "no",
    "no one",
    "nobody",
    "n/a",
    "na",
    "null",
    "nic",
    "nic nie czeka",
    "na razie nic",
    "obecnie nic",
    "brak",
];
