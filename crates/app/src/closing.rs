//! The window closes, and something is still on its way to a file or the tracker. It waits, says after a moment what for, and
//! ends after a while whatever comes of it. What didn't get through is kept for the next window.
//!
//! A part that saves something adds it here in two places: what it still saves to [`waits_for`], in words for the person,
//! and what is left at the end to [`App::quit`]. While the window waits, everything goes on as before, so answers come in.

use std::time::{Duration, Instant};

use look::{Look, size, space, text};
use rune::{CloseResponse, El, Tx, col, row};

use crate::app::App;
use crate::parts::{display, voice};

/// Until then it only looks as if the window took a moment.
const SAYS: Duration = Duration::from_secs(1);
/// The longest that a window waits.
const LONGEST: Duration = Duration::from_secs(10);

/// What the parts are still saving, by the name that the person knows it by.
fn waits_for(s: &App) -> Vec<String> {
    let tracker = s.tracker_waits().then(|| "changes in the work tracker".to_owned());
    display::saving(s).into_iter().chain(tracker).collect()
}

/// The person closes the window. A second time means at once.
pub fn asked(s: &mut App, tx: &mut Tx) -> CloseResponse {
    if s.closing.is_some() {
        return CloseResponse::Close;
    }
    voice::end(s, tx);
    display::quit(s, tx);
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

/// What the window waits for, above everything else.
pub fn layer(s: &App) -> Option<El> {
    s.closing.filter(|since| since.elapsed() >= SAYS)?;
    let look: &Look = host::Host::look(s);
    let waits = waits_for(s);
    let shown = waits.iter().take(4).map(|what| format!("• {what}"));
    let more = (waits.len() > 4).then(|| format!("and {} more", waits.len() - 4));
    let lines = shown.chain(more).map(|line| rune::text(line).font(text::BODY).color(look.text).truncate());
    let stay = look::button(look, "closing-stay", "Keep it open").on_press(|s: &mut App, _: &mut Tx| s.closing = None);
    let close = look::button(look, "closing-anyway", "Close anyway").fill(look.selected);
    let buttons = row()
        .w_full()
        .gap(space::S)
        .child(rune::spacer())
        .child(stay)
        .child(close.on_press(|_: &mut App, tx: &mut Tx| tx.close_window()));
    let words = "What isn't saved when the window closes is kept, and the next window saves it.";
    let card = col()
        .key("closing")
        .role("alertdialog")
        .label("Still saving")
        .w(420.0)
        .padding(space::L)
        .gap(space::M)
        .radius(look::corner::MENU)
        .border(size::LINE, look.line)
        .fill(look.raised)
        .child(rune::text("Still saving").font(text::HEADING).color(look.text))
        .child(col().w_full().gap(space::XS).children(lines))
        .child(rune::text(words).font(text::SMALL).color(look.muted).wrap())
        .child(buttons);
    // As "Keep it open".
    let card = card.on_escape(|s: &mut App, _: &mut Tx| s.closing = None);
    let ground = col().key("closing-ground").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center();
    Some(ground.fill(rune::Color::BLACK.alpha(0.6)).child(card))
}
