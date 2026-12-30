//! What stands above the text box while no provider is connected, so that no model can answer.

use std::collections::HashSet;

use host::Place;
use look::{corner, size, space, text};
use rune::{El, Tx, col};

use crate::commands::catalog;
use crate::{Draft, TextBoxHost, small_button};

/// How long there have to be no models until the user is told, in seconds. While the server starts, its first list can be
/// empty.
const SURE: f64 = 2.0;

/// Notes since when a folder has no models, and whether the button is "Copy" again. Returns whether something changed that
/// is drawn.
pub(crate) fn poll<H: TextBoxHost>(s: &mut H, tx: &mut Tx) -> bool {
    let now = s.clock();
    let lacks = |draft: &Draft| s.store().catalog(&draft.directory)?.as_ref().ok().map(|known| known.models.is_empty());
    let lacking = s.text_box().drafts().filter(|draft| lacks(draft) == Some(true)).map(|draft| draft.directory.clone());
    let lacking: HashSet<String> = lacking.collect();
    let state = s.text_box_mut();
    let before = state.lacks.len();
    state.lacks.retain(|directory, _| lacking.contains(directory));
    let mut changed = state.lacks.len() < before;
    for directory in lacking {
        let lack = state.lacks.entry(directory).or_insert(Lack { since: now, said: false });
        let left = lack.since + SURE - now;
        if !lack.said && left <= 0.0 {
            (lack.said, changed) = (true, true);
        } else if !lack.said {
            tx.wake_after(std::time::Duration::from_secs_f64(left));
        }
    }
    changed
}

/// A folder without models.
pub(crate) struct Lack {
    /// On the window's clock.
    since: f64,
    /// It has been so for long enough, or the user wanted to send something.
    said: bool,
}

/// Tells the user at once.
pub(crate) fn say<H: TextBoxHost>(s: &mut H, session: &str) {
    let (now, directory) = (s.clock(), crate::commands::directory(s, session));
    s.text_box_mut().lacks.insert(directory, Lack { since: now, said: true });
}

/// Whether nobody can answer in `session`. Until the harness said which models there are, nobody knows.
pub(crate) fn is_missing<H: TextBoxHost>(s: &H, session: &str) -> bool {
    catalog(s, session).is_some_and(|catalog| catalog.models.is_empty())
}

/// Whether an AI provider is connected, as far as `session` shows it. `None`: nobody knows yet.
pub fn is_there<H: TextBoxHost>(s: &H, session: &str) -> Option<bool> {
    let lack = s.text_box().draft(session).and_then(|draft| s.text_box().lacks.get(&draft.directory));
    if is_missing(s, session) {
        return lack.is_some_and(|lack| lack.said).then_some(false);
    }
    catalog(s, session).map(|_| true)
}

/// What to do while no model can answer in `session`.
pub fn view<H: TextBoxHost>(s: &H, session: &str) -> Option<El> {
    let lack = s.text_box().draft(session).and_then(|draft| s.text_box().lacks.get(&draft.directory));
    if !is_missing(s, session) || !lack.is_some_and(|lack| lack.said) {
        return None;
    }
    let look = s.look();
    let says = "No agent can answer yet, because no AI provider is connected. Sign in with a subscription, such as that for Claude or \
                ChatGPT, or paste a key. What you wrote here stays.";
    let connect = small_button(look, &format!("connect-{session}"), "Connect an AI provider");
    let connect =
        look::main(look, connect).shrink_by(0.0).on_press(|s: &mut H, tx: &mut Tx| s.go(Place::Accounts(None), tx));
    let panel = col().key(format!("no-provider-{session}")).role("status").w_full().padding(space::M).gap(space::S);
    let panel = panel.radius(corner::ROW).border(size::LINE, look.line).fill(look.raised).items_start();
    Some(panel.child(rune::text(says).font(text::BODY).color(look.text).w_full().wrap()).child(connect))
}
