//! The messages of a conversation or a thread, and what can be done with one. This crate belongs to the "Conversation"
//! part of docs/plan.md. The window still shows OpenCode's message view (`crates/app/src/parts/conversation.rs`). What is
//! here is the shape it gets, with a plain row for each message.

use host::{Host, Scene};
use look::{size, space, text};
use rune::{El, KeyEvent, Tx, col, row};
use types::{Message, Part, Reply, Update, UserMessage, tracker};

mod scenes;

pub use scenes::scenes;

/// What the view itself keeps, for every session that is drawn: folds, menus, how far it is scrolled.
#[derive(Default)]
pub struct State {}

/// The window, as this part sees it.
pub trait ConversationHost: Host {
    fn conversation(&self) -> &State;
    fn conversation_mut(&mut self) -> &mut State;
}

/// The messages of `session`. The same view is used in the chat and for a thread on the display, also both at once, so
/// every key in it has to name the session.
pub fn view<H: ConversationHost>(s: &H, session: &str) -> El {
    let look = s.look();
    let messages = s.store().talk(session).map(|talk| talk.messages.as_slice()).unwrap_or_default();
    let rows = messages.iter().filter_map(|message| message_row(s, message));
    col().key(format!("messages-{session}")).w_full().py(space::M).fill(look.chat).children(rows)
}

fn message_row<H: ConversationHost>(s: &H, message: &Message) -> Option<El> {
    let look = s.look();
    let (name, label, words) = match message {
        Message::User(UserMessage { text, .. }) => ("You", None, text.clone()),
        Message::Reply(reply) => {
            let name = reply.agent.as_deref().unwrap_or("Agent");
            (name, reply.model.as_ref().map(|model| model.id.clone()), reply_words(reply))
        }
        Message::Notice(notice) if notice.text.is_empty() => return None,
        Message::Notice(notice) => ("Notice", None, notice.text.clone()),
        Message::Compaction(compaction) => ("Summary", None, compaction.summary.clone()),
    };
    let heading = row()
        .items_center()
        .gap(space::S)
        .child(rune::text(name.to_owned()).font(text::NAME).color(look.tint(name).name))
        .children(label.map(|label| look::badge(look, &label)));
    let words = rune::text(words).font(text::BODY).color(look.text).wrap_anywhere();
    let row = row()
        .key(format!("message-{}", message.id()))
        .w_full()
        .px(space::L)
        .py(space::S)
        .gap(space::L)
        .hover(look.hover)
        .child(look::picture(look, name, size::PICTURE))
        .child(col().grow(1.0).min_w(0.0).child(heading).child(words));
    Some(row)
}

fn reply_words(reply: &Reply) -> String {
    let words = reply.parts.iter().map(|part| match part {
        Part::Text { text } => text.trim().to_owned(),
        Part::Reasoning { .. } => "Thought about it".to_owned(),
        Part::Step(step) => format!("{}: {}", step.tool, step.title),
    });
    let failure = reply.failure.iter().map(|failure| failure.message.clone());
    words.chain(failure).collect::<Vec<_>>().join("\n")
}

/// Takes in what the store doesn't keep, such as the answer to a command of this part.
pub fn hear<H: ConversationHost>(_: &mut H, _: &Update, _: &mut Tx) {}

/// Takes in what the tracker says about a change of this part. New records are in the store already.
pub fn hear_tracker<H: ConversationHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: ConversationHost>(_: &mut H, _: &mut Tx) -> bool {
    false
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: ConversationHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
