//! The window closes, and something is still on its way to a file, the tracker or an agent. It waits, says after a moment
//! what for, and ends after a while whatever comes of it. What didn't get through is kept for the next window.
//!
//! First of all it asks when a web page has something that isn't saved, also when the app starts anew. Then it asks, when the team ends with the window and
//! something runs in a terminal: that ends too, and nobody could get it back.
//!
//! A part that saves something adds it here in two places: what it still saves to [`waits_for`], in words for the person,
//! and what is left at the end to [`App::quit`]. While the window waits, everything goes on as before, so answers come in.

use std::time::{Duration, Instant};

use look::motion::TOO_SOON;
use look::{Look, size, space, text};
use rune::{CloseResponse, El, Tx, col, row};
use text_box::Draft;
use types::agents::Running;
use types::{Command, Ticket, Update};

use crate::app::App;
use crate::crash;
use crate::parts::{display, voice};
use crate::team::Team;
use crate::updating;

/// Until then it only looks as if the window took a moment.
const SAYS: Duration = Duration::from_secs(1);
/// The longest that a window waits.
const LONGEST: Duration = Duration::from_secs(10);
/// How long the server may take to say what runs in terminals. It gives up by itself a little earlier, and takes half a second for 500 conversations.
const TELLS: Duration = Duration::from_secs(3);
/// So many lines are shown of a list.
const LINES: usize = 4;

/// What closing the window would end or lose.
pub enum Leaves {
    /// The web pages were asked whether something in them isn't saved.
    Pages(Instant),
    /// The person decides: these have something.
    Unsaved(Vec<String>),
    /// The server was asked.
    Asked(Ticket, Instant),
    /// The person decides. `None`: the server didn't say.
    Runs(Option<Vec<Running>>),
    /// A new version of the app is being built, and the person decides whether that stops.
    Builds,
    /// The person decides, because what they wrote or set can't be kept, and why.
    Unkept(String),
}

/// What the parts are still saving, by the name that the person knows it by.
fn waits_for(s: &App) -> Vec<String> {
    let tracker = s.tracker_waits().then(|| "changes to tasks, reactions or reminders".to_owned());
    display::saving(s).into_iter().chain(tracker).chain(sends(s).then(|| "a message to an agent".to_owned())).collect()
}

/// Whether a message is on its way, and somebody is there to take it. The first one of a conversation goes out only once the
/// server has made that, so without the window it wouldn't go at all. One in the queue that is changed or moved is in this
/// window only for a moment.
fn sends(s: &App) -> bool {
    s.store.offline.is_none() && (s.text_box.state.drafts().any(Draft::sending) || !s.requeues.is_empty())
}

/// The person closes the window. A second time is no answer to what it asks then: it can be the second half of a double click,
/// and what is lost is gone. Only the buttons are one.
pub fn asked(s: &mut App, tx: &mut Tx) -> CloseResponse {
    let response = begins(s, tx);
    fades(s, tx);
    response
}

fn begins(s: &mut App, tx: &mut Tx) -> CloseResponse {
    if s.leaves.is_some() || s.closing.is_some() {
        return CloseResponse::Defer;
    }
    asks_pages(s, tx)
}

fn asks_pages(s: &mut App, tx: &mut Tx) -> CloseResponse {
    ::display::ask_pages(s);
    match ::display::unsaved_pages(s) {
        Some(unsaved) => pages_said(s, unsaved, tx),
        None => {
            s.leaves = Some(Leaves::Pages(Instant::now()));
            tx.wake_after(Duration::ZERO);
            CloseResponse::Defer
        }
    }
}

fn pages_said(s: &mut App, unsaved: Vec<String>, tx: &mut Tx) -> CloseResponse {
    if unsaved.is_empty() {
        return after_pages(s, tx);
    }
    s.leaves = Some(Leaves::Unsaved(unsaved));
    CloseResponse::Defer
}

/// Nothing is lost in pages, or the person wants it so.
fn after_pages(s: &mut App, tx: &mut Tx) -> CloseResponse {
    s.leaves = None;
    if s.restarting {
        looks_what_runs(s, tx);
        return CloseResponse::Defer;
    }
    if updating::builds(s) {
        s.leaves = Some(Leaves::Builds);
        tx.wake_after(Duration::ZERO);
        return CloseResponse::Defer;
    }
    ends_with_the_team(s, tx)
}

fn ends_with_the_team(s: &mut App, tx: &mut Tx) -> CloseResponse {
    if s.ends_the_team() {
        looks_what_runs(s, tx);
        return CloseResponse::Defer;
    }
    saves(s, tx)
}

/// The team stops, and asks the window to close. What the window asks the person already goes on as it is.
fn team_asks(s: &mut App, tx: &mut Tx) {
    if asked(s, tx) == CloseResponse::Close {
        tx.close_window();
    }
}

fn looks_what_runs(s: &mut App, tx: &mut Tx) {
    let ticket = s.ask(Command::Running);
    s.leaves = Some(Leaves::Asked(ticket, Instant::now()));
    tx.wake_after(Duration::ZERO);
}

/// The person wants the app to start anew. That ends the whole team, also when other windows are open.
pub fn restarts(s: &mut App, tx: &mut Tx) {
    if s.closing.is_none() && s.leaves.is_none() {
        s.restarting = true;
        let answer = asks_pages(s, tx);
        assert!(answer == CloseResponse::Defer, "what runs is always looked at before a restart");
    }
}

/// The build may stop.
fn stops_building(s: &mut App, tx: &mut Tx) {
    s.leaves = None;
    if ends_with_the_team(s, tx) == CloseResponse::Close {
        tx.close_window();
    }
}

/// Whether `update` answers what only the dialog shows.
pub fn shows_itself(s: &App, update: &Update) -> bool {
    matches!((&s.leaves, update), (Some(Leaves::Asked(asked, _)), Update::Refused { ticket, .. }) if asked == ticket)
}

pub fn hear(s: &mut App, update: &Update) {
    let Some(Leaves::Asked(asked, _)) = &s.leaves else { return };
    match update {
        Update::Running { ticket, programs } if ticket == asked => {
            s.leaves = Some(Leaves::Runs(Some(programs.clone())))
        }
        Update::Refused { ticket, .. } if ticket == asked => s.leaves = Some(Leaves::Runs(None)),
        _ => {}
    }
}

/// Nothing is lost in terminals, or the person wants it so. What is still to be saved has its turn, and [`poll`] closes the
/// window.
fn goes_on(s: &mut App, tx: &mut Tx) {
    s.leaves = None;
    saves(s, tx);
    if s.leaves.is_none() {
        waits(s, tx);
    }
}

/// The window closes with one of the next frames.
fn waits(s: &mut App, tx: &mut Tx) {
    s.closing = Some(Instant::now());
    tx.wake_after(Duration::ZERO);
}

/// It is lost, and the person wants it so.
fn lets_go(s: &mut App, tx: &mut Tx) {
    s.leaves = None;
    waits(s, tx);
}

/// Why something that the person wrote or set would be gone when the window closed now. It is tried once more before.
fn unkept(s: &mut App) -> Option<String> {
    text_box::save(s);
    s.kept.again_what_failed();
    let drafts = text_box::unkept(&s.text_box.state).map(str::to_owned);
    let fields = || crash::unkept(s).map(str::to_owned);
    drafts.or_else(fields).or_else(|| s.kept.failed().map(str::to_owned))
}

fn saves(s: &mut App, tx: &mut Tx) -> CloseResponse {
    voice::end(s, tx);
    display::quit(s, tx);
    if let Some(why) = unkept(s) {
        s.leaves = Some(Leaves::Unkept(why));
        return CloseResponse::Defer;
    }
    if waits_for(s).is_empty() {
        return CloseResponse::Close;
    }
    s.closing = Some(Instant::now());
    tx.wake_after(Duration::ZERO);
    CloseResponse::Defer
}

/// Whether the window has waited enough.
pub fn ends(s: &App) -> bool {
    s.closing.is_some_and(|since| waits_for(s).is_empty() || since.elapsed() >= LONGEST)
}

/// Closes the window when there is nothing to wait for any more. Returns whether something changed that is drawn.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let changed = look_after(s, tx);
    fades(s, tx);
    changed
}

/// Lets what the window asks fade in and out also when nobody clicked, such as when the server has answered. It has its place
/// from the start, because its buttons can be clicked at once.
fn fades(s: &mut App, tx: &mut Tx) {
    let on_screen = s.asks.get();
    let asks = question(s).is_some();
    // Only what is drawn is on screen.
    s.asks.set(on_screen);
    if on_screen.is_some() != asks {
        tx.animated();
    }
}

fn look_after(s: &mut App, tx: &mut Tx) -> bool {
    if s.team.as_mut().is_some_and(Team::asks_to_close) {
        team_asks(s, tx);
    }
    if let Some(Leaves::Pages(since)) = s.leaves {
        let Some(unsaved) = ::display::unsaved_pages(s) else {
            tx.wake_after(Duration::from_millis(50));
            return since.elapsed() >= SAYS;
        };
        if matches!(pages_said(s, unsaved, tx), CloseResponse::Close) {
            tx.close_window();
        }
        return true;
    }
    match &s.leaves {
        Some(Leaves::Asked(_, since)) if since.elapsed() < TELLS => {
            tx.wake_after(Duration::from_millis(50));
            return since.elapsed() >= SAYS;
        }
        Some(Leaves::Asked(..)) => {
            s.leaves = Some(Leaves::Runs(None));
            return true;
        }
        Some(Leaves::Runs(Some(programs))) if programs.is_empty() && at_work(s).is_empty() => {
            goes_on(s, tx);
        }
        Some(Leaves::Runs(_) | Leaves::Builds | Leaves::Unkept(_) | Leaves::Unsaved(_)) => return false,
        Some(Leaves::Pages(_)) => unreachable!("that is above"),
        None => {}
    }
    let Some(since) = s.closing else { return false };
    // What was typed after that is saved too.
    display::quit(s, tx);
    if ends(s) {
        tx.close_window();
    } else {
        tx.wake_after(Duration::from_millis(50));
    }
    since.elapsed() >= SAYS
}

/// What the window asks or waits for, above everything else.
pub fn layer(s: &App) -> Option<El> {
    let question = question(s);
    if question.is_none() {
        s.asks.set(None);
    }
    question
}

fn question(s: &App) -> Option<El> {
    match &s.leaves {
        Some(Leaves::Asked(_, since)) if since.elapsed() >= SAYS => {
            let words = if s.restarting { RESTART } else { "It ends when the app closes." };
            return Some(dialog(s, "Checking what runs in your terminals", Vec::new(), words, goes_on));
        }
        Some(Leaves::Pages(since)) if since.elapsed() >= SAYS => {
            let words = if s.restarting {
                "What isn't saved in them is lost when the app restarts."
            } else {
                "What isn't saved in them is lost when the app closes."
            };
            return Some(dialog(s, "Checking your web pages", Vec::new(), words, closes_pages));
        }
        Some(Leaves::Asked(..) | Leaves::Pages(_)) => return None,
        Some(Leaves::Unsaved(pages)) => {
            let title =
                if let [_] = &**pages { "A web page has unsaved changes" } else { "Web pages have unsaved changes" };
            let lines = pages.iter().map(|page| look::unseen::spelled(page)).collect();
            let words = if s.restarting {
                "They are lost when the app restarts."
            } else {
                "They are lost when the app closes."
            };
            return Some(dialog(s, title, lines, words, closes_pages));
        }
        Some(Leaves::Runs(programs)) if s.restarting => return ends_with_a_restart(s, programs.as_deref()),
        Some(Leaves::Runs(programs)) => return ends_in_terminals(s, programs.as_deref()),
        Some(Leaves::Builds) => {
            let words =
                "Closing the window stops that. What was built so far is kept, and the next time goes on from there.";
            return Some(dialog(s, "A new version of the app is being built", Vec::new(), words, stops_building));
        }
        Some(Leaves::Unkept(why)) => {
            let words = format!(
                "{why}. Send what you wrote or copy it before you close the app, or put that right and try again."
            );
            let title = "What you wrote or changed last would be lost";
            return Some(dialog(s, title, Vec::new(), &words, lets_go));
        }
        None => {}
    }
    s.closing.filter(|since| since.elapsed() >= SAYS)?;
    let words = if sends(s) {
        "If you close now, the rest is kept for the next time you open the app. The message is in its text box then."
    } else {
        "If you close now, the rest is kept and saved the next time you open the app."
    };
    let anyway = |_: &mut App, tx: &mut Tx| tx.close_window();
    Some(dialog(s, "Still saving", waits_for(s), words, anyway))
}

const RESTART: &str = "It stops when the app restarts.";

/// The agents that a restart would cut off, by the names of their conversations and threads. Closing the window doesn't: the
/// team goes on until they are done.
fn at_work(s: &App) -> Vec<String> {
    if !s.restarting {
        return Vec::new();
    }
    let mut all: Vec<String> =
        s.store.working().map(|session| format!("An agent, in #{}", host::Host::name(s, session))).collect();
    all.sort();
    all
}

/// Asks before a restart cuts something off.
fn ends_with_a_restart(s: &App, programs: Option<&[Running]>) -> Option<El> {
    let mut lines = at_work(s);
    lines.extend(programs.unwrap_or_default().iter().map(|one| in_terminal(s, one)));
    if programs.is_none() {
        lines.push("A terminal may still be running something".into());
    }
    // The window closes with the next frame.
    (!lines.is_empty()).then(|| dialog(s, "This is still working", lines, RESTART, goes_on))
}

fn in_terminal(s: &App, one: &Running) -> String {
    let place = format!("{} in #{}", one.terminal, host::Host::name(s, &one.session));
    let line = match &one.program {
        Some(program) => format!("{program}, {place}"),
        None => format!("{place} may still be running something"),
    };
    look::unseen::spelled(&line)
}

/// Asks before what runs in terminals ends.
fn ends_in_terminals(s: &App, programs: Option<&[Running]>) -> Option<El> {
    let (title, lines, words) = match programs {
        // The window closes with the next frame.
        Some([]) => return None,
        Some(programs) => {
            let title = "This still runs in a terminal";
            (title, programs.iter().map(|one| in_terminal(s, one)).collect(), "It ends when the app closes.")
        }
        None => {
            let words = "It isn't known what runs in your terminals. It ends when the app closes.";
            ("Something may still run in a terminal", Vec::new(), words)
        }
    };
    Some(dialog(s, title, lines, words, goes_on))
}

/// Whether a question stands there for so short that no answer can be meant for it.
fn is_unread(s: &App) -> bool {
    s.asks.get().is_none_or(|(_, since)| since.elapsed() < TOO_SOON)
}

/// As if the person had read the question.
#[cfg(test)]
pub fn is_read(s: &App) {
    s.asks.set(s.asks.get().map(|(title, since)| (title, since - TOO_SOON)));
}

fn closes_pages(s: &mut App, tx: &mut Tx) {
    if matches!(after_pages(s, tx), CloseResponse::Close) {
        tx.close_window();
    }
}

fn stays(s: &mut App, _: &mut Tx) {
    if is_unread(s) {
        return;
    }
    (s.closing, s.leaves, s.restarting) = (None, None, false);
    if let Some(Err(why)) = s.team.as_mut().map(Team::stays) {
        s.says(why);
    }
}

fn dialog(s: &App, title: &'static str, lines: Vec<String>, words: &str, anyway: fn(&mut App, &mut Tx)) -> El {
    if s.asks.get().is_none_or(|(before, _)| before != title) {
        s.asks.set(Some((title, Instant::now())));
    }
    let look: &Look = host::Host::look(s);
    let shown = lines.iter().take(LINES).map(|what| format!("• {what}"));
    let more = (lines.len() > LINES).then(|| format!("and {} more", lines.len() - LINES));
    let shown: Vec<El> =
        shown.chain(more).map(|line| rune::text(line).font(text::BODY).color(look.text).truncate()).collect();
    let lines = (!shown.is_empty()).then(|| col().w_full().gap(space::XS).children(shown));
    // It has the keyboard first, so that Enter, which somebody may have meant for the text box, loses nothing.
    let stay = look::button(look, "closing-stay", "Keep the window open").autofocus().on_press(stays);
    let anyways = if s.restarting { "Restart anyway" } else { "Close anyway" };
    let close = look::button(look, "closing-anyway", anyways).fill(look.selected);
    let close = close.on_press(move |s: &mut App, tx: &mut Tx| {
        if !is_unread(s) {
            anyway(s, tx);
        }
    });
    let buttons = row().w_full().gap(space::S).child(rune::spacer()).child(stay).child(close);
    let card = col()
        .key("closing")
        .role("alertdialog")
        .label(title.to_owned())
        .w(480.0)
        .padding(space::L)
        .gap(space::M)
        .radius(look::corner::MENU)
        .border(size::LINE, look.line)
        .fill(look.raised)
        .child(rune::text(title).font(text::HEADING).color(look.text))
        .children(lines)
        .child(rune::text(words).font(text::SMALL).color(look.muted).wrap())
        .child(buttons);
    // Nothing behind it takes keys or clicks: Enter would send what isn't finished.
    let card = card.modal_tx(false, stays);
    let ground = col().key("closing-ground").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center();
    ground.fill(rune::Color::BLACK.alpha(0.6)).child(card)
}
