//! The display: what the user and the agents look at beside the chat. This crate belongs to the "Display" part of
//! docs/plan.md. The window still shows files side by side in OpenCode's viewer (`crates/app/src/parts/display/`), kept by
//! [`Canvases`]. The view here is the shape that ours gets, with a place for the chat of a thread.

use host::{Host, Scene};
use look::{size, space, text};
use rune::{El, KeyEvent, Tx, col, row};
use types::{Item, Update, tracker};

mod canvas;
mod scenes;

pub use canvas::{Along, Ask, Canvas, Canvases, Missing, Pane, Part, Question, Split};
pub use scenes::scenes;

/// What the display itself keeps, for every session.
#[derive(Default)]
pub struct State {
    pub canvases: Canvases,
}

/// The window, as this part sees it.
pub trait DisplayHost: Host {
    fn display(&self) -> &State;
    fn display_mut(&mut self) -> &mut State;

    /// The chat of another session, for its place on the display: its messages, with the text box or the request that
    /// waits under them. The window draws it, because this crate doesn't know the parts it is made of. Until "Putting it
    /// together" does that, a note stands there.
    fn chat(&self, session: &str) -> El {
        let look = self.look();
        let words = format!("The chat with #{} will be here.", self.name(session));
        let words = rune::text(words).font(text::BODY).color(look.muted);
        col().key(format!("chat-{session}")).w_full().h_full().center().child(words)
    }
}

/// The tabs, and under them the item of the open one.
pub fn view<H: DisplayHost>(s: &H, items: &[Item], open: usize) -> El {
    let look = s.look();
    let tabs = items.iter().enumerate().map(|(at, item)| {
        let (color, line) = if at == open { (look.text, look.accent) } else { (look.muted, look.side) };
        col().key(format!("tab-{at}")).h_full().child(row().w_full().h(2.0).fill(line)).child(
            row().grow(1.0).items_center().px(space::L).child(rune::text(title(s, item)).font(text::BODY).color(color)),
        )
    });
    let tabs = row().w_full().h(size::HEADING).shrink_by(0.0).fill(look.side).children(tabs);
    let content = items.get(open).map(|item| match item {
        Item::Chat { session } => s.chat(session),
        other => {
            let words = rune::text(title(s, other)).font(text::BODY).color(look.muted);
            col().w_full().h_full().center().child(words)
        }
    });
    col()
        .key("display")
        .role("region")
        .label("Display")
        .w_full()
        .h_full()
        .fill(look.chat)
        .child(tabs)
        .child(look::line_across(look))
        .children(content.map(|content| content.grow(1.0).min_h(0.0)))
}

/// What stands on the tab of `item`.
pub fn title<H: DisplayHost>(s: &H, item: &Item) -> String {
    let last = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
    match item {
        Item::File { path, .. } => last(path),
        Item::Folder { path } if path.is_empty() => "Files".to_owned(),
        Item::Folder { path } => last(path),
        Item::Changes { .. } => "Changes".to_owned(),
        Item::Web { address, .. } => address.split("://").last().unwrap_or(address).to_owned(),
        Item::Terminal { name } => name.clone(),
        Item::Chat { session } => format!("# {}", s.name(session)),
    }
}

/// Takes in what the store doesn't keep: answers about files, and what the display's plugin says.
pub fn hear<H: DisplayHost>(s: &mut H, update: &Update, _: &mut Tx) {
    let Update::Display { ticket, session, answer } = update else { return };
    let canvases = &mut s.display_mut().canvases;
    let problem = match (ticket, answer) {
        (Some(ticket), answer) => canvases.answered(*ticket, answer),
        (None, Ok(canvas)) => {
            let odd = canvases.changed(session, canvas).err();
            odd.map(|problem| format!("The canvas didn't change: {problem}"))
        }
        (None, Err(refusal)) => unreachable!("an event brings a canvas and not {refusal:?}"),
    };
    problem.into_iter().for_each(|problem| s.say(problem));
}

/// Takes in what the tracker says about a change of this part. New records are in the store already.
pub fn hear_tracker<H: DisplayHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: DisplayHost>(_: &mut H, _: &mut Tx) -> bool {
    false
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: DisplayHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
