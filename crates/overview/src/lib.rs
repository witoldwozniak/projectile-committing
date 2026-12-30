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

use std::collections::BTreeSet;
use std::time::Duration;

use host::{Host, Place};
use rune::{El, Tx};
use serde_json::{Map, Value};
use types::{Command, ModelChoice, Refusal, Ticket, Time, Update, tracker};

pub use kept::PART;
use kept::{Asked, Failed, Kept, Said};
use policy::{
    AN_HOUR, ANSWERS, FAILURE, KEEPS_TURN, LIMITS_TOLD, LOOKED_UP, MINUTE, NAME, OTHER_WINDOW, SETTLES, STATEMENT,
};
pub use scenes::scenes;
use source::{Models, Need, Ran, plain, prompt, sources};
pub use view::{action, view};

/// What this part needs of the window besides [`Host`].
pub trait OverviewHost: Host {
    fn overview(&self) -> &State;
    fn overview_mut(&mut self) -> &mut State;

    /// Whether the window is in front.
    fn in_front(&self) -> bool;

    /// The icon of the project in the folder `home`, as it stands everywhere else. The window knows the pictures.
    fn project_icon(&self, home: &str, side: f32) -> El {
        look::project(self.look(), self.store().projects.name(home), side)
    }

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
    /// With which models the reports were written, as far as that was asked.
    models: Models,
    /// What this window asked a model.
    asked: Option<Mine>,
    /// The projects that had something new when the user clicked, by the ids of their records. Each is asked about once.
    wanted: BTreeSet<String>,
    /// The user stopped it. Nothing more is asked until they click or come back to the start screen. What a model writes
    /// at that moment is still taken in.
    stopped: bool,
    /// When a model was asked last or the user clicked, on the window's clock.
    began: Option<f64>,
    /// When the last question ended, on the same clock.
    ended: Option<f64>,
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
    /// The name of the model.
    model: String,
    /// Without its words.
    said: Said,
}

/// Changes what is kept, on top of what other windows kept since. `None`: it can't be kept, and the page says why.
fn change<H: OverviewHost, T>(s: &mut H, change: impl FnOnce(&mut Kept) -> T) -> Option<T> {
    let (mut change, mut result, mut unread) = (Some(change), None, None);
    let written = s.change_overview(&mut |entries| {
        let mut kept = Kept::read(entries).unwrap_or_else(|problem| {
            unread = Some(problem);
            Kept::unreadable()
        });
        let change = change.take().expect("the window changes it once");
        result = Some((change(&mut kept), kept.clone()));
        kept.write(entries);
    });
    if let Some(problem) = unread {
        s.say(format!("What was kept of the overview can't be read. It begins anew, and nothing is summed up by itself until you switch that on in the settings: \
             {problem}"));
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
    let at_home = s.place() == Place::Home;
    if !at_home || !s.in_front() {
        let state = s.overview_mut();
        state.since = None;
        // Whoever stops it and looks at another program still wants it stopped.
        state.stopped &= at_home;
        state.wanted.clear();
        return false;
    }
    let clock = s.clock();
    let mut changed = false;
    if s.overview().since.is_none() || !s.overview().read {
        // Another window may have written something since.
        change(s, |_| ());
        let state = s.overview_mut();
        (state.since, state.read, state.next) = (Some(clock), true, 0.0);
        state.models.retain(|_, ran| *ran != Ran::Unknown);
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
    if state.stopped || (state.kept.only_on_click && state.wanted.is_empty()) {
        return (f64::INFINITY, false);
    }
    let looks = clock - state.since.expect("the user looks at it");
    // A limit counts for a click too.
    let waits = match (s.store().plans.is_none(), state.wanted.is_empty()) {
        (true, _) => LIMITS_TOLD,
        (false, true) => SETTLES,
        (false, false) => 0.0,
    };
    if looks < waits {
        return (waits - looks, false);
    }
    ask(s)
}

/// The user clicked: whatever is new now is asked about, once for each project. Between two projects this button stands for
/// a moment where the one that stops was, so a click right then was meant for that.
fn want<H: OverviewHost>(s: &mut H) {
    let clock = s.clock();
    let state = s.overview();
    let goes_on =
        |source: &source::Source| matches!(source.need(s, &state.kept, &state.models), Need::Now | Need::Models);
    let between = !state.kept.only_on_click && !state.stopped && is_too_soon(state.ended, clock);
    if between && sources(s).iter().any(goes_on) {
        return stop(s);
    }
    let state = s.overview();
    let is_new = |source: &source::Source| !matches!(source.need(s, &state.kept, &state.models), Need::None);
    let wanted = sources(s).iter().filter(|source| is_new(source)).map(|source| source.project.to_owned()).collect();
    let state = s.overview_mut();
    (state.wanted, state.stopped, state.next) = (wanted, false, 0.0);
    state.began = Some(clock);
}

fn is_too_soon(since: Option<f64>, clock: f64) -> bool {
    since.is_some_and(|since| clock - since < look::motion::TOO_SOON.as_secs_f64())
}

/// The button that stops takes the place of the one that begins. A click right after that was meant for the other one.
fn stop<H: OverviewHost>(s: &mut H) {
    if is_too_soon(s.overview().began, s.clock()) {
        return;
    }
    let state = s.overview_mut();
    state.stopped = true;
    state.wanted.clear();
}

/// Whether projects are summed up without a click. The settings page shows it.
pub fn by_itself<H: OverviewHost>(s: &H) -> bool {
    if s.overview().read {
        return !s.overview().kept.only_on_click;
    }
    // Nobody looked at the start screen yet, so what an earlier window kept wasn't taken in.
    match s.kept(PART) {
        Some(Value::Object(entries)) => !Kept::read(entries).unwrap_or_else(|_| Kept::unreadable()).only_on_click,
        _ => true,
    }
}

/// Has projects summed up without a click, or not any more.
pub fn sum_up_by_itself<H: OverviewHost>(s: &mut H, on: bool) {
    if change(s, |kept| kept.only_on_click = !on).is_none() {
        let why = s.overview().broken.clone().expect("it says why nothing was kept");
        s.say(format!("This setting couldn't be kept: {why}"));
    }
    let state = s.overview_mut();
    // What was kept is known now, also when nobody looked at the start screen yet.
    (state.read, state.next) = (state.read || state.broken.is_none(), 0.0);
}

fn ask<H: OverviewHost>(s: &mut H) -> (f64, bool) {
    let (now, clock, state) = (s.now(), s.clock(), s.overview());
    let kept = &state.kept;
    let mut again = f64::INFINITY;
    let mut done = Vec::new();
    let mut found = None;
    let (mut unknown, mut keeps) = (Vec::new(), false);
    // Those that the user asked for don't wait behind the others.
    let mut all = sources(s);
    // Then they take turns: the one whose last turn is the longest ago is next.
    all.sort_by_key(|source| (!state.wanted.contains(source.project), kept.turn(source.project)));
    // Only the oldest of the last hour makes room for the next one.
    let times: Vec<Time> = kept.within_an_hour(now).collect();
    let full = (times.len() >= AN_HOUR).then(|| times.iter().min().expect("there are some") + 60 * MINUTE);
    for source in &all {
        let wanted = state.wanted.contains(source.project);
        if !wanted && kept.only_on_click {
            break;
        }
        match source.need(s, kept, &state.models) {
            Need::Models => {
                for record in source.unread(kept.said.get(source.project)) {
                    // When that takes long, the others go on meanwhile.
                    let since = match state.models.get(&source::key(record)) {
                        Some(Ran::Asked(_, since)) => *since,
                        Some(_) => continue,
                        None => clock,
                    };
                    let left = since + KEEPS_TURN - clock;
                    if left > 0.0 {
                        (keeps, again) = (true, again.min(left));
                    }
                    if !state.models.contains_key(&source::key(record)) {
                        let author = source::author(record).expect("only reports of agents are taken").to_owned();
                        unknown.push((source::key(record), author, record.changed.at));
                    }
                }
            }
            Need::Later(next) if !wanted => again = again.min((next - now) as f64 / 1000.0),
            // It isn't its turn yet.
            Need::Now | Need::Later(_) if keeps => {}
            Need::Now | Need::Later(_) => {
                if let Some(next) = full.filter(|_| !wanted) {
                    again = again.min((next - now) as f64 / 1000.0);
                    break;
                }
                let unread = source.unread(kept.said.get(source.project));
                let read = source.readable(unread, &state.models);
                let said = source.to_say(&read, unread.len() - read.len(), now);
                // How hard the agent thinks is for its work, and this is a small text.
                let model = source.model(&state.models).cloned().expect("there is a need only with one");
                found = Some((source.project.to_owned(), said, prompt(&read), ModelChoice { effort: None, ..model }));
                break;
            }
            Need::None | Need::Limit(_) | Need::NoModel => done.push(source.project.to_owned()),
        }
    }
    look_up(s, unknown);
    s.overview_mut().wanted.retain(|project| !done.contains(project));
    let Some((project, said, prompt, model)) = found else {
        // The words about how old it all is change with the time. Limits renew without a word, too.
        return (again.clamp(0.1, 60.0), true);
    };
    let name = plain(&format!("{}/{}", model.provider, model.id), NAME);
    // Only one window gets this far with the same report.
    let mine = change(s, |kept| {
        let same = |known: &Said| (&known.report, known.revision) == (&said.report, said.revision);
        if kept.said.get(&project).is_some_and(same) || kept.asked.as_ref().is_some_and(|asked| asked.runs(now)) {
            return false;
        }
        kept.asked = Some(Asked { project: project.clone(), at: now });
        kept.times = kept.within_an_hour(now).chain([now]).collect();
        true
    });
    match mine {
        Some(true) => {
            let ticket = s.send(Command::Compose { prompt, model: Some(model) });
            let state = s.overview_mut();
            state.wanted.remove(&project);
            state.began = Some(clock);
            state.asked = Some(Mine { ticket, project, model: name, said });
            (ANSWERS as f64 / 1000.0, true)
        }
        Some(false) => (0.1, true),
        None => (60.0, true),
    }
}

/// Asks the harness with which model these reports were written, each by its session at a time: the first ones, as many as
/// may be under way at once. An answer has the next ones asked about.
fn look_up<H: OverviewHost>(s: &mut H, reports: Vec<((String, u64), String, Time)>) {
    let under_way = s.overview().models.values().filter(|ran| matches!(ran, Ran::Asked(..))).count();
    let clock = s.clock();
    for (report, session, at) in reports.into_iter().take(LOOKED_UP.saturating_sub(under_way)) {
        let ticket = s.send(Command::RanWith { session, at });
        s.overview_mut().models.insert(report, Ran::Asked(ticket, clock));
    }
}

/// Takes in with which model the report was written that `ticket` asked about, if it did.
fn ran<H: OverviewHost>(s: &mut H, ticket: Ticket, model: Option<ModelChoice>) {
    let state = s.overview_mut();
    if let Some(ran) = state.models.values_mut().find(|ran| ran.is_asked(ticket)) {
        *ran = model.map_or(Ran::Unknown, Ran::With);
        state.next = 0.0;
    }
}

/// Ends the question of this window, and keeps why it has no answer. The other projects go on.
fn failed<H: OverviewHost>(s: &mut H, why: String) {
    let mine = s.overview().asked.as_ref().expect("this window asked");
    let (project, model) = (mine.project.clone(), mine.model.clone());
    let why = plain(&why, FAILURE).trim_end_matches('.').to_owned();
    end(s, |kept, at| {
        let times = kept.failed.get(&project).map_or(0, |before| before.times) + 1;
        kept.failed.insert(project, Failed { at, why, model, times });
    });
}

fn end<H: OverviewHost>(s: &mut H, then: impl FnOnce(&mut Kept, Time)) {
    let clock = s.clock();
    let state = s.overview_mut();
    state.ended = Some(clock);
    let mine = state.asked.take().expect("this window asked");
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
            state.models.clear();
        }
        // Which reports count depends on these.
        Update::Session(_) | Update::Projects(_) | Update::AllSessions | Update::Limits(_) => {
            s.overview_mut().next = 0.0;
        }
        Update::RanWith { ticket, model } => ran(s, *ticket, model.clone()),
        Update::Composed { ticket, text } if asked_for(s, *ticket) => {
            let text = plain(text, STATEMENT);
            if !text.contains(char::is_alphanumeric) {
                return failed(s, "The model wrote nothing.".into());
            }
            let mine = s.overview().asked.as_ref().expect("this window asked");
            let (project, said) = (mine.project.clone(), Said { text, ..mine.said.clone() });
            end(s, |kept, at| {
                kept.failed.remove(&project);
                kept.said.insert(project, Said { at, ..said });
            });
            forget(s);
        }
        Update::Refused { ticket, why } if asked_for(s, *ticket) => match why {
            Refusal::NotSupported(_) => {
                s.overview_mut().cannot = true;
                end(s, |_, _| ());
            }
            why => failed(s, why.words().to_owned()),
        },
        Update::Refused { ticket, .. } => ran(s, *ticket, None),
        _ => {}
    }
}

/// Of projects that the tracker doesn't know any more nothing is kept.
fn forget<H: OverviewHost>(s: &mut H) {
    if !s.overview().tracked {
        return;
    }
    let kept = &s.overview().kept;
    let ids: Vec<String> = kept.said.keys().chain(kept.failed.keys()).cloned().collect();
    let gone: Vec<String> = ids.into_iter().filter(|id| s.store().records.get(id).is_none()).collect();
    if !gone.is_empty() {
        change(s, |kept| {
            kept.said.retain(|id, _| !gone.contains(id));
            kept.failed.retain(|id, _| !gone.contains(id));
        });
    }
}

fn asked_for<H: OverviewHost>(s: &H, ticket: Ticket) -> bool {
    s.overview().asked.as_ref().is_some_and(|mine| mine.ticket == ticket)
}

/// Whether `update` refuses something that this part asked by itself and says in its place. Then the window needn't say it
/// too. Call it before [`hear`].
pub fn shows_itself<H: OverviewHost>(s: &H, update: &Update) -> bool {
    let looked_up = |ticket| s.overview().models.values().any(|ran| ran.is_asked(ticket));
    matches!(update, Update::Refused { ticket, .. } if asked_for(s, *ticket) || looked_up(*ticket))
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
