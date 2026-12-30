//! Somebody who writes, while agents ask, conversations are deleted and the window changes its size. Every letter is another
//! one, so it is always known where each of them has to be. `dev/README.md` lists the rules, and what they leave out.

use std::cell::RefCell;

use opencode::testing::Incoming;

use super::*;

mod key;
mod set_up;

const LONG: usize = 120;
/// How the key of the field begins in which somebody renames a conversation.
const NAME: &str = "rename-";
/// Two sides of the display need so much width.
const TWO_SIDES: f32 = 2.0 * look::size::BESIDE + look::size::LINE;
/// How many letters one step can have.
const WORD: usize = 5;

/// Where a letter is.
#[derive(Clone, Debug, PartialEq)]
enum At {
    /// It wasn't sent from the conversation, or not received.
    Draft(String),
    /// In another field, by its key.
    Field(String),
    /// Of a key for a service. It goes to the server once, as the key, and is nowhere else.
    Key,
    /// Of a token, on the page "Set up". The same goes for it.
    Token,
    /// The server has the message of this conversation, and no agent has read it.
    Unread(String),
    /// An agent has the message, or the answer.
    Received,
    /// Typed after the field went away under whoever typed. It has to be in the message of the chat that got the keyboard, or
    /// nowhere when that field was on the display.
    Adrift,
    /// For a program in a terminal. No message ever has it, whatever happens to the terminal.
    Terminal,
    /// It went with its field, or was told. No message has it.
    Gone,
}

impl At {
    fn is_secret(&self) -> bool {
        matches!(self, At::Key | At::Token)
    }
}

/// A message, from Enter until the server has it.
struct Going {
    session: String,
    id: String,
    text: String,
}

/// A request that waits.
struct Waits {
    id: String,
    session: String,
    asks: bool,
}

struct Writer {
    used: Used,
    /// The next letter, as a number.
    next: u32,
    letters: BTreeMap<char, At>,
    /// The field that somebody types in, as they see it.
    writes: Option<At>,
    /// Rune's path of the last field that they wrote in and that isn't on a card.
    before: Option<String>,
    /// They went to a card, typed nothing there yet, and wrote elsewhere before. The cursor may still go back there.
    looks: bool,
    /// The conversation whose text box went away under them last. What they typed before the next picture can still get there.
    left: Option<String>,
    /// Where they were when what they typed in on the display went away, as Rune's path.
    on_display: Option<String>,
    /// They typed something since they saw where the cursor is.
    wrote: bool,
    going: Vec<Going>,
    /// Those that the server has and no agent has read.
    unread: Vec<Going>,
    requests: Vec<Waits>,
    /// The cards that could be read for long enough.
    old: Vec<String>,
    /// The request whose button was clicked, when that counts.
    means: Option<String>,
    /// Enter was pressed in the text box of this conversation.
    sends: Option<String>,
    accounts: key::Accounts,
    set_up: set_up::SetUp,
    did: Did,
}

/// How often something happened. A rule about what never happens proves nothing.
#[derive(Default)]
struct Did {
    letters: usize,
    under_a_card: usize,
    sent: usize,
    refused: usize,
    answered: usize,
    too_soon: usize,
    deleted: usize,
    adrift: usize,
    gone: usize,
    of_a_key: usize,
    keys: usize,
    set_up: usize,
}

#[test]
#[ignore = "a window doesn't do the same twice, so this could fail for a change that has nothing to do with it: dev/README.md"]
fn what_somebody_types_ends_up_where_they_typed_it() {
    if !apart("app::random::rules::what_somebody_types_ends_up_where_they_typed_it") {
        return;
    }
    let work = |nth| {
        let (mut windows, mut broken, mut all) = (0, 0, Did::default());
        for seed in numbers(WINDOWS, nth, side_by_side()) {
            windows += 1;
            // The others go on, so that a long run finds more than one thing. What is wrong was told by then.
            let Ok(did) = std::panic::catch_unwind(|| write_in_a_window(seed)) else {
                broken += 1;
                continue;
            };
            all.letters += did.letters;
            all.under_a_card += did.under_a_card;
            all.sent += did.sent;
            all.refused += did.refused;
            all.answered += did.answered;
            all.too_soon += did.too_soon;
            all.deleted += did.deleted;
            all.adrift += did.adrift;
            all.gone += did.gone;
            all.of_a_key += did.of_a_key;
            all.keys += did.keys;
            all.set_up += did.set_up;
        }
        let Did {
            letters,
            under_a_card,
            sent,
            refused,
            answered,
            too_soon,
            deleted,
            adrift,
            gone,
            of_a_key,
            keys,
            set_up,
        } = all;
        println!(
            "{windows} windows were used, {broken} broke a rule: {letters} letters, {under_a_card} of them under a card, {sent} messages sent, \
             {refused} refused, {answered} answers, {too_soon} clicks that came too soon, {deleted} conversations deleted, {adrift} letters after their field was gone, {gone} buttons that went, \
             {of_a_key} letters of keys, {keys} keys handed over, {set_up} times what Set up needs"
        );
        (
            broken,
            [letters, under_a_card, sent, refused, answered, too_soon, deleted, adrift, gone, of_a_key, keys, set_up],
        )
    };
    let did: Vec<(usize, [usize; 12])> = std::thread::scope(|threads| {
        let all: Vec<_> = (0..side_by_side()).map(|nth| threads.spawn(move || work(nth))).collect();
        all.into_iter().map(|one| one.join().expect("it catches what goes wrong")).collect()
    });
    assert_eq!(did.iter().map(|(broken, _)| broken).sum::<usize>(), 0, "windows broke a rule");
    let never = (0..12).filter(|which| did.iter().all(|(_, did)| did[*which] == 0)).count();
    assert_eq!(never, 0, "something never happened, so nothing was found out about it");
}

fn write_in_a_window(seed: u64) -> Did {
    let home = std::env::temp_dir().join(format!("writes-{}-{seed}", std::process::id()));
    let mut writer = Writer {
        used: Used::new(seed, &home),
        next: 0,
        letters: BTreeMap::new(),
        writes: Some(At::Draft("ses_a".into())),
        before: None,
        looks: false,
        left: None,
        on_display: None,
        wrote: false,
        going: Vec::new(),
        unread: Vec::new(),
        requests: Vec::new(),
        old: Vec::new(),
        means: None,
        sends: None,
        accounts: Default::default(),
        set_up: Default::default(),
        did: Did::default(),
    };
    writer.used.drawn.state.setting_up.instead = Some(set_up::program(&home));
    // The order of news, keys and what is drawn has to be the one of the window: `frame` does all three.
    writer.used.drawn.poll = Some(poll);
    NEWS.take();
    writer.settle();
    writer.writes = writer.sees_the_cursor();
    for _ in 0..LONG {
        writer.step();
    }
    writer.presses_a_button_that_goes();
    writer.looks_for_the_key_in(&home);
    let did = std::mem::take(&mut writer.did);
    drop(writer);
    std::fs::remove_dir_all(home).unwrap();
    did
}

enum News {
    Server(Box<Update>),
    /// From the program behind the page "Set up".
    SetUp(setup::Tell),
}

thread_local! {
    /// What the server says next, besides what goes through the adapter.
    static NEWS: RefCell<Vec<News>> = const { RefCell::new(Vec::new()) };
}

/// Hears the news as a window does: before the keys that came since the last picture, and with a picture after that.
fn poll(app: &mut App, now: f64, tx: &mut Tx) -> bool {
    let news = NEWS.take();
    let has_news = !news.is_empty();
    for news in news {
        match news {
            News::Server(update) => {
                app.store.apply((*update).clone());
                app.hear(&update, tx);
            }
            // Nobody listens to that program once the page is closed, unless a step goes on.
            News::SetUp(tell) if app.page == Page::SetUp || setup::SetupHost::setup(app).is_busy() => {
                setup::hear(app, tell)
            }
            News::SetUp(_) => {}
        }
    }
    App::poll(app, now, tx) || has_news
}

/// The screen of the terminal of `session`.
fn terminal(session: &str) -> String {
    format!("terminal-pty_{session}")
}

/// The request that a card or something on it is about.
fn button(id: &str) -> String {
    format!("once-{id}")
}

impl Writer {
    fn app(&self) -> &App {
        &self.used.drawn.state
    }

    fn say(&self, what: String) {
        self.used.log.say(what);
    }

    /// The letters that were typed after their field was gone stand in one message, whole and in order. From now on they
    /// belong to that: whoever looks up sees them there.
    fn find_what_went_adrift(&mut self) {
        let adrift: String =
            self.letters.iter().filter(|(_, at)| **at == At::Adrift).map(|(letter, _)| letter).collect();
        if adrift.is_empty() {
            return;
        }
        let only = |text: &str| text.chars().filter(|letter| adrift.contains(*letter)).collect::<String>();
        let drafts = self.app().text_box.state.drafts().map(|draft| (&draft.session, only(&draft.unarrived_text())));
        let found: Vec<(String, String)> = drafts
            .filter(|(_, letters)| !letters.is_empty())
            .map(|(draft, letters)| (draft.clone(), letters))
            .collect();
        if self.went_from_the_display() {
            // Those that came while it still showed stay in the message that they were typed in.
            let stays = found.first().map(|(_, letters)| letters.clone()).unwrap_or_default();
            let holds = found.is_empty()
                || matches!(&found[..], [(session, _)] if self.left.as_ref() == Some(session))
                    && adrift.starts_with(&stays);
            self.rule(holds, || format!("{adrift} was typed for what was on the display, and is in {found:?}"));
            for (letter, at) in self.letters.iter_mut().filter(|(_, at)| **at == At::Adrift) {
                let to = found.first().filter(|_| stays.contains(*letter));
                *at = to.map_or(At::Gone, |(session, _)| At::Draft(session.clone()));
            }
            self.did.adrift += adrift.chars().count();
            return;
        }
        // The same question can stand on the display of the conversation that is open now, and they go on in their answer.
        if let Some(At::Field(key)) = self.keyboard()
            && key.starts_with("own-")
            && self.value(&key).is_some_and(|value| only(&value) == adrift)
            && found.is_empty()
        {
            let to = At::Field(key);
            return self.letters.values_mut().filter(|at| **at == At::Adrift).for_each(|at| *at = to.clone());
        }
        // The first of them came while that field still showed, and stay in the message that they were typed in.
        if let Some(stays) = found.iter().position(|(session, _)| self.left.as_ref() == Some(session))
            && let [_, _] = &found[..]
            && format!("{}{}", found[stays].1, found[1 - stays].1) == adrift
        {
            for (session, letters) in &found {
                self.puts(letters, At::Draft(session.clone()));
            }
            self.did.adrift += adrift.chars().count();
            return;
        }
        // A thread can have no text box, and then there is no message that they could go to.
        let nowhere = found.is_empty() && !self.app().writes_in(self.app().here());
        self.rule(nowhere || matches!(&found[..], [(_, letters)] if *letters == adrift), || {
            format!("{adrift} was typed after the field was gone, and is in {found:?}")
        });
        let to = found.first().map_or(At::Gone, |(session, _)| At::Draft(session.clone()));
        self.letters.values_mut().filter(|at| **at == At::Adrift).for_each(|at| *at = to.clone());
        self.did.adrift += adrift.chars().count();
    }

    /// Whether they were on the display, and what they were in there is gone. A chat that is still there has another place for what
    /// they type.
    fn went_from_the_display(&self) -> bool {
        let Some(path) = &self.on_display else { return false };
        let is_there = |chat: &String| {
            path.split('/').any(|part| part == crate::view::beside_key(chat))
                && self.app().text_box.state.draft(chat).is_some()
        };
        !self.app().chats().iter().any(is_there)
    }

    /// Ends this window unless `holds`. What it did last is told with it.
    fn rule(&self, holds: bool, broken: impl FnOnce() -> String) {
        if !holds {
            let broken = broken();
            self.say(format!("BROKEN: {broken}"));
            panic!("{broken}");
        }
    }

    fn hears(&mut self, update: Update) {
        self.say(format!("hears {}", format!("{update:?}").chars().take(140).collect::<String>()));
        NEWS.with_borrow_mut(|news| news.push(News::Server(update.into())));
    }

    /// Something happens elsewhere. The window hears of it before the next frame.
    fn event(&mut self, session: &str, ty: &str, mut data: Value) {
        data["sessionID"] = session.into();
        self.say(format!("the server says {ty} {data}"));
        self.used.drawn.state.agents.hear_event(ty, &data);
    }

    fn step(&mut self) {
        if self.looks || matches!(self.writes, Some(At::Adrift)) {
            // By now they see that their field is gone, and where the cursor is.
            self.writes = self.sees_the_cursor();
        }
        if self.looks_up_from_the_key() {
            self.writes = self.sees_the_cursor();
        }
        if self.waits_for_set_up() {
            self.writes = None;
        }
        let types = self.used.dice.one_in(2);
        // Before the letters, between them, or after them. What comes from outside doesn't wait for a frame.
        let news = self.used.dice.one_in(2);
        if types {
            let count = 1 + self.used.dice.upto(WORD);
            let at = self.used.dice.upto(count + 1);
            for nth in 0..count {
                if news && nth == at {
                    self.news();
                }
                self.types_a_letter();
                // An Enter for what they were writing sends nothing where the letters went.
                if self.writes == Some(At::Adrift) && self.used.dice.one_in(3) {
                    // What went away was still drawn before this, and an Enter in it means it.
                    self.frame();
                    self.say("presses Enter".into());
                    self.key(Key::Enter, Mods::NONE);
                }
                if self.used.dice.one_in(3) {
                    self.frame();
                }
            }
            if news && at == count {
                self.news();
            }
        } else {
            if news {
                self.news();
            }
            self.does();
        }
        self.settle();
    }

    /// No longer than this: in a longer one, a window that isn't on screen polls and draws several times, which a real one
    /// doesn't, and a letter meets a later state than it would there.
    fn frame(&mut self) {
        self.used.drawn.frame(1.0 / 60.0);
    }

    fn settle(&mut self) {
        (0..15).for_each(|_| self.frame());
        self.look_at_what_was_asked();
        (0..12).for_each(|_| self.frame());
        self.old.retain(|id| self.used.drawn.find(&format!("request-{id}")).is_some());
        if ::projects::is_open(self.app()) {
            // It lies over the cards.
            self.old.clear();
        }
        self.find_what_went_adrift();
        self.check();
        self.check_set_up();
    }

    // What the person does

    fn key(&mut self, key: Key, mods: Mods) {
        let event = KeyEvent { key, mods };
        self.used.drawn.key(event.clone());
        self.used.drawn.key_up(event);
    }

    fn types_a_letter(&mut self) {
        // Whoever types nowhere types nothing.
        let Some(at) = self.writes.clone() else { return };
        if self.used.dice.one_in(4) {
            self.say(format!("types a space in {at:?}"));
            if at == At::Key {
                self.types_for_the_key(" ");
            }
            self.types_on_set_up(&at, " ");
            return self.key(Key::Text(" ".into()), Mods::NONE);
        }
        // Letters that a font has, and none that is put together with the one before.
        let letters = ('\u{100}'..='\u{24f}').chain('\u{400}'..='\u{481}').chain('\u{48a}'..='\u{52f}');
        let Some(letter) = letters.clone().nth(self.next as usize) else { return };
        self.next += 1;
        self.did.letters += 1;
        if self.focus().is_some_and(|path| path.contains("/request-")) {
            self.did.under_a_card += 1;
        }
        self.say(format!("types {letter} in {at:?}, with the keyboard in {:?}", self.focus()));
        if at == At::Key {
            self.did.of_a_key += 1;
            self.types_for_the_key(&letter.to_string());
        }
        self.types_on_set_up(&at, &letter.to_string());
        self.letters.insert(letter, at);
        self.wrote = true;
        if let Some(path) = self.focus().filter(|path| path.contains("/waits-in-")) {
            // Whoever writes over a card is there, and comes back to it.
            self.before = Some(path);
        }
        self.key(Key::Text(letter.to_string()), Mods::NONE);
        if std::mem::take(&mut self.looks) {
            self.frame();
        }
    }

    fn does(&mut self) {
        if self.on_the_accounts() {
            return self.does_on_the_accounts();
        }
        if self.is_on_set_up() {
            return self.does_on_set_up();
        }
        match self.used.dice.upto(15) {
            0..=2 => self.sends(),
            3..=5 => self.goes_to_a_field(),
            // What lies behind the search can't be clicked.
            6 if !::projects::is_open(self.app()) => {
                let sessions: Vec<String> =
                    self.app().text_box.state.drafts().map(|draft| draft.session.clone()).collect();
                let all: Vec<String> = SESSIONS.map(str::to_owned).into_iter().chain(sessions).collect();
                let session = self.used.dice.of(&all);
                if self.app().store.session(&session).is_none() && self.app().directory_of(&session).is_none() {
                    return;
                }
                // They see what the last news changed first: words for a thread can go on in another chat once it is open.
                self.frame();
                self.say(format!("opens {session}"));
                self.used.drawn.update(|app, tx| app.open(&session, tx));
                self.finds_the_keyboard();
            }
            7 => {
                self.say("searches".into());
                self.key(Key::Command('k'), Mods { ctrl: true, ..Mods::NONE });
                self.finds_the_keyboard();
            }
            8 if ::projects::is_open(self.app()) => {
                self.say("closes the search".into());
                self.key(Key::Escape, Mods::NONE);
                self.finds_the_keyboard();
            }
            9 | 10 if !::projects::is_open(self.app()) => self.opens_the_accounts(),
            11 if !::projects::is_open(self.app()) => self.opens_set_up(),
            12 => self.presses_a_key_of_the_window(),
            _ => self.answers(),
        }
    }

    /// One of those that VS Code has too. No letter gets lost by it, wherever it leads.
    fn presses_a_key_of_the_window(&mut self) {
        let keys = [('g', true), ('e', true), ('b', true), ('p', true), ('p', false), ('b', false), ('w', false)];
        let (letter, shift) = self.used.dice.of(&keys);
        self.say(format!("presses Ctrl and {letter}, with Shift: {shift}"));
        self.key(Key::Command(letter), Mods { ctrl: true, cmd: true, shift, ..Mods::NONE });
        self.finds_the_keyboard();
    }

    /// They look where the cursor is before they go on.
    fn finds_the_keyboard(&mut self) {
        self.writes = None;
        self.settle();
        self.writes = self.sees_the_cursor();
        // What was typed into a search or an address is gone with it. An answer stays on its card.
        let left = |at: &At| matches!(at, At::Field(key) if !key.starts_with("own-"));
        self.letters.values_mut().filter(|at| left(at)).for_each(|at| *at = At::Gone);
        self.say(format!("sees the cursor in {:?}, {:?}", self.writes, self.focus()));
    }

    fn sends(&mut self) {
        let Some(At::Draft(session)) = self.writes.clone() else { return };
        self.say(format!("presses Enter in {session}"));
        if self.app().store.family.parent(&session).is_some() {
            // A thread that has its answer needs no text box.
            self.writes = None;
        }
        self.sends = Some(session);
        self.key(Key::Enter, Mods::NONE);
    }

    fn goes_to_a_field(&mut self) {
        let drafts = self.app().text_box.state.drafts();
        let boxes = drafts.map(|draft| format!("text-box-{}/prompt", draft.session));
        let own = self.requests.iter().map(|waits| format!("own-{}-k", waits.id));
        let terminals = SESSIONS.map(terminal);
        let mut fields: Vec<String> = boxes.chain(own).chain(["display-address".to_owned()]).chain(terminals).collect();
        // A double click makes a field of its name.
        let channels = SESSIONS.map(|session| format!("channel-{session}"));
        fields.extend(channels.clone());
        // Without room for them they are behind a button.
        fields.push("show-channels".into());
        fields.retain(|key| self.used.drawn.find(key).is_some());
        if fields.is_empty() {
            return;
        }
        let mut field = self.used.dice.of(&fields);
        if field == "show-channels" {
            // Whoever opens the list writes nowhere for now.
            self.writes = None;
            host::click(&mut self.used.drawn, &field);
            self.settle();
            let shown: Vec<String> = channels.into_iter().filter(|key| self.used.drawn.find(key).is_some()).collect();
            if shown.is_empty() {
                return self.finds_the_keyboard();
            }
            field = self.used.dice.of(&shown);
        }
        self.say(format!("clicks into {field}"));
        let (x, y) = self.used.drawn.find(&field).expect("it was just found");
        host::click(&mut self.used.drawn, &field);
        // Something else can be over it now. When the folded list closed, the second click belongs to the first.
        let is_there = self.used.drawn.find(&field).is_some() && !::projects::is_open(self.app());
        if field.starts_with("channel-") && (is_there || self.used.drawn.find("second-click").is_some()) {
            self.frame();
            self.used.drawn.pointer_down(x, y);
            self.used.drawn.pointer_up(x, y);
            self.frame();
        }
        self.finds_the_keyboard();
    }

    fn answers(&mut self) {
        // Time passes only when everything on screen was drawn.
        if self.used.dice.one_in(2) {
            self.settle();
            let time = self.used.dice.of(&[0, 200, 499, 500, 3000]);
            self.say(format!("{time} ms pass"));
            self.used.drawn.state.approvals.state.shown_for(std::time::Duration::from_millis(time));
            self.old.clear();
            if time >= 500 && !::projects::is_open(self.app()) {
                let ids = self.requests.iter().map(|waits| waits.id.clone());
                self.old = ids.filter(|id| self.used.drawn.find(&format!("request-{id}")).is_some()).collect();
            }
        }
        let buttons = self.requests.iter().map(|waits| {
            let key = if waits.asks { format!("send-{}", waits.id) } else { button(&waits.id) };
            (waits.id.clone(), key)
        });
        let mut buttons: Vec<(String, String)> = buttons.collect();
        buttons.retain(|(_, key)| self.used.drawn.find(key).is_some());
        if buttons.is_empty() || ::projects::is_open(self.app()) {
            return;
        }
        let (id, key) = self.used.dice.of(&buttons);
        let old = self.old.contains(&id);
        self.say(format!("clicks on {key}, which could be read: {old}"));
        if old {
            self.means = Some(id.clone())
        } else {
            self.did.too_soon += 1
        }
        // Whoever is on a card and typed nothing has no place there to come back to.
        let on_a_card = self.focus().is_some_and(|path| path.contains("/waits-in-"));
        let no_place = on_a_card && !self.wrote;
        let mut before = self.writes.take().filter(|_| !no_place);
        // A click elsewhere ends that, and keeps the name.
        if let Some(name) = before.take_if(|at| matches!(at, At::Field(key) if key.starts_with(NAME))) {
            self.letters.values_mut().filter(|at| **at == name).for_each(|at| *at = At::Gone);
        }
        host::click(&mut self.used.drawn, &key);
        self.settle();
        self.means = None;
        if self.requests.iter().any(|waits| waits.id == id) {
            // It still waits, so they see where the cursor is now.
            self.writes = self.sees_the_cursor();
        } else {
            // Whoever answered goes on where they were, unless that was the answer, or the next card is there.
            let gone =
                matches!(&before, Some(At::Field(key)) if key.contains(&id)) || matches!(before, Some(At::Adrift));
            let next = self.focus().is_some_and(|path| path.contains("/request-"));
            self.writes = if gone || next { self.sees_the_cursor() } else { before.or_else(|| self.sees_the_cursor()) };
        }
        self.say(format!("goes on in {:?}, {:?}", self.writes, self.focus()));
    }

    /// Rune's path of what has the keyboard.
    fn focus(&self) -> Option<String> {
        let mut elements = self.used.drawn.elements().into_iter();
        elements.find(|element| element.focused && !element.exiting).map(|element| element.path)
    }

    /// The field that has the keyboard. While it is on a card, what is typed goes on in the draft that it stands for.
    fn keyboard(&self) -> Option<At> {
        let path = self.focus()?;
        let part = |name: &str| path.split('/').find(|part| part.starts_with(name)).map(str::to_owned);
        if let Some(field) = part("own-").or_else(|| part(NAME)) {
            return Some(At::Field(field));
        }
        if part("service-key").is_some() {
            return Some(At::Key);
        }
        if part("setup-github_token-token").is_some() {
            return Some(At::Token);
        }
        if part("terminal-").is_some() {
            return Some(At::Terminal);
        }
        let fields = ["finder-field", "display-address", "find-service", "setup-git-name", "setup-git-email"];
        if let Some(field) = fields.into_iter().find_map(part) {
            return Some(At::Field(field));
        }
        if let Some(session) = part("text-box-") {
            return Some(At::Draft(session["text-box-".len()..].to_owned()));
        }
        let card = path.rsplit('/').next().is_some_and(|last| last.starts_with("request-"));
        let session = part("foot-of-").filter(|_| card)?["foot-of-".len()..].to_owned();
        self.app().writes_in(&session).then_some(At::Draft(session))
    }

    /// Where they go on from here. Nowhere, when it is known that the window would take them away.
    fn sees_the_cursor(&mut self) -> Option<At> {
        let at = self.keyboard()?;
        let path = self.focus().unwrap_or_default();
        (self.looks, self.wrote) = (false, false);
        // The same chat can stand on the display and be the main one later, which is another place.
        let Some((foot, _)) = path.split_once("/waits-in-") else {
            self.before = Some(path);
            return Some(at);
        };
        let elsewhere = self.before.as_ref().is_some_and(|before| !before.starts_with(foot));
        self.looks = elsewhere;
        Some(at)
    }

    /// What stands in the field `key`, when that has the keyboard.
    fn value(&self, key: &str) -> Option<String> {
        if self.keyboard() != Some(At::Field(key.to_owned())) {
            return None;
        }
        let tree = self.used.drawn.accessibility_tree();
        let (_, node) = tree.nodes.iter().find(|(id, _)| *id == tree.focus)?;
        node.value().map(str::to_owned)
    }

    // What comes from outside

    fn news(&mut self) {
        let before = self.writes.clone();
        let path = self.focus().filter(|_| self.writes_on_the_display());
        self.something_comes();
        if before != Some(At::Adrift) && self.writes == Some(At::Adrift) {
            self.on_display = path;
        }
        if let (Some(At::Draft(session)), Some(At::Adrift)) = (before, &self.writes) {
            self.left = Some(session);
        }
    }

    fn something_comes(&mut self) {
        if self.looks {
            // They haven't begun, so they see where the cursor is after this.
            self.writes = None;
        }
        if self.waits_for_the_accounts() && self.used.dice.one_in(2) {
            // Otherwise the page would stay empty for most of the time that somebody is there.
            return self.accounts_are_told();
        }
        if self.is_on_set_up() && self.used.dice.one_in(2) {
            return self.set_up_is_told();
        }
        match self.used.dice.upto(17) {
            0..=4 => self.asks(),
            5 | 6 => self.answered_elsewhere(),
            7 => self.deletes(),
            8..=10 => self.receives(),
            11 => {
                let size = self.used.dice.of(&[(1400.0, 900.0), (1100.0, 900.0), (700.0, 800.0)]);
                self.say(format!("the window is {size:?} large"));
                self.used.drawn.set_viewport(size, 1.0);
                // A small window folds the list of channels, and the name that they write there with it.
                // Above the chat it stays.
                let in_list = |key: &str| key.starts_with(NAME) && !key.starts_with("rename-heading-");
                let named = matches!(&self.writes, Some(At::Field(key)) if in_list(key));
                if let Some(field) = self.writes.take_if(|_| named && size.0 < 1000.0) {
                    self.letters.values_mut().filter(|at| **at == field).for_each(|at| *at = At::Gone);
                    self.writes = Some(At::Adrift);
                    // Until it is drawn, a letter still goes into the name.
                    self.frame();
                }
            }
            12 => {
                let session = self.used.dice.of(&SESSIONS);
                let ty = self.used.dice.of(&["session.execution.started", "session.execution.succeeded"]);
                let writes =
                    self.writes == Some(At::Draft(session.into())) && self.app().store.family.parent(session).is_some();
                if self.app().store.session(session).is_some() {
                    self.event(session, ty, json!({}));
                }
                if writes {
                    // A thread that goes on has no text box.
                    self.writes = Some(At::Adrift);
                }
            }
            13 => self.accounts_are_told(),
            14 => self.ends_a_terminal(),
            _ => self.shows(),
        }
    }

    /// Its program ends, or the server forgets it.
    fn ends_a_terminal(&mut self) {
        let session = self.app().here().to_owned();
        self.frame();
        self.look_at_what_was_asked();
        let was = self.used.drawn.find(&terminal(&session)).is_some();
        self.hears(Update::Terminals { session, terminals: Vec::new() });
        if was && self.writes == Some(At::Terminal) {
            self.writes = Some(At::Adrift);
            // Until it is drawn, a letter still goes into it.
            self.frame();
        }
    }

    fn asks(&mut self) {
        let session = self.used.dice.of(&SESSIONS);
        if self.app().store.session(session).is_none() || self.requests.len() > 3 {
            return;
        }
        self.used.asked += 1;
        let nth = self.used.asked;
        let asks = self.used.dice.one_in(2);
        let id = if asks { format!("frm_{nth}") } else { format!("per_{nth}") };
        if asks {
            let options = json!([{"value": "top", "label": "Top", "description": ""}]);
            let field = json!({"key": "k", "type": "string", "title": "Place", "description": "Where?",
                "options": options, "custom": true});
            self.event(session, "form.created", json!({"id": id, "fields": [field]}));
        } else {
            self.event(session, "permission.asked", json!({"id": id, "action": "shell", "resources": ["ls"]}));
        }
        self.requests.push(Waits { id, session: session.into(), asks });
    }

    fn answered_elsewhere(&mut self) {
        if self.requests.is_empty() {
            return;
        }
        let nth = self.used.dice.upto(self.requests.len());
        self.is_answered(nth, false);
    }

    /// The request is over. What was written as an answer to it is taken with it when it was sent, and goes back to the
    /// conversation otherwise.
    fn is_answered(&mut self, nth: usize, here: bool) {
        let Waits { id, session, asks } = self.requests.remove(nth);
        if here {
            self.hears(Update::Answered(id.clone()));
        } else {
            let ty = if asks { "form.replied" } else { "permission.replied" };
            self.event(&session, ty, json!({"id": id, "requestID": id}));
        }
        let field = At::Field(format!("own-{id}-k"));
        // It stays in a thread that has a text box.
        let own = self.app().writes_in(&session) && self.app().text_box.state.draft(&session).is_some();
        let root = if own { session.clone() } else { self.app().store.root(&session).to_owned() };
        let has_draft = self.app().directory_of(&root).is_some();
        let to = match (here, has_draft) {
            (true, _) => At::Received,
            (false, true) => At::Draft(root.clone()),
            (false, false) => At::Gone,
        };
        self.letters.values_mut().filter(|at| **at == field).for_each(|at| *at = to.clone());
        if self.writes.as_ref() == Some(&field) {
            self.writes = Some(At::Adrift);
        }
    }

    /// Somebody deletes a conversation in another window. Its threads go with it.
    fn deletes(&mut self) {
        let session = self.used.dice.of(&SESSIONS).to_owned();
        if self.app().store.session(&session).is_none() {
            return;
        }
        if session == "ses_a" && self.app().store.session("ses_c").is_some() {
            self.is_deleted("ses_c".into());
        }
        self.is_deleted(session);
    }

    fn is_deleted(&mut self, session: String) {
        // What was asked for until now is looked at first, because it isn't about the next conversation.
        self.settle();
        if matches!(self.writes, Some(At::Adrift | At::Gone)) {
            // They paused for that long, after the one before this.
            self.writes = self.sees_the_cursor();
        }
        self.did.deleted += 1;
        let known: Vec<String> = self.app().text_box.state.drafts().map(|draft| draft.session.clone()).collect();
        let (open, beside) = (self.app().here() == session, self.writes_on_the_display());
        let root = self.app().store.root(&session).to_owned();
        // What nobody read comes back, and goes along with the rest.
        for message in self.unread.extract_if(.., |message| message.session == session).collect::<Vec<_>>() {
            self.puts(&message.text, At::Draft(session.clone()));
        }
        let written = At::Draft(session.clone());
        self.event(&session, "session.deleted", json!({}));
        // The window asks what still waits there, and nothing does. That can come right behind it, or later.
        if self.used.dice.one_in(2) {
            self.frame();
        }
        let agents = &mut self.used.drawn.state.agents;
        let epoch = agents.requests_read();
        let (permissions, forms) = (Ok(Vec::new()), Ok(Vec::new()));
        agents.hear(Incoming::Pending {
            session: session.clone(),
            directory: Some(String::new()),
            epoch,
            permissions,
            forms,
        });
        let (gone, left) = std::mem::take(&mut self.requests).into_iter().partition(|waits| waits.session == session);
        self.requests = left;
        let gone: Vec<Waits> = gone;
        self.going.retain(|going| going.session != session);
        (0..3).for_each(|_| self.frame());
        let new = self.app().text_box.state.drafts().map(|draft| draft.session.clone());
        let new: Vec<String> = new.filter(|session| !known.contains(session)).collect();
        self.rule(new.len() < 2, || format!("one conversation makes way for one: {new:?}"));
        // Without a new one, nothing was written there.
        let to = new.first().map_or(At::Gone, |new| At::Draft(new.clone()));
        let lost: Vec<char> =
            self.letters.iter().filter(|(_, at)| **at == written).map(|(letter, _)| *letter).collect();
        self.rule(lost.is_empty() || !new.is_empty(), || format!("{lost:?} went with {session}"));
        self.letters.values_mut().filter(|at| **at == written).for_each(|at| *at = to.clone());
        // An answer that nobody gets any more goes to where the conversation goes on, or is told where there is none.
        for waits in gone {
            let field = At::Field(format!("own-{}-k", waits.id));
            // With a message that they had begun in the thread, it goes into the new conversation.
            let written = |home: &&String| {
                self.app().text_box.state.draft(home).map(|draft| draft.unarrived_text()).unwrap_or_default()
            };
            let holds = |home: &&String| {
                self.letters.iter().any(|(letter, at)| *at == field && written(home).contains(*letter))
            };
            let homes = new.first().into_iter().chain((root != session).then_some(&root));
            let home = homes.into_iter().find(holds);
            let kept = home.as_ref().map(written).unwrap_or_default();
            let told = self.app().problem.clone().unwrap_or_default();
            let mine: Vec<char> =
                self.letters.iter().filter(|(_, at)| **at == field).map(|(letter, _)| *letter).collect();
            self.rule(mine.iter().all(|letter| kept.contains(*letter) || told.contains(*letter)), || {
                format!("the answer {mine:?} went with {session}")
            });
            for letter in mine {
                let home = home.filter(|_| kept.contains(letter));
                self.letters.insert(letter, home.map_or(At::Gone, |home| At::Draft(home.clone())));
            }
            if self.writes.as_ref() == Some(&field) {
                self.writes = Some(At::Adrift);
            }
        }
        self.writes = match self.writes.take() {
            Some(at) if at == written => Some(if open { to } else { At::Adrift }),
            // The new conversation has another display.
            Some(At::Draft(_) | At::Terminal) if open && beside => Some(At::Adrift),
            // The field for its name goes with it. That of another one stays.
            Some(At::Field(key)) if key.starts_with(NAME) => {
                Some(if key.ends_with(&session) { At::Adrift } else { At::Field(key) })
            }
            Some(At::Field(key)) if open && beside && key != "finder-field" => Some(At::Adrift),
            other => other,
        };
        let gone = At::Field(format!("{NAME}{session}"));
        self.letters.values_mut().filter(|at| **at == gone).for_each(|at| *at = At::Gone);
    }

    /// The server takes a message or refuses it, or an agent reads one.
    fn receives(&mut self) {
        self.look_at_what_was_asked();
        if !self.unread.is_empty() && self.used.dice.one_in(2) {
            let Going { session, id, text } = self.unread.remove(0);
            self.event(&session, "session.inbox.delivered", json!({"inboxID": id}));
            self.puts(&text, At::Received);
            return;
        }
        if self.going.is_empty() {
            return;
        }
        let message = self.going.remove(self.used.dice.upto(self.going.len()));
        let Going { session, id, text } = &message;
        let (session, id) = (session.clone(), id.clone());
        let agents = &mut self.used.drawn.state.agents;
        if self.used.dice.one_in(3) {
            self.did.refused += 1;
            self.used.log.say(format!("the server refuses {text:?}"));
            return agents.hear(Incoming::SendFailed {
                session,
                id,
                error: "The server refused it.".to_owned().into(),
            });
        }
        self.used.log.say(format!("the server takes {text:?}"));
        if self.used.drawn.state.store.session(&session).is_none() {
            let folder = self.used.folder.to_str().unwrap().to_owned();
            agents.hear(Incoming::Created(opencode::testing::session(&session, None, &folder, 9), None));
        }
        agents.hear(Incoming::PromptAccepted { session: session.clone(), id });
        self.puts(text, At::Unread(session));
        self.unread.push(message);
    }

    fn puts(&mut self, letters: &str, at: At) {
        for letter in letters.chars() {
            self.letters.entry(letter).and_modify(|before| *before = at.clone());
        }
    }

    fn writes_on_the_display(&self) -> bool {
        self.writes.is_some() && self.focus().is_some_and(|path| path.contains("/display-column/"))
    }

    /// An agent shows something on the display of the conversation that is open. What stood there may be what somebody
    /// types in.
    fn shows(&mut self) {
        // The server knows by now where they type. What an agent shows in the very moment of the first letter can cover it.
        self.frame();
        self.look_at_what_was_asked();
        let session = self.app().here().to_owned();
        let item = match self.used.dice.upto(5) {
            4 => json!({"kind": "terminal", "name": "Terminal 1"}),
            0 => json!({"kind": "file", "path": "notes.md"}),
            1 => json!({"kind": "chat", "session": "ses_c"}),
            _ => json!({"kind": "chat", "session": "ses_b"}),
        };
        let beside = self.used.dice.one_in(3);
        let typed_in = self.focus();
        // A narrow display shows one side only.
        let folds = self
            .used
            .drawn
            .elements()
            .into_iter()
            .any(|element| element.path.ends_with(&format!("/display-{session}")) && element.rect[2] < TWO_SIDES);
        let display = self.used.displays.entry(session.clone()).or_default();
        let open = |display: &Canvas| display.sides.iter().map(|(open, _)| open.clone()).collect::<Vec<_>>();
        let before = open(display);
        display.show_unless_held(item, beside);
        // The tab in which they type can stay where it is while another side shows something else.
        let mut after = open(display);
        if folds {
            after = vec![after[display.front].clone()];
        }
        let covers =
            |path: String| before.iter().any(|tab| path.contains(&format!("%2F{tab}/")) && !after.contains(tab));
        let covers = before.is_empty() || typed_in.is_some_and(covers);
        let answer = Ok(display.told());
        let (here, main) = (At::Draft(session.clone()), self.app().talks_in() == session);
        self.hears(Update::Display { ticket: None, session, answer });
        // The search lies over everything, the main chat isn't on the display, and an address that somebody types stays there.
        let stays = !covers
            || self.on_the_accounts()
            || self.is_on_set_up()
            || matches!(&self.writes, Some(At::Field(key)) if main || key.starts_with(NAME) || ["finder-field", "display-address"].contains(&&**key));
        self.writes = match self.writes.take() {
            Some(at) if at == here || stays => Some(at),
            Some(_) => Some(At::Adrift),
            None => None,
        };
    }

    /// At the end, somebody who has written something clicks on a button, and it goes. They go on with Tab and press Enter,
    /// which sends nothing. The button can be any in the window, and nobody knows what the rest looks like after it, so
    /// nothing comes after this.
    fn presses_a_button_that_goes(&mut self) {
        if self.on_the_accounts() {
            if ::projects::is_open(self.app()) {
                self.key(Key::Escape, Mods::NONE);
            }
            self.leaves_the_accounts();
        }
        if self.is_on_set_up() {
            if ::projects::is_open(self.app()) {
                self.key(Key::Escape, Mods::NONE);
            }
            self.leaves_set_up();
        }
        self.settle();
        let boxes = self.app().text_box.state.drafts().map(|draft| format!("text-box-{}/prompt", draft.session));
        let boxes: Vec<String> = boxes.filter(|key| self.used.drawn.find(key).is_some()).collect();
        if boxes.is_empty() || ::projects::is_open(self.app()) {
            return;
        }
        let into = self.used.dice.of(&boxes);
        self.say(format!("clicks into {into}, and writes"));
        host::click(&mut self.used.drawn, &into);
        self.key(Key::Text("half a word".into()), Mods::NONE);
        if self.used.dice.one_in(2) {
            self.used.drawn.state.problem = Some("Something is wrong.".into());
        }
        (0..10).for_each(|_| self.frame());
        let is_button = |element: &rune::ElementInfo| {
            let [x, y, width, height] = element.rect;
            element.role == "button"
                && !element.exiting
                && !element.disabled
                && width * height > 0.0
                && x > 0.0
                && y > 0.0
        };
        let buttons: Vec<_> = self.used.drawn.elements().into_iter().filter(is_button).collect();
        let button = match buttons.iter().find(|button| button.key.as_deref() == Some("close-problem")) {
            Some(close) => close.clone(),
            None if buttons.is_empty() => return,
            None => self.used.dice.of(&buttons),
        };
        let ([x, y, width, height], path) = (button.rect, button.path);
        self.say(format!("clicks on {path}"));
        self.used.drawn.pointer_move(x + width / 2.0, y + height / 2.0);
        self.used.drawn.pointer_down(x + width / 2.0, y + height / 2.0);
        // A quick click is over before the next frame.
        if self.used.dice.one_in(2) {
            self.frame();
        }
        self.used.drawn.pointer_up(x + width / 2.0, y + height / 2.0);
        (0..1 + self.used.dice.upto(10)).for_each(|_| self.frame());
        let is_there = self.used.drawn.elements().iter().any(|element| element.path == path && !element.exiting);
        if is_there || self.focus().is_some() {
            return;
        }
        self.did.gone += 1;
        // What the button itself did counts for it.
        self.used.drawn.state.asked.clear();
        let shift = self.used.dice.one_in(2);
        self.say(format!("goes on with Tab, backward: {shift}"));
        self.key(Key::Tab, Mods { shift, ..Mods::NONE });
        (0..self.used.dice.upto(6)).for_each(|_| self.frame());
        self.say(format!("presses Enter, with the keyboard in {:?}", self.focus()));
        self.key(Key::Enter, Mods::NONE);
        (0..6).for_each(|_| self.frame());
        let asked = std::mem::take(&mut self.used.drawn.state.asked);
        let sent = asked.iter().find(|(_, asked)| matches!(asked, Command::Send { .. } | Command::Start(_)));
        self.rule(sent.is_none(), || format!("a button went, and Enter after Tab sends {sent:?}"));
    }

    // The rules

    /// What the window asked the server for.
    fn look_at_what_was_asked(&mut self) {
        for (ticket, command) in std::mem::take(&mut self.used.drawn.state.asked) {
            self.has_no_key(&format!("{command:?}"));
            match command {
                Command::Send { session, prompt, .. } => self.is_sent(session, prompt),
                // The first message of a new conversation.
                Command::Start(new) => self.is_sent(new.session, new.prompt),
                Command::Answer { request, .. } => {
                    self.say(format!("the window answers {request}"));
                    let means = self.means.take();
                    self.rule(means.as_ref() == Some(&request), || {
                        format!("{request} is answered, and they meant {means:?}")
                    });
                    self.did.answered += 1;
                    let nth = self.requests.iter().position(|waits| waits.id == request).expect("it waits");
                    // That it got through comes first, and that the request is over after that.
                    self.hears(Update::Done(ticket));
                    self.is_answered(nth, true);
                }
                Command::Terminals { session } => {
                    let one = types::agents::Terminal {
                        id: format!("pty_{session}"),
                        name: "Terminal 1".into(),
                        runs: true,
                        ..Default::default()
                    };
                    self.hears(Update::Terminals { session, terminals: vec![one] });
                }
                Command::Accounts(ask) => self.accounts_are_asked(ticket, ask),
                Command::Display { .. } => {
                    self.used.waiting.push_front((ticket, command));
                    self.used.answer();
                    self.used.drawn.update(|_, _| {});
                }
                // Nobody asked for these. A space can press a button.
                Command::Stop { .. } | Command::Move { .. } | Command::Order { .. } => {
                    self.rule(false, || format!("nobody asked for {command:?}"));
                }
                _ => {}
            }
        }
        // Enter that sent nothing by now never will.
        self.sends = None;
    }

    fn is_sent(&mut self, session: String, prompt: types::Prompt) {
        self.say(format!("the window sends {:?} to {session}", prompt.text));
        let sends = self.sends.take();
        self.rule(sends.as_ref() == Some(&session), || format!("sent to {session}, and Enter was for {sends:?}"));
        let from = At::Draft(session.clone());
        for letter in prompt.text.chars().filter(|letter| !letter.is_whitespace()) {
            let at = self.letters.get(&letter);
            self.rule(at == Some(&from), || format!("{letter} is sent to {session}, and was in {at:?}"));
            let again = self.going.iter().any(|going| going.text.contains(letter));
            self.rule(!again, || format!("{letter} is sent twice"));
        }
        self.did.sent += 1;
        self.going.push(Going { session, id: prompt.id, text: prompt.text });
    }

    fn check(&self) {
        // A space would press it. Whoever goes to one with a click writes nowhere.
        let button = self.used.drawn.elements().into_iter().find(|element| element.focused && !element.exiting);
        let button = button.filter(|element| self.writes.is_some() && element.role == "button");
        self.rule(button.is_none(), || {
            format!("they write in {:?}, and a button has the keyboard: {:?}", self.writes, self.focus())
        });
        self.check_the_key();
        let drafts: Vec<(&str, String)> =
            self.app().text_box.state.drafts().map(|draft| (&*draft.session, draft.unarrived_text())).collect();
        let value = |key: &str| self.value(key);
        for (letter, at) in &self.letters {
            let holds = |text: &str| text.chars().filter(|found| found == letter).count();
            let found: Vec<(&str, usize)> =
                drafts.iter().map(|(session, text)| (*session, holds(text))).filter(|(_, count)| *count > 0).collect();
            match at {
                At::Draft(session) => {
                    self.rule(found == [(&**session, 1)], || {
                        format!("{letter} was typed in {session}, and is in {found:?}")
                    });
                }
                At::Unread(_) | At::Received => {
                    self.rule(found.is_empty(), || format!("{letter} was received, and is a draft again: {found:?}"));
                }
                At::Field(key) => {
                    self.rule(found.is_empty(), || format!("{letter} was typed in {key}, and is in {found:?}"));
                    let types = self.writes.as_ref() == Some(at);
                    let value = if types { value(key) } else { None };
                    self.rule(!types || value.is_some(), || {
                        format!("{key} has no keyboard any more: {:?}", self.focus())
                    });
                    let there = value.is_none_or(|value| holds(&value) == 1);
                    self.rule(there, || format!("{letter} was typed in {key}, and isn't there"));
                }
                At::Terminal => self.rule(found.is_empty(), || format!("{letter} for a terminal is in {found:?}")),
                At::Key | At::Token => self.rule(found.is_empty(), || format!("{letter} of a key is in {found:?}")),
                At::Gone => {
                    self.rule(found.is_empty(), || format!("{letter} went with its field, and is in {found:?}"))
                }
                At::Adrift => {}
            }
        }
    }
}
