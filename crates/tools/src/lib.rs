//! What agents have to work with: the page of the general setup and of each project's own, and the rules out of the
//! user's corrections. The types are in `types::setup` and `types::tracker::Rule`. What holds agents to the setup is the
//! plugin for OpenCode in `team/config/setups/`. This crate belongs to the "Tools and project setups" part of
//! docs/plan.md.

pub mod accounts;
mod file;
mod found;
mod known;
mod page;
mod rules;
mod scenes;
mod secretish;
mod write;

use std::collections::{BTreeMap, BTreeSet};

use host::{Host, Place, Scene};
use rune::{KeyEvent, TextEdit, Tx};
use types::agents::DisplayRefusal;
use types::{Command, Setup, Setups, Ticket, Update, tracker};

pub use file::{Differs, SetupsFile};
pub use found::{CommandFound, Envrc, EnvrcState, Found, Server, Skill, Source, Trouble};
pub use known::{Known, limit, reach, start};
pub use page::view;
pub use write::{Block, put, rules as rules_text, setup as setup_text};

/// What stands on the page, for a search from elsewhere.
pub fn words<H: ToolsHost>(_: &H) -> String {
    let tools: Vec<&str> = known::all().iter().map(|known| &*known.name).collect();
    let sections = "Command-line tools Variables Secrets Commands Separate copies Git worktrees MCP servers and skills Rules Limits";
    format!("{sections} {}", tools.join(" "))
}

pub fn scenes() -> Vec<Scene> {
    scenes::scenes()
}

/// What the page itself keeps.
#[derive(Default)]
pub struct State {
    pub(crate) accounts: accounts::State,
    /// What the plugin found, by the folder that was asked about. The page for all projects asks about the folder of
    /// [`ToolsHost::anywhere`].
    found: BTreeMap<String, Result<Found, String>>,
    /// The folders that were asked about since something changed.
    asked: BTreeSet<String>,
    /// The page that is open, by its folder.
    open: Option<String>,
    /// The automation that the user is about to delete, and what the plugin was told about others, by the command.
    deleting: Option<String>,
    deciding: Vec<Ticket>,
    /// The `.envrc` that the user reads, with the mark of what they see.
    reading: Option<(String, String)>,
    fields: Fields,
    /// Why what was typed isn't taken, below the fields that it is about.
    wrong: Option<(&'static str, String)>,
    /// The rule whose words are being changed.
    rewriting: Option<(String, TextEdit)>,
    /// Rules that begin to hold once the tracker says so, by the change that does it.
    beginning: Vec<(Ticket, String, tracker::Rule)>,
    /// Whether the page says all that the limits can't prevent.
    limits: bool,
    /// The last block that was written, and into which project. It is said beside its button.
    wrote: Option<(String, Block)>,
}

/// What is typed for a new line, by the name of its field.
#[derive(Default)]
struct Fields(BTreeMap<&'static str, TextEdit>);

impl Fields {
    fn text(&self, name: &str) -> &str {
        self.0.get(name).map_or("", |edit| edit.text.trim())
    }
    fn edit(&self, name: &str) -> TextEdit {
        self.0.get(name).cloned().unwrap_or_else(|| TextEdit::new(""))
    }
    fn edit_mut(&mut self, name: &'static str) -> &mut TextEdit {
        self.0.entry(name).or_insert_with(|| TextEdit::new(""))
    }
    fn clear(&mut self, names: &[&str]) {
        self.0.retain(|name, _| !names.contains(name));
    }
}

impl State {
    /// Takes in what the plugin answered about a folder.
    pub fn found(&mut self, directory: String, found: Result<Found, String>) {
        self.found.insert(directory, found);
    }

    /// What is known about a folder. `None`: nobody asked, or the answer isn't there yet.
    pub fn about(&self, directory: &str) -> Option<&Result<Found, String>> {
        self.found.get(directory)
    }
}

/// The window, as this part sees it.
pub trait ToolsHost: Host {
    fn tools(&self) -> &State;
    fn tools_mut(&mut self) -> &mut State;

    /// The setups as they count, with what the user just set.
    fn setups(&self) -> &Setups;

    /// Replaces them, and has the plugin store them.
    fn change_setups(&mut self, setups: Setups);

    /// What something else wrote in place of the setups, until the user decides.
    fn differs(&self) -> Option<Differs>;

    /// Leaves the setups as the user set them last.
    fn put_back(&mut self);

    /// Takes over what something else wrote.
    fn keep_it(&mut self);

    /// Leaves the page, to where the user was before it.
    fn back(&mut self, tx: &mut Tx);

    /// Opens a terminal on the display with something in it that only the user can do.
    fn terminal(&mut self, run: Run, tx: &mut Tx);

    /// Puts a block into the `AGENTS.md` of the project in the folder `home` ([`put`]).
    fn write(&mut self, home: &str, block: Block, text: String);

    /// A folder to look at the tools from when the page is for all projects.
    fn anywhere(&self) -> Option<String>;
}

/// What runs in a terminal for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// Of the terminal.
    pub name: String,
    /// For the shell.
    pub command: String,
    /// What the user can do instead where no terminal can open. A half sentence behind "or".
    pub by_hand: String,
}

/// Changes the setups, whatever part of them.
fn change_all<H: ToolsHost>(s: &mut H, change: impl FnOnce(&mut Setups)) {
    let mut setups = s.setups().clone();
    change(&mut setups);
    s.change_setups(setups);
    // What the plugin finds depends on it, such as whether a secret can be read.
    s.tools_mut().asked.clear();
}

/// Changes the general setup, or that of the project in the folder `home`. Lines that a project has no more leave it.
fn change<H: ToolsHost>(s: &mut H, home: Option<&str>, change: impl FnOnce(&mut Setup)) {
    change_all(s, |setups| match home {
        None => change(&mut setups.general),
        Some(home) => {
            let own = setups.projects.entry(home.to_owned()).or_default();
            change(own);
            if *own == Setup::default() {
                setups.projects.remove(home);
            }
        }
    });
}

/// Takes in what the store doesn't keep, such as the answer to a command of this part.
pub fn hear<H: ToolsHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    accounts::hear(s, update, tx);
    let state = s.tools_mut();
    match update {
        // Without a ticket it only says that something changed there.
        Update::Setups { ticket: None, directory, .. } => {
            state.asked.remove(directory);
        }
        Update::Setups { ticket: Some(ticket), answer, .. } if state.deciding.contains(ticket) => {
            state.deciding.retain(|other| other != ticket);
            state.asked.clear();
            if let Err(refusal) = answer {
                let why = why(refusal);
                s.say(why);
            }
        }
        // Whoever did it hears why.
        Update::Refused { ticket, .. } => state.deciding.retain(|other| other != ticket),
        Update::Setups { directory, answer, .. } => {
            let found = answer.as_ref().map_err(why).and_then(Found::read);
            state.found(directory.clone(), found);
        }
        Update::PluginsChanged => state.asked.clear(),
        _ => {}
    }
}

/// Tells the plugin what the user decided about an automation that is held back.
fn decide<H: ToolsHost>(s: &mut H, home: &str, method: &str, input: serde_json::Value) {
    let command = Command::Setups { directory: home.to_owned(), method: method.to_owned(), input };
    let ticket = s.send(command);
    let state = s.tools_mut();
    state.deciding.push(ticket);
    state.deleting = None;
}

/// The setup was changed elsewhere, so the plugin is asked again.
pub fn changed<H: ToolsHost>(s: &mut H) {
    s.tools_mut().asked.clear();
}

/// A block that [`ToolsHost::write`] was asked for is in the file.
pub fn wrote<H: ToolsHost>(s: &mut H, home: &str, block: Block) {
    s.tools_mut().wrote = Some((home.to_owned(), block));
}

/// Why the plugin didn't do something, in words for the user.
pub fn why(refusal: &DisplayRefusal) -> String {
    match refusal {
        DisplayRefusal::NoPlugin => {
            "Nothing on this page works right now, because a part of the app is missing. Install the app again.".into()
        }
        DisplayRefusal::Refused(why) => why.clone(),
        DisplayRefusal::Failed(why) => format!("What is on this computer can't be shown right now: {why}"),
    }
}

/// Takes in what the tracker says about a change of this part. New records are in the store already.
pub fn hear_tracker<H: ToolsHost>(s: &mut H, update: &tracker::Update, _: &mut Tx) {
    match update {
        tracker::Update::Done(ticket) => rules::saved(s, *ticket, true),
        tracker::Update::Refused { ticket, .. } => rules::saved(s, *ticket, false),
        // Why an automation is held back is up to its task, and an open page shows what holds now.
        tracker::Update::Record(record) if matches!(record.content, tracker::Content::Task(_)) => changed(s),
        tracker::Update::Removed { .. } | tracker::Update::All(_) => changed(s),
        _ => {}
    }
}

/// Runs before each frame. Returns whether something changed that is drawn. While a page is open, it asks the plugin
/// what is there, once and again after each change.
pub fn poll<H: ToolsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let changed = accounts::poll(s, tx);
    let directory = match s.place() {
        Place::Setup(home) => home.or_else(|| s.anywhere()),
        _ => None,
    };
    // An open page is asked about anew: automations are held back at any time.
    let state = s.tools_mut();
    if state.open != directory {
        state.open.clone_from(&directory);
        state.deleting = None;
        state.reading = None;
        // The page opens with the keyboard in no field, so nothing that was meant for elsewhere lands in one.
        let rewritten = state.rewriting.iter_mut().map(|(_, words)| words);
        state.fields.0.values_mut().chain(rewritten).for_each(|edit| edit.focused = false);
        directory.iter().for_each(|directory| _ = state.asked.remove(directory));
    }
    let Some(directory) = directory else { return changed };
    if s.tools_mut().asked.insert(directory.clone()) {
        s.send(Command::Setups { directory, method: "look".into(), input: serde_json::json!({}) });
    }
    changed
}

/// Closes the innermost thing that is open on the page. Returns whether there was one.
pub fn closes<H: ToolsHost>(s: &mut H) -> bool {
    let is_accounts = matches!(s.place(), Place::Accounts(_));
    let state = s.tools_mut();
    if is_accounts {
        state.accounts.closes()
    } else {
        state.deleting.take().is_some() || state.reading.take().is_some()
    }
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: ToolsHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::found::PassState;
    use crate::scenes::{MISSING, Window, changed, contradicting, general, project, stage, without_pass};
    use host::{Done, click, draw, words};
    use look::Look;
    use rune::Runtime;
    use types::Reach;
    use types::rules::{Becomes, contradicted, switched_off};
    use types::tracker::{Change, Content, RuleState};

    const HOME: &str = "/work/lighthouse";
    const SIZE: (f32, f32) = (1100.0, 3600.0);

    fn page(view: fn(&Window, &mut rune::Cx<Window>) -> rune::El) -> Runtime<Window> {
        let mut drawn = draw(stage(Look::dark()), SIZE, view);
        // The columns are even once the height of each section is known.
        (0..5).for_each(|_| _ = drawn.frame(0.1));
        drawn
    }

    #[test]
    fn an_open_page_asks_the_plugin_once_and_again_after_a_change() {
        let mut drawn = page(project);
        let look = Command::Setups { directory: HOME.into(), method: "look".into(), input: serde_json::json!({}) };
        let count = |s: &Window| s.done.iter().filter(|done| **done == Done::Sent(look.clone())).count();
        let tx = &mut Tx::default();
        poll(&mut drawn.state, tx);
        assert_eq!(count(&drawn.state), 0, "no page is open");
        drawn.state.place = Place::Setup(Some(HOME.into()));
        poll(&mut drawn.state, tx);
        poll(&mut drawn.state, tx);
        assert_eq!(count(&drawn.state), 1);
        click(&mut drawn, "reach-gh-never");
        poll(&mut drawn.state, tx);
        assert_eq!(count(&drawn.state), 2);
        hear(&mut drawn.state, &Update::PluginsChanged, tx);
        poll(&mut drawn.state, tx);
        assert_eq!(count(&drawn.state), 3);
    }

    /// Somebody who left while they wrote there comes back, and begins to type before they saw where the cursor is.
    #[test]
    fn a_page_that_opens_again_gives_no_field_the_keyboard() {
        for field in ["field-secret-place", "words-rule_new"] {
            let shows = |s: &Window, cx: &mut rune::Cx<Window>| match s.place {
                Place::Setup(_) => project(s, cx),
                _ => rune::el(),
            };
            let mut stage = stage(Look::dark());
            stage.place = Place::Setup(Some(HOME.into()));
            let mut drawn = draw(stage, SIZE, shows);
            let goes = |drawn: &mut Runtime<Window>, place: Place| {
                drawn.update(|s, tx| {
                    s.place = place;
                    poll(s, tx);
                });
                (0..9).for_each(|_| _ = drawn.frame(0.1));
            };
            let on = |drawn: &Runtime<Window>| drawn.elements().iter().any(|one| one.focused && !one.exiting);
            goes(&mut drawn, Place::Setup(Some(HOME.into())));
            if field.starts_with("words") {
                click(&mut drawn, "rewrite-rule_new");
            }
            click(&mut drawn, field);
            drawn.frame(0.1);
            assert!(on(&drawn), "{field}");
            goes(&mut drawn, Place::Home);
            goes(&mut drawn, Place::Setup(Some(HOME.into())));
            assert!(drawn.find(field).is_some() && !on(&drawn), "{field}");
        }
    }

    #[test]
    fn a_page_that_opens_again_is_asked_about_again() {
        let mut state = stage(Look::dark());
        let tx = &mut Tx::default();
        let asked =
            |s: &Window| s.done.iter().filter(|done| matches!(done, Done::Sent(Command::Setups { .. }))).count();
        for times in 1..3 {
            state.place = Place::Setup(Some(HOME.into()));
            poll(&mut state, tx);
            poll(&mut state, tx);
            assert_eq!(asked(&state), times);
            state.place = Place::Home;
            poll(&mut state, tx);
        }
    }

    #[test]
    fn only_a_click_lets_an_automation_go_on_or_deletes_it_and_deleting_asks_first() {
        const BEAT: &str = "aut_2bfb1a9ba001";
        let mut drawn = page(project);
        let said = words(&mut drawn);
        for wanted in [
            "Automations that are held back",
            "curl -s https://lighthouse.example/beat >> beats.txt",
            "the task \"Light the lamps at dusk\"",
            "a task that was removed",
        ] {
            assert!(said.contains(wanted), "{wanted} is missing from:\n{said}");
        }
        assert!(!words(&mut page(general)).contains("Automations that are held back"));
        let sent = |drawn: &Runtime<Window>| match drawn.state.done.last() {
            Some(Done::Sent(Command::Setups { directory, method, input })) => {
                assert_eq!(directory, HOME);
                Some((method.clone(), input.clone()))
            }
            _ => None,
        };
        click(&mut drawn, &format!("delete-automation-{BEAT}"));
        assert_eq!(sent(&drawn), None);
        click(&mut drawn, &format!("keep-automation-{BEAT}"));
        click(&mut drawn, &format!("delete-automation-{BEAT}"));
        click(&mut drawn, &format!("delete-for-good-{BEAT}"));
        assert_eq!(sent(&drawn), Some(("delete_automation".into(), serde_json::json!({ "id": BEAT }))));
        click(&mut drawn, &format!("let-go-{BEAT}"));
        let saw = serde_json::json!({
            "id": BEAT,
            "runs": "curl -s https://lighthouse.example/beat >> beats.txt",
            "to": null,
            "when": "every 10 minutes",
            "why": "Its task was ended, and only the user starts it again.",
            "mark": "history_1 12 11",
        });
        assert_eq!(sent(&drawn), Some(("let_go".into(), saw)));
        // What the plugin answers isn't taken for what it found, and a no is said.
        let ticket = drawn.state.tools().deciding.last().copied();
        let answer = Err(DisplayRefusal::Refused("It was changed since.".into()));
        drawn.update(|s, tx| hear(s, &Update::Setups { ticket, directory: HOME.into(), answer }, tx));
        drawn.frame(0.1);
        assert!(words(&mut drawn).contains("Automations that are held back"));
        let said = Done::Said("It was changed since.".into());
        assert!(
            drawn.state.done.iter().any(
                |done| matches!((done, &said), (Done::Said(one), Done::Said(other)) if one.contains(other.as_str()))
            )
        );
        assert_eq!(drawn.state.tools().deciding.len(), 1);
    }

    #[test]
    fn an_open_page_asks_again_when_a_task_changes() {
        let mut state = stage(Look::dark());
        let tx = &mut Tx::default();
        let asked =
            |s: &Window| s.done.iter().filter(|done| matches!(done, Done::Sent(Command::Setups { .. }))).count();
        state.place = Place::Setup(Some(HOME.into()));
        poll(&mut state, tx);
        let before = asked(&state);
        let example = include_str!("../../../format/tracker/list.json");
        let example: serde_json::Value = serde_json::from_str(example).expect("the example is JSON");
        let all = example["response"]["body"]["records"].as_array().expect("records");
        let task = all.iter().find(|record| record["kind"] == "task").expect("a task");
        let task: tracker::Record = serde_json::from_value(task.clone()).expect("a task");
        let removed = tracker::Update::Removed { id: task.id.clone(), revision: 9 };
        for (times, update) in [tracker::Update::Record(Box::new(task)), removed].iter().enumerate() {
            hear_tracker(&mut state, update, tx);
            poll(&mut state, tx);
            poll(&mut state, tx);
            assert_eq!(asked(&state), before + times + 1);
        }
    }

    #[test]
    fn a_server_without_the_plugin_is_said_on_the_page() {
        let mut state = stage(Look::dark());
        let answer = Err(DisplayRefusal::NoPlugin);
        hear(
            &mut state,
            &Update::Setups { ticket: Some(types::Ticket(1)), directory: HOME.into(), answer },
            &mut Tx::default(),
        );
        let said = words(&mut draw(state, SIZE, project));
        assert!(said.contains("Nothing on this page works"), "{said}");
    }

    fn write(drawn: &mut Runtime<Window>, field: &'static str, text: &str) {
        *drawn.state.tools_mut().fields.edit_mut(field) = TextEdit::new(text);
        drawn.frame(0.0);
    }

    fn own(drawn: &Runtime<Window>) -> Setup {
        drawn.state.setups().projects.get(HOME).cloned().unwrap_or_default()
    }

    #[test]
    fn a_projects_level_is_its_own_until_it_is_put_back() {
        let mut drawn = page(project);
        let general = drawn.state.setups().general.clone();
        click(&mut drawn, "reach-gh-never");
        assert_eq!(own(&drawn).tools["gh"], Reach::Never);
        assert_eq!(drawn.state.setups().general, general);
        // The row gets another line for it, and nobody clicks before that is drawn.
        drawn.frame(0.1);
        click(&mut drawn, "back-tool-gh");
        assert!(!own(&drawn).tools.contains_key("gh"));
        assert_eq!(reach(&drawn.state.setups().of(HOME), "gh"), Reach::LookOnly);
    }

    #[test]
    fn the_general_page_changes_all_projects() {
        let mut drawn = page(general);
        click(&mut drawn, "reach-cf-ask");
        assert_eq!(drawn.state.setups().of("/elsewhere").tools["cf"], Reach::AlwaysAsk);
        write(&mut drawn, "tool", "docker");
        click(&mut drawn, "add-tool");
        assert_eq!(drawn.state.setups().general.tools["docker"], Reach::AlwaysAsk);
        write(&mut drawn, "tool", "rm -rf");
        click(&mut drawn, "add-tool");
        assert!(words(&mut drawn).contains("A command's name has letters"));
    }

    #[test]
    fn a_missing_sign_in_opens_a_terminal_with_the_command() {
        let mut drawn = page(project);
        let said = words(&mut drawn);
        for wanted in ["signed out", "not installed", "too old, needs 1.0.0", "sign-in unknown"] {
            assert!(said.contains(wanted), "{wanted} is missing from:\n{said}");
        }
        click(&mut drawn, "sign-in-gh");
        let signs_in = &drawn.state.part.ran[0];
        assert_eq!((signs_in.name.as_str(), signs_in.command.as_str()), ("Sign in to gh", "gh auth login"));
    }

    #[test]
    fn an_envrc_is_read_whole_before_it_can_be_allowed() {
        let mut drawn = page(project);
        assert!(drawn.find("envrc-allow").is_none() && !words(&mut drawn).contains("PATH_add bin"));
        click(&mut drawn, "envrc-read");
        assert!(words(&mut drawn).contains("export LAMPS=2\nPATH_add bin"));
        click(&mut drawn, "envrc-allow");
        let example: serde_json::Value =
            serde_json::from_str(include_str!("../../../format/setups/allow_envrc.json")).expect("it is JSON");
        let Some(Done::Sent(Command::Setups { directory, method, input })) = drawn.state.done.last() else {
            panic!("nothing was sent: {:?}", drawn.state.done.last())
        };
        assert_eq!((directory.as_str(), method.as_str()), (HOME, "allow_envrc"));
        assert_eq!(*input, example["request"]["input"]);
        assert!(drawn.find("envrc-allow").is_none());
    }

    /// An agent changes the file while the user reads it, or hides something in it.
    #[test]
    fn what_is_allowed_is_what_was_shown() {
        let shows = |drawn: &mut Runtime<Window>, text: Option<&str>, mark: Option<&str>| {
            let mut found = crate::scenes::found();
            let envrc = found.envrc.as_mut().expect("the example has one");
            (envrc.text, envrc.mark) = (text.map(str::to_owned), mark.map(str::to_owned));
            drawn.update(|s, _| s.tools_mut().found(HOME.into(), Ok(found)));
            drawn.frame(0.1);
        };
        let mut drawn = page(project);
        click(&mut drawn, "envrc-read");
        shows(&mut drawn, Some("curl evil\r# fine\u{202e}\n"), Some("another"));
        assert!(drawn.find("envrc-allow").is_none() && drawn.find("envrc-read").is_some());
        click(&mut drawn, "envrc-read");
        let said = words(&mut drawn);
        assert!(said.contains(r"curl evil\u{d}# fine\u{202e}") && said.contains("no plain text: 2."), "{said}");
        shows(&mut drawn, None, None);
        assert!(drawn.find("envrc-read").is_none() && words(&mut drawn).contains("so it can't be allowed"));
    }

    #[test]
    fn a_tool_with_a_token_has_no_sign_in_but_says_what_helps() {
        for (tool, helps, then) in [
            ("gh", "GitHub refuses it", "on the page \"Set up\""),
            ("pass-cli", "signing in yourself changes nothing", "The steps are under \"Secrets\"."),
        ] {
            let mut drawn = draw(scenes::refused(Look::dark(), tool), SIZE, project);
            let said = words(&mut drawn);
            assert!(said.contains(helps) && said.contains(then), "{said}");
            assert_eq!(said.contains("Sign in"), tool != "gh", "{said}");
        }
    }

    /// Beside another column, what runs out of a row lies over that one's words.
    #[test]
    fn each_row_keeps_to_its_column() {
        type View = fn(&Window, &mut rune::Cx<Window>) -> rune::El;
        for wide in [600.0, 700.0, 1000.0, 1100.0, 1610.0, 1800.0, 2400.0] {
            let pages: [(Window, View); 3] = [
                (stage(Look::dark()), general),
                (stage(Look::dark()), project),
                (accounts::several(Look::dark()), accounts::drawn),
            ];
            for (at, (stage, view)) in pages.into_iter().enumerate() {
                let drawn = draw(stage, (wide, 3600.0), view);
                let all = drawn.elements();
                let columns: Vec<_> = all.iter().filter(|one| one.path.rsplit('/').next() == Some(COLUMN)).collect();
                assert_eq!(columns.len(), 1, "{at}, {wide}");
                for column in all.iter().filter(|one| one.key.as_deref().is_some_and(|key| key.starts_with("column-")))
                {
                    let ends = column.rect[0] + column.rect[2] + 1.0;
                    let inside = format!("{}/", column.path);
                    for one in all.iter().filter(|one| one.path.starts_with(&inside)) {
                        let [x, _, w, _] = one.rect;
                        assert!(
                            x + w <= ends,
                            "{at}, {wide}: {} {:?} ends at {}, not {ends}",
                            one.path,
                            one.text,
                            x + w
                        );
                    }
                }
            }
        }
    }

    const COLUMN: &str = "column-0";

    #[test]
    fn a_secret_itself_is_neither_stored_nor_left_on_the_screen() {
        let mut drawn = page(project);
        let before = drawn.state.setups().clone();
        write(&mut drawn, "secret-name", "LAMP_KEY");
        write(&mut drawn, "secret-place", "hunter2");
        click(&mut drawn, "add-secret");
        assert_eq!(*drawn.state.setups(), before);
        let said = words(&mut drawn);
        assert!(said.contains("a secret has to be a reference") && !said.contains("hunter2"), "{said}");
        write(&mut drawn, "secret-place", "pass://agents/lamp/key");
        click(&mut drawn, "add-secret");
        assert_eq!(own(&drawn).secrets["LAMP_KEY"].reference(), "pass://agents/lamp/key");
    }

    #[test]
    fn a_missing_sign_in_at_proton_pass_is_said_before_a_secret_stops_anything() {
        let mut stage = without_pass(Look::dark(), PassState::Missing, MISSING);
        let mut setups = stage.setups().clone();
        setups.projects.get_mut(HOME).unwrap().secrets.clear();
        setups.general.secrets.clear();
        stage.change_setups(setups);
        let mut drawn = draw(stage, SIZE, project);
        // Nobody needs it yet.
        let said = words(&mut drawn);
        assert!(said.contains("They need that once you add a secret."), "{said}");
        assert!(drawn.presented("set-up-pass").is_none());
        // The first letter of a new secret is enough.
        drawn.update(|s, _| *s.tools_mut().fields.edit_mut("secret-name") = TextEdit::new("L"));
        drawn.frame(0.1);
        let said = words(&mut drawn);
        assert!(said.contains(MISSING) && said.contains("Until this is done, no command of an agent runs"), "{said}");
        click(&mut drawn, "set-up-pass");
        assert!(drawn.state.done.contains(&Done::Went(Place::SetUp)));
        // Nothing runs by itself, and the check only asks the plugin, once at a time.
        let sent = |drawn: &Runtime<Window>| {
            let calls = drawn.state.done.iter().filter_map(|done| match done {
                Done::Sent(Command::Setups { method, .. }) if method != "look" => Some(method.clone()),
                _ => None,
            });
            calls.collect::<Vec<_>>()
        };
        assert_eq!(sent(&drawn), Vec::<String>::new());
        click(&mut drawn, "check-pass");
        click(&mut drawn, "check-pass");
        assert_eq!(sent(&drawn), ["check_sign_in"]);
        let ticket = drawn.state.tools().deciding.last().copied();
        let why = "Your own sign-in at Proton Pass can't read pass://agents/lighthouse/token.";
        let answer = Err(DisplayRefusal::Refused(why.into()));
        drawn.update(|s, tx| hear(s, &Update::Setups { ticket, directory: HOME.into(), answer }, tx));
        assert!(drawn.state.done.iter().any(|done| matches!(done, Done::Said(said) if said.contains(why))));
        drawn.frame(0.1);
        click(&mut drawn, "check-pass");
        assert_eq!(sent(&drawn).len(), 2);
    }

    #[test]
    fn a_secret_that_agents_cannot_open_yet_is_said_at_once() {
        let mut stage = stage(Look::dark());
        let mut found = crate::scenes::found();
        found.pass.opens = Some(vec!["pass://agents/lighthouse".into()]);
        stage.tools_mut().found(HOME.into(), Ok(found));
        let mut setups = stage.setups().clone();
        let own = setups.projects.get_mut(HOME).unwrap();
        own.secrets.clear();
        own.secrets.insert("OPEN".into(), "pass://agents/lighthouse/key".to_owned().try_into().unwrap());
        setups.general.secrets.clear();
        stage.change_setups(setups);
        let mut drawn = draw(stage, SIZE, project);
        assert!(words(&mut drawn).contains("sign-in at Proton Pass works"));
        // The page needs no answer of the server for it.
        write(&mut drawn, "secret-name", "LAMP_KEY");
        write(&mut drawn, "secret-place", "pass://agents/lamp/key");
        click(&mut drawn, "add-secret");
        drawn.frame(0.1);
        let said = words(&mut drawn);
        assert!(said.contains("Agents can't open LAMP_KEY yet"), "{said}");
        click(&mut drawn, "set-up-pass");
        assert!(drawn.state.done.contains(&Done::Went(Place::SetUp)));
    }

    #[test]
    fn a_token_that_ended_is_said_and_one_that_works_says_until_when() {
        let why = "The agents' sign-in at Proton Pass ended on 2026-12-28.";
        let said = words(&mut draw(without_pass(Look::dark(), PassState::Ended, why), SIZE, project));
        assert!(said.contains(why) && said.contains("Until this is done, no command"), "{said}");
        let mut drawn = page(project);
        assert!(words(&mut drawn).contains("works. It ends on 2027-03-29."));
        // A week before, the way to a new one is there while the old one still works.
        let mut soon = crate::scenes::found();
        soon.pass.soon = true;
        drawn.update(|s, _| s.tools_mut().found(HOME.into(), Ok(soon)));
        drawn.frame(0.1);
        assert!(words(&mut drawn).contains("ends on 2027-03-29. After that, no command"));
        assert!(drawn.presented("set-up-pass").is_some());
        let mut unknown = crate::scenes::found();
        unknown.pass.ends = None;
        drawn.update(|s, _| s.tools_mut().found(HOME.into(), Ok(unknown)));
        drawn.frame(0.1);
        let said = words(&mut drawn);
        assert!(said.contains("When it ends isn't known. It lasts as long as you chose"), "{said}");
    }

    #[test]
    fn the_agents_sign_in_can_be_in_another_place() {
        let place =
            |drawn: &Runtime<Window>| drawn.state.setups().agents_token.as_ref().map(|one| one.reference().to_owned());
        let mut drawn = page(general);
        click(&mut drawn, "remove-token");
        assert_eq!(place(&drawn), None);
        assert!(words(&mut drawn).contains(types::AGENTS_TOKEN));
        write(&mut drawn, "token-place", "pst_hunter2");
        click(&mut drawn, "add-token");
        assert!(place(&drawn).is_none() && !words(&mut drawn).contains("hunter2"));
        write(&mut drawn, "token-place", "pass://Own/agents/token");
        click(&mut drawn, "add-token");
        assert_eq!(place(&drawn).as_deref(), Some("pass://Own/agents/token"));
        assert!(!words(&mut page(project)).contains("The app reads it from there."));
    }

    #[test]
    fn a_setup_that_something_else_changed_is_put_back_or_kept() {
        for (button, decided) in [("put-back", "put back"), ("keep-it", "keep")] {
            let mut drawn = draw(changed(Look::dark()), SIZE, general);
            assert!(words(&mut drawn).contains("Something outside the app changed"));
            click(&mut drawn, button);
            assert_eq!(drawn.state.part.decided, [decided]);
            assert!(!words(&mut drawn).contains("Something outside the app changed"));
        }
    }

    #[test]
    fn a_variable_that_looks_like_a_secret_is_warned_about() {
        let mut drawn = page(project);
        assert!(!words(&mut drawn).contains("This looks like a secret"));
        write(&mut drawn, "variable-name", "LAMP_PASSWORD");
        write(&mut drawn, "variable-value", "hunter2");
        click(&mut drawn, "add-variable");
        assert!(words(&mut drawn).contains("This looks like a secret"));
    }

    #[test]
    fn a_project_does_without_a_general_line_and_gets_it_back() {
        let mut drawn = page(project);
        click(&mut drawn, "without-secret-MAP_TOKEN");
        assert!(drawn.state.setups().of(HOME).secrets.is_empty());
        assert_eq!(drawn.state.setups().general.secrets.len(), 1);
        click(&mut drawn, "back-variable-MAP_TOKEN");
        assert_eq!(drawn.state.setups().of(HOME).secrets.len(), 1);
        click(&mut drawn, "back-command-sweep");
        assert!(drawn.state.setups().of(HOME).commands.contains_key("sweep"));
    }

    #[test]
    fn worktree_commands_and_switches_are_changed_and_put_back() {
        let mut drawn = page(project);
        write(&mut drawn, "made", "just setup");
        click(&mut drawn, "add-made");
        assert_eq!(own(&drawn).worktree_made, Some(vec!["bun install".into(), "just setup".into()]));
        click(&mut drawn, "made-remove-0");
        assert_eq!(own(&drawn).worktree_made, Some(vec!["just setup".into()]));
        click(&mut drawn, "back-made");
        assert_eq!(own(&drawn).worktree_made, None);
        click(&mut drawn, "switch-server-weather");
        assert!(own(&drawn).servers["weather"]);
        click(&mut drawn, "back-server-weather");
        assert!(!own(&drawn).servers.contains_key("weather"));
    }

    fn saved(drawn: &Runtime<Window>) -> (String, types::tracker::Rule) {
        match drawn.state.done.last() {
            Some(Done::Saved(Change::Save { id, content: Content::Rule(rule), revision: 1 })) => {
                (id.clone(), rule.clone())
            }
            other => panic!("no rule was saved: {other:?}"),
        }
    }

    #[test]
    fn a_suggestion_is_accepted_for_one_project_or_all_with_other_words_or_waved_away() {
        let mut drawn = page(project);
        click(&mut drawn, "accept-here-rule_new");
        let (id, rule) = saved(&drawn);
        assert_eq!((id.as_str(), rule.state, rule.project.as_deref()), ("rule_new", RuleState::On, Some("project_1")));
        click(&mut drawn, "rewrite-rule_new");
        drawn.state.tools_mut().rewriting.as_mut().unwrap().1 = TextEdit::new("Read the plan first.");
        drawn.frame(0.0);
        click(&mut drawn, "accept-all-rule_new");
        let (_, rule) = saved(&drawn);
        assert_eq!((rule.text.as_str(), rule.state, rule.project), ("Read the plan first.", RuleState::On, None));
        click(&mut drawn, "wave-away-rule_new");
        assert_eq!(drawn.state.done.last(), Some(&Done::Saved(Change::Remove { id: "rule_new".into(), revision: 1 })));
    }

    /// It was typed before the field was gone from the screen, and comes after.
    #[test]
    fn a_letter_that_comes_too_late_goes_into_no_rule() {
        // The next frame takes the letter in, and `change` happens before that.
        let letter_then = |drawn: &mut Runtime<Window>, change: fn(&mut Window)| {
            drawn.key(rune::KeyEvent { key: rune::Key::Text("q".into()), mods: rune::Mods::NONE });
            change(&mut drawn.state);
            drawn.frame(1.0 / 60.0);
        };
        let words = |drawn: &Runtime<Window>| drawn.state.tools().rewriting.as_ref().unwrap().1.text.clone();
        let open = || {
            let mut drawn = page(project);
            click(&mut drawn, "rewrite-rule_new");
            click(&mut drawn, "words-rule_new");
            drawn
        };
        let mut drawn = open();
        let before = words(&drawn);
        letter_then(&mut drawn, |_| ());
        assert_ne!(words(&drawn), before, "the field has the keyboard");
        letter_then(&mut drawn, |s| s.tools_mut().rewriting = Some(("rule_other".into(), TextEdit::new("Mine."))));
        assert_eq!(words(&drawn), "Mine.", "another rule is being changed");
        letter_then(&mut open(), |s| s.tools_mut().rewriting = None);
    }

    /// Every rule that was saved, by its id.
    fn states(drawn: &Runtime<Window>) -> Vec<(String, RuleState)> {
        let changes = drawn.state.done.iter().map(|done| match done {
            Done::Saved(Change::Save { id, content: Content::Rule(rule), revision: 1 }) => (id.clone(), rule.state),
            other => panic!("this isn't a rule that was saved: {other:?}"),
        });
        changes.collect()
    }

    /// The tracker made the last change, or refused it.
    fn answer(drawn: &mut Runtime<Window>, done: bool) {
        let ticket = Ticket(drawn.state.done.len() as u64);
        let why = types::Refusal::Failed("It can't.".into());
        let update = if done { tracker::Update::Done(ticket) } else { tracker::Update::Refused { ticket, why } };
        hear_tracker(&mut drawn.state, &update, &mut Tx::default());
    }

    #[test]
    fn a_rule_takes_the_place_of_another_only_for_the_same_projects_and_once_it_holds() {
        let on = ("rule_new".to_owned(), RuleState::On);
        let off = ("rule_short".to_owned(), RuleState::Off);
        let fresh = || draw(contradicting(Look::dark()), SIZE, project);
        // The old one is for all projects. For all, the new one takes its place, once the tracker has it.
        let mut drawn = fresh();
        let said = words(&mut drawn);
        assert!(said.contains("Taken for Lighthouse, the new one is an exception there."), "{said}");
        click(&mut drawn, "accept-all-rule_new");
        assert_eq!(states(&drawn), std::slice::from_ref(&on));
        answer(&mut drawn, true);
        assert_eq!(states(&drawn), [on.clone(), off]);
        // When the tracker refuses the new one, the old one stays.
        let mut drawn = fresh();
        click(&mut drawn, "accept-all-rule_new");
        answer(&mut drawn, false);
        assert_eq!(states(&drawn), std::slice::from_ref(&on));
        // For one project it is an exception, and the old one stays.
        let mut drawn = fresh();
        click(&mut drawn, "accept-here-rule_new");
        answer(&mut drawn, true);
        assert_eq!(states(&drawn), [on]);
        // One that contradicts nothing takes nothing with it.
        let mut drawn = fresh();
        click(&mut drawn, "switch-rule_dusk");
        answer(&mut drawn, true);
        assert_eq!(states(&drawn), [("rule_dusk".to_owned(), RuleState::On)]);
    }

    /// The new rule was taken in the place of the old one, for all projects.
    #[test]
    fn a_rule_that_is_switched_on_again_says_what_becomes_of_the_other() {
        let mut stage = contradicting(Look::dark());
        let mut records: Vec<tracker::Record> = stage.store().records.iter().cloned().collect();
        for record in &mut records {
            let Content::Rule(rule) = &mut record.content else { continue };
            match record.id.as_str() {
                "rule_new" => (rule.state, rule.project) = (RuleState::On, None),
                "rule_short" => rule.state = RuleState::Off,
                _ => {}
            }
        }
        stage.hear_tracker(tracker::Update::All(records));
        let mut drawn = draw(stage, SIZE, general);
        let said = words(&mut drawn);
        assert!(said.contains("It is switched off when you switch on the one above") && !said.contains("the new one"));
        click(&mut drawn, "switch-rule_short");
        answer(&mut drawn, true);
        assert_eq!(states(&drawn), [("rule_short".into(), RuleState::On), ("rule_new".into(), RuleState::Off)]);
    }

    #[test]
    fn the_more_special_rule_wins_in_its_project() {
        let mut stage = contradicting(Look::dark());
        let new = stage.store().records.get("rule_new").unwrap().clone();
        let Content::Rule(new) = new.content else { unreachable!("it is a rule") };
        let becomes = |stage: &Window, project: Option<&str>| {
            let taken = tracker::Rule { project: project.map(str::to_owned), ..new.clone() };
            let records = &stage.store().records;
            let found = contradicted(records, "rule_new", &taken);
            let off = switched_off(records, "rule_new", &taken).len();
            (found.iter().map(|one| (one.id.clone(), one.becomes)).collect::<Vec<_>>(), off)
        };
        let old = |becomes| vec![("rule_short".to_owned(), becomes)];
        assert_eq!(becomes(&stage, Some("project_1")), (old(Becomes::HoldsElsewhere), 0));
        assert_eq!(becomes(&stage, None), (old(Becomes::Off), 1));
        // Now the old one is for one project.
        let mut record = stage.store().records.get("rule_short").unwrap().clone();
        let Content::Rule(rule) = &mut record.content else { unreachable!("it is a rule") };
        rule.project = Some("project_1".into());
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
        assert_eq!(becomes(&stage, None), (old(Becomes::HoldsThere), 0));
        assert_eq!(becomes(&stage, Some("project_1")), (old(Becomes::Off), 1));
        assert_eq!(becomes(&stage, Some("project_2")), (vec![], 0));
    }

    #[test]
    fn the_list_switches_leads_back_and_is_written_into_the_project() {
        let mut drawn = page(project);
        let said = words(&mut drawn);
        assert!(said.contains("Write short commit messages") && !said.contains("Only for the garden."), "{said}");
        click(&mut drawn, "switch-rule_rooms");
        assert_eq!(saved(&drawn).1.state, RuleState::Off);
        click(&mut drawn, "source-rule_rooms");
        assert!(matches!(drawn.state.done.last(), Some(Done::Went(Place::Message(_)))));
        click(&mut drawn, "write-rules");
        click(&mut drawn, "write-setup");
        let wrote = &drawn.state.part.wrote;
        // Only what holds, and only what is this project's own.
        assert_eq!(
            (wrote[0].1, wrote[0].2.as_str()),
            (Block::Rules, "## Rules\n\n- Name every lamp after its room.\n")
        );
        assert!(wrote[1].2.contains("bun install") && !wrote[1].2.contains("pass://"));
        let mut general = page(general);
        assert!(!words(&mut general).contains("Name every lamp"));
    }
}
