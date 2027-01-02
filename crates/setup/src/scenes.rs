//! The page on computers that don't exist, for the gallery and for tests.

use host::Scene;
use look::Look;
use rune::{Cx, El, Tx};
use serde_json::Value;

use crate::{Ask, SetupHost, State, Tell, breaks, hear, view};

/// The example in `format/`, which the program's own tests read too.
const EXAMPLE: &str = include_str!("../../../format/setup.json");

pub(crate) struct Window {
    look: Look,
    pages: look::Pages,
    pub state: State,
    pub asked: Vec<Ask>,
    /// Whether this is the window before there is a team, and how often it started one.
    pub starts: bool,
    pub started: u32,
    pub ran: Vec<String>,
    pub went: Vec<crate::Page>,
}

impl SetupHost for Window {
    fn look(&self) -> &Look {
        &self.look
    }
    fn pages(&self) -> &look::Pages {
        &self.pages
    }
    fn setup(&self) -> &State {
        &self.state
    }
    fn setup_mut(&mut self) -> &mut State {
        &mut self.state
    }
    fn ask_setup(&mut self, ask: Ask) {
        self.asked.push(ask);
    }
    fn starts(&self) -> bool {
        self.starts
    }
    fn start(&mut self, _: &mut Tx) {
        self.started += 1;
    }
    fn has_team(&self) -> bool {
        !self.starts
    }
    fn run(&mut self, command: &str, _: &mut Tx) {
        self.ran.push(command.to_owned());
    }
    fn open_page(&mut self, page: crate::Page, _: &mut Tx) {
        self.went.push(page);
    }
    fn say(&mut self, why: String) {
        panic!("{why}");
    }
}

pub(crate) fn example(name: &str) -> Value {
    let all: Value = serde_json::from_str(EXAMPLE).expect("the example is JSON");
    let (kind, name) = name.split_once('/').expect("a kind and a name");
    all[kind][name].clone()
}

pub(crate) fn tell(name: &str) -> Tell {
    serde_json::from_value(example(&format!("tells/{name}"))).expect("the example is in the format")
}

/// Before anything is known.
pub(crate) fn empty(look: Look) -> Window {
    Window {
        look,
        pages: look::Pages::default(),
        state: State::default(),
        asked: Vec::new(),
        starts: true,
        started: 0,
        ran: Vec::new(),
        went: Vec::new(),
    }
}

pub(crate) fn first(look: Look) -> Window {
    let mut s = empty(look);
    hear(&mut s, tell("rows"));
    s
}

/// The same rows once everything is there that the team needs.
pub(crate) fn there() -> Tell {
    let Tell::Rows { mut rows } = tell("rows") else { unreachable!("the example holds rows") };
    for row in &mut rows[..2] {
        (row.state, row.says, row.shows) = (crate::Is::There, None, None);
    }
    (rows[0].button, rows[1].says) = (None, Some("Ada <ada@example.com>".into()));
    for (field, value) in rows[1].fields.iter_mut().zip(["Ada", "ada@example.com"]) {
        field.value = Some(value.into());
    }
    Tell::Rows { rows }
}

fn ready(look: Look) -> Window {
    let mut s = first(look);
    hear(&mut s, there());
    s
}

fn works(look: Look) -> Window {
    let mut s = first(look);
    crate::act(&mut s, "programs");
    for line in ["Updating and loading repositories:", "Repositories loaded.", "[1/2] Installing gh-0:2.83.1-1.fc44"] {
        hear(&mut s, Tell::Wrote { id: "programs".into(), line: line.into() });
    }
    s.state.unfolded.insert("programs".into());
    s
}

fn failed(look: Look) -> Window {
    let mut s = works(look);
    let problem = "Nothing was installed, because the password wasn't given.";
    hear(&mut s, Tell::Ended { id: "programs".into(), problem: Some(problem.into()) });
    hear(&mut s, tell("ended"));
    s
}

fn broken(look: Look) -> Window {
    let mut s = empty(look);
    s.starts = false;
    breaks(&mut s, "This window was opened without the app, so it can't look. Open the app from its icon.".into());
    s
}

/// In the settings, where the team runs already.
fn token(look: Look) -> Window {
    let mut s = ready(look);
    s.starts = false;
    let edit = s.state.edits.get_mut(&("github_token".to_owned(), "token".to_owned()));
    edit.expect("the field is there").insert("github_pat_lampoil");
    s
}

/// The line on top of every page, in each way that it comes. In the app there is one at a time.
fn tokens(s: &Window, cx: &mut Cx<Window>) -> El {
    look::rings(&s.look, cx);
    let all: Value = serde_json::from_str(include_str!("../../../format/tokens.json")).expect("the example is JSON");
    let lines = ["locked", "signed_out", "trying", "not_installed"].map(|name| {
        let missing = serde_json::from_value(all[name].clone()).expect("the example is in the format");
        let line = crate::missing(&s.look, &missing, |_: &mut Window, _| {}, |_, _| {}, |_, _| {});
        rune::col().key(name).w_full().child(line)
    });
    rune::col().w_full().h_full().gap(look::space::L).py(look::space::L).fill(s.look.chat).children(lines)
}

pub(crate) fn draw(s: &Window, cx: &mut Cx<Window>) -> El {
    s.pages.room(cx.window_size().0);
    view(s)
}

pub fn scenes() -> Vec<Scene> {
    let size = (720.0, 760.0);
    vec![
        Scene::new("setup/first", "Before the team can start: a program and Git's name are missing", size, first, draw),
        Scene::new("setup/works", "A program is being installed, and what that says shows", size, works, draw),
        Scene::new("setup/failed", "The password wasn't given, and a name was left out", (720.0, 900.0), failed, draw),
        Scene::new("setup/ready", "Everything is there, and the team can start", (720.0, 560.0), ready, draw),
        Scene::new("setup/token", "The token for GitHub is typed, once the team runs", (720.0, 1060.0), token, draw),
        Scene::new(
            "setup/tokens",
            "Proton Pass is locked, signed the user out, is asked again, and isn't installed",
            (1100.0, 250.0),
            empty,
            tokens,
        ),
        Scene::new("setup/broken", "The window was started without the app", (720.0, 260.0), broken, draw),
    ]
}
