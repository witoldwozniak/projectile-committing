//! Which project and which conversation something that waits comes from. A request can be here before the lists of projects and
//! conversations are, after a start and when an agent has just begun one. For a moment its row keeps a place free for both, so
//! that no wrong name stands there and nothing jumps. After that it says what is known.

use std::collections::HashMap;
use std::time::Duration;

use look::{Look, corner, size, space};
use rune::{El, Tx, el, row};
use types::tracker::Record;

use crate::{ProjectsHost, asks, bits, doing, waits};

/// How long a name may be missing before the row does without, in seconds.
const WAITS: f64 = 4.0;

#[derive(Default)]
pub struct Missing {
    /// The window's clock when it first looked.
    began: Option<f64>,
    /// Since when each conversation of a request or a question isn't known.
    since: HashMap<String, f64>,
    /// How many of these times are over.
    over: usize,
}

/// Where something comes from.
pub enum Whence<'a> {
    /// The lists that say it aren't here yet, but may be in a moment.
    Loading,
    /// The project's folder, and what stands beside its name. Whatever isn't known is `None`.
    From(Option<&'a str>, Option<String>),
}

/// The name of the conversation `session` with its `#`. `None`: nothing is known of it.
pub fn channel<H: ProjectsHost>(s: &H, session: &str) -> Option<String> {
    let known = s.store().session(session).is_some() || s.starts_as(session).is_some() || s.draft(session).is_some();
    known.then(|| format!("#{}", s.name(session)))
}

/// The same for the agent in it, at the start of a sentence.
pub fn agent<H: ProjectsHost>(s: &H, session: &str) -> String {
    channel(s, session).unwrap_or_else(|| "An agent".into())
}

pub fn session<'a, H: ProjectsHost>(s: &'a H, session: &str) -> Whence<'a> {
    let (home, name) = (home(s, session), channel(s, session));
    let missing = &s.projects().missing;
    let is_early = match missing.since.get(session) {
        Some(since) => s.clock() - since < WAITS,
        // One that came since the last look.
        None if name.is_none() => true,
        None => lists_come(s) && home.is_none_or(|home| !is_final(s, home)),
    };
    if is_early { Whence::Loading } else { Whence::From(home, name) }
}

/// The same for a task whose agent works in `session`. The task itself says its project.
pub fn task<'a, H: ProjectsHost>(s: &'a H, record: &Record, session: &str) -> Whence<'a> {
    match self::session(s, session) {
        Whence::From(None, name) => Whence::From(asks::home_of(s, record), name),
        whence => whence,
    }
}

/// The same for something that belongs to no conversation. `home`: the project's folder.
pub fn folder<'a, H: ProjectsHost>(s: &'a H, home: Option<&'a str>, name: Option<String>) -> Whence<'a> {
    if home.is_some_and(|home| !is_final(s, home)) && lists_come(s) {
        return Whence::Loading;
    }
    Whence::From(home, name)
}

/// A conversation that the harness has says it itself, also that its project isn't known yet.
fn home<'a, H: ProjectsHost>(s: &'a H, session: &str) -> Option<&'a str> {
    if s.store().session(session).is_some() { s.store().home(session) } else { doing::home_of(s, session) }
}

/// Before the projects are listed, a folder inside one looks like a project of its own.
fn is_final<H: ProjectsHost>(s: &H, home: &str) -> bool {
    s.listed() || s.store().projects.order().iter().any(|listed| listed == home)
}

/// Whether the lists aren't here yet, and it isn't long since the window opened.
fn lists_come<H: ProjectsHost>(s: &H) -> bool {
    !s.listed() && s.projects().missing.began.is_none_or(|began| s.clock() - began < WAITS)
}

/// Notices what isn't known. Returns whether something has been missing for long enough just now.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let clock = s.clock();
    let asked = s.store().requests().iter().filter_map(|request| request.session.as_deref());
    let asked = asked.chain(asks::asking(s).iter().map(String::as_str));
    let unknown = asked.filter(|session| home(s, session).is_none() || channel(s, session).is_none());
    let before = &s.projects().missing.since;
    let since = unknown.map(|session| (session.to_owned(), before.get(session).copied().unwrap_or(clock))).collect();
    let listed = s.listed();
    let missing = &mut s.projects_mut().missing;
    missing.since = since;
    let began = *missing.began.get_or_insert(clock);
    let began = (!listed).then_some(began);
    let ends = missing.since.values().copied().chain(began).map(|since| since + WAITS);
    let (over, left): (Vec<f64>, Vec<f64>) = ends.partition(|end| clock >= *end);
    if let Some(next) = left.into_iter().reduce(f64::min) {
        tx.wake_after(Duration::from_secs_f64(next - clock));
    }
    let more = over.len() > missing.over;
    missing.over = over.len();
    more && !waits::all(s).is_empty()
}

/// Stands where the project's icon comes.
pub fn no_icon(look: &Look) -> El {
    el().size(size::PROJECT, size::PROJECT).shrink_by(0.0).radius(corner::PROJECT).fill(look.line)
}

/// Stands where the names come, as high as they are.
pub fn no_names(look: &Look) -> El {
    let bar = el().size(9.0 * space::M, space::S).radius(corner::ROW).fill(look.line);
    row().items_center().child(bar).child(bits::note(look, "\u{a0}"))
}
