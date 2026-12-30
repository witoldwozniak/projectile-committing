use host::{Host, Place, Scene, Stage};
use look::Look;
use rune::{Cx, El, Tx, col};
use types::tracker::{Author, Content, Mark, MessageRef, Project, ProjectState, Record, Rule, RuleState};
use types::{Reach, Setups, recordings};

use crate::found::{Pass, PassState};
use crate::rules::section_of;
use crate::{Block, Differs, Found, Run, State, ToolsHost, view};

const LIGHTHOUSE: &str = "/work/lighthouse";
const SIZE: (f32, f32) = (1100.0, 2490.0);

/// What the pages asked of the window beyond [`host::Done`].
#[derive(Default)]
pub(crate) struct Tools {
    state: State,
    setups: Setups,
    differs: Option<Differs>,
    /// What the user decided about that.
    pub(crate) decided: Vec<&'static str>,
    pub(crate) ran: Vec<Run>,
    pub(crate) wrote: Vec<(String, Block, String)>,
}

pub(crate) type Window = Stage<Tools>;

impl ToolsHost for Window {
    fn tools(&self) -> &State {
        &self.part.state
    }
    fn tools_mut(&mut self) -> &mut State {
        &mut self.part.state
    }
    fn setups(&self) -> &Setups {
        &self.part.setups
    }
    fn change_setups(&mut self, setups: Setups) {
        self.part.setups = setups;
    }
    fn differs(&self) -> Option<Differs> {
        self.part.differs.clone()
    }
    fn put_back(&mut self) {
        self.part.differs = None;
        self.part.decided.push("put back");
    }
    fn keep_it(&mut self) {
        self.part.differs = None;
        self.part.decided.push("keep");
    }
    fn back(&mut self, tx: &mut Tx) {
        self.go(Place::Home, tx);
    }
    fn terminal(&mut self, run: Run, _: &mut Tx) {
        self.part.ran.push(run);
    }
    fn write(&mut self, home: &str, block: Block, text: String) {
        self.part.wrote.push((home.to_owned(), block, text));
    }
    fn anywhere(&self) -> Option<String> {
        Some(LIGHTHOUSE.to_owned())
    }
}

pub(crate) fn scenes() -> Vec<Scene> {
    vec![
        Scene::new("tools/general", "What agents have to work with in all projects", SIZE, stage, general),
        Scene::new("tools/project", "A project's page, with lines of its own", (1100.0, 3000.0), stage, project),
        Scene::new(
            "tools/signed-out",
            "A sign-in that is missing, a tool that is too old and a secret that can't be read",
            (1100.0, 700.0),
            troubled,
            project,
        ),
        Scene::new(
            "tools/token-refused",
            "A token that GitHub refuses, where a sign-in in a terminal doesn't help",
            (1100.0, 620.0),
            |look| refused(look, "gh"),
            project,
        ),
        Scene::new(
            "tools/pass-missing",
            "The way to a sign-in for agents at Proton Pass",
            (900.0, 340.0),
            |look| without_pass(look, PassState::Missing, MISSING),
            secrets_alone,
        ),
        Scene::new(
            "tools/pass-ended",
            "The agents' token has ended",
            (900.0, 340.0),
            |look| without_pass(look, PassState::Ended, "The agents' token for Proton Pass ended on 2026-12-28."),
            secrets_alone,
        ),
        Scene::new("tools/pass-closed", "A secret that agents can't open yet", (900.0, 340.0), closed, secrets_alone),
        Scene::new(
            "tools/changed",
            "The setup was changed by something else, and the user decides",
            (1100.0, 420.0),
            changed,
            general,
        ),
        Scene::new(
            "tools/envrc",
            "The user reads an .envrc before they allow it",
            (900.0, 560.0),
            |look| {
                let mut stage = stage(look);
                let mut found = found();
                let envrc = found.envrc.as_mut().expect("the example has one");
                envrc.text = Some("export LAMPS=2\nPATH_add bin\nsource_env ../common/.envrc\n# caf\u{e9}\n".into());
                let sees = envrc.file.clone().zip(envrc.mark.clone());
                stage.part.state.found(LIGHTHOUSE.into(), Ok(found));
                stage.part.state.reading = sees;
                stage
            },
            variables_alone,
        ),
        Scene::new(
            "tools/contradiction",
            "A suggested rule that contradicts one that holds",
            (900.0, 450.0),
            contradicting,
            rules_alone,
        ),
    ]
    .into_iter()
    .chain(crate::accounts::scenes())
    .collect()
}

/// The example of the format.
pub(crate) fn found() -> Found {
    let example = include_str!("../../../format/setups/look.json");
    let example: serde_json::Value = serde_json::from_str(example).expect("it is JSON");
    Found::read(&example["response"]["output"]).expect("it is what the plugin answers")
}

fn rule(id: &str, project: Option<&str>, text: &str, state: RuleState) -> Record {
    let mark = |by| Mark { by, at: 1_798_468_558_000 };
    Record {
        id: id.to_owned(),
        revision: 1,
        changed_from: None,
        made: mark(Author::Agent(recordings::LIGHTHOUSE_COORDINATOR.into())),
        changed: mark(Author::User),
        content: Content::Rule(Rule {
            project: project.map(str::to_owned),
            text: text.to_owned(),
            state,
            from: message(),
            against: None,
        }),
    }
}

fn message() -> MessageRef {
    MessageRef { session: recordings::LIGHTHOUSE_COORDINATOR.into(), message: "msg_guide".into() }
}

pub(crate) fn stage(look: Look) -> Window {
    let place = Place::Session(recordings::LIGHTHOUSE_COORDINATOR.into());
    let mut stage = Stage::new(Tools::default(), look, &recordings::lighthouse(), place);
    let example = include_str!("../../../format/setups.json");
    stage.part.setups = serde_json::from_str(example).expect("a test of the format reads it");
    stage.part.setups.general.tools.insert("podman".into(), Reach::AlwaysAsk);
    stage.part.state.found(LIGHTHOUSE.into(), Ok(found()));
    let project = Record {
        content: Content::Project(Project {
            name: "Lighthouse".into(),
            directory: LIGHTHOUSE.into(),
            state: ProjectState::Active,
        }),
        ..rule("project_1", None, "", RuleState::On)
    };
    let records = vec![
        project,
        rule("rule_rooms", Some("project_1"), "Name every lamp after its room.", RuleState::On),
        rule("rule_short", None, "Write short commit messages in the present tense.", RuleState::On),
        rule("rule_dusk", Some("project_1"), "Ask before you change when the lamps light up.", RuleState::Off),
        rule("rule_new", Some("project_1"), "Read docs/rooms.md before you write about a room.", RuleState::Suggested),
        rule("rule_other", Some("project_2"), "Only for the garden.", RuleState::On),
    ];
    stage.hear_tracker(types::tracker::Update::All(records));
    stage
}

/// The suggestion contradicts a rule that holds for all projects.
pub(crate) fn contradicting(look: Look) -> Window {
    let mut stage = stage(look);
    let text = "Write long commit messages that say why.";
    let mut new = rule("rule_new", Some("project_1"), text, RuleState::Suggested);
    let Content::Rule(content) = &mut new.content else { unreachable!("it is a rule") };
    content.against = Some("rule_short".into());
    let mut records: Vec<Record> = stage.store().records.iter().cloned().collect();
    records.retain(|record| record.id != "rule_new");
    records.push(new);
    stage.hear_tracker(types::tracker::Update::All(records));
    stage
}

/// Something else changed the setup.
pub(crate) fn changed(look: Look) -> Window {
    let mut stage = stage(look);
    stage.part.differs = Some(Differs {
        says: "Something outside the app changed what agents have to work with, and nothing was taken over: general > tools > gh (was \"Not at all\", now \"Freely\").".into(),
        lines: vec!["general > tools > gh (was \"Not at all\", now \"Freely\")".into()],
        can_stay: true,
    });
    stage
}

/// The token that a tool was given is refused.
pub(crate) fn refused(look: Look, tool: &str) -> Window {
    let mut stage = stage(look);
    let mut example: serde_json::Value =
        serde_json::from_str(include_str!("../../../format/setups/look.json")).expect("it is JSON");
    let tools = example["response"]["output"]["tools"].as_array_mut().expect("a list");
    let tool = tools.iter_mut().find(|one| one["name"] == tool).expect("it is in the example");
    (tool["installed"]["token"], tool["installed"]["signed_in"]) = (true.into(), false.into());
    stage.part.state.found(LIGHTHOUSE.into(), Found::read(&example["response"]["output"]));
    stage
}

fn troubled(look: Look) -> Window {
    let mut stage = stage(look);
    let mut found = found();
    let page = "The page \"What agents have to work with\" of this project says under \"Secrets\" what to do.";
    found.problems = vec![format!(
        "No command of an agent runs in this project now, because the secret for MAP_TOKEN can't be read. Look whether pass://agents/maps/token is there, and whether the agents' token opens that vault. {page} It says: no such item"
    )];
    stage.part.state.found(LIGHTHOUSE.into(), Ok(found));
    stage
}

/// The agents' sign-in at Proton Pass doesn't work.
pub(crate) fn without_pass(look: Look, state: PassState, why: &str) -> Window {
    let mut stage = stage(look);
    let mut found = found();
    found.pass = Pass { state, ends: None, soon: false, why: Some(why.into()), opens: None };
    stage.part.state.found(LIGHTHOUSE.into(), Ok(found));
    stage
}

/// A secret was added since the agents' sign-in was made.
fn closed(look: Look) -> Window {
    let mut stage = stage(look);
    let mut found = found();
    found.pass.opens = Some(Vec::new());
    stage.part.state.found(LIGHTHOUSE.into(), Ok(found));
    stage
}

pub(crate) const MISSING: &str = "Agents aren't signed in to Proton Pass. The app found no token for them at pass://agents/lighthouse/token when it started, or when you last pressed \"Check\".";

fn secrets_alone(s: &Window, _: &mut Cx<Window>) -> El {
    let list = crate::page::secrets_of(s, Some(LIGHTHOUSE));
    col().w_full().h_full().padding(look::space::L).fill(s.look().chat).child(list)
}

fn variables_alone(s: &Window, _: &mut Cx<Window>) -> El {
    let list = crate::page::variables_of(s, Some(LIGHTHOUSE));
    col().w_full().h_full().padding(look::space::L).fill(s.look().chat).child(list)
}

pub(crate) fn general(s: &Window, cx: &mut Cx<Window>) -> El {
    s.pages.room(cx.window_size().0);
    view(s, None)
}

pub(crate) fn project(s: &Window, cx: &mut Cx<Window>) -> El {
    s.pages.room(cx.window_size().0);
    view(s, Some(LIGHTHOUSE))
}

fn rules_alone(s: &Window, cx: &mut Cx<Window>) -> El {
    s.pages.room(cx.window_size().0);
    let list = section_of(s, Some(LIGHTHOUSE));
    col().w_full().h_full().padding(look::space::L).fill(s.look().chat).child(list)
}
