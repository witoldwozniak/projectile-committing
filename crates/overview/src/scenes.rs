//! Scenes for the gallery, and the window that they and the tests use: three projects whose Coordinators reported.

use host::{Host as _, Place, Scene, Stage};
use look::{Look, space};
use rune::{Cx, El, col, row, spacer};
use serde_json::{Map, Value};
use types::tracker::{
    self, Author, Content, Project as Tracked, ProjectState, Record, Report, Task, TaskState, sample,
};
use types::{ModelChoice, Outcome, Project, Session, Time, Update};

use crate::kept::{Asked, Failed, Kept, Said};
use crate::policy::MINUTE;
use crate::{OverviewHost, PART, State, action, view};

pub const NOW: Time = 1_800_000_000_000;
pub const PROJECTS: [&str; 3] = ["Lighthouse", "Garden", "Harbor"];

pub type Window = Stage<State>;

impl OverviewHost for Window {
    fn overview(&self) -> &State {
        &self.part
    }
    fn overview_mut(&mut self) -> &mut State {
        &mut self.part
    }
    fn in_front(&self) -> bool {
        #[cfg(test)]
        return !self.part.behind;
        #[cfg(not(test))]
        true
    }
    fn project_icon(&self, home: &str, side: f32) -> El {
        // Its key shows that the window was asked: it knows the projects' own pictures.
        look::project(self.look(), self.store().projects.name(home), side).key(format!("icon-{home}"))
    }
    fn change_overview(&mut self, change: &mut dyn FnMut(&mut Map<String, Value>)) -> Result<(), String> {
        #[cfg(test)]
        if self.part.full {
            return Err("the disk is full".into());
        }
        let mut entries = match self.kept.remove(PART) {
            Some(Value::Object(entries)) => entries,
            None => Map::new(),
            Some(other) => panic!("{other}"),
        };
        change(&mut entries);
        self.kept.insert(PART.into(), Value::Object(entries));
        Ok(())
    }
}

pub fn folder(project: &str) -> String {
    format!("/work/{}", project.to_lowercase())
}

/// The session of the project's Coordinator.
pub fn coordinator(project: &str) -> String {
    format!("ses_{}", project.to_lowercase())
}

pub fn project_id(project: &str) -> String {
    format!("project_{}", project.to_lowercase())
}

/// A report `ago` before now.
pub fn report(id: &str, project: &str, by: Author, ago: Time, [now, waits, next]: [&str; 3]) -> Record {
    let content = Content::Report(Report {
        project: project_id(project),
        now: now.into(),
        waits: waits.into(),
        next: next.into(),
    });
    sample(id, by, NOW - ago, content)
}

pub fn by(project: &str) -> Author {
    Author::Agent(coordinator(project))
}

/// The projects, a Coordinator in each and their records, without any report.
pub fn window(look: Look, reports: Vec<Record>) -> Window {
    let mut stage = Stage::new(State::default(), look, &[], Place::Home);
    stage.now = NOW;
    let project = |name: &str| Project {
        id: format!("prj_{}", name.to_lowercase()),
        name: name.into(),
        directory: folder(name),
        ..Project::default()
    };
    stage.hear(Update::Projects(PROJECTS.map(project).into()));
    let mut records = Vec::new();
    for (at, name) in PROJECTS.into_iter().enumerate() {
        let idle = NOW - (1 + at as Time) * MINUTE;
        stage.hear(Update::Session(Box::new(Session {
            id: coordinator(name),
            project: Some(project(name).id),
            title: "coordinator".into(),
            directory: folder(name),
            model: Some(ModelChoice { provider: "standin".into(), id: "standin".into(), effort: None }),
            created: idle - 60 * MINUTE,
            idle: Some(idle),
            viewed: Some(idle),
            outcome: Some(Outcome::Succeeded),
            ..Session::default()
        })));
        let content = Tracked { name: name.into(), directory: folder(name), state: ProjectState::Active };
        records.push(sample(&project_id(name), Author::User, NOW - 90 * MINUTE, Content::Project(content)));
    }
    stage.store.arrange(&[]);
    stage.hear(Update::Limits(Vec::new()));
    records.extend(reports);
    tell(&mut stage, tracker::Update::All(records));
    stage
}

pub fn tell(stage: &mut Window, update: tracker::Update) {
    stage.hear_tracker(update.clone());
    crate::hear_tracker(stage, &update, &mut rune::Tx::default());
}

fn reports() -> Vec<Record> {
    let lamp = ["The lamp turns. Its two tests pass.", "", "The stairs."];
    let boats = ["Boats stop at the pier.", "Whether the ferry may sail at night.", "Nothing until that is answered."];
    let reports = vec![
        report("report_1", "Lighthouse", by("Lighthouse"), 50 * MINUTE, ["The lamp is being built.", "", "Its tests."]),
        report("report_2", "Lighthouse", by("Lighthouse"), 9 * MINUTE, lamp),
        report("report_3", "Garden", by("Garden"), 70 * MINUTE, ["The beds load twice as fast.", "", "The map."]),
        report("report_4", "Garden", by("Garden"), 2 * MINUTE, ["The map is drawn.", "", "The paths."]),
        report("report_5", "Harbor", by("Harbor"), 25 * MINUTE, boats),
    ];
    // The tracker counts every change.
    (1..).zip(reports).map(|(revision, report)| Record { revision, ..report }).collect()
}

fn said(project: &str, text: &str, ago: Time, (report, reported): (&str, Time), reports: usize) -> (String, Said) {
    let said = Said {
        text: text.into(),
        at: NOW - ago,
        home: folder(project),
        report: report.into(),
        revision: report.trim_start_matches("report_").parse().expect("they are numbered"),
        reported: NOW - reported,
        words: String::new(),
        reports,
        others: 0,
    };
    (project_id(project), said)
}

fn keep(stage: &mut Window, kept: Kept) {
    let mut entries = Map::new();
    kept.write(&mut entries);
    stage.keep(PART, Value::Object(entries));
    stage.part.kept = kept;
}

fn written(look: Look) -> Window {
    let mut stage = window(look, reports());
    let said = [
        said(
            "Lighthouse",
            "The lamp was built and turns, and its two tests pass. The stairs come next.",
            8 * MINUTE,
            ("report_2", 9 * MINUTE),
            2,
        ),
        said(
            "Garden",
            "The beds load twice as fast as before. The map is next.",
            65 * MINUTE,
            ("report_3", 70 * MINUTE),
            1,
        ),
        said(
            "Harbor",
            "Boats stop at the pier now. The report asks whether the ferry may sail at night, and nothing goes on until that is answered.",
            20 * MINUTE,
            ("report_5", 25 * MINUTE),
            1,
        ),
    ];
    keep(&mut stage, Kept { said: said.into(), ..Kept::default() });
    tell(
        &mut stage,
        tracker::Update::Record(Box::new(sample("task_1", by("Harbor"), NOW, Content::Task(Box::new(ferry()))))),
    );
    stage
}

/// A task that needs the user.
pub fn ferry() -> Task {
    Task {
        project: project_id("Harbor"),
        issue: None,
        goal: "Let the ferry sail at night".into(),
        agent: None,
        model: None,
        permissions: None,
        place: types::agents::Place::Folder(folder("Harbor")),
        check: "It sails".into(),
        state: TaskState::NeedsUser,
        session: None,
        commits: Vec::new(),
        pull_requests: Vec::new(),
        position: 1.0,
    }
}

fn reading(look: Look) -> Window {
    let mut stage = written(look);
    let asked = Some(Asked { project: project_id("Garden"), at: NOW - 2_000 });
    let kept = Kept { asked, ..stage.part.kept.clone() };
    keep(&mut stage, kept);
    stage
}

fn failed(look: Look) -> Window {
    let mut stage = written(look);
    let failed =
        Failed { at: NOW - 4 * MINUTE, why: "Usage limit reached".into(), model: "standin/standin".into(), times: 1 };
    let failed = [(project_id("Garden"), failed)].into();
    let kept = Kept { failed, ..stage.part.kept.clone() };
    keep(&mut stage, kept);
    let stranger =
        Record { revision: 6, ..report("report_6", "Harbor", by("Garden"), MINUTE, ["All is well.", "", ""]) };
    tell(&mut stage, tracker::Update::Record(Box::new(stranger)));
    stage
}

/// The first look: one is read right now, one waits for its turn, and about the third only others wrote.
fn new(look: Look) -> Window {
    let stranger = report("report_5", "Harbor", by("Garden"), 25 * MINUTE, ["All is well.", "", ""]);
    let mut all = reports();
    all.retain(|report| report.id != "report_5");
    all.push(Record { revision: 5, ..stranger });
    let mut stage = window(look, all);
    let asked = Some(Asked { project: project_id("Lighthouse"), at: NOW - 2_000 });
    keep(&mut stage, Kept { asked, ..Kept::default() });
    stage
}

/// New reports, and nobody can sum them up now.
fn held_up(look: Look) -> Window {
    let mut stage = written(look);
    stage.hear(Update::Offline("Nobody answers.".into()));
    stage
}

fn away(look: Look) -> Window {
    let mut stage = written(look);
    tell(&mut stage, tracker::Update::Offline("Nobody answers.".into()));
    stage
}

fn cannot(look: Look) -> Window {
    let mut stage = written(look);
    stage.part.cannot = true;
    stage
}

/// As the start screen draws it, under its heading.
pub fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    let look = s.look();
    let title = view(s).map(|content| {
        let heading = rune::text("Overview").role("heading").font(look::text::TITLE).color(look.text);
        let heading = row().w_full().items_center().gap(space::S).child(heading).child(spacer()).children(action(s));
        col().w_full().max_w(832.0).gap(space::S).child(heading).child(content)
    });
    col().w_full().h_full().items_center().padding(space::XL).fill(look.chat).children(title)
}

pub fn scenes() -> Vec<Scene> {
    const PAGE: (f32, f32) = (880.0, 520.0);
    vec![
        Scene::new(
            "overview/written",
            "A statement for each project, and one that needs the user",
            PAGE,
            written,
            draw,
        ),
        Scene::new("overview/new", "The first look: nothing was summed up before", PAGE, new, draw),
        Scene::new("overview/held-up", "New reports while OpenCode isn't there", PAGE, held_up, draw),
        Scene::new("overview/reading", "A model reads the new report of a project", PAGE, reading, draw),
        Scene::new(
            "overview/failed",
            "The last try failed, and a report of a stranger is left out",
            PAGE,
            failed,
            draw,
        ),
        Scene::new("overview/away", "Without the tracker: what was written before", PAGE, away, draw),
        Scene::new("overview/cannot", "A server that can't have a text written", PAGE, cannot, draw),
        Scene::new(
            "overview/narrow",
            "A very small phone, with a long reason without spaces",
            (280.0, 900.0),
            |look| {
                let mut stage = failed(look.for_touch());
                let mut kept = stage.part.kept.clone();
                kept.failed.values_mut().for_each(|failed| failed.why = "Model.not.found.".repeat(12));
                keep(&mut stage, std::mem::take(&mut kept));
                stage
            },
            draw,
        ),
        Scene::new("overview/phone", "The same on a phone", (390.0, 760.0), |look| written(look.for_touch()), draw),
    ]
}
