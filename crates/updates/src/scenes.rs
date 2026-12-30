//! What the program may say, for the gallery and for tests.

use host::Scene;
use look::{Look, space};
use rune::{Cx, El, Tx, col};
use serde_json::Value;
use types::Time;

use crate::{Ask, State, Tell, UpdatesHost, breaks, build, card, hear, lines};

/// The example in `format/`, which the program's own tests read too.
const EXAMPLE: &str = include_str!("../../../format/update.json");
/// A quarter of an hour after the look in the example.
pub(crate) const NOW: Time = 1_798_598_100_000 + 15 * 60_000;

pub(crate) struct Window {
    look: Look,
    pub now: Time,
    pub state: State,
    pub asked: Vec<Ask>,
    pub kept: Vec<Time>,
    pub restarts: u32,
    pub set_up: u32,
    /// Home, and not the settings.
    pub home: bool,
}

impl UpdatesHost for Window {
    fn look(&self) -> &Look {
        &self.look
    }
    fn now(&self) -> Time {
        self.now
    }
    fn updates(&self) -> &State {
        &self.state
    }
    fn updates_mut(&mut self) -> &mut State {
        &mut self.state
    }
    fn ask_updates(&mut self, ask: Ask) {
        self.asked.push(ask);
    }
    fn keep_later(&mut self, until: Time) {
        self.kept.push(until);
    }
    fn open_set_up(&mut self, _: &mut Tx) {
        self.set_up += 1;
    }
    fn restart(&mut self, _: &mut Tx) {
        self.restarts += 1;
    }
}

pub(crate) fn example(kind: &str, name: &str) -> Value {
    let all: Value = serde_json::from_str(EXAMPLE).expect("the example is JSON");
    all[kind][name].clone()
}

pub(crate) fn tell(name: &str) -> Tell {
    serde_json::from_value(example("tells", name)).expect("the example is in the format")
}

pub(crate) fn window(look: Look, home: bool, tells: &[&str]) -> Window {
    let mut s = Window {
        look,
        now: NOW,
        state: State::default(),
        asked: Vec::new(),
        kept: Vec::new(),
        restarts: 0,
        set_up: 0,
        home,
    };
    for name in tells {
        hear(&mut s, tell(name));
    }
    s
}

fn builds(look: Look) -> Window {
    let mut s = window(look, true, &["newer"]);
    s.now -= 4 * 60_000;
    build(&mut s);
    s.now = NOW;
    hear(&mut s, tell("step"));
    s
}

fn stopped(look: Look) -> Window {
    let mut s = window(look, false, &["newer"]);
    build(&mut s);
    hear(&mut s, tell("ended_with_a_problem"));
    s
}

fn unfolded(look: Look) -> Window {
    let mut s = window(look, false, &["newer"]);
    s.state.unfolded = true;
    s
}

fn broken(look: Look) -> Window {
    let mut s = window(look, false, &[]);
    breaks(&mut s, "This window can't look for updates, because it wasn't opened from the app's icon. Close it and open the app from there.".into());
    s
}

pub(crate) fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    let page = col().w_full().h_full().fill(s.look.chat).padding(space::L).gap(space::S);
    if s.home { page.children(card(s)) } else { page.children(lines(s)) }
}

pub fn scenes() -> Vec<Scene> {
    let size = (640.0, 260.0);
    vec![
        Scene::new(
            "updates/newer",
            "Home says that a newer version can be installed",
            size,
            |look| window(look, true, &["newer"]),
            draw,
        ),
        Scene::new("updates/builds", "It is being built while everything goes on", size, builds, draw),
        Scene::new(
            "updates/waits",
            "It is built and waits for the next start",
            size,
            |look| window(look, true, &["waits"]),
            draw,
        ),
        Scene::new(
            "updates/details",
            "The settings, with why newer commits aren't offered",
            (640.0, 420.0),
            unfolded,
            draw,
        ),
        Scene::new("updates/stopped", "The settings after a build was stopped", (640.0, 360.0), stopped, draw),
        Scene::new(
            "updates/failed",
            "The new version didn't start, and GitHub can't be reached",
            (640.0, 420.0),
            |look| window(look, false, &["failed"]),
            draw,
        ),
        Scene::new(
            "updates/code",
            "The app runs from its code",
            (640.0, 140.0),
            |look| window(look, false, &["code"]),
            draw,
        ),
        Scene::new("updates/broken", "The window wasn't opened from the app's icon", (640.0, 140.0), broken, draw),
    ]
}
