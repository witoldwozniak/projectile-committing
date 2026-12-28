//! What can be done with a message: the bar over it, the menus that open out of the bar, and what each of them stores in
//! the tracker or asks of the harness.

use std::sync::Arc;

use look::{Look, corner, motion, size, space, text};
use rune::{Align, El, Icon, Side, TextEdit, Tx, col, el, icon, row};
use rune_kit::{Kit, TextArea};
use rune_theme_opencode::icons as shared;
use tools::Contradicted;
use types::agents::When;
use types::tracker::{
    Author, Bookmark, Change, Content, Edit, Forward, MessageRef, Reaction, Reminder, Reply, Rule, RuleState, new_id,
};
use types::{Command, Message, Prompt, Store, Ticket, Time};

use crate::page::{Marks, Page, count, place, said};
use crate::state::{Kind, Menu, Saving, Sending, Step, Toggle, Way, Writing, source, thread_fold};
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

fn store<H: ConversationHost>(s: &mut H, content: Content) {
    s.save(Change::Save { id: new_id(&content), content, revision: 0 });
}

/// Removes a record as it is now. `None` when it is gone already.
pub(crate) fn remove<H: ConversationHost>(s: &mut H, id: &str) -> Option<Ticket> {
    let revision = s.store().records.get(id)?.revision;
    Some(s.save(Change::Remove { id: id.to_owned(), revision }))
}

/// Gives something, or takes back every record that says the user gave it. Two windows can have given it twice. Until the
/// records show the change, another click does nothing.
fn toggle<H: ConversationHost>(s: &mut H, what: String, given: Vec<String>, content: Content) {
    if s.conversation().toggles(&what, s.store()) {
        return;
    }
    let toggle = if given.is_empty() {
        let id = new_id(&content);
        let ticket = s.save(Change::Save { id: id.clone(), content, revision: 0 });
        Toggle { tickets: vec![ticket], records: vec![id], gives: true }
    } else {
        let tickets = given.iter().filter_map(|id| remove(s, id)).collect();
        Toggle { tickets, records: given, gives: false }
    };
    s.conversation_mut().wait_for_toggle(what, toggle);
}

/// Gives a reaction, or takes back the one that the user gave.
pub(crate) fn react<H: ConversationHost>(s: &mut H, on: &On, emoji: &str) {
    let given = marks(s, on).mine(emoji);
    let content = Content::Reaction(Reaction { on: on.0.clone(), emoji: emoji.to_owned() });
    toggle(s, on.key(emoji), given, content);
}

/// What the tracker knows about one message.
fn marks<H: ConversationHost>(s: &H, on: &On) -> Marks {
    Page::new(&source(s, &on.0.session), None, 0).marks.remove(&on.0.message).unwrap_or_default()
}

pub(crate) fn bookmark<H: ConversationHost>(s: &mut H, on: &On) {
    let given = marks(s, on).bookmarks;
    toggle(s, on.key("bookmark"), given, Content::Bookmark(Bookmark { on: on.0.clone(), note: String::new() }));
}

fn message<'a, H: ConversationHost>(s: &'a H, on: &On) -> Option<&'a Message> {
    s.store().talk(&on.0.session)?.messages.iter().rfind(|message| message.id() == on.0.message)
}

/// What the message says now. `None` when it was deleted or isn't here.
fn words<H: ConversationHost>(s: &H, on: &On) -> Option<String> {
    let said = said(message(s, on)?);
    marks(s, on).edit.map_or(Some(said), |(_, words)| words).filter(|words| !words.is_empty())
}

/// Whether the user said it, and so can correct it.
fn is_mine<H: ConversationHost>(s: &H, on: &On) -> bool {
    message(s, on).and_then(|message| source(s, &on.0.session).author(message)) == Some(Author::User)
}

/// Opens the reply thread on the message, with the keyboard in its field.
pub(crate) fn begin_reply<H: ConversationHost>(s: &mut H, on: &On) {
    let root = thread_around(s, on).unwrap_or_else(|| on.0.message.clone());
    let room = s.conversation_mut().room_mut(&on.0.session);
    room.drafts.values_mut().for_each(|edit| edit.focused = false);
    room.drafts.entry(root.clone()).or_default().focused = true;
    room.open.insert(thread_fold(&root));
}

/// The message that the reply thread around this one is on. A reply to one that stands in a thread goes on with it.
fn thread_around<H: ConversationHost>(s: &H, on: &On) -> Option<String> {
    let page = Page::new(&source(s, &on.0.session), None, 0);
    page.find(s.store().talk(&on.0.session)?, &on.0.message)?.1.map(str::to_owned)
}

/// Sends what was written in the reply thread on `root`. Its words are kept until the harness has them. `other`: at the other time than the settings say.
pub(crate) fn send_reply<H: ConversationHost>(s: &mut H, session: &str, root: &str, other: bool) {
    let room = s.conversation_mut().room_mut(session);
    let Some(edit) = room.drafts.get_mut(root) else { return };
    let text = edit.text.trim().to_owned();
    if text.is_empty() {
        return;
    }
    *edit = focused("");
    let id = s.message_id();
    // The record goes first, so that the message never stands in the main chat.
    let on = MessageRef { session: session.to_owned(), message: root.to_owned() };
    let content = Content::Reply(Reply { on, message: id.clone() });
    let record = new_id(&content);
    let saving = s.save(Change::Save { id: record.clone(), content, revision: 0 });
    s.conversation_mut().wait_for_save(saving, Saving::Reply { record: record.clone() });
    let when = match (s.settings().enter, other) {
        (When::Now, false) | (When::Queued, true) => When::Now,
        (When::Queued, false) | (When::Now, true) => When::Queued,
    };
    let prompt = Prompt { id: id.clone(), text: text.clone(), ..Prompt::default() };
    let ticket = s.send(Command::Send { session: session.to_owned(), prompt, when });
    let (session, root) = (session.to_owned(), root.to_owned());
    s.conversation_mut().wait_for_reply(id, Sending { ticket, session, root, record, text });
}

fn begin_edit<H: ConversationHost>(s: &mut H, on: &On) {
    let Some(words) = words(s, on) else { return };
    let edits = &mut s.conversation_mut().room_mut(&on.0.session).edits;
    let writing = edits.entry(on.0.message.clone()).or_insert_with(|| Writing { edit: focused(&words), saving: false });
    writing.edit.focused = true;
}

/// Stores the correction. What was typed stays in its field until the tracker has it.
pub(crate) fn save_edit<H: ConversationHost>(s: &mut H, session: &str, message: &str) {
    let on = On::new(session, message);
    let edits = &s.conversation().room(session).edits;
    let Some(writing) = edits.get(message).filter(|writing| !writing.saving) else { return };
    let text = writing.edit.text.trim().to_owned();
    if words(s, &on).as_deref() == Some(&text) {
        s.conversation_mut().room_mut(session).edits.remove(message);
        return;
    }
    let content = Content::Edit(Edit { on: on.0, text: Some(text).filter(|text| !text.is_empty()) });
    let ticket = s.save(Change::Save { id: new_id(&content), content, revision: 0 });
    let state = s.conversation_mut();
    state.room_mut(session).edits.get_mut(message).expect("found above").saving = true;
    state.wait_for_save(ticket, Saving::Edit { session: session.to_owned(), message: message.to_owned() });
}

fn delete<H: ConversationHost>(s: &mut H, on: &On) {
    store(s, Content::Edit(Edit { on: on.0.clone(), text: None }));
}

fn remind<H: ConversationHost>(s: &mut H, on: &On, at: Time) {
    store(s, Content::Reminder(Reminder { on: on.0.clone(), at, note: String::new(), done: false }));
}

/// Passes the message on, with the note that was written for it. The note is kept until the tracker has it.
fn forward<H: ConversationHost>(s: &mut H, on: &On, to: &str) {
    let Some(text) = words(s, on) else { return };
    let note = s.conversation().room(&on.0.session).notes.get(&on.0.message);
    let note = note.map_or_else(String::new, |note| note.text.trim().to_owned());
    let content = Content::Forward(Forward { on: on.0.clone(), text, to: to.to_owned(), note });
    let ticket = s.save(Change::Save { id: new_id(&content), content, revision: 0 });
    let MessageRef { session, message } = on.0.clone();
    s.conversation_mut().wait_for_save(ticket, Saving::Note { session, message });
}

/// The first message that goes when the user goes back to `on`: a message of the user goes too, and its words come back
/// into the text box, while an answer stays.
fn goes_first<H: ConversationHost>(s: &H, on: &On) -> Option<(String, Option<String>)> {
    let talk = s.store().talk(&on.0.session)?;
    let at = talk.messages.iter().rposition(|message| message.id() == on.0.message)?;
    if let Message::User(_) = &talk.messages[at] {
        return Some((on.0.message.clone(), words(s, on).filter(|_| is_mine(s, on))));
    }
    let after = talk.messages[at + 1..].iter().find(|message| match message {
        Message::Notice(notice) => !notice.text.is_empty(),
        _ => true,
    });
    after.map(|message| (message.id().to_owned(), None))
}

fn rewind<H: ConversationHost>(s: &mut H, on: &On, files: bool) {
    let Some((to, words)) = goes_first(s, on) else { return };
    go(s, Step { session: on.0.session.clone(), way: Way::Back { to, files, words }, overwrite: false });
}

/// Takes a step back or forth. When it would overwrite files, the harness does nothing, and the person is asked.
pub(crate) fn go<H: ConversationHost>(s: &mut H, step: Step) {
    if s.conversation().steps_in(&step.session) {
        return;
    }
    let (session, overwrite) = (step.session.clone(), step.overwrite);
    s.conversation_mut().room_mut(&session).asks = None;
    let ticket = s.send(match &step.way {
        Way::Back { to, files, .. } => Command::Rewind { session, to: to.clone(), files: *files, overwrite },
        Way::Forth => Command::UndoRewind { session, overwrite },
    });
    s.conversation_mut().wait_for_step(ticket, step);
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
    if let Some(writing) = room.wordings.get(id)
        && !writing.edit.text.trim().is_empty()
    {
        rule.text = writing.edit.text.trim().to_owned();
    }
    Some((revision, rule))
}

pub(crate) fn begin_wording<H: ConversationHost>(s: &mut H, session: &str, id: &str) {
    if let Some((_, rule)) = rule(s, session, id) {
        let writing = Writing { edit: focused(&rule.text), saving: false };
        s.conversation_mut().room_mut(session).wordings.insert(id.to_owned(), writing);
    }
}

/// Keeps the wording. It stays a suggestion until the user accepts it.
pub(crate) fn save_wording<H: ConversationHost>(s: &mut H, session: &str, id: &str) {
    if let Some((revision, rule)) = rule(s, session, id) {
        save_rule(s, session, id, rule, revision);
    }
}

fn save_rule<H: ConversationHost>(s: &mut H, session: &str, id: &str, rule: Rule, revision: u64) {
    let ticket = s.save(Change::Save { id: id.to_owned(), content: Content::Rule(rule.clone()), revision });
    let state = s.conversation_mut();
    if let Some(writing) = state.room_mut(session).wordings.get_mut(id) {
        writing.saving = true;
    }
    state.wait_for_save(ticket, Saving::Rule { session: session.to_owned(), id: id.to_owned(), rule });
}

/// The project that the rule `id` can be for, with its name: the one that it names, or else the one of `session`.
pub(crate) fn project_of<'a>(store: &'a Store, session: &str, id: &str) -> Option<(&'a str, &'a str)> {
    let rule = store.records.get(id).map(|record| &record.content);
    let named = if let Some(Content::Rule(rule)) = rule { rule.project.as_deref() } else { None };
    let named = named.and_then(|project| store.records.get(project));
    let record = named.or_else(|| store.records.project_at(store.home(session)?))?;
    if let Content::Project(project) = &record.content { Some((&record.id, &project.name)) } else { None }
}

/// Each rule that contradicts the suggestion `id`, with what becomes of it, in words. That depends on whether the
/// suggestion is taken for its project or for all.
pub(crate) fn contradicts(store: &Store, session: &str, id: &str) -> Vec<(Contradicted, String)> {
    let Some(Content::Rule(rule)) = store.records.get(id).map(|record| &record.content) else { return Vec::new() };
    let here = project_of(store, session, id);
    // Taken for all projects, it meets every rule that it can contradict.
    let general = Rule { project: None, ..rule.clone() };
    let says = |other: &Contradicted| {
        let named = other.project.as_deref().and_then(|project| store.records.get(project));
        let theirs = match named.map(|record| &record.content) {
            Some(Content::Project(project)) => &*project.name,
            _ => "another project",
        };
        match (&other.project, here) {
            (None, Some((_, here))) => format!(
                "This rule for all projects says something else. Taken for {here}, the new one is an exception there. Taken for all projects, it takes the place of this one:"
            ),
            (None, None) => "This rule for all projects says something else. The new one takes its place:".into(),
            (Some(project), Some((here, _))) if project == here => format!(
                "This rule for {theirs} says something else. Taken for {theirs}, the new one takes its place. Taken for all projects, this one stays as an exception there:"
            ),
            (Some(_), _) => format!(
                "This rule for {theirs} says something else. Taken for all projects, the new one leaves it as an exception there:"
            ),
        }
    };
    let all = tools::contradicted(&store.records, id, &general).into_iter();
    all.map(|other| {
        let says = says(&other);
        (other, says)
    })
    .collect()
}

/// Makes the suggestion a rule, for its project or for `all`.
pub(crate) fn accept_rule<H: ConversationHost>(s: &mut H, session: &str, id: &str, all: bool) {
    let project = project_of(s.store(), session, id).map(|(project, _)| project.to_owned());
    if project.is_none() && !all {
        return s.say("The tracker doesn't know this project yet, so the rule can't be kept for it alone.".into());
    }
    let Some((revision, rule)) = rule(s, session, id) else { return };
    let rule = Rule { project: project.filter(|_| !all), state: RuleState::On, ..rule };
    save_rule(s, session, id, rule, revision);
}

pub(crate) fn wave_away<H: ConversationHost>(s: &mut H, session: &str, id: &str) {
    s.conversation_mut().room_mut(session).wordings.remove(id);
    remove(s, id);
}

// The bar

pub(crate) fn open<H: ConversationHost>(s: &mut H, on: &On, kind: Kind) {
    let MessageRef { session, message } = on.0.clone();
    let state = s.conversation_mut();
    if kind == Kind::Forward {
        state.room_mut(&session).notes.entry(message.clone()).or_default();
    }
    state.menu = Some(Menu { session, message, kind });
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
    let kept = marks.is_some_and(|marks| !marks.bookmarks.is_empty());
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
        Kind::Forward => passes_on(s, &on, kit),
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
    let keeps = if !marks.bookmarks.is_empty() { "Remove the bookmark" } else { "Bookmark" };
    let mut items = vec![
        opens("do-react", &icons::SMILE, "React", Kind::Emoji),
        item(look, on.key("do-reply"), Some(&icons::REPLY), "Reply", move |s: &mut H, _| begin_reply(s, &reply)),
        opens("do-forward", &icons::FORWARD, "Forward", Kind::Forward),
        item(look, on.key("do-bookmark"), Some(&icons::BOOKMARK), keeps, move |s: &mut H, _| bookmark(s, &keep)),
        opens("do-remind", &icons::CLOCK, "Remind me", Kind::Remind),
    ];
    if words(s, on).is_some() {
        items.push(item(look, on.key("do-copy"), Some(&shared::COPY), "Copy", move |s: &mut H, tx| {
            words(s, &copy).into_iter().for_each(|words| tx.copy(words));
        }));
    }
    // Only whoever said something can correct it.
    if words(s, on).is_some() && is_mine(s, on) {
        items.extend([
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
    // One that is there can be taken back.
    let there = marks(s, on).reminders.into_iter().map(|(by, id, at)| {
        let whose = if by == Author::User { "yours" } else { "an agent's" };
        let words = format!("Take back {whose}: {} {}", when::day(at, s.now(), offset), when::clock(at, offset));
        item(s.look(), format!("remind-not-{id}"), None, &words, move |s: &mut H, _| {
            remove(s, &id);
        })
    });
    let title = el().padding(space::S).child(title(s.look(), "Bring this message back"));
    std::iter::once(title).chain(times).chain(there).collect()
}

fn rewinds<H: ConversationHost>(s: &H, on: &On) -> Vec<El> {
    let look = s.look();
    let Some((to, mine)) = goes_first(s, on) else { return Vec::new() };
    let talk = s.store().talk(&on.0.session).expect("the message is in it");
    let from = place(talk, &to);
    let goes = match count(&talk.messages[from..]) {
        1 => "1 message goes".to_owned(),
        many => format!("{many} messages go"),
    };
    // A thread is only a way to show the one conversation, so more goes than what stands in it.
    let everywhere = if thread_around(s, on).is_some() { ", in the main chat and in all reply threads" } else { "" };
    let about = if to == on.0.message { "this one and everything after it" } else { "everything after this one" };
    let back = if mine.is_some() { " Its words come back into the text box." } else { "" };
    let about = format!("{goes}: {about}{everywhere}. The agent carries on as if it never happened.{back}");
    let (keep, back) = (on.clone(), on.clone());
    vec![
        row().padding(space::S).child(title(look, &about)),
        item(look, "rewind-keep".into(), None, "Leave the files as they are", move |s: &mut H, _| {
            rewind(s, &keep, false);
        }),
        item(look, "rewind-files".into(), None, "Take the files back too", move |s: &mut H, _| rewind(s, &back, true)),
    ]
}

/// Where a message can be passed on to: first what belongs to the same project, then the other conversations.
fn passes_on<H: ConversationHost>(s: &H, on: &On, kit: &Arc<Kit>) -> Vec<El> {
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
                    close(s);
                    forward(s, &from, &to);
                })
        })
        .collect();
    if rows.is_empty() {
        rows.push(row().padding(space::S).child(title(look, "There is no other conversation to pass it on to.")));
        return rows;
    }
    let nothing = TextEdit::default();
    let field = on.0.clone();
    let note = TextArea::new(s.conversation().room(&on.0.session).notes.get(&on.0.message).unwrap_or(&nothing))
        .label("What you add")
        .placeholder("Add a note")
        .auto_grow(1, 4)
        .width(None)
        .on_edit_opt(move |s: &mut H| s.conversation_mut().room_mut(&field.session).notes.get_mut(&field.message))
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
    go(s, Step { session: session.to_owned(), way: Way::Forth, overwrite: false });
}

/// Puts the words of a deleted message back.
pub(crate) fn undelete<H: ConversationHost>(s: &mut H, record: &str) {
    remove(s, record);
}
