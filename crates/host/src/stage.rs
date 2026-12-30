use std::collections::HashMap;

use look::Look;
use rune::{AppSpec, Cx, El, Env, KeyEvent, Runtime, Tx};
use serde_json::Value;
use types::recordings::{self, Told};
use types::{Command, Draft, Item, Settings, Store, Ticket, Time, Update, tracker};

use crate::{Beside, Host, Insert, Place};

/// A window without a server, for the scenes and tests of a part. It knows what a recording says, and writes down what
/// the part asks for instead of doing it. `part` is the part's own state, which its trait hands out:
///
/// ```text
/// impl ConversationHost for Stage<conversation::State> { … }
/// ```
pub struct Stage<T> {
    pub part: T,
    pub look: Look,
    pub store: Store,
    pub drafts: Vec<Draft>,
    pub place: Place,
    pub settings: Settings,
    pub kept: HashMap<String, Value>,
    pub clock: f64,
    pub now: Time,
    /// What was asked for, in order.
    pub done: Vec<Done>,
    pub pages: look::Pages,
}

/// Something that a part asked of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    Sent(Command),
    Saved(tracker::Change),
    Went(Place),
    Showed(Item, Beside),
    Inserted(String, Insert),
    TookOut(String, Insert),
    /// The link, and whether the other place was asked for.
    Followed(String, bool),
    Said(String),
}

impl<T> Stage<T> {
    /// A window that heard all of `told` and has `place` open.
    pub fn new(part: T, look: Look, told: &[Told], place: Place) -> Stage<T> {
        let now = told.last().map_or(0, |told| told.at);
        Stage {
            part,
            look,
            store: recordings::store(told),
            drafts: Vec::new(),
            place,
            settings: Settings::default(),
            kept: HashMap::new(),
            clock: 0.0,
            now,
            done: Vec::new(),
            pages: look::Pages::default(),
        }
    }

    pub fn hear(&mut self, update: Update) {
        self.store.apply(update);
    }

    pub fn hear_tracker(&mut self, update: tracker::Update) {
        self.store.records.apply(update);
    }

    fn did(&mut self, done: Done) -> Ticket {
        self.done.push(done);
        Ticket(self.done.len() as u64)
    }
}

impl<T: 'static> Host for Stage<T> {
    fn look(&self) -> &Look {
        &self.look
    }
    fn pages(&self) -> &look::Pages {
        &self.pages
    }
    fn store(&self) -> &Store {
        &self.store
    }
    fn drafts(&self) -> Vec<Draft> {
        self.drafts.clone()
    }
    fn place(&self) -> Place {
        self.place.clone()
    }
    fn settings(&self) -> &Settings {
        &self.settings
    }
    fn kept(&self, part: &str) -> Option<&Value> {
        self.kept.get(part)
    }
    fn clock(&self) -> f64 {
        self.clock
    }
    fn now(&self) -> Time {
        self.now
    }
    fn send(&mut self, command: Command) -> Ticket {
        self.did(Done::Sent(command))
    }
    fn save(&mut self, change: tracker::Change) -> Ticket {
        self.did(Done::Saved(change))
    }
    fn change_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }
    fn keep(&mut self, part: &str, what: Value) {
        self.kept.insert(part.to_owned(), what);
    }
    fn message_id(&self) -> String {
        format!("msg_{}", self.done.len())
    }
    fn go(&mut self, place: Place, _: &mut Tx) {
        self.place = place.clone();
        self.did(Done::Went(place));
    }
    fn show(&mut self, item: Item, how: Beside, _: &mut Tx) {
        self.did(Done::Showed(item, how));
    }
    fn insert(&mut self, session: &str, insert: Insert, _: &mut Tx) {
        self.did(Done::Inserted(session.to_owned(), insert));
    }
    fn take_out(&mut self, session: &str, inserted: &Insert) {
        self.did(Done::TookOut(session.to_owned(), inserted.clone()));
    }
    fn follow(&mut self, _: &str, link: &str, _: Option<&str>, other: bool, _: &mut Tx) {
        self.did(Done::Followed(link.to_owned(), other));
    }
    fn say(&mut self, problem: String) {
        self.did(Done::Said(problem));
    }
}

/// Draws `state` without a window, for tests. [`click`] and Rune's `Runtime::key` act on it like a person.
pub fn draw<S: 'static>(state: S, size: (f32, f32), view: fn(&S, &mut Cx<S>) -> El) -> Runtime<S> {
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        ..AppSpec::new("test", size, || unreachable!("the state is made below"), view)
    };
    let mut drawn = spec.with_state(state).headless_runtime(size, Env::new(true, 1.0));
    drawn.frame(0.0);
    drawn
}

/// Something that is drawn without a window, whatever state is behind it.
pub trait Drawn {
    /// The middle of everything with a key, and that key.
    fn places(&self) -> Vec<(f32, f32, String)>;
    /// Presses and lets go, and draws nothing.
    fn press(&mut self, x: f32, y: f32);
    /// The next frame takes it in.
    fn key(&mut self, event: KeyEvent);
    fn frame(&mut self, seconds: f64);
    /// Every word on the screen and every one that a screen reader says, line by line.
    fn words(&mut self) -> String;
}

impl<S: 'static> Drawn for Runtime<S> {
    fn places(&self) -> Vec<(f32, f32, String)> {
        let middle = |[x, y, wide, high]: [f32; 4]| (x + wide / 2.0, y + high / 2.0);
        let place = |(key, (x, y))| (x, y, key);
        self.elements().into_iter().filter_map(|one| Some(place((one.key?, middle(one.rect))))).collect()
    }
    fn words(&mut self) -> String {
        words(self)
    }
    fn press(&mut self, x: f32, y: f32) {
        self.pointer_down(x, y);
        self.pointer_up(x, y);
    }
    fn key(&mut self, event: KeyEvent) {
        Runtime::key(self, event);
    }
    fn frame(&mut self, seconds: f64) {
        Runtime::frame(self, seconds);
    }
}

/// Clicks in the middle of the element with the key `key`, and draws again.
pub fn click<S: 'static>(drawn: &mut Runtime<S>, key: &str) {
    let (x, y) = drawn.find(key).unwrap_or_else(|| panic!("nothing has the key {key}"));
    drawn.pointer_down(x, y);
    drawn.pointer_up(x, y);
    drawn.frame(1.0 / 60.0);
}

/// Everything that a screen reader finds, one label to a line.
pub fn words<S: 'static>(drawn: &mut Runtime<S>) -> String {
    let tree = drawn.accessibility_tree();
    let words = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned));
    words.collect::<Vec<_>>().join("\n")
}
