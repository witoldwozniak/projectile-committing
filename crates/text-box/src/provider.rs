//! What stands above the text box while no provider is connected, so that no model can answer.

use std::collections::HashSet;

use look::{corner, size, space, text};
use rune::{El, Tx, col, row};

use crate::commands::catalog;
use crate::{Draft, TextBoxHost, small_button};

/// How the user connects a model provider. No key and no sign-in goes through this app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connects {
    /// For a terminal.
    pub command: String,
    /// It ends the server of this window, so the app has to be opened again after it.
    pub reopens: bool,
    /// The server has a password, which the command needs and doesn't show.
    pub password: bool,
}

/// How long the button says that it copied, in seconds.
const COPIED: f64 = 2.0;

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
    changed | state.copied.take_if(|at| now - *at >= COPIED).is_some()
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

/// What to do while no model can answer in `session`.
pub fn view<H: TextBoxHost>(s: &H, session: &str) -> Option<El> {
    let lack = s.text_box().draft(session).and_then(|draft| s.text_box().lacks.get(&draft.directory));
    if !is_missing(s, session) || !lack.is_some_and(|lack| lack.said) {
        return None;
    }
    let look = s.look();
    let Connects { command, reopens, password } = s.connects();
    let then = if reopens { "Then open the app again." } else { "Then come back here." };
    let first = if password { " This server has a password: set OPENCODE_PASSWORD to it there first." } else { "" };
    let says = format!(
        "No model can answer yet, because no model provider is connected. Run this in a terminal, and pick yours from the \
         list, such as OpenCode Console or Claude Agent.{first} {then}"
    );
    let copies = command.clone();
    let words = if s.text_box().copied.is_some() { "Copied" } else { "Copy" };
    let copy = small_button(look, &format!("copy-connect-{session}"), words)
        .shrink_by(0.0)
        .fill(look.selected)
        .on_press(move |s: &mut H, tx: &mut Tx| {
            tx.copy(copies.clone());
            let now = s.clock();
            s.text_box_mut().copied = Some(now);
            tx.wake_after(std::time::Duration::from_secs_f64(COPIED + 0.05));
        });
    let line = row()
        .w_full()
        .gap(space::S)
        .px(space::S)
        .py(space::XS)
        .items_center()
        .radius(corner::ROW)
        .fill(look.sunken)
        .child(
            rune::text(command).font(text::CODE).color(look.text).selectable(true).wrap_anywhere().grow(1.0).min_w(0.0),
        )
        .child(copy);
    let panel = col().key(format!("connect-{session}")).role("status").w_full().padding(space::M).gap(space::S);
    let panel = panel.radius(corner::ROW).border(size::LINE, look.line).fill(look.raised);
    Some(panel.child(rune::text(says).font(text::BODY).color(look.text).wrap()).child(line))
}
