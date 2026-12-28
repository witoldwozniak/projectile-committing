//! Where the person writes. This crate belongs to the "Text box" part of docs/plan.md. The window still shows OpenCode's
//! text box and pickers (`crates/app/src/parts/text_box.rs`). They write into the [`Draft`]s here already, and the view
//! here is the shape that ours gets.

use host::{Host, Insert, Scene};
use look::{corner, size, space, text};
use rune::{El, KeyEvent, Tx, el, row};
use types::{Update, tracker};

mod draft;
mod scenes;

pub use draft::Draft;
pub use scenes::scenes;

/// What the text box itself keeps, for every session it is drawn for.
#[derive(Default)]
pub struct State {
    drafts: std::collections::HashMap<String, Draft>,
}

impl State {
    /// Every conversation that was opened has one, most of them empty.
    pub fn drafts(&self) -> impl Iterator<Item = &Draft> {
        self.drafts.values()
    }

    pub fn draft(&self, session: &str) -> Option<&Draft> {
        self.drafts.get(session)
    }

    pub fn draft_mut(&mut self, session: &str) -> Option<&mut Draft> {
        self.drafts.get_mut(session)
    }

    pub fn insert(&mut self, draft: Draft) {
        self.drafts.insert(draft.session.clone(), draft);
    }

    pub fn remove(&mut self, session: &str) -> Option<Draft> {
        self.drafts.remove(session)
    }
}

/// The window, as this part sees it.
pub trait TextBoxHost: Host {
    fn text_box(&self) -> &State;
    fn text_box_mut(&mut self) -> &mut State;
}

/// The text box of `session`. It can be drawn for a thread on the display while the chat has its own, so every key in it
/// has to name the session.
pub fn view<H: TextBoxHost>(s: &H, session: &str) -> El {
    let look = s.look();
    let written = s.text_box().draft(session).map(|draft| draft.edit.text.clone()).unwrap_or_default();
    let words = if written.is_empty() { format!("Message #{}", s.name(session)) } else { written.clone() };
    let color = if written.is_empty() { look.muted } else { look.text };
    let words = rune::text(words).font(text::BODY).color(color);
    el().w_full().padding(space::S).fill(look.chat).child(
        row()
            .key(format!("text-box-{session}"))
            .w_full()
            .min_h(44.0)
            .items_center()
            .px(space::L)
            .radius(corner::ROW)
            .border(size::LINE, look.line)
            .fill(look.raised)
            .child(words),
    )
}

/// Puts something behind what is in the text box of `session`.
pub fn insert<H: TextBoxHost>(s: &mut H, session: &str, insert: Insert, _: &mut Tx) {
    let words = match insert {
        Insert::Text(text) => text,
        Insert::File(path) => path,
        Insert::Comment { path, lines: (first, last), text } => format!("{path}:{first}-{last}: {text}"),
        Insert::Attachment(_) => return s.say("The text box can't hold files yet.".into()),
    };
    let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
    let before = draft.edit.text.trim_end().to_owned();
    let focused = draft.edit.focused;
    draft.edit = rune::TextEdit::new(&if before.is_empty() { words } else { format!("{before}\n{words}") });
    draft.edit.focused = focused;
}

/// Takes in what the store doesn't keep, such as a message that comes back.
pub fn hear<H: TextBoxHost>(s: &mut H, update: &Update, _: &mut Tx) {
    match update {
        Update::Sent { session, message } => {
            s.text_box_mut().draft_mut(session).into_iter().for_each(|draft| draft.sent(message));
        }
        Update::NotSent { session, message, text, files: _, why } => {
            // A conversation that was deleted handed its messages on.
            let draft = s.text_box_mut().draft_mut(session);
            draft.into_iter().for_each(|draft| draft.give_back(message, text, why));
        }
        _ => {}
    }
}

/// Takes in what the tracker says about a change of this part. New records are in the store already.
pub fn hear_tracker<H: TextBoxHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: TextBoxHost>(_: &mut H, _: &mut Tx) -> bool {
    false
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: TextBoxHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
