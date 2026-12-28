//! What can be done with a message: the bar over it, the menus that open out of the bar, and what each of them stores in
//! the tracker or asks of the harness.

use std::sync::Arc;

use look::{Look, corner, motion, size, space, text};
use rune::{Align, El, Icon, Side, TextEdit, Tx, col, el, icon, row};
use rune_kit::{Kit, TextArea};
use rune_theme_opencode::icons as shared;
use types::agents::When;
use types::tracker::{
    Bookmark, Change, Content, Edit, Forward, MessageRef, Reaction, Reminder, Reply, Rule, RuleState, new_id,
};
use types::{Command, Message, Prompt, Time};

use crate::page::{Marks, Page, Row, What, said};
use crate::state::{Kind, Menu};
use crate::{ConversationHost, dense, for_fingers, icons, offset, when};

/// The emoji of the first button.
const YES: &str = "👍";
const EMOJI: [&str; 24] = [
    "👍", "👎", "❤️", "😄", "🎉", "👀", "🤔", "🙏", "🚀", "✅", "❌", "🔥", "😅", "😢", "😮", "😡", "💡", "🐛", "✨",
    "⏳", "🛑", "➕", "👏", "💯",
];
const MENU: f32 = 280.0;

/// A message, as the handlers of its buttons name it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct On(pub MessageRef);

impl On {
    pub fn new(session: &str, message: &str) -> On {
        On(MessageRef { session: session.to_owned(), message: message.to_owned() })
    }

    /// The key of the part `name` of this message.
    pub fn key(&self, name: &str) -> String {
        format!("{name}-{}", self.0.message)
    }
}

// What is stored and sent

fn store<H: ConversationHost>(s: &mut H, content: Content) -> String {
    let id = new_id(&content);
    s.save(Change::Save { id: id.clone(), content, revision: 0 });
    id
}

/// Gives a reaction, or takes back the one that the user gave.
pub(crate) fn react<H: ConversationHost>(s: &mut H, on: &On, emoji: &str) {
    let mine = mine(s, on, emoji);
    match mine {
        Some(id) => {
            s.save(Change::Remove { id });
        }
        None => {
            store(s, Content::Reaction(Reaction { on: on.0.clone(), emoji: emoji.to_owned() }));
        }
    }
}

/// What the tracker knows about one message.
fn marks<H: ConversationHost>(s: &H, on: &On) -> Marks {
    Page::new(s.store(), &on.0.session, None, 0).marks.remove(&on.0.message).unwrap_or_default()
}

fn mine<H: ConversationHost>(s: &H, on: &On, emoji: &str) -> Option<String> {
    marks(s, on).mine(emoji).map(str::to_owned)
}

pub(crate) fn bookmark<H: ConversationHost>(s: &mut H, on: &On) {
    match marks(s, on).bookmark {
        Some(id) => {
            s.save(Change::Remove { id });
        }
        None => {
            store(s, Content::Bookmark(Bookmark { on: on.0.clone(), note: String::new() }));
        }
    }
}

/// What the message says now. `None` when it was deleted or isn't here.
fn words<H: ConversationHost>(s: &H, on: &On) -> Option<String> {
    let talk = s.store().talk(&on.0.session)?;
    let message = talk.messages.iter().rfind(|message| message.id() == on.0.message)?;
    match s.store().records.edited(&on.0.session, &on.0.message) {
        Some(edited) => edited.map(str::to_owned),
        None => Some(said(message)),
    }
}

/// Opens the reply thread on the message, with the keyboard in its field.
pub(crate) fn begin_reply<H: ConversationHost>(s: &mut H, on: &On) {
    let page = Page::new(s.store(), &on.0.session, None, 0);
    let talk = s.store().talk(&on.0.session);
    // A reply to one that stands in a thread goes on with that thread.
    let root = talk.and_then(|talk| page.find(talk, &on.0.message)).and_then(|(_, root)| root).map(str::to_owned);
    let root = root.unwrap_or_else(|| on.0.message.clone());
    let room = s.conversation_mut().room_mut(&on.0.session);
    if room.reply.as_ref().is_none_or(|(known, _)| *known != root) {
        room.reply = Some((root.clone(), focused("")));
    }
    room.reply.iter_mut().for_each(|(_, edit)| edit.focused = true);
    let fold = format!("thread-{root}");
    if !room.is_open(&fold) {
        room.toggle(&fold, 0.0);
    }
}

/// Sends what was written in the reply thread. `other`: at the other time than the settings say.
pub(crate) fn send_reply<H: ConversationHost>(s: &mut H, session: &str, other: bool) {
    let room = s.conversation_mut().room_mut(session);
    let Some((root, edit)) = &mut room.reply else { return };
    let text = edit.text.trim().to_owned();
    if text.is_empty() {
        return;
    }
    let root = root.clone();
    *edit = focused("");
    let id = s.message_id();
    // The record goes first, so that the message never stands in the main chat.
    let on = MessageRef { session: session.to_owned(), message: root };
    let record = store(s, Content::Reply(Reply { on, message: id.clone() }));
    s.conversation_mut().wait_for_reply(id.clone(), record);
    let when = match (s.settings().enter, other) {
        (When::Now, false) | (When::Queued, true) => When::Now,
        (When::Queued, false) | (When::Now, true) => When::Queued,
    };
    let prompt = Prompt { id, text, ..Prompt::default() };
    s.send(Command::Send { session: session.to_owned(), prompt, when });
}

fn begin_edit<H: ConversationHost>(s: &mut H, on: &On) {
    let Some(words) = words(s, on) else { return };
    s.conversation_mut().room_mut(&on.0.session).edit = Some((on.0.message.clone(), focused(&words)));
}

pub(crate) fn save_edit<H: ConversationHost>(s: &mut H, session: &str) {
    let Some((message, edit)) = s.conversation_mut().room_mut(session).edit.take() else { return };
    let on = On::new(session, &message);
    let text = edit.text.trim();
    if text.is_empty() {
        return delete(s, &on);
    }
    if words(s, &on).as_deref() != Some(text) {
        store(s, Content::Edit(Edit { on: on.0, text: Some(text.to_owned()) }));
    }
}

fn delete<H: ConversationHost>(s: &mut H, on: &On) {
    store(s, Content::Edit(Edit { on: on.0.clone(), text: None }));
}

fn remind<H: ConversationHost>(s: &mut H, on: &On, at: Time) {
    store(s, Content::Reminder(Reminder { on: on.0.clone(), at, note: String::new(), done: false }));
}

fn forward<H: ConversationHost>(s: &mut H, on: &On, to: &str, note: &str) {
    let Some(text) = words(s, on) else { return };
    store(s, Content::Forward(Forward { on: on.0.clone(), text, to: to.to_owned(), note: note.trim().to_owned() }));
}

/// The first message that goes when the user goes back to `on`: a message of the user goes too, and its words come back
/// into the text box, while an answer stays.
fn goes_first<H: ConversationHost>(s: &H, on: &On) -> Option<(String, Option<String>)> {
    let talk = s.store().talk(&on.0.session)?;
    let at = talk.messages.iter().rposition(|message| message.id() == on.0.message)?;
    if let Message::User(_) = &talk.messages[at] {
        return Some((on.0.message.clone(), words(s, on)));
    }
    let after = talk.messages[at + 1..].iter().find(|message| match message {
        Message::Notice(notice) => !notice.text.is_empty(),
        _ => true,
    });
    after.map(|message| (message.id().to_owned(), None))
}

fn rewind<H: ConversationHost>(s: &mut H, on: &On, files: bool) {
    let Some((to, words)) = goes_first(s, on) else { return };
    let session = on.0.session.clone();
    let ticket = s.send(Command::Rewind { session: session.clone(), to, files });
    if let Some(words) = words {
        s.conversation_mut().wait_for_rewind(ticket, session, words);
    }
}

/// What is written in a field that gets the keyboard as soon as it is drawn.
pub(crate) fn focused(words: &str) -> TextEdit {
    let mut edit = TextEdit::new(words);
    edit.focused = true;
    edit
}

// Rules out of corrections

/// The rule `id` with its revision, and with the wording that the person is changing.
fn rule<H: ConversationHost>(s: &mut H, session: &str, id: &str) -> Option<(u64, Rule)> {
    let record = s.store().records.get(id)?;
    let Content::Rule(rule) = &record.content else { panic!("{id} is no rule") };
    let (revision, mut rule) = (record.revision, rule.clone());
    let room = s.conversation_mut().room_mut(session);
    if let Some((_, edit)) = room.rule.take_if(|(known, _)| known == id)
        && !edit.text.trim().is_empty()
    {
        rule.text = edit.text.trim().to_owned();
    }
    Some((revision, rule))
}

pub(crate) fn begin_wording<H: ConversationHost>(s: &mut H, session: &str, id: &str) {
    if let Some((_, rule)) = rule(s, session, id) {
        s.conversation_mut().room_mut(session).rule = Some((id.to_owned(), focused(&rule.text)));
    }
}

/// Keeps the wording. It stays a suggestion until the user accepts it.
pub(crate) fn save_wording<H: ConversationHost>(s: &mut H, session: &str, id: &str) {
    if let Some((revision, rule)) = rule(s, session, id) {
        s.save(Change::Save { id: id.to_owned(), content: Content::Rule(rule), revision });
    }
}

/// Makes the suggestion a rule, for this project or for `all`.
pub(crate) fn accept_rule<H: ConversationHost>(s: &mut H, session: &str, id: &str, all: bool) {
    let home = s.store().home(session);
    let project = home.and_then(|home| s.store().records.project_at(home)).map(|record| record.id.clone());
    if project.is_none() && !all {
        return s.say("The tracker doesn't know this project yet, so the rule can't be kept for it alone.".into());
    }
    let Some((revision, rule)) = rule(s, session, id) else { return };
    let rule = Rule { project: project.filter(|_| !all), state: RuleState::On, ..rule };
    s.save(Change::Save { id: id.to_owned(), content: Content::Rule(rule), revision });
}

pub(crate) fn wave_away<H: ConversationHost>(s: &mut H, session: &str, id: &str) {
    s.conversation_mut().room_mut(session).rule.take_if(|(known, _)| known == id);
    s.save(Change::Remove { id: id.to_owned() });
}

// The bar

pub(crate) fn open<H: ConversationHost>(s: &mut H, on: &On, kind: Kind) {
    let menu = Menu { session: on.0.session.clone(), message: on.0.message.clone(), kind, note: TextEdit::default() };
    s.conversation_mut().menu = Some(menu);
}

fn close<H: ConversationHost>(s: &mut H) {
    s.conversation_mut().menu = None;
}

/// Opens everything that can be done with the message: for a right click and the keyboard.
pub(crate) fn open_all<H: ConversationHost>(s: &mut H, on: &On) {
    open(s, on, Kind::More);
}

/// The buttons over the message under the pointer.
pub(crate) fn bar<H: ConversationHost>(s: &H, on: &On, marks: Option<&Marks>) -> El {
    let look = s.look();
    let button = |name: &str, says: &str, glyph: &'static Icon| {
        look::icon_button(look, &on.key(name), says, glyph).press_scale(motion::PRESSED)
    };
    let opens = |name: &str, says: &str, glyph: &'static Icon, kind: Kind| {
        let to = on.clone();
        // The menu is this button in another shape, so while it is open the button isn't also it.
        let button = button(name, says, glyph);
        let is_menu = s.conversation().menu_on(&on.0.session, &on.0.message) == Some(kind);
        let button = if is_menu { button.fill(look.selected) } else { button.matched(menu_id(on, kind)) };
        button.on_press(move |s: &mut H, _: &mut Tx| open(s, &to, kind))
    };
    // Buttons for fingers don't all fit over a message on a phone. Those left out are under "More".
    let all = !for_fingers(look);
    let kept = marks.is_some_and(|marks| marks.bookmark.is_some());
    let (yes, reply, keep) = (on.clone(), on.clone(), on.clone());
    row()
        .key(on.key("bar"))
        // Half above the message, so that it ends where the words begin.
        .pin(None, Some(-look.icon / 2.0), Some(space::L), None)
        .padding(2.0)
        .radius(corner::MENU)
        .fill(look.raised)
        .border(size::LINE, look.line)
        .transition(rune::Transition::opacity().springs(look::motion::ARRIVE))
        .child(
            el().key(on.key("yes"))
                .role("button")
                .label("Give a thumbs up")
                .help("Give a thumbs up")
                .focusable(true)
                .size(look.icon, look.icon)
                .center()
                .radius(corner::ROW)
                .hover(look.selected)
                .press_scale(motion::PRESSED)
                .focus_ring(2.0, 0.0, look.accent)
                .child(rune::text(YES).font(text::BODY))
                .on_press(move |s: &mut H, _: &mut Tx| react(s, &yes, YES)),
        )
        .child(opens("emoji", "React", &icons::SMILE, Kind::Emoji))
        .child(button("reply-to", "Reply", &icons::REPLY).on_press(move |s: &mut H, _: &mut Tx| begin_reply(s, &reply)))
        .children(all.then(|| opens("forward", "Forward", &icons::FORWARD, Kind::Forward)))
        .child(
            button("bookmark", if kept { "Remove the bookmark" } else { "Bookmark" }, &icons::BOOKMARK)
                .on_press(move |s: &mut H, _: &mut Tx| bookmark(s, &keep)),
        )
        .children(all.then(|| opens("remind", "Remind me", &icons::CLOCK, Kind::Remind)))
        .child(opens("more", "More", &icons::MORE, Kind::More))
}

/// A menu and the button that it opens out of are the same thing in two shapes.
fn menu_id(on: &On, kind: Kind) -> String {
    format!("menu-{kind:?}-{}", on.0.message)
}

// The menus

/// The menu that is open in `session`, with what closes it behind it.
pub(crate) fn menu<H: ConversationHost>(s: &H, session: &str, kit: &Arc<Kit>) -> Vec<El> {
    let Some(menu) = s.conversation().menu.as_ref().filter(|menu| menu.session == session) else { return Vec::new() };
    let look = s.look();
    let on = On::new(session, &menu.message);
    let items = match menu.kind {
        Kind::Emoji => vec![emoji::<H>(look, &on)],
        Kind::More => more(s, &on),
        Kind::Forward => passes_on(s, &on, menu, kit),
        Kind::Remind => reminds(s, &on),
        Kind::Rewind => rewinds(s, &on),
    };
    let behind = el()
        .key(format!("menu-behind-{session}"))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .on_press(|s: &mut H, _: &mut Tx| close(s));
    let menu = col()
        .key(format!("menu-{session}"))
        .role("menu")
        .anchored(on.key("bar"), Side::Bottom, Align::End, space::XS)
        .anchored_in(crate::view::view_key(session))
        .w(MENU)
        .max_h(420.0)
        .scroll(rune::ScrollSpec::default())
        .padding(space::XS)
        .radius(corner::MENU)
        .fill(look.raised)
        .border(size::LINE, look.line)
        .shadow(6.0, 20.0, rune::Color::BLACK.alpha(0.4))
        .matched(menu_id(&on, menu.kind))
        .matched_motion(motion::TURN)
        .transition(motion::arrive())
        .on_escape(|s: &mut H, _: &mut Tx| close(s))
        .children(items);
    vec![behind, menu]
}

fn title(look: &Look, words: &str) -> El {
    rune::text(words.to_owned()).font(text::SMALL).color(look.muted).wrap().shrink().min_w(0.0)
}

/// A row of a menu. What it does closes the menu first.
fn item<H: ConversationHost>(
    look: &Look,
    key: String,
    glyph: Option<&'static Icon>,
    words: &str,
    does: impl Fn(&mut H, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("menuitem")
        .label(words.to_owned())
        .focusable(true)
        .w_full()
        .min_h(look.row)
        .px(space::S)
        .py(space::XS)
        .gap(space::S)
        .items_center()
        .radius(corner::ROW)
        .hover(look.selected)
        .press(look.line)
        .focus_ring(2.0, 0.0, look.accent)
        .children(glyph.map(|glyph| icon(glyph, 16.0).color(look.muted)))
        .child(rune::text(words.to_owned()).font(text::BODY).color(look.text).truncate().shrink().min_w(0.0))
        .on_press(move |s: &mut H, tx: &mut Tx| {
            close(s);
            does(s, tx);
        })
}

fn emoji<H: ConversationHost>(look: &Look, on: &On) -> El {
    let one = |emoji: &'static str| {
        let to = on.clone();
        el().key(format!("emoji-{emoji}"))
            .role("button")
            .label(emoji)
            .focusable(true)
            .size(dense(look, 33.0), dense(look, 33.0))
            .center()
            .radius(corner::ROW)
            .hover(look.selected)
            .press_scale(motion::PRESSED)
            .focus_ring(2.0, 0.0, look.accent)
            .child(rune::text(emoji).font(text::TITLE))
            .on_press(move |s: &mut H, _: &mut Tx| {
                close(s);
                react(s, &to, emoji);
            })
    };
    row().flex_wrap().w_full().children(EMOJI.map(one))
}

fn more<H: ConversationHost>(s: &H, on: &On) -> Vec<El> {
    let look = s.look();
    let marks = marks(s, on);
    let opens = |name: &str, glyph, words: &str, kind: Kind| {
        let to = on.clone();
        item(look, on.key(name), Some(glyph), words, move |s: &mut H, _| open(s, &to, kind))
    };
    let (reply, keep, copy, edit, gone) = (on.clone(), on.clone(), on.clone(), on.clone(), on.clone());
    let keeps = if marks.bookmark.is_some() { "Remove the bookmark" } else { "Bookmark" };
    let mut items = vec![
        opens("do-react", &icons::SMILE, "React", Kind::Emoji),
        item(look, on.key("do-reply"), Some(&icons::REPLY), "Reply", move |s: &mut H, _| begin_reply(s, &reply)),
        opens("do-forward", &icons::FORWARD, "Forward", Kind::Forward),
        item(look, on.key("do-bookmark"), Some(&icons::BOOKMARK), keeps, move |s: &mut H, _| bookmark(s, &keep)),
        opens("do-remind", &icons::CLOCK, "Remind me", Kind::Remind),
    ];
    if words(s, on).is_some() {
        items.extend([
            item(look, on.key("do-copy"), Some(&shared::COPY), "Copy", move |s: &mut H, tx| {
                words(s, &copy).into_iter().for_each(|words| tx.copy(words));
            }),
            item(look, on.key("do-edit"), Some(&shared::EDIT), "Edit", move |s: &mut H, _| begin_edit(s, &edit)),
            item(look, on.key("do-delete"), Some(&shared::TRASH), "Delete", move |s: &mut H, _| delete(s, &gone)),
        ]);
    }
    if goes_first(s, on).is_some() {
        items.push(opens("do-rewind", &shared::RESET, "Rewind to here", Kind::Rewind));
    }
    items
}

fn reminds<H: ConversationHost>(s: &H, on: &On) -> Vec<El> {
    let offset = offset(s);
    let times = when::later(s.now(), offset).into_iter().enumerate().map(|(at, (words, time))| {
        let to = on.clone();
        item(s.look(), format!("remind-{at}"), None, words, move |s: &mut H, _| remind(s, &to, time))
    });
    let title = el().padding(space::S).child(title(s.look(), "Bring this message back"));
    std::iter::once(title).chain(times).collect()
}

fn rewinds<H: ConversationHost>(s: &H, on: &On) -> Vec<El> {
    let look = s.look();
    let mine = goes_first(s, on).is_some_and(|(_, words)| words.is_some());
    let about = if mine {
        "This message and everything after it go, and its words come back into the text box."
    } else {
        "Everything after this message goes, and the agent carries on as if it never happened."
    };
    let (keep, back) = (on.clone(), on.clone());
    vec![
        row().padding(space::S).child(title(look, about)),
        item(look, "rewind-keep".into(), None, "Leave the files as they are", move |s: &mut H, _| {
            rewind(s, &keep, false);
        }),
        item(look, "rewind-files".into(), None, "Take the files back too", move |s: &mut H, _| rewind(s, &back, true)),
    ]
}

/// Where a message can be passed on to: first what belongs to the same project, then the other conversations.
fn passes_on<H: ConversationHost>(s: &H, on: &On, menu: &Menu, kit: &Arc<Kit>) -> Vec<El> {
    const MOST: usize = 50;
    let look = s.look();
    let store = s.store();
    let home = store.home(&on.0.session);
    let near = home.map(|home| store.conversations(home)).unwrap_or_default();
    let near = near.into_iter().flat_map(|root| std::iter::once(root).chain(store.threads(&root.id)));
    let far = store.all_conversations().into_iter().filter(|other| Some(store.projects.home(other)) != home);
    let targets = near.chain(far).filter(|session| session.id != on.0.session && session.archived.is_none());
    let mut rows: Vec<El> = targets
        .take(MOST)
        .map(|session| {
            let (from, to) = (on.clone(), session.id.clone());
            let place = store.home(&session.id).filter(|other| Some(*other) != home);
            let place = place.map_or(String::new(), |place| format!(" ({})", store.projects.name(place)));
            let words = format!("# {}{place}", s.name(&session.id));
            row()
                .key(format!("forward-to-{to}"))
                .role("menuitem")
                .label(words.clone())
                .focusable(true)
                .w_full()
                .h(look.row)
                .shrink_by(0.0)
                .px(space::S)
                .items_center()
                .radius(corner::ROW)
                .hover(look.selected)
                .press(look.line)
                .focus_ring(2.0, 0.0, look.accent)
                .child(rune::text(words).font(text::BODY).color(look.text).truncate().shrink().min_w(0.0))
                .on_press(move |s: &mut H, _: &mut Tx| {
                    let note = s.conversation_mut().menu.take().map_or_else(String::new, |menu| menu.note.text.clone());
                    forward(s, &from, &to, &note);
                })
        })
        .collect();
    if rows.is_empty() {
        rows.push(row().padding(space::S).child(title(look, "There is no other conversation to pass it on to.")));
        return rows;
    }
    let note = TextArea::new(&menu.note)
        .label("What you add")
        .placeholder("Add a note")
        .auto_grow(1, 4)
        .width(None)
        .on_edit_opt(|s: &mut H| s.conversation_mut().menu.as_mut().map(|menu| &mut menu.note))
        .build(kit)
        .min_h(look.row)
        .key("forward-note");
    let mut items =
        vec![row().padding(space::S).child(title(look, "Pass it on to")), el().w_full().padding(space::XS).child(note)];
    items.append(&mut rows);
    items
}

/// Brings back what is hidden after going back to a message.
pub(crate) fn undo_rewind<H: ConversationHost>(s: &mut H, session: &str) {
    s.send(Command::UndoRewind { session: session.to_owned() });
}

/// Puts the words of a deleted message back.
pub(crate) fn undelete<H: ConversationHost>(s: &mut H, record: &str) {
    s.save(Change::Remove { id: record.to_owned() });
}

/// The message that the actions of a row are about: what the user said, or the agent's answer.
pub(crate) fn of_row(talk: &types::Talk, row: &Row) -> Option<String> {
    match &row.what {
        What::User(at) | What::Notice(at) | What::Compaction(at) => talk.messages.get(*at).map(|m| m.id().to_owned()),
        What::Turn(turn) => turn.answer(talk).or(turn.replies(talk).next_back()).map(|reply| reply.id.clone()),
    }
}
