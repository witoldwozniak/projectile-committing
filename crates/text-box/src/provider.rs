//! What stands above the text box while no provider is connected, so that no model can answer.

use look::{corner, size, space, text};
use rune::{El, Tx, col, row};

use crate::commands::catalog;
use crate::{TextBoxHost, small_button};

/// How the user connects a model provider. No key and no sign-in goes through this app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connects {
    /// For a terminal.
    pub command: String,
    /// It ends the server of this window, so the app has to be opened again after it.
    pub reopens: bool,
}

/// Whether nobody can answer in `session`. Until the harness said which models there are, nobody knows.
pub(crate) fn is_missing<H: TextBoxHost>(s: &H, session: &str) -> bool {
    catalog(s, session).is_some_and(|catalog| catalog.models.is_empty())
}

pub(crate) fn view<H: TextBoxHost>(s: &H, session: &str) -> Option<El> {
    if !is_missing(s, session) {
        return None;
    }
    let look = s.look();
    let Connects { command, reopens } = s.connects();
    let then = if reopens { "Then open the app again." } else { "Then write here." };
    let says = format!(
        "No model can answer yet, because no model provider is connected. Run this in a terminal, and pick yours from the \
         list, such as OpenCode Console or Claude Agent. {then}"
    );
    let copies = command.clone();
    let words = if s.text_box().copied { "Copied" } else { "Copy" };
    let copy = small_button(look, &format!("copy-connect-{session}"), words)
        .shrink_by(0.0)
        .fill(look.selected)
        .on_press(move |s: &mut H, tx: &mut Tx| {
            tx.copy(copies.clone());
            s.text_box_mut().copied = true;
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
