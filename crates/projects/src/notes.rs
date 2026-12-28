//! Small notes inside the window. They stand in for the system's notifications while the window has the focus, and follow
//! the same settings.

use std::collections::{HashMap, HashSet};

use host::Place;
use look::{corner, motion, size, space, text};
use rune::{Color, El, Tx, col, el, row};
use types::tracker::Content;
use types::{Halt, Notifications, State as Doing, Time, Waits};

use crate::bits::{self, DAY};
use crate::doing::{home_of, state};
use crate::{ProjectsHost, keep, usage};

/// How long a note stays, in seconds.
const STAYS: f64 = 8.0;
/// The most that are on screen. The newest count.
const MOST: usize = 3;
/// A limit is nearly used up from here on.
const NEARLY: f64 = 90.0;
/// How long before a banked reset is lost the user hears of it.
const EXPIRES: [(Time, &str); 2] = [(DAY, "a day"), (7 * DAY, "a week")];

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub title: String,
    pub words: String,
    color: Color,
    leads_to: Place,
    /// When it goes, on the window's clock.
    until: f64,
    id: u64,
}

/// What was known the last time, to see what is new.
#[derive(Default)]
pub struct Seen {
    /// Nothing before this is news: the lists of what goes on have to arrive first.
    pub listed: bool,
    started: bool,
    states: HashMap<String, Doing>,
    requests: HashSet<String>,
    limits: HashSet<String>,
    count: u64,
}

/// Compares what goes on with the last time, and makes a note of what the user wants to hear about.
pub fn look_for_news<H: ProjectsHost>(s: &mut H) {
    let store = s.store();
    let look = *s.look();
    let states: HashMap<String, Doing> = store.sessions().map(|info| (info.id.clone(), state(s, &info.id))).collect();
    let requests: HashSet<String> = store.requests().iter().map(|request| request.id.clone()).collect();
    let mut limits = HashSet::new();
    let mut notes: Vec<(bool, Option<String>, String, String, Color, Place)> = Vec::new();
    let seen = &s.projects().seen;
    for request in store.requests().iter().filter(|request| !seen.requests.contains(&request.id)) {
        let home = store.home_of_request(request).map(str::to_owned);
        let title = request.session.as_ref().map_or("An agent".to_owned(), |id| format!("#{}", s.name(id)));
        let shown = matches!(s.place(), Place::Session(open) if request.session.as_ref().is_some_and(|id| store.family.descends(id, &open)));
        if !shown {
            notes.push((true, home, title, request.words(), look.waits, Place::Request(request.id.clone())));
        }
    }
    for (id, now) in &states {
        let before = seen.states.get(id);
        if before == Some(now) || s.place() == Place::Session(id.clone()) {
            continue;
        }
        let ended = before == Some(&Doing::Works);
        let halted = store.session(id).and_then(|info| info.halted.as_ref());
        let (needs, words, color) = match (now, halted) {
            // Requests are above.
            (Doing::Waits, Some(halted)) => match &halted.why {
                Halt::UsedUp(_) => (true, "A limit is used up. How should it go on?", look.waits),
                Halt::Restart => (true, "It stopped in the middle of its work.", look.waits),
            },
            (Doing::Failed, _) => (true, "It stopped with an error.", look.failed),
            (Doing::NewReply | Doing::Idle, _) if ended => (false, "It has finished.", look.done),
            _ => continue,
        };
        let home = home_of(s, id).map(str::to_owned);
        notes.push((needs, home, format!("#{}", s.name(id)), words.into(), color, Place::Session(id.clone())));
    }
    for plan in store.plans.iter().flatten() {
        for limit in &plan.limits {
            let (words, color) = match limit.percent {
                _ if limit.used_up => ("is used up", look.failed),
                Some(percent) if percent >= NEARLY => ("is nearly used up", look.waits),
                _ => continue,
            };
            let id = format!("{}/{}/{words}", plan.provider, limit.name);
            if !seen.limits.contains(&id) {
                let words = format!("The limit \"{}\" {words}.", limit.name);
                notes.push((true, None, plan.name.clone(), words, color, Place::Usage));
            }
            limits.insert(id);
        }
    }
    let count = seen.count + notes.len() as u64;
    // What was there at the start is on the home page, and no news.
    let starts = !seen.started;
    let started = seen.started || (seen.listed && store.waits != Waits::Unknown);
    let listed = seen.listed;
    s.projects_mut().seen = Seen { listed, started, states, requests, limits, count };
    if starts {
        return;
    }
    // A HashMap has no order of its own.
    notes.sort_by(|a, b| (!a.0, &a.2).cmp(&(!b.0, &b.2)));
    for (at, (needs, home, title, words, color, leads_to)) in notes.into_iter().enumerate() {
        let level = s.settings().notifications;
        let wanted = level == Notifications::Everything || (level == Notifications::NeedsUser && needs);
        let muted = home.is_some_and(|home| s.settings().muted.contains(&home));
        if wanted && !muted {
            add(s, Note { title, words, color, leads_to, until: 0.0, id: count - at as u64 });
        }
    }
}

fn add<H: ProjectsHost>(s: &mut H, note: Note) {
    if !s.focused() || !s.settings().notes_in_window {
        return;
    }
    let until = s.clock() + STAYS;
    let notes = &mut s.projects_mut().notes;
    notes.push(Note { until, ..note });
    let gone = notes.len().saturating_sub(MOST);
    notes.drain(..gone);
}

/// What comes with the time and not with an update: reminders, and banked resets that will be lost. Each is said once.
fn look_at_the_clock<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    let (now, look) = (s.now(), *s.look());
    let mut due: Vec<(String, Note)> = Vec::new();
    let mut next = now + DAY;
    for record in s.store().records.iter() {
        let Content::Reminder(reminder) = &record.content else { continue };
        let id = format!("{}/{}", record.id, reminder.at);
        if reminder.done || s.projects().kept().told.contains(&id) {
            continue;
        }
        if reminder.at > now {
            next = next.min(reminder.at);
            continue;
        }
        let leads_to = Place::Message(reminder.on.clone());
        let words = if reminder.note.is_empty() { "You wanted to come back to a message." } else { &reminder.note };
        due.push((
            id,
            Note { title: "Reminder".into(), words: words.to_owned(), color: look.link, leads_to, until: 0.0, id: 0 },
        ));
    }
    for (plan, resets) in usage::resets(s) {
        for reset in resets {
            let left = reset.until - now;
            for (before, _) in EXPIRES {
                if left > before {
                    next = next.min(reset.until - before);
                }
            }
            let Some((_, words)) = EXPIRES.iter().find(|(before, _)| (0..=*before).contains(&left)) else { continue };
            let id = format!("{plan}/{}/{words}", reset.until);
            if s.projects().kept().told.contains(&id) {
                continue;
            }
            let words = format!("A banked reset is lost in less than {words}, on {}.", bits::date(reset.until));
            due.push((
                id,
                Note { title: plan.clone(), words, color: look.waits, leads_to: Place::Usage, until: 0.0, id: 0 },
            ));
        }
    }
    // Without the focus the system's notification says it, and with notifications off nobody does.
    let says = s.focused() && s.settings().notes_in_window && s.settings().notifications != Notifications::Off;
    if says && !due.is_empty() {
        keep(s, |kept| kept.told.extend(due.iter().map(|(id, _)| id.clone())));
        for (_, note) in due {
            s.projects_mut().seen.count += 1;
            let id = s.projects().seen.count;
            add(s, Note { id, ..note });
        }
    }
    s.projects_mut().look_again = next;
    tx.wake_after(std::time::Duration::from_millis((next - now).clamp(1_000, DAY) as u64));
}

/// Takes away what was there long enough. Returns whether something changed.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let before = s.projects().notes.clone();
    if std::mem::take(&mut s.projects_mut().stirred) {
        look_for_news(s);
        look_at_the_clock(s, tx);
    } else if s.now() >= s.projects().look_again {
        look_at_the_clock(s, tx);
    }
    let clock = s.clock();
    let place = s.place();
    // Whoever is there already needs no note.
    s.projects_mut().notes.retain(|note| note.until > clock && note.leads_to != place);
    let next = s.projects().notes.iter().map(|note| note.until).reduce(f64::min);
    if let Some(next) = next {
        tx.wake_after(std::time::Duration::from_secs_f64((next - clock).max(0.01)));
    }
    s.projects().notes != before
}

pub fn view<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let notes = &s.projects().notes;
    if notes.is_empty() {
        return None;
    }
    let rows = notes.iter().map(|note| {
        let id = note.id;
        let close = look::icon_button(look, &format!("close-note-{id}"), "Close", &bits::CLOSE)
            .on_press(move |s: &mut H, _: &mut Tx| s.projects_mut().notes.retain(|note| note.id != id));
        let words = col()
            .grow(1.0)
            .min_w(0.0)
            .child(rune::text(note.title.clone()).font(text::NAME).color(look.text).truncate())
            .child(rune::text(note.words.clone()).font(text::BODY).color(look.muted).max_lines(2).wrap_anywhere());
        let leads_to = note.leads_to.clone();
        bits::pressable(look, format!("note-{id}"), format!("{}: {}", note.title, note.words))
            .w_full()
            .items_start()
            .gap(space::S)
            .padding(space::M)
            .radius(corner::MENU)
            .fill(look.raised)
            .hover(look.selected)
            .border(size::LINE, look.line)
            .transition(motion::arrive())
            .child(el().w(3.0).h(36.0).shrink_by(0.0).radius(1.5).fill(note.color))
            .child(words)
            .child(close)
            .on_press(move |s: &mut H, tx: &mut Tx| {
                s.projects_mut().notes.retain(|note| note.id != id);
                s.go(leads_to.clone(), tx);
            })
    });
    let stack = col()
        .key("notes")
        .role("status")
        .label("News")
        .pin(None, Some(size::HEADING + space::M), Some(space::L), None)
        .w(320.0)
        .gap(space::S)
        .motion(motion::ASIDE)
        .children(rows);
    Some(row().key("notes-layer").pin(Some(0.0), Some(0.0), Some(0.0), None).h(0.0).child(stack))
}
