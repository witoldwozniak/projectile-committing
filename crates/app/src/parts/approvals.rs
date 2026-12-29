//! The "Approvals and questions" part, connected to the window.

use approvals::{ApprovalsHost, OnScreen, Polled, State};
use host::Host as _;
use opencode_ui::popup;
use rune::{El, Key, KeyEvent, Mods, TextEdit, Tx};
use types::{Ask, Questions, Request, Update, tracker};

use crate::app::App;

#[derive(Default)]
pub struct Part {
    pub state: State,
    /// Where somebody types or reads, until they do something else than answer what waits.
    typed: Option<Typed>,
    /// The chat that gets the cursor when the place that it was just given back to is gone.
    given_back: Option<(String, String)>,
    /// Something came or went while a dialog, the search or a menu lay over the window. Once that closed, this many frames
    /// pass until it is known whether anything has the keyboard again.
    behind: Option<u8>,
}

/// The place in the window where somebody types or reads, as Rune's path of what has the keyboard.
struct Typed {
    path: String,
    /// They went to a card since, to answer it.
    answers: bool,
}

impl ApprovalsHost for App {
    fn approvals(&self) -> &State {
        &self.approvals.state
    }
    fn approvals_mut(&mut self) -> &mut State {
        &mut self.approvals.state
    }
    /// The request of a thread whose chat is on screen too stands only there. So the person can write to its Coordinator
    /// meanwhile, and one thing isn't asked twice side by side.
    fn stands_elsewhere(&self, session: &str, request: &Request) -> bool {
        beside(self, session, request).is_some()
    }
    fn typed(&mut self, session: &str, ev: &KeyEvent) -> bool {
        let new_line = ev.key == Key::Enter && ev.mods == Mods { shift: true, ..Mods::NONE };
        if !new_line && !types_words(ev) {
            return false;
        }
        goes_on(self, session, |edit| if new_line { edit.insert_user("\n") } else { drop(edit.key(ev, None)) })
    }
}

/// Lets `write` go on in the message of `session` that a card stands for. A thread that has no text box has none.
fn goes_on(s: &mut App, session: &str, write: impl FnOnce(&mut TextEdit)) -> bool {
    let draft = if s.writes_in(session) { s.text_box.state.draft_mut(session) } else { None };
    draft.map(|draft| write(&mut draft.edit)).is_some()
}

/// Something was pasted while no text field had the keyboard.
pub fn paste(s: &mut App, words: &str, tx: &Tx) {
    let session = s.talks_in().to_owned();
    let card = approvals::card(s, &session, s.directory_of(&session).unwrap_or_default());
    if card.is_some() && tx.focused() == card.as_deref() {
        goes_on(s, &session, |edit| edit.insert_user(&words.replace("\r\n", "\n")));
    }
}

/// Whether the key writes or takes back words, and does nothing else, such as sending them.
fn types_words(ev: &KeyEvent) -> bool {
    matches!(ev.key, Key::Text(_) | Key::Backspace | Key::Delete)
}

/// The other chat on screen where `request` stands, and not in that of `session`. The card has to be seen there.
fn beside(s: &App, session: &str, request: &Request) -> Option<String> {
    let (asker, family) = (request.session.as_ref()?, &s.store.family);
    let nearer = |chat: &String| chat != session && family.descends(chat, session) && family.descends(asker, chat);
    s.chats().into_iter().find(|chat| nearer(chat) && super::display::has_room(s, chat))
}

/// Says in the chat of `session` that threads wait beside it, because nothing else there does.
pub fn waits_beside(s: &App, session: &str) -> Option<String> {
    let directory = s.directory_of(session).unwrap_or_default();
    let ours = s.store.requests().iter().filter(|request| s.store.shows(session, directory, request));
    let mut chats: Vec<String> = ours.filter_map(|request| beside(s, session, request)).collect();
    chats.sort_unstable();
    chats.dedup();
    match &chats[..] {
        [] => None,
        [one] => Some(format!("“{}” waits for you, in its own chat.", s.name(one))),
        all => Some(format!("{} threads wait for you, in their own chats.", all.len())),
    }
}

/// Whether a dialog, the palette or a menu lies over the window, so that nobody reads what waits, or means to press it.
fn covered(s: &App) -> bool {
    let menu = s.right_click.is_some() || ::conversation::covers(s) || ::projects::is_open(s);
    menu || s.display.state.has_dialog() || crate::closing::layer(s).is_some()
}

/// Swaps the text box for what waits, and back.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let folder = |session: String| {
        let directory = s.directory_of(&session)?.to_owned();
        Some((session, directory))
    };
    let sessions = s.chats().into_iter().filter_map(folder).collect();
    // What lies over it hides it, as when the window is behind another.
    let focused = s.focused && !covered(s);
    let Polled { changed, swapped } = ::approvals::poll(s, OnScreen { sessions, focused }, tx);
    follow(s, tx);
    if !swapped.is_empty() && covered(s) {
        s.approvals.behind = Some(2);
    }
    let shows = closes(s, tx);
    if swapped.is_empty() && !shows {
        return changed;
    }
    if !swapped.is_empty() {
        popup::dismiss(s, tx);
    }
    if !stays(s, &swapped, tx) {
        // Where the person is, unless a narrow window doesn't draw that chat.
        let (writes, chats) = (s.talks_in().to_owned(), s.chats());
        let chat = if chats.contains(&writes) { Some(writes) } else { chats.into_iter().next() };
        // Nothing has the keyboard, and nothing changed where the person would type.
        let idle = tx.focused_path().is_none() && !shows;
        if let Some(chat) = chat.filter(|chat| !idle || swapped.contains(chat)) {
            hand_over(s, chat, tx);
        }
    }
    true
}

/// Whether the keyboard stays where it is although something came or went in the chats `swapped`. It is only ever where one
/// types or reads or on a card, and never on another button, which a space would press: it can come to one by itself, when
/// what had it goes.
fn stays(s: &App, swapped: &[String], tx: &Tx) -> bool {
    let Some(path) = tx.focused_path() else { return covered(s) };
    let changed = swapped.iter().any(|chat| tx.focus_within(&crate::view::foot_key(chat)));
    covered(s) || !changed && (is_place(path, tx) || ::approvals::is_card(path))
}

/// Whether somebody types in what has the keyboard, at Rune's path `path`, or reads it and goes on in it with the keys.
fn is_place(path: &str, tx: &Tx) -> bool {
    tx.text_focused() || ::display::takes_words(path) || ::pdf::leads_to_pages(path)
}

/// Gives the keyboard to what waits in `chat`, or else to where the person typed or read before they answered, or
/// else to the text box.
fn hand_over(s: &mut App, chat: String, tx: &mut Tx) {
    if focus(s, &chat, tx) {
        return;
    }
    match s.approvals.typed.take_if(|typed| typed.answers) {
        Some(Typed { path, .. }) => give_back(s, chat, path, tx),
        None => to_text_box(s, &chat, tx),
    }
}

/// Whether what lay over the window is gone by now, and something had come or gone behind it.
fn closes(s: &mut App, tx: &mut Tx) -> bool {
    let Some(left) = s.approvals.behind.filter(|_| !covered(s)) else { return false };
    s.approvals.behind = left.checked_sub(1);
    if left > 0 {
        tx.wake_after(std::time::Duration::from_millis(16));
    }
    left == 0
}

/// The text box takes the keyboard back, and a thread has none.
fn to_text_box(s: &mut App, session: &str, tx: &mut Tx) {
    let has_one = s.writes_in(session);
    if !has_one {
        tx.blur();
    }
    s.text_box.state.draft_mut(session).into_iter().for_each(|draft| draft.edit.focused = has_one);
}

/// Whoever answered goes on where they typed or read before, at the same place.
fn give_back(s: &mut App, session: String, path: String, tx: &mut Tx) {
    let (within, last) = path.rsplit_once('/').unwrap_or(("", &path));
    // Rune writes a key like this in a path when it has a slash, such as the name of a file.
    let key = last.strip_prefix("#!").map(|key| key.replace("%2F", "/").replace("%25", "%"));
    tx.focus_in_path(within, key.unwrap_or_else(|| last.to_owned()), false);
    s.approvals.given_back = Some((session, path));
}

/// Notes where somebody types or reads, and whether they went from there to a card.
fn follow(s: &mut App, tx: &mut Tx) {
    if let Some((session, path)) = s.approvals.given_back.take()
        && tx.focused_path() != Some(&*path)
    {
        to_text_box(s, &session, tx);
    }
    let Some(path) = tx.focused_path() else {
        // A button that was pressed is gone, or they clicked where nothing takes the keyboard.
        s.approvals.typed.take_if(|typed| !typed.answers);
        return;
    };
    let foot = s.chats().iter().map(|chat| crate::view::foot_key(chat)).find(|foot| tx.focus_within(foot));
    let is_place = is_place(path, tx);
    let typed = &mut s.approvals.typed;
    if ::approvals::is_card(path) {
        // The text box that the card stands for is no other place.
        typed.take_if(|typed| typed.path.split('/').any(|part| Some(part) == foot.as_deref()));
        typed.iter_mut().for_each(|typed| typed.answers = true);
    } else {
        *typed = is_place.then(|| Typed { path: path.to_owned(), answers: false });
    }
}

/// Gives the keyboard to what waits in the chat of `session`, if something does. It goes to the card and not to a button, so
/// that a key that was meant for the text box presses nothing.
pub fn focus(s: &mut App, session: &str, tx: &mut Tx) -> bool {
    let card = approvals::card(s, session, s.directory_of(session).unwrap_or_default());
    if let Some(card) = &card {
        s.text_box.state.draft_mut(session).into_iter().for_each(|draft| draft.edit.focused = false);
        // The same request can stand in both chats.
        tx.focus_in(crate::view::foot_key(session), card.clone(), false);
    }
    card.is_some()
}

pub fn hear_tracker(s: &mut App, update: &tracker::Update, tx: &mut Tx) {
    ::approvals::hear_tracker(s, update, tx);
}

pub fn shows_itself(s: &App, update: &Update) -> bool {
    ::approvals::shows_itself(s, update)
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    ::approvals::hear(s, update, tx);
}

pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    ::approvals::key(s, ev, tx)
}

/// Whether something stands in the text box's place in `session`.
pub fn waits(s: &App, session: &str) -> bool {
    approvals::card(s, session, s.directory_of(session).unwrap_or_default()).is_some()
}

/// The request to answer first in `session`.
pub fn first<'a>(s: &'a App, session: &str) -> Option<&'a Request> {
    approvals::waiting(s, session, s.directory_of(session).unwrap_or_default()).first().copied()
}

/// What waits in `session`, in the place of its text box.
pub fn request(s: &App, session: &str) -> Option<El> {
    approvals::view(s, session, s.directory_of(session).unwrap_or_default())
}

/// What to say when a question waits whose every field is of a kind OpenCode's client leaves out, such as a link to open.
pub fn trouble(s: &App, session: &str) -> Option<String> {
    let empty = |request: &&Request| matches!(&request.ask, Ask::Questions(Questions { questions, .. }) if questions.is_empty());
    let waits = approvals::waiting(s, session, s.directory_of(session).unwrap_or_default());
    let words = "An agent asks for something this app can't show, and waits. Answer it in OpenCode's own app.";
    // One that a duel holds back comes by itself, and that app would name the model.
    let held = |request: &&Request| types::blind::held(request).is_some();
    waits.iter().any(|request| empty(request) && !held(request)).then(|| words.to_owned())
}

#[cfg(test)]
mod tests {
    use opencode::testing::{approval, session};
    use rune::{AppSpec, Env, Runtime};

    use super::*;
    use crate::app::Page;
    use crate::kept::Kept;
    use crate::launch::{Conversation, Launch};

    const ROOT: &str = "ses_root";
    const CARD: &str = "request-per_ses_root";

    /// The window, drawn as [`crate::view::view`] has it, on a conversation that exists.
    fn window() -> Runtime<App> {
        let (agents, _) = opencode::testing::opencode();
        let conversation = Conversation::Open(ROOT.into());
        let kept = Kept::read(crate::kept::tests::nowhere()).unwrap();
        let mut app = App::new(Launch {
            agents,
            tracker: Box::new(::tracker::Nowhere::default()),
            directory: "/work".into(),
            conversation,
            start: false,
            by_chance: false,
            kept,
        });
        app.attach(std::sync::Arc::new(|| {}));
        app.agents.hear_info(session(ROOT, None, "/work", 1));
        let size = (1000.0, 700.0);
        let spec = AppSpec {
            fonts: look::FONTS,
            families: look::FAMILIES,
            ..AppSpec::new("test", size, || unreachable!("the state is made here"), crate::view::view)
        };
        let mut drawn = spec.with_state(app).headless_runtime(size, Env::new(true, 1.0));
        drawn.window_focus(true);
        frame(&mut drawn);
        drawn
    }

    fn frame(drawn: &mut Runtime<App>) {
        for _ in 0..3 {
            let now = drawn.state.frame.0 + 0.1;
            drawn.update(|s, tx| {
                s.poll(now, tx);
            });
            drawn.frame(0.1);
        }
    }

    fn event(drawn: &mut Runtime<App>, ty: &str, mut data: serde_json::Value) {
        data["sessionID"] = ROOT.into();
        drawn.state.agents.hear_event(ty, &data);
        frame(drawn);
    }

    fn press(drawn: &mut Runtime<App>, key: Key) {
        let key = KeyEvent { key, mods: rune::Mods::default() };
        drawn.key(key.clone());
        drawn.key_up(key);
        frame(drawn);
    }

    #[test]
    fn an_approval_stands_in_the_text_boxs_place_and_gets_the_keyboard() {
        let mut drawn = window();
        assert!(drawn.find("prompt").is_some() && drawn.find(CARD).is_none());
        press(&mut drawn, Key::Text("Hel".into()));
        event(&mut drawn, "permission.asked", approval(ROOT));
        assert!(drawn.find("prompt").is_none() && drawn.find(CARD).is_some());
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        // What was meant for the text box goes there, and presses no button.
        [Key::Text("lo".into()), Key::Text(" ".into()), Key::Enter].into_iter().for_each(|key| press(&mut drawn, key));
        assert_eq!(drawn.state.writing().edit.text, "Hello ");
        assert!(!drawn.state.store.answering("per_ses_root"));
        event(&mut drawn, "permission.replied", serde_json::json!({"requestID": "per_ses_root"}));
        assert!(drawn.find("prompt").is_some() && drawn.find(CARD).is_none());
        press(&mut drawn, Key::Text("you".into()));
        assert_eq!(drawn.state.writing().edit.text, "Hello you");
        // From the card, Tab goes to its first button.
        event(
            &mut drawn,
            "permission.asked",
            serde_json::json!({"id": "per_next", "sessionID": ROOT,
            "action": "shell", "resources": ["ls"]}),
        );
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        press(&mut drawn, Key::Tab);
        press(&mut drawn, Key::Text(" ".into()));
        assert!(drawn.state.store.answering("per_next"));
    }

    /// Goes to "Allow once" of the request `id` with Tab.
    fn tab_to_allow(drawn: &mut Runtime<App>, id: &str) {
        let button = format!("once-{id}");
        for _ in 0..12 {
            if drawn.presented_focus_key() == Some(&*button) {
                return;
            }
            press(drawn, Key::Tab);
        }
        panic!("Tab doesn't lead to {button}, but to {:?}", drawn.presented_focus_key());
    }

    fn hold_enter(drawn: &mut Runtime<App>, times: usize) {
        for _ in 0..times {
            drawn.repeat_key(KeyEvent { key: Key::Enter, mods: rune::Mods::default() });
            frame(drawn);
        }
    }

    #[test]
    fn enter_presses_the_allow_button_that_somebody_went_to() {
        let mut drawn = window();
        event(&mut drawn, "permission.asked", approval(ROOT));
        tab_to_allow(&mut drawn, "per_ses_root");
        press(&mut drawn, Key::Enter);
        assert!(!drawn.state.store.answering("per_ses_root"), "nobody could read it yet");
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        press(&mut drawn, Key::Enter);
        assert!(drawn.state.store.answering("per_ses_root"));
    }

    #[test]
    fn an_enter_for_something_else_answers_no_request() {
        // It sends a message and is still held when the request comes.
        let mut drawn = window();
        press(&mut drawn, Key::Text("Go.".into()));
        drawn.key(KeyEvent { key: Key::Enter, mods: rune::Mods::default() });
        frame(&mut drawn);
        assert!(drawn.state.writing().edit.text.is_empty(), "it was sent");
        event(&mut drawn, "permission.asked", approval(ROOT));
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        hold_enter(&mut drawn, 5);
        assert!(!drawn.state.store.answering("per_ses_root"));
        // Also when the keyboard is on the button by now.
        drawn.update(|_, tx| tx.focus("once-per_ses_root", true));
        frame(&mut drawn);
        hold_enter(&mut drawn, 5);
        assert!(!drawn.state.store.answering("per_ses_root"));
    }

    #[test]
    fn an_enter_that_is_held_answers_one_request_and_not_the_next() {
        let mut drawn = window();
        event(&mut drawn, "permission.asked", approval(ROOT));
        let next = serde_json::json!({"id": "per_next", "action": "shell", "resources": ["ls"]});
        event(&mut drawn, "permission.asked", next);
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        tab_to_allow(&mut drawn, "per_ses_root");
        drawn.key(KeyEvent { key: Key::Enter, mods: rune::Mods::default() });
        frame(&mut drawn);
        assert!(drawn.state.store.answering("per_ses_root"));
        drawn.update(|s, tx| {
            let over = Update::Answered("per_ses_root".into());
            s.store.apply(over.clone());
            hear(s, &over, tx);
        });
        frame(&mut drawn);
        assert!(drawn.find("once-per_next").is_some(), "the next one stands there");
        hold_enter(&mut drawn, 3);
        press(&mut drawn, Key::Enter);
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        hold_enter(&mut drawn, 3);
        assert!(!drawn.state.store.answering("per_next"));
    }

    #[test]
    fn enter_answers_a_question_only_on_the_button_that_somebody_went_to() {
        let mut drawn = window();
        press(&mut drawn, Key::Text("Go.".into()));
        drawn.key(KeyEvent { key: Key::Enter, mods: rune::Mods::default() });
        frame(&mut drawn);
        let options = serde_json::json!([{"value": "top", "label": "Top", "description": ""},
            {"value": "door", "label": "Door", "description": ""}]);
        let field = serde_json::json!({"key": "k", "type": "multiselect", "title": "Place", "description": "Where?",
            "options": options, "minItems": 1});
        event(&mut drawn, "form.created", serde_json::json!({"id": "frm_1", "fields": [field]}));
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        // It is still held, wherever the keyboard goes meanwhile.
        for key in ["pick-frm_1-k-top", "send-frm_1", "dismiss-frm_1"] {
            drawn.update(move |_, tx| tx.focus(key, true));
            frame(&mut drawn);
            hold_enter(&mut drawn, 3);
        }
        assert!(!drawn.state.store.answering("frm_1"));
        drawn.key_up(KeyEvent { key: Key::Enter, mods: rune::Mods::default() });
        let go = |drawn: &mut Runtime<App>, key: &'static str| {
            drawn.update(move |_, tx| tx.focus(key, true));
            frame(drawn);
            assert_eq!(drawn.presented_focus_key(), Some(key));
            press(drawn, Key::Enter);
        };
        go(&mut drawn, "pick-frm_1-k-top");
        assert!(!drawn.state.store.answering("frm_1"), "it is only picked");
        go(&mut drawn, "send-frm_1");
        assert!(drawn.state.store.answering("frm_1"));
    }

    #[test]
    fn a_click_counts_only_in_a_window_that_has_been_in_front_for_a_while() {
        let mut drawn = window();
        event(&mut drawn, "permission.asked", approval(ROOT));
        let click = |drawn: &mut Runtime<App>| {
            let (x, y) = drawn.find("once-per_ses_root").unwrap();
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            frame(drawn);
            drawn.state.store.answering("per_ses_root")
        };
        // It stood there for long, and the person comes back to the window, which the system tells the app.
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        drawn.window_focus(false);
        drawn.state.focused = false;
        frame(&mut drawn);
        drawn.window_focus(true);
        drawn.state.focused = true;
        frame(&mut drawn);
        assert!(!click(&mut drawn), "it only brought the window to the front");
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        assert!(click(&mut drawn), "it is the first click since then, but the card could be read before");
    }

    #[test]
    fn an_approval_that_came_behind_another_page_has_to_be_read_when_the_person_is_back() {
        let mut drawn = window();
        drawn.state.page = Page::Setup;
        frame(&mut drawn);
        event(&mut drawn, "permission.asked", approval(ROOT));
        assert!(drawn.find(CARD).is_none(), "it isn't on this page");
        [Key::Tab, Key::Text(" ".into()), Key::Enter].into_iter().for_each(|key| press(&mut drawn, key));
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        drawn.state.page = Page::Talk;
        frame(&mut drawn);
        let click = |drawn: &mut Runtime<App>| {
            let (x, y) = drawn.find("once-per_ses_root").expect("the card is here");
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            frame(drawn);
            drawn.state.store.answering("per_ses_root")
        };
        assert!(!click(&mut drawn), "nobody could read it yet");
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        assert!(click(&mut drawn));
    }

    /// A double click beside the dialog closes it, and must not answer what was under it.
    #[test]
    fn a_click_right_after_a_dialog_was_closed_does_not_count() {
        let mut drawn = window();
        drawn.state.focused = true;
        event(&mut drawn, "permission.asked", approval(ROOT));
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        let item = types::Item::Asked { request: "per_ses_root".into(), path: "a.md".into() };
        drawn.update(|s, tx| super::super::display::show(s, item, host::Beside::Over, tx));
        frame(&mut drawn);
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        let click = |drawn: &mut Runtime<App>| {
            let (x, y) = drawn.find("once-per_ses_root").expect("the card is under it");
            drawn.pointer_down(x, y);
            drawn.pointer_up(x, y);
            frame(drawn);
            drawn.state.store.answering("per_ses_root")
        };
        assert!(!click(&mut drawn), "the dialog is over it");
        drawn.update(|s, tx| {
            super::super::display::key(s, &KeyEvent { key: Key::Escape, mods: rune::Mods::default() }, tx);
        });
        drawn.frame(0.1);
        assert!(!drawn.state.display.state.has_dialog());
        assert!(!click(&mut drawn), "the card has only just come back");
        drawn.state.approvals.state.shown_for(approvals::TOO_SOON);
        assert!(click(&mut drawn));
    }
}
