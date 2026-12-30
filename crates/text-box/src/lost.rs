//! Does at random whatever people, agents, servers and other parts of the window do to a text box, thousands of times, and
//! looks after each step where everything is that was ever written. Every word and every file must be in exactly one place,
//! in the conversation that it was written for, and goes out once.
//!
//! Every word is made up once, so it can be followed. A step that throws something away on purpose, such as "Discard",
//! says so.

use std::collections::{BTreeMap, BTreeSet};

use host::{Done, Insert, Place};
use look::Look;
use rune::{ClipboardContent, Key, KeyEvent, Mods, Tx};
use types::agents::{PermissionMode, Waiting, When};
use types::{Attachment, Command as Ask, Message, Prompt, Refusal, Ticket, Update, UserMessage};

use crate::dictation::{self, Ears, Heard};
use crate::draft::Stands;
use crate::scenes::{HARBOR, Window, window};
use crate::written::Written;
use crate::{Asked, Draft, State, aside, commands, files, keep, menu, submit};

const CTRL: Mods = Mods { cmd: true, ctrl: true, ..Mods::NONE };

/// Says what the test wants it to.
#[derive(Clone, Default)]
struct Voice(std::rc::Rc<std::cell::RefCell<Vec<Heard>>>);

impl Ears for Voice {
    fn listen(&mut self, _: Option<crate::dictation::First>, _: rune::Waker) {}
    fn finish(&mut self) {}
    fn discard(&mut self) {
        self.0.borrow_mut().clear();
    }
    fn heard(&mut self) -> Vec<Heard> {
        std::mem::take(&mut self.0.borrow_mut())
    }
}

/// Numbers that only have to differ, and are the same for the same seed.
struct Dice(u64);

impl Dice {
    fn upto(&mut self, count: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % count.max(1)
    }
}

struct World {
    s: Window,
    voice: Voice,
    dice: Dice,
    words: u32,
    /// Everything that must be somewhere.
    alive: BTreeSet<String>,
    /// Commands that carry something written and have no answer yet, by the number of what was done.
    going: BTreeMap<u64, Vec<String>>,
    /// The conversation that each word was written for.
    home: BTreeMap<String, String>,
    /// What was sent and hasn't come back.
    out: BTreeSet<String>,
    /// Messages that came back because nobody confirmed them, as the conversation, the id and the words.
    unsure: Vec<(String, String, Vec<String>)>,
    /// What the harness has.
    arrived: BTreeSet<String>,
    /// Messages that the harness has and can still give back, with their words.
    taken: Vec<(String, Prompt, Vec<String>)>,
    /// Words that were typed into a message of the queue, and into which.
    changes: BTreeMap<String, String>,
    /// The second conversation. It is deleted now and then, and another one takes its place.
    other: String,
    seen: usize,
    /// What was picked for each word that waits until the turn is over.
    kept_with: BTreeMap<String, crate::Picked>,
    /// What a dictation said so far.
    spoken: Vec<String>,
    log: Vec<String>,
}

fn said(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| word.starts_with("ż")).map(str::to_owned)
}

fn all_of(written: &Written) -> Vec<String> {
    let files = written.files.iter().flat_map(|file| said(&file.file.name).collect::<Vec<_>>());
    said(&written.text).chain(files).collect()
}

/// The recording gives its messages the ids that new ones get here, and in earnest an id stands for one message.
fn harbor() -> Window {
    let mut s = window(Look::dark(), HARBOR);
    let talk = s.store.talk(HARBOR).unwrap();
    let (mut messages, mut waiting) = (talk.messages.clone(), talk.waiting.clone());
    let said = messages.iter_mut().filter_map(|message| match message {
        Message::User(said) => Some(said),
        _ => None,
    });
    let all = said.chain(waiting.iter_mut().map(|waiting| &mut waiting.message));
    all.for_each(|message| message.id.insert_str(0, "recorded_"));
    s.hear(Update::Messages { session: HARBOR.into(), messages, older: false });
    s.hear(Update::Queue { session: HARBOR.into(), waiting });
    s
}

impl World {
    fn new(seed: u64) -> World {
        let mut s = harbor();
        let voice = Voice::default();
        s.part = State::with_ears(Box::new(voice.clone()));
        for session in [HARBOR, "ses_maps"] {
            s.part.insert(Draft::new(session.into(), "/work/lighthouse".into()));
        }
        s.part.draft_mut(HARBOR).unwrap().edit.focused = true;
        // Half of them follow the settings of the harness at first.
        if seed.is_multiple_of(2) {
            let known = s.store.session(HARBOR).unwrap().clone();
            s.hear(Update::Session(Box::new(types::Session { permissions: None, ..known })));
        }
        World {
            s,
            voice,
            dice: Dice(seed),
            words: 0,
            alive: BTreeSet::new(),
            going: BTreeMap::new(),
            home: BTreeMap::new(),
            out: BTreeSet::new(),
            unsure: Vec::new(),
            arrived: BTreeSet::new(),
            taken: Vec::new(),
            changes: BTreeMap::new(),
            other: "ses_maps".into(),
            seen: 0,
            kept_with: BTreeMap::new(),
            spoken: Vec::new(),
            log: Vec::new(),
        }
    }

    /// A word that nobody wrote before.
    fn word(&mut self) -> String {
        self.words += 1;
        let word = format!("ż{}ó", self.words);
        self.alive.insert(word.clone());
        self.home.insert(word.clone(), self.here());
        word
    }

    fn here(&self) -> String {
        let Place::Session(session) = &self.s.place else { unreachable!("it only goes to sessions") };
        session.clone()
    }

    fn draft(&mut self) -> &mut Draft {
        let session = self.here();
        self.s.part.draft_mut(&session).unwrap()
    }

    fn hear(&mut self, update: Update) {
        self.s.hear(update.clone());
        crate::hear(&mut self.s, &update, &mut Tx::default());
    }

    /// The person means to throw this away.
    fn thrown(&mut self, words: Vec<String>) {
        for word in words {
            self.alive.remove(&word);
        }
    }

    fn key(&mut self, key: Key, mods: Mods) {
        let session = self.here();
        submit::preview(&mut self.s, &session, &KeyEvent { key, mods }, &mut Tx::default());
    }

    fn step(&mut self) {
        let session = self.here();
        let tx = &mut Tx::default();
        let aside: Vec<String> = keep::aside(&self.s).unwrap().values().flat_map(all_of).collect();
        let choice = self.dice.upto(40);
        let shown = crate::choice(&self.s, &session);
        let ids: BTreeSet<String> = self.draft().later().iter().map(|later| later.id.clone()).collect();
        let draft = self.s.part.draft(&session).unwrap();
        let (listens, changing) = (draft.listens, draft.changing().map(str::to_owned));
        self.log.push(format!("{choice} in {session}, listens: {listens}, changes: {changing:?}"));
        match choice {
            // The text area takes no letters while it listens.
            0..=5 if !listens => {
                let word = self.word();
                if let Some(message) = &changing {
                    self.changes.insert(word.clone(), message.clone());
                }
                let at = self.dice.upto(3);
                let edit = &mut self.draft().edit;
                match at {
                    0 => edit.set_caret(0),
                    1 => edit.set_caret(edit.text.len()),
                    _ => {}
                }
                edit.insert(&format!(" {word} "));
                submit::changed(&mut self.s, &session);
            }
            6 | 7 => {
                self.s.part.closed = Some((session.clone(), self.draft().edit.text.clone()));
                submit::submit(&mut self.s, &session, choice == 7, tx);
            }
            8 => {
                // A list over the text belongs to what is typed, and Escape only closes it.
                if menu::typed(&self.s, &session).is_none() {
                    if listens {
                        let spoken = std::mem::take(&mut self.spoken);
                        self.thrown(spoken);
                    } else if let Some(id) = &changing {
                        let mut words = all_of(&self.draft().written());
                        // What a kept message was before stays.
                        let later = self.draft().later().iter().find(|later| later.id == *id);
                        let before = later.map(|later| all_of(&later.written)).unwrap_or_default();
                        words.retain(|word| !before.contains(word));
                        self.thrown(words);
                    }
                    self.key(Key::Escape, Mods::NONE);
                }
            }
            9 => self.key(Key::Up, Mods::NONE),
            10 => self.key(Key::Down, Mods::NONE),
            11 => aside::toggle(&mut self.s, &session, tx),
            12 => {
                let names: Vec<String> = keep::aside(&self.s).unwrap().into_keys().collect();
                if !names.is_empty() {
                    let name = names[self.dice.upto(names.len())].clone();
                    aside::bring_back(&mut self.s, &session, &name);
                }
            }
            13 | 14 => {
                let waiting = self.s.store.talk(HARBOR).unwrap().waiting.clone();
                if !waiting.is_empty() {
                    let id = waiting[self.dice.upto(waiting.len())].message.id.clone();
                    submit::start_change(&mut self.s, HARBOR, &id, tx);
                }
            }
            15 => self.queue(),
            16 | 17 => self.answer(),
            18 => {
                let name = self.word();
                let file = Attachment { name, mime: "a/b".into(), data: Some("AAAA".into()) };
                self.s.part.reading.arrives(&session, file.into());
            }
            19 => {
                let word = self.word();
                let insert = match self.dice.upto(4) {
                    0 => Insert::Text(word),
                    1 => Insert::File(format!("docs/{word}")),
                    2 => Insert::Comment { path: "a.md".into(), lines: (1, 2), text: word },
                    _ => Insert::Attachment(Attachment {
                        name: word,
                        data: Some("AAAA".into()),
                        ..Attachment::default()
                    }),
                };
                crate::insert(&mut self.s, &session, insert, tx);
            }
            20 => {
                let picture = rune::ClipboardImage::from_rgba(1, 1, &[1, 2, 3, 255]).unwrap();
                files::paste(&mut self.s, &session, &ClipboardContent::new("").with_image(picture));
            }
            21 => {
                let was = self.s.part.listening.is_some();
                dictation::toggle(&mut self.s, &session);
                if !was {
                    self.spoken.clear();
                }
            }
            22 | 23 if self.s.part.listening.is_some() => {
                let word = self.word();
                if let Some(message) =
                    &self.s.part.draft(&self.s.part.listening.as_ref().unwrap().session).unwrap().changing()
                {
                    self.changes.insert(word.clone(), (*message).to_owned());
                }
                // Who speaks can look at another conversation meanwhile.
                let listening = self.s.part.listening.as_ref().unwrap().session.clone();
                self.home.insert(word.clone(), listening);
                self.spoken.push(word);
                let words = self.spoken.join(" ");
                let ending = self.s.part.listening.as_ref().unwrap().ending;
                self.voice.0.borrow_mut().push(if ending { Heard::All(words) } else { Heard::SoFar(words) });
            }
            24 => {
                let to = if session == HARBOR { self.other.clone() } else { HARBOR.into() };
                self.draft().edit.focused = false;
                self.s.place = Place::Session(to);
                self.draft().edit.focused = true;
            }
            25 | 26 => {
                let Some(id) = self.pick_unsent() else { return };
                if choice == 25 {
                    submit::bring_unsent(&mut self.s, &session, id, tx);
                } else {
                    submit::send_again(&mut self.s, &session, id, tx);
                }
            }
            27 => {
                let Some(id) = self.pick_unsent() else { return };
                let unsent = self.draft().listed().iter().find(|unsent| unsent.id == id).unwrap();
                let words = all_of(&unsent.written);
                if let Stands::Thrown(_) = unsent.stands {
                    self.draft().stand(id, Stands::Waits);
                    self.alive.extend(words);
                } else {
                    self.draft().stand(id, Stands::Thrown(None));
                    self.thrown(words);
                }
            }
            28 => {
                // One of the app's commands, in front of what is there.
                let what = [commands::Own::Task, commands::Own::Open, commands::Own::Compact][self.dice.upto(3)];
                commands::run(&mut self.s, &session, &commands::What::Own(what), tx);
            }
            29 => {
                let id = ["command:review", "skill:review", "command:init"][self.dice.upto(3)];
                commands::run(&mut self.s, &session, &commands::What::Shortcut(id.into()), tx);
            }
            30 => self.key(Key::Enter, CTRL),
            31 => self.delete(),
            32 => self.give_back(),
            33 => self.turns_up(),
            34 => {
                // Another model, so that the next one can't go into the work that goes on.
                let model = ["wide", "large"][self.dice.upto(2)];
                let model = types::ModelChoice { provider: "garden".into(), id: model.into(), effort: None };
                // Not everybody says what it may do.
                let mode = [None, Some(PermissionMode::AskFirst), Some(PermissionMode::FullAccess)][self.dice.upto(3)];
                crate::choice::pick(&mut self.s, &session, |pick| {
                    pick.model = Some(model);
                    pick.permissions = mode.or(pick.permissions);
                });
            }
            35 => self.turn(),
            39 => {
                // Another window picks what the agent may do.
                let mode = [PermissionMode::AskFirst, PermissionMode::FullAccess][self.dice.upto(2)];
                let known = self.s.store.session(HARBOR).unwrap().clone();
                self.hear(Update::Session(Box::new(types::Session { permissions: Some(mode), ..known })));
            }
            38 => submit::go_on(&mut self.s, &session, tx),
            36 => {
                let later: Vec<String> = self.draft().later().iter().map(|later| later.id.clone()).collect();
                if !later.is_empty() {
                    let id = later[self.dice.upto(later.len())].clone();
                    match self.dice.upto(3) {
                        0 => submit::start_change(&mut self.s, &session, &id, tx),
                        1 => self.draft().move_later(&id, true),
                        _ => _ = self.draft().take_back_later(&id),
                    }
                }
            }
            37 => {
                // The answer to a question, whatever it was about.
                let now = self.dice.upto(2) == 0;
                if self.s.part.question.take().is_some() {
                    submit::steer(&mut self.s, &session, now, tx);
                }
            }
            _ => {}
        }
        // Whoever opens a list picks something or closes it.
        if let Some(menu::Open { kind: menu::Kind::Which(name), session, .. }) = self.s.part.menu.take() {
            let does = menu::Does::Run(commands::What::Shortcut("command:review".into()));
            commands::meant(&mut self.s, &session, &name, does, tx);
        }
        // What was put aside is for any conversation.
        let still: Vec<String> = keep::aside(&self.s).unwrap().values().flat_map(all_of).collect();
        for word in aside.into_iter().filter(|word| !still.contains(word)) {
            self.home.insert(word, session.clone());
        }
        // What goes out or is kept because of a key is what the buttons showed.
        let by_key = matches!(choice, 6 | 7 | 30);
        for later in self.draft().later().iter().filter(|later| by_key && !ids.contains(&later.id)) {
            assert_eq!(later.pick, shown, "kept with something else");
        }
        self.look_at_what_was_done(by_key.then_some(&shown));
        let later = self.s.part.drafts().flat_map(|draft| draft.later());
        self.kept_with =
            later.flat_map(|later| all_of(&later.written).into_iter().map(|word| (word, later.pick.clone()))).collect();
        self.s.clock += self.dice.upto(3) as f64 / 2.0;
        crate::poll(&mut self.s, tx);
        // What waited goes out by itself, whatever the buttons show now.
        self.look_at_what_was_done(None);
    }

    /// The second conversation is deleted, as the window does it (`App::deleted`).
    fn delete(&mut self) {
        self.words += 1;
        let instead = format!("ses_new_{}", self.words);
        let gone = std::mem::replace(&mut self.other, instead.clone());
        self.home.values_mut().filter(|home| **home == gone).for_each(|home| home.clone_from(&instead));
        // What is on its way there comes along, whatever becomes of it.
        for (ticket, words) in &mut self.going {
            if let Done::Sent(Ask::Send { session, .. }) = &self.s.done[*ticket as usize - 1]
                && *session == gone
            {
                std::mem::take(words).iter().for_each(|word| _ = self.out.remove(word));
            }
        }
        let moved = self.s.part.draft(&gone).unwrap();
        let moved = moved.moved_to(instead.clone(), moved.directory.clone(), Some(types::Deleted::default()));
        self.s.part.insert(moved);
        crate::hear(&mut self.s, &Update::Gone(gone.clone()), &mut Tx::default());
        self.s.part.remove(&gone);
        if self.here() == gone {
            self.s.place = Place::Session(instead);
        }
    }

    /// The agent reads the next message, or another one waits.
    fn queue(&mut self) {
        let mut waiting = self.s.store.talk(HARBOR).unwrap().waiting.clone();
        if waiting.is_empty() || self.dice.upto(2) == 0 {
            self.words += 1;
            let message =
                UserMessage { id: format!("wait_{}", self.words), text: "crane".into(), ..Default::default() };
            waiting.push(Waiting { message, when: When::Queued });
        } else {
            waiting.remove(0);
        }
        self.hear(Update::Queue { session: HARBOR.into(), waiting });
    }

    /// The agent of the harbor ends its turn or begins one.
    fn turn(&mut self) {
        let works = !self.s.store.works(HARBOR);
        if !works {
            let outcome = [types::Outcome::Succeeded, types::Outcome::Stopped][self.dice.upto(2)];
            let runs = self.s.store.session(HARBOR).unwrap().clone();
            self.s.now += 1;
            self.hear(Update::Queue { session: HARBOR.into(), waiting: Vec::new() });
            self.hear(Update::Session(Box::new(types::Session {
                outcome: Some(outcome),
                idle: Some(self.s.now),
                ..runs
            })));
        }
        self.hear(Update::Works { session: HARBOR.into(), works });
    }

    /// Notes what goes out.
    /// `shown`: what the buttons showed when the person sent something.
    fn look_at_what_was_done(&mut self, shown: Option<&crate::Picked>) {
        while self.seen < self.s.done.len() {
            let done = self.s.done[self.seen].clone();
            self.seen += 1;
            let ticket = self.seen as u64;
            match done {
                Done::Sent(Ask::Send { session, prompt, .. }) => {
                    let words: Vec<String> =
                        said(&prompt.text).chain(prompt.files.iter().flat_map(|file| said(&file.name))).collect();
                    let with = |known: Option<&types::Session>| crate::Picked {
                        agent: prompt.agent.clone().or_else(|| known?.agent.clone()),
                        model: prompt.model.clone().or_else(|| known?.model.clone()),
                        permissions: prompt.permissions.or_else(|| known?.permissions),
                    };
                    let with = with(self.s.store.session(&session));
                    match words.iter().find_map(|word| self.kept_with.get(word)) {
                        Some(kept) => assert_eq!(with, *kept, "{words:?} waited with something else"),
                        None => assert!(session != HARBOR || shown.is_none_or(|shown| *shown == with), "{words:?}"),
                    }
                    for word in &words {
                        assert_eq!(self.home[word], session, "{word} goes to the wrong conversation");
                        assert!(self.out.insert(word.clone()), "{word} goes out twice");
                    }
                    self.going.insert(ticket, words);
                }
                Done::Sent(Ask::Rewrite { message, text, .. }) => {
                    let words = said(&text).collect();
                    self.check_owner(&words, &message);
                    self.going.insert(ticket, words);
                }
                // The tracker isn't there, so nothing is saved. What `/open` looks for is thrown away on purpose.
                Done::Showed(item, _) => {
                    let words = said(&format!("{item:?}")).collect();
                    self.thrown(words);
                }
                _ => {}
            }
        }
    }

    /// What was typed into a message of the queue goes out with it, or as a message that the person sends later. What
    /// wasn't never goes out with it.
    fn check_owner(&self, words: &Vec<String>, message: &str) {
        for word in words {
            assert_eq!(self.changes.get(word).map(String::as_str), Some(message), "{word} is in the wrong message");
        }
    }

    /// The harness answers one of the commands.
    fn answer(&mut self) {
        let tickets: Vec<u64> = self.going.keys().copied().collect();
        if tickets.is_empty() {
            return;
        }
        let ticket = tickets[self.dice.upto(tickets.len())];
        let words = self.going.remove(&ticket).unwrap();
        let Done::Sent(ask) = self.s.done[ticket as usize - 1].clone() else { unreachable!() };
        let how = self.dice.upto(4);
        let why = if how == 1 { Refusal::Unsure("lost".into()) } else { Refusal::Failed("no".into()) };
        if how != 0 {
            words.iter().for_each(|word| _ = self.out.remove(word));
        }
        match (ask, how) {
            (Ask::Send { session, prompt, .. }, 0) => {
                self.arrived.extend(words.iter().cloned());
                // From here on the session runs with it.
                if let Some(known) = self.s.store.session(&session).cloned() {
                    let model = prompt.model.clone().or(known.model.clone());
                    let permissions = prompt.permissions.or(known.permissions);
                    self.hear(Update::Session(Box::new(types::Session { model, permissions, ..known })));
                }
                self.hear(Update::Sent { session: session.clone(), message: prompt.id.clone() });
                self.taken.push((session, prompt, words));
            }
            (Ask::Send { session, prompt, .. }, 1 | 2) => {
                if how == 1 {
                    self.unsure.push((session.clone(), prompt.id.clone(), words));
                }
                // Some are told twice.
                for _ in 0..=self.dice.upto(2) {
                    let (session, message, text) = (session.clone(), prompt.id.clone(), prompt.text.clone());
                    self.hear(Update::NotSent { session, message, text, files: Vec::new(), why: why.clone() });
                }
            }
            (Ask::Rewrite { .. }, 0 | 1) => {
                self.arrived.extend(words);
                self.hear(Update::Done(Ticket(ticket)));
            }
            _ => self.hear(Update::Refused { ticket: Ticket(ticket), why }),
        }
    }

    /// The person stopped the agent before it read a message that the harness has.
    fn give_back(&mut self) {
        // One of a conversation that is deleted is gone with it.
        let part = &self.s.part;
        self.taken.retain(|(session, ..)| part.draft(session).is_some());
        if self.taken.is_empty() {
            return;
        }
        let (session, prompt, words) = self.taken.remove(self.dice.upto(self.taken.len()));
        for word in &words {
            self.arrived.remove(word);
            self.out.remove(word);
        }
        let why = Refusal::Failed("stopped".into());
        self.hear(Update::NotSent { session, message: prompt.id, text: prompt.text, files: Vec::new(), why });
    }

    /// A message that nobody confirmed turns out to have arrived.
    fn turns_up(&mut self) {
        if self.unsure.is_empty() {
            return;
        }
        let (session, id, words) = self.unsure.remove(self.dice.upto(self.unsure.len()));
        // Whoever took it out of the list writes a message of their own with it.
        let draft = self.s.part.draft(&session);
        if draft.is_some_and(|draft| draft.waiting().any(|unsent| unsent.maybe.as_ref() == Some(&id))) {
            self.out.extend(words.iter().cloned());
            self.arrived.extend(words);
        }
        let message = Message::User(UserMessage { id, ..UserMessage::default() });
        // Only the text box hears of it: the arrows would bring back its text.
        let update = Update::Message { session, message: Box::new(message) };
        crate::hear(&mut self.s, &update, &mut Tx::default());
    }

    /// One of those that wait above the text box, or were thrown away from there.
    fn pick_unsent(&mut self) -> Option<u64> {
        let ids: Vec<u64> = self.draft().listed().iter().map(|unsent| unsent.id).collect();
        (!ids.is_empty()).then(|| ids[self.dice.upto(ids.len())])
    }

    /// Where every word is, with the conversation if it is in one.
    fn places(&self) -> BTreeMap<String, Vec<Option<String>>> {
        let mut places: BTreeMap<String, Vec<Option<String>>> = BTreeMap::new();
        let mut put = |words: Vec<String>, session: Option<&str>| {
            for word in words {
                places.entry(word).or_default().push(session.map(str::to_owned));
            }
        };
        for (session, words) in written_in(&self.s) {
            put(words, Some(&session));
        }
        for asked in self.s.part.asked.values() {
            if let Asked::Rewrite { session, written } = asked {
                put(all_of(written), Some(session));
            }
        }
        put(self.arrived.iter().cloned().collect(), None);
        put(keep::aside(&self.s).unwrap().values().flat_map(all_of).collect(), None);
        put(self.s.part.reading.arriving().iter().flat_map(|name| said(name).collect::<Vec<_>>()).collect(), None);
        // What is still to be heard says the words again that are in the text box already.
        for heard in self.voice.0.borrow().iter() {
            if let Heard::SoFar(words) | Heard::All(words) = heard {
                said(words).for_each(|word| _ = places.entry(word).or_insert_with(|| vec![None]));
            }
        }
        places
    }

    /// Looks for every word, and says which one is wrong.
    fn check(&self) -> Result<(), String> {
        for draft in self.s.part.drafts() {
            // What the window shows of it is only looked at, not copied, and has to be the same.
            let line = |text: String| text.lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_owned);
            let all = draft.unarrived();
            let file = all.iter().flat_map(|written| &written.files).next().map(|file| file.name.clone());
            let words = all.into_iter().find_map(|written| line(written.text)).or(file);
            if draft.summary().words != words {
                return Err(format!("{:?} is shown for {words:?}", draft.summary().words));
            }
        }
        let places = self.places();
        for word in &self.alive {
            let home = &self.home[word];
            match places.get(word).map_or(&[][..], Vec::as_slice) {
                [] => return Err(format!("{word} is gone")),
                [None] => {}
                [Some(place)] if place == home => {}
                [Some(place)] => return Err(format!("{word} was written for {home} and is in {place}")),
                several => return Err(format!("{word} is there {} times: {several:?}", several.len())),
            }
        }
        Ok(())
    }
}

/// The words in each conversation that nobody received, once for each place.
fn written_in(s: &Window) -> Vec<(String, Vec<String>)> {
    let all = |draft: &Draft| draft.unarrived().iter().flat_map(all_of).collect();
    s.part.drafts().map(|draft| (draft.session.clone(), all(draft))).collect()
}

/// The same, to compare two windows.
fn sorted(s: &Window) -> Vec<(String, String)> {
    let each = written_in(s).into_iter();
    let mut all: Vec<_> =
        each.flat_map(|(home, words)| words.into_iter().map(move |word| (home.clone(), word))).collect();
    all.sort();
    all
}

#[test]
fn everything_that_was_written_is_in_one_place() {
    let steps = 250;
    for seed in 0..150 {
        let mut world = World::new(seed);
        crate::poll(&mut world.s, &mut Tx::default());
        for step in 0..steps {
            world.step();
            if let Err(why) = world.check() {
                let log = world.log[world.log.len().saturating_sub(12)..].join("\n");
                panic!("seed {seed}, step {step}: {why} after\n{log}");
            }
        }
        // The window closes, and another one opens.
        crate::save(&mut world.s);
        let mut next = harbor();
        next.kept = world.s.kept.clone();
        next.part.keeping.window = "next".into();
        next.part.keeping.is_open = |_| false;
        crate::poll(&mut next, &mut Tx::default());
        assert_eq!(sorted(&next), sorted(&world.s), "seed {seed}");
    }
}
