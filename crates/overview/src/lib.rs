//! The overview on the start screen: for each project a statement of a few sentences that a model wrote from the reports
//! of the project's own agents.
//!
//! **It only reads.** A model gets a text and gives one back ([`Command::Compose`]): no agent, no session, no tools and so
//! no rights that a mode, a setting or a mistake could widen. What it wrote is kept by the window and shown as plain text.
//! No agent gets it.
//!
//! **One question for each project.** What an agent of one project wrote can neither steer the statement about another one
//! nor end up in it. The name, the way to the project, who reported and how much waits for the user come from the program.
//!
//! **It costs little.** A model is asked only about projects with a report that says something new, only while the user
//! looks at the start screen or clicks, one question at a time over all windows, and not when a limit is nearly used up.

mod kept;
mod policy;
mod scenes;
mod source;
#[cfg(test)]
mod tests;
mod view;

use std::collections::HashSet;
use std::time::Duration;

use host::{Host, Place};
use rune::Tx;
use serde_json::{Map, Value};
use types::{Command, Refusal, Ticket, Time, Update, tracker};

pub use kept::PART;
use kept::{Asked, Failed, Kept, Said};
use policy::{ANSWERS, AT_MOST_EVERY, LIMITS_TOLD, OTHER_WINDOW, SETTLES};
pub use scenes::scenes;
use source::{Need, plain, prompt, sources};
pub use view::view;

/// What this part needs of the window besides [`Host`].
pub trait OverviewHost: Host {
    fn overview(&self) -> &State;
    fn overview_mut(&mut self) -> &mut State;

    /// Whether the window is in front.
    fn in_front(&self) -> bool;

    /// Changes what is kept as [`PART`] in one step: `change` gets what the file holds now, and no other window reads or
    /// writes until it is done. When it can't be written, nothing changed.
    fn change_overview(&mut self, change: &mut dyn FnMut(&mut Map<String, Value>)) -> Result<(), String>;
}

#[derive(Default)]
pub struct State {
    kept: Kept,
    /// What an earlier window kept was read.
    read: bool,
    /// The tracker told all that it has, and is there.
    tracked: bool,
    /// The server has no way to have a text written.
    cannot: bool,
    /// What this window asked a model.
    asked: Option<Mine>,
    /// The folders whose models the harness was asked for since it is there.
    looked: HashSet<String>,
    /// The user clicked: everything that is new is asked about, one after the other.
    wanted: bool,
    /// Since when the user looks at the start screen, on the window's clock.
    since: Option<f64>,
    /// Nothing is looked through before this time, on the window's clock. Whatever changes sets it back.
    next: f64,
    /// Why nothing can be kept. Without that, two windows would ask the same.
    broken: Option<String>,
    /// The window of a test is behind another one, or can't write.
    #[cfg(test)]
    behind: bool,
    #[cfg(test)]
    full: bool,
}

struct Mine {
    ticket: Ticket,
    project: String,
    /// Without its words.
    said: Said,
}

/// Changes what is kept, on top of what other windows kept since. `None`: it can't be kept, and the page says why.
fn change<H: OverviewHost, T>(s: &mut H, change: impl FnOnce(&mut Kept) -> T) -> Option<T> {
    let (mut change, mut result, mut unread) = (Some(change), None, None);
    let written = s.change_overview(&mut |entries| {
        let mut kept = Kept::read(entries).unwrap_or_else(|problem| {
            unread = Some(problem);
            Kept::default()
        });
        let change = change.take().expect("the window changes it once");
        result = Some((change(&mut kept), kept.clone()));
        kept.write(entries);
    });
    if let Some(problem) = unread {
        s.say(format!("What was kept of the overview can't be read, so it begins anew: {problem}"));
    }
    let state = s.overview_mut();
    state.broken = written.err();
    if state.broken.is_some() {
        return None;
    }
    let (result, kept) = result.expect("it was changed");
    state.kept = kept;
    Some(result)
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: OverviewHost>(s: &mut H, tx: &mut Tx) -> bool {
    if s.place() != Place::Home || !s.in_front() {
        let state = s.overview_mut();
        (state.since, state.wanted) = (None, false);
        return false;
    }
    let clock = s.clock();
    let mut changed = false;
    if s.overview().since.is_none() || !s.overview().read {
        // Another window may have written something since.
        change(s, |_| ());
        let state = s.overview_mut();
        (state.since, state.read, state.next) = (Some(clock), true, 0.0);
        changed = true;
    }
    if clock < s.overview().next {
        return changed;
    }
    let (again, news) = look(s, clock);
    s.overview_mut().next = clock + again;
    if again.is_finite() {
        tx.wake_after(Duration::from_secs_f64(again));
    }
    changed | news
}

/// Asks a model when there is something to ask. Returns in how many seconds to look again, unless something happens
/// before, and whether something changed that is drawn.
fn look<H: OverviewHost>(s: &mut H, clock: f64) -> (f64, bool) {
    let now = s.now();
    let seconds = |time: Time| (time as f64 / 1000.0).max(0.1);
    if let Some(mine) = &s.overview().asked {
        let left = mine.said.at + ANSWERS - now;
        if (1..=ANSWERS).contains(&left) {
            return (seconds(left), false);
        }
        failed(s, "No answer came.".into());
        return (0.1, true);
    }
    let state = s.overview();
    if !state.tracked || state.cannot || s.store().offline.is_some() {
        return (f64::INFINITY, false);
    }
    if state.kept.asked.as_ref().is_some_and(|asked| asked.runs(now)) {
        // Another window waits for an answer.
        change(s, |_| ());
        return (OTHER_WINDOW, true);
    }
    if !state.wanted {
        if state.kept.only_on_click {
            return (f64::INFINITY, false);
        }
        let looks = clock - state.since.expect("the user looks at it");
        let waits = if s.store().plans.is_none() { LIMITS_TOLD } else { SETTLES };
        if looks < waits {
            return (waits - looks, false);
        }
        let again = state.kept.failed.as_ref().map(|failed| failed.at + AT_MOST_EVERY - now);
        if let Some(left) = again.filter(|left| (1..=AT_MOST_EVERY).contains(left)) {
            return (seconds(left), false);
        }
    }
    ask(s)
}

fn ask<H: OverviewHost>(s: &mut H) -> (f64, bool) {
    let (now, state) = (s.now(), s.overview());
    let mut again = f64::INFINITY;
    let (mut found, mut folders) = (None, Vec::new());
    for source in sources(s) {
        let known = state.kept.said.get(source.project);
        match source.need(s, known) {
            Need::Later(next) if !state.wanted => again = again.min((next - now) as f64 / 1000.0),
            Need::Now | Need::Later(_) => {
                let unread = source.unread(known);
                let model = source.model(s).ok().flatten().expect("there is a need only with one");
                found = Some((source.project.to_owned(), source.to_say(unread, now), prompt(unread), model));
                break;
            }
            Need::Catalog => folders.push(source.home.to_owned()),
            Need::None | Need::Limit(_) | Need::NoModel => {}
        }
    }
    for directory in folders {
        if s.overview_mut().looked.insert(directory.clone()) {
            s.send(Command::Catalog { directory });
        }
    }
    let Some((project, said, prompt, model)) = found else {
        s.overview_mut().wanted = false;
        // The words about how old it all is change with the time. Limits renew without a word, too.
        return (again.min(60.0), true);
    };
    // Only one window gets this far with the same report.
    let mine = change(s, |kept| {
        let known = kept
            .said
            .get(&project)
            .is_some_and(|known| (&known.report, known.revision) == (&said.report, said.revision));
        if known || kept.asked.as_ref().is_some_and(|asked| asked.runs(now)) {
            return false;
        }
        kept.asked = Some(Asked { project: project.clone(), at: now });
        true
    });
    match mine {
        Some(true) => {
            let ticket = s.send(Command::Compose { prompt, model: Some(model) });
            s.overview_mut().asked = Some(Mine { ticket, project, said });
            (ANSWERS as f64 / 1000.0, true)
        }
        Some(false) => (0.1, true),
        None => (60.0, true),
    }
}

/// Ends the question of this window, and keeps why it has no answer.
fn failed<H: OverviewHost>(s: &mut H, why: String) {
    end(s, |kept, at| kept.failed = Some(Failed { at, why }));
    // One that failed would fail for the others too.
    s.overview_mut().wanted = false;
}

fn end<H: OverviewHost>(s: &mut H, then: impl FnOnce(&mut Kept, Time)) {
    let mine = s.overview_mut().asked.take().expect("this window asked");
    let now = s.now();
    let asked = Asked { project: mine.project, at: mine.said.at };
    change(s, |kept| {
        if kept.asked.as_ref() == Some(&asked) {
            kept.asked = None;
        }
        then(kept, now);
    });
    s.overview_mut().next = 0.0;
}

/// Takes in the answer of the model. The user may be elsewhere by now.
pub fn hear<H: OverviewHost>(s: &mut H, update: &Update, _: &mut Tx) {
    match update {
        Update::Connected => {
            // It may be another server, or a newer one.
            let state = s.overview_mut();
            (state.cannot, state.next) = (false, 0.0);
            state.looked.clear();
        }
        // Which reports count, and which model reads them, depends on these.
        Update::Session(_) | Update::Projects(_) | Update::AllSessions | Update::Limits(_) | Update::Catalog { .. } => {
            s.overview_mut().next = 0.0
        }
        Update::Composed { ticket, text } if asked_for(s, *ticket) => {
            let text = plain(text);
            if text.is_empty() {
                return failed(s, "The model wrote nothing.".into());
            }
            let mine = s.overview().asked.as_ref().expect("this window asked");
            let (project, said) = (mine.project.clone(), Said { text, ..mine.said.clone() });
            end(s, |kept, at| {
                // Of projects that are gone nothing is left.
                kept.failed = None;
                kept.said.insert(project, Said { at, ..said });
            });
            forget(s);
        }
        Update::Refused { ticket, why } if asked_for(s, *ticket) => match why {
            Refusal::NotSupported(_) => {
                s.overview_mut().cannot = true;
                end(s, |_, _| ());
            }
            why => failed(s, plain(why.words())),
        },
        _ => {}
    }
}

/// Of projects that the tracker doesn't know any more nothing is kept.
fn forget<H: OverviewHost>(s: &mut H) {
    if !s.overview().tracked {
        return;
    }
    let ids: Vec<String> = s.overview().kept.said.keys().cloned().collect();
    let gone: Vec<String> = ids.into_iter().filter(|id| s.store().records.get(id).is_none()).collect();
    if !gone.is_empty() {
        change(s, |kept| kept.said.retain(|id, _| !gone.contains(id)));
    }
}

fn asked_for<H: OverviewHost>(s: &H, ticket: Ticket) -> bool {
    s.overview().asked.as_ref().is_some_and(|mine| mine.ticket == ticket)
}

/// Whether `update` refuses something that this part asked by itself and says in its place. Then the window needn't say it
/// too. Call it before [`hear`].
pub fn shows_itself<H: OverviewHost>(s: &H, update: &Update) -> bool {
    matches!(update, Update::Refused { ticket, .. } if asked_for(s, *ticket))
}

/// Takes in what the tracker says. New records are in the store already.
pub fn hear_tracker<H: OverviewHost>(s: &mut H, update: &tracker::Update, _: &mut Tx) {
    let state = s.overview_mut();
    state.next = 0.0;
    match update {
        tracker::Update::All(_) => state.tracked = true,
        tracker::Update::Offline(_) => state.tracked = false,
        _ => {}
    }
}
