//! The way from one thing that needed the user to the next one. Whoever answered in a thread would otherwise have to go home
//! for each.

use std::collections::HashSet;
use std::time::Duration;

use host::Place;
use look::{size, space};
use rune::{El, Tx, row};
use types::tracker::Task;

use crate::waits::{self, Waiting};
use crate::{ProjectsHost, asks, bits, settled, whence};

/// How long the line stays, in seconds.
const STAYS: f64 = 30.0;

/// The key of the line, and of the button that it is.
const KEY: &str = "next-waits";

#[derive(Default)]
pub struct Next {
    /// The conversation that is open, and what waits for the user in it.
    here: Option<(String, HashSet<String>)>,
    /// Something doesn't wait there any more, and until when that is said, on the window's clock.
    until: Option<f64>,
}

/// Where a click leads.
#[derive(Clone)]
enum Leads {
    To(Place),
    Duel(String),
}

/// Its name, the conversation in which it can be answered, what it says, and where a click on it leads.
fn about<H: ProjectsHost>(s: &H, waiting: &Waiting) -> (String, Option<String>, String, Leads) {
    let home = Leads::To(Place::Home);
    let talk = |session: &str| Leads::To(Place::Session(session.to_owned()));
    let own = |session: &str| Some(session.to_owned());
    match waiting {
        Waiting::Request(request) => {
            let leads = Leads::To(Place::Request(request.id.clone()));
            (request.id.clone(), request.session.clone(), request.words(), leads)
        }
        Waiting::Denied(root, all) => (format!("denied-{root}"), own(root), all[0].words(), talk(root)),
        Waiting::UsedUp(by) => {
            let session = &by.sessions[0].id;
            (format!("limit-{session}"), own(session), "A limit is used up".into(), talk(session))
        }
        Waiting::Restart(info) => (info.id.clone(), own(&info.id), "Stopped by a restart".into(), talk(&info.id)),
        Waiting::Note(_) => ("note".into(), None, "A question about messages between agents".into(), home),
        Waiting::Word(record, Task { goal, session, .. }) => {
            let leads = session.as_deref().map_or(home, talk);
            // A thread is called like its task.
            let words = if session.is_some() { "Continue anyway?" } else { goal };
            (record.id.clone(), session.clone(), words.to_owned(), leads)
        }
        // They are agreed to on Home, all in one row.
        Waiting::Proposals(agent, tasks) => {
            let words = format!("{} proposes {} tasks", whence::agent(s, agent), tasks.len());
            (format!("proposals-{agent}-{}", tasks[0].1.project), None, words, home)
        }
        Waiting::Talk(record, task, session) => {
            let words = asks::question(s, record).unwrap_or_else(|| task.goal.clone());
            (record.id.clone(), own(session), words, talk(session))
        }
        Waiting::Moved(draft, _) => {
            (draft.session.clone(), own(&draft.session), "A message that isn't sent".into(), talk(&draft.session))
        }
        Waiting::Left(session, _) => (format!("left-{session}"), own(session), "It failed".into(), talk(session)),
        Waiting::Duel(record, _, _) => {
            (record.id.clone(), None, "Choose in a duel".into(), Leads::Duel(record.id.clone()))
        }
    }
}

/// Whether it can be answered in the conversation `here`, or in a thread of it.
fn is_here<H: ProjectsHost>(s: &H, session: Option<&str>, here: &str) -> bool {
    session.is_some_and(|session| session == here || s.store().family.descends(session, here))
}

/// Notices what doesn't wait any more in the open conversation. Returns whether the line comes or goes.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let clock = s.clock();
    let now = match s.place() {
        Place::Session(here) => {
            let waiting = waits::all(s).iter().map(|waiting| about(s, waiting)).collect::<Vec<_>>();
            let of_here = waiting.into_iter().filter(|(_, session, ..)| is_here(s, session.as_deref(), &here));
            let of_here = of_here.map(|(name, ..)| name).collect::<HashSet<_>>();
            Some((here, of_here))
        }
        _ => None,
    };
    let next = &mut s.projects_mut().next;
    let before = std::mem::replace(&mut next.here, now);
    let was = next.until;
    match (&before, &next.here) {
        (Some((then, waited)), Some((here, waits))) if then == here => {
            if waited.iter().any(|name| !waits.contains(name)) {
                next.until = Some(clock + STAYS);
            }
        }
        _ => next.until = None,
    }
    next.until = next.until.filter(|until| clock < *until);
    if let Some(until) = next.until {
        tx.wake_after(Duration::from_secs_f64(until - clock));
    }
    was.is_some() != next.until.is_some()
}

/// The line above the text box of `session`, after something was answered there: what needs the user next, somewhere else.
pub fn line<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    let look = s.look();
    let next = &s.projects().next;
    next.until.filter(|_| next.here.as_ref().is_some_and(|(here, _)| here == session))?;
    let all = waits::all(s);
    let mut elsewhere =
        all.iter().map(|waiting| about(s, waiting)).filter(|(_, of, ..)| !is_here(s, of.as_deref(), session));
    let (_, of, words, leads) = elsewhere.next()?;
    let more = match elsewhere.count() {
        0 => String::new(),
        more => format!(" ({more} more)"),
    };
    let name = of.map(|of| {
        let home = s.store().home(&of).filter(|home| Some(*home) != s.store().home(session));
        let project = home.map(|home| format!("{} ", s.store().projects.name(home))).unwrap_or_default();
        whence::channel(s, &of).map(|channel| format!("{project}{channel}: ")).unwrap_or_default()
    });
    let name = name.unwrap_or_default();
    let words = format!("{name}{}", bits::flat(&words));
    let line = bits::pressable(look, KEY, format!("Next: {words}{more}"))
        .w_full()
        .h(bits::low(look, size::LOW))
        .shrink_by(0.0)
        .px(space::XL)
        .gap(space::XS)
        .child(bits::note(look, "Next:").color(look.waits).nowrap())
        .child(bits::note(look, words).color(look.text).truncate().shrink().min_w(0.0))
        .children((!more.is_empty()).then(|| bits::note(look, more.trim().to_owned()).nowrap()))
        .child(bits::glyph(look, &bits::RIGHT, size::ARROW))
        .on_press(move |s: &mut H, tx: &mut Tx| {
            // The second of two clicks on "Allow once" isn't meant for it.
            if !settled::settled(s, KEY) {
                return settled::miss(s, KEY, KEY);
            }
            match leads.clone() {
                Leads::To(place) => s.go(place, tx),
                Leads::Duel(duel) => s.open_duel(&duel, tx),
            }
        });
    Some(row().key("next-line").w_full().shrink_by(0.0).child(settled::follow::<H>(line, KEY.to_owned())))
}
