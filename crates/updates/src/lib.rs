//! A newer version of the app: what is new in it, how far its build is, and the restart that it waits for. `README.md` says how
//! it fits together.

use look::Look;
use rune::Tx;
use serde::{Deserialize, Serialize};
use types::Time;

mod scenes;
#[cfg(test)]
mod tests;
mod view;

pub use scenes::scenes;
pub use view::{card, lines};

/// How often the app looks by itself, and how long "Later" keeps the card away.
pub const EVERY: Time = 24 * HOUR;
/// The same after a look that failed.
const SOONER: Time = HOUR;
const HOUR: Time = 60 * 60 * 1000;

/// What the window asks the program for (`team/update/run.ts`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// What is known, without asking anybody.
    Stands,
    /// Asks GitHub first.
    Look,
    /// The commit is the one that the user saw.
    Build {
        commit: String,
    },
    Stop,
}

/// What the program says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tell", rename_all = "snake_case")]
pub enum Tell {
    Stands(Box<Stands>),
    Step(Step),
    /// The build ended. `problem`: why there is no new version now.
    Ended {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
    },
}

/// Which versions there are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stands {
    /// The version in use. `None`: the app runs from its code, and isn't updated here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<Built>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newer: Option<Newer>,
    /// This version is built, and is used from the next start on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits: Option<String>,
    /// The version that didn't start last time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<Failed>,
    /// When GitHub was asked last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looked: Option<Time>,
    /// Why the last look didn't work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Why newer commits aren't offered.
    pub why: Vec<String>,
    /// What to know before a build.
    pub notes: Vec<String>,
    /// Programs that a build needs are missing. The page "Set up" gets them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lacks: bool,
    /// How long a build takes.
    pub takes: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Built {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// It was built from a folder with changes that are in no commit.
    pub changed: bool,
    pub from: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Newer {
    pub commit: String,
    pub at: Time,
    /// What changed, the newest first. Words of others.
    pub news: Vec<String>,
    /// How many changes there are besides.
    pub more: usize,
    /// The version in use has something that main doesn't have.
    pub apart: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failed {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub why: String,
}

/// How far a build is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub step: u32,
    pub of: u32,
    pub says: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
}

/// A build that goes on.
struct Building {
    since: Time,
    step: Option<Step>,
    /// It was asked to end.
    stops: bool,
}

#[derive(Default)]
pub struct State {
    /// Nothing until the program has said it.
    stands: Option<Stands>,
    looks: bool,
    /// When this window looked last, whatever came of it.
    tried: Option<Time>,
    building: Option<Building>,
    /// Why the last build ended without a new version.
    problem: Option<String>,
    /// Why the program doesn't answer.
    broken: Option<String>,
    /// Until then the card stays away from Home.
    later: Time,
    /// The details are shown.
    unfolded: bool,
}

impl State {
    pub fn is_building(&self) -> bool {
        self.building.is_some()
    }

    /// Whether an answer of the program is still to come.
    pub fn is_busy(&self) -> bool {
        self.looks || self.is_building()
    }

    /// The version that is used from the next start on.
    pub fn waits(&self) -> Option<&str> {
        self.stands.as_ref()?.waits.as_deref()
    }

    /// Until when the card stays away, for the next window.
    pub fn later(&self) -> Time {
        self.later
    }

    pub fn put_away(&mut self, until: Time) {
        self.later = until;
    }

    /// What the program says stands now. Only the answer to a look says why it failed, so that reason stays until somebody
    /// has looked again, here or in another window.
    fn take(&mut self, mut stands: Stands) {
        if stands.problem.is_none()
            && let Some(before) = &self.stands
            && before.looked == stands.looked
        {
            stands.problem.clone_from(&before.problem);
        }
        self.stands = Some(stands);
    }
}

/// The window, as this part sees it.
pub trait UpdatesHost: 'static {
    fn look(&self) -> &Look;
    fn now(&self) -> Time;
    fn updates(&self) -> &State;
    fn updates_mut(&mut self) -> &mut State;
    /// Hands `ask` to the program. What it says comes to [`hear`], and when it can't be asked, [`breaks`] is called.
    fn ask_updates(&mut self, ask: Ask);
    /// The card was put away until then.
    fn keep_later(&mut self, until: Time);
    /// Opens the page that gets what is missing.
    fn open_set_up(&mut self, tx: &mut Tx);
    /// Opens the app again, in the version that waits. It asks before that when something would be cut off.
    fn restart(&mut self, tx: &mut Tx);
}

/// Asks what is known. It asks nobody outside of this computer.
pub fn begin<H: UpdatesHost>(s: &mut H) {
    s.ask_updates(Ask::Stands);
}

/// Looks for a newer version, unless something is going on already.
pub fn look<H: UpdatesHost>(s: &mut H) {
    if s.updates().is_busy() {
        return;
    }
    let now = s.now();
    let state = s.updates_mut();
    (state.looks, state.tried, state.broken) = (true, Some(now), None);
    s.ask_updates(Ask::Look);
}

/// When to look next by itself. `None`: not before it is known when somebody looked last, and never for an app that isn't
/// updated here. A time that is still to come, from a clock that was wrong, counts for nothing.
pub fn due<H: UpdatesHost>(s: &H) -> Option<Time> {
    let (now, state) = (s.now(), s.updates());
    let stands = state.stands.as_ref().filter(|stands| stands.installed.is_some())?;
    let after = |at: Option<Time>, wait| at.filter(|at| *at <= now).map_or(0, |at| at + wait);
    Some(after(stands.looked, EVERY).max(after(state.tried, SOONER)))
}

/// Builds the newer version that is offered.
fn build<H: UpdatesHost>(s: &mut H) {
    if s.updates().is_busy() {
        return;
    }
    let newer = s.updates().stands.as_ref().and_then(|stands| stands.newer.as_ref());
    let Some(commit) = newer.map(|newer| newer.commit.clone()) else { return };
    let since = s.now();
    let state = s.updates_mut();
    (state.building, state.problem) = (Some(Building { since, step: None, stops: false }), None);
    s.ask_updates(Ask::Build { commit });
}

fn stop<H: UpdatesHost>(s: &mut H) {
    if let Some(building) = &mut s.updates_mut().building
        && !std::mem::replace(&mut building.stops, true)
    {
        s.ask_updates(Ask::Stop);
    }
}

fn later<H: UpdatesHost>(s: &mut H) {
    let until = s.now() + EVERY;
    s.updates_mut().later = until;
    s.keep_later(until);
}

pub fn hear<H: UpdatesHost>(s: &mut H, tell: Tell) {
    let state = s.updates_mut();
    match tell {
        Tell::Stands(stands) => {
            // During a build it is the answer to an earlier question.
            state.looks = false;
            state.take(*stands);
        }
        Tell::Step(step) => {
            if let Some(building) = &mut state.building {
                building.step = Some(step);
            }
        }
        Tell::Ended { problem } => {
            // What comes of it is shown, also to somebody who had put the card away.
            (state.building, state.problem, state.later) = (None, problem, 0);
        }
    }
}

/// The answer to [`begin`]. It is no answer to a look, which may still go on.
pub fn stands<H: UpdatesHost>(s: &mut H, stands: Stands) {
    s.updates_mut().take(stands);
}

/// The program can't be asked, or has ended.
pub fn breaks<H: UpdatesHost>(s: &mut H, why: String) {
    let state = s.updates_mut();
    (state.building, state.looks, state.broken) = (None, false, Some(why));
}
