use super::*;
use crate::kept::{Dragged, Settled, Target};
use crate::sample;
use crate::shelf::List;
use host::Stage;
use look::{Look, text};
use rune::{Cx, col};
use types::agents::PermissionMode;
use types::recordings::{self, LIGHTHOUSE_COORDINATOR};

pub(crate) type Window = Stage<State>;

impl ProjectsHost for Window {
    fn marks(&mut self, query: &str) {
        self.kept.insert("marks".into(), query.into());
    }
    fn shows_work(&self, session: &str) -> bool {
        self.kept.get("work").is_some_and(|shown| shown == session)
    }
    fn show_work(&mut self, session: &str, shows: bool) {
        self.kept.insert("work".into(), if shows { session.into() } else { serde_json::Value::Null });
    }
    // As the overview keeps it.
    fn sums_up(&self) -> Option<bool> {
        Some(self.kept.get("overview").is_none_or(|kept| kept["only_on_click"] != true))
    }
    fn sum_up(&mut self, on: bool) {
        self.kept.insert("overview".into(), serde_json::json!({ "only_on_click": !on }));
    }
    fn stands_on(&self, place: &Place) -> String {
        if matches!(place, Place::Accounts(_)) { "Harbor Garden Orchard".into() } else { String::new() }
    }
    // As the window has it: a line of another part among ours.
    fn more_settings(&self) -> Vec<crate::MoreSettings> {
        let open = look::button(&self.look, "open-set-up", "Open").label("Open Set up");
        vec![crate::MoreSettings {
            key: "set-up",
            title: "Set up",
            about: "What the app needs from this computer, and what is missing.",
            words: "install installed programs email".into(),
            within: Some("agents"),
            content: open,
        }]
    }
    fn arrange(&mut self) {
        // What a scene opened without a conversation stays, unless it was taken off the list.
        let open = self.store.projects.order().to_vec();
        self.store.projects.decide(crate::decided(self));
        self.store.arrange(&open);
    }
    fn folder_is(&self, folder: &str) -> crate::OnDisk {
        self.part.folders.get(folder).copied().unwrap_or_default()
    }
    fn has_permissions(&self) -> Vec<String> {
        self.part.rules.clone()
    }
    fn permissions_move(&mut self, plan: &crate::Plan) -> Result<bool, String> {
        for step in &plan.steps {
            self.part
                .rules
                .iter_mut()
                .filter(|home| **home == step.part.home)
                .for_each(|home| home.clone_from(&step.to));
        }
        Ok(true)
    }
    fn folder_moved(&mut self, old: &str, new: &str, _: bool) {
        self.say(format!("Moved {old} to {new}"));
    }
    fn take_picture(&mut self, home: &str, file: Option<&std::path::Path>) {
        let bytes = file.map(|file| std::fs::read(file).expect("the test wrote it").into());
        crate::chose_picture(self, home, "a picture".into(), bytes);
    }
    fn projects(&self) -> &State {
        &self.part
    }
    fn projects_mut(&mut self) -> &mut State {
        &mut self.part
    }
    fn focused(&self) -> bool {
        #[cfg(test)]
        return !self.part.away;
        #[cfg(not(test))]
        true
    }
    fn listed(&self) -> bool {
        #[cfg(test)]
        return !self.part.unlisted;
        #[cfg(not(test))]
        true
    }
    fn open_duel(&mut self, duel: &str, _: &mut Tx) {
        self.say(format!("Opened {duel}"));
    }
    fn same_folders(&self) -> bool {
        true
    }
    fn leads(&self, session: &str) -> Option<bool> {
        let store = &self.store;
        let main = doing::home_of(self, session).and_then(|home| store.coordinator(home)).map(|main| &*main.id);
        let afresh = store.session(session).is_none() && self.draft(session).is_some_and(|draft| draft.afresh);
        main.map(|main| afresh || main == session)
    }
    fn written_in(&self, home: &str) -> Vec<&str> {
        let ours = |draft: &&types::Draft| {
            draft.words.is_some()
                && self.store.session(&draft.session).is_none()
                && self.store.projects.around(&draft.directory) == home
        };
        self.drafts.iter().filter(ours).map(|draft| &*draft.session).collect()
    }
    fn folder(&self, session: &str) -> Option<&str> {
        self.drafts.iter().find(|draft| draft.session == session).map(|draft| &*draft.directory)
    }
    fn state(&self, session: &str) -> types::State {
        self.store.state(session, self.draft(session).as_ref())
    }
    fn whole_state(&self, root: &str) -> types::State {
        self.store.whole_state(root, self.draft(root).as_ref())
    }
    fn again(&mut self) -> Option<serde_json::Value> {
        self.kept.get(kept::PART).cloned()
    }
    fn commands(&self, session: &str) -> Vec<Offered> {
        let offered = |name: &str, says: &str| Offered {
            id: name.into(),
            name: name.into(),
            says: says.into(),
            why_not: self.part.no_text_box.then(|| "Answer what waits here first.".into()),
        };
        let works = self.store.works(session).then(|| offered("stop", "Stops the agent"));
        let all = [
            offered("task", "Adds a task to the project"),
            offered("model", "Picks the provider and the model"),
            offered("usage", "Shows limits, tokens and cost"),
            offered("compact", "Makes room by summing up the conversation"),
            offered("review", "Reviews what changed since the last commit, file by file (Project)"),
        ];
        works.into_iter().chain(all).collect()
    }
    fn run_command(&mut self, session: &str, id: &str, _: &mut Tx) {
        let words = host::Insert::Text(format!("/{id}"));
        self.done.push(host::Done::Inserted(session.to_owned(), words));
    }
}

pub fn scenes() -> Vec<Scene> {
    const WINDOW: (f32, f32) = (1600.0, 900.0);
    const THREADS: (f32, f32) = (1100.0, 860.0);
    vec![
        Scene::new(
            "projects/window",
            "The strip with a folder open, the channels, chat and display",
            WINDOW,
            project,
            draw,
        ),
        Scene::new(
            "projects/swapped",
            "A folder closed, what was put away, the display in the center",
            WINDOW,
            swapped,
            draw,
        ),
        Scene::new("projects/narrow", "The channels are folded, behind a button", (900.0, 600.0), project, draw),
        Scene::new("projects/unfolded", "They lie over the chat until one is chosen", (700.0, 600.0), unfolded, draw),
        Scene::new("projects/dragging", "A project is dragged between two others", (420.0, 520.0), dragging, draw),
        Scene::new(
            "projects/edges",
            "Marks at the edge that point to what waits further down",
            (1300.0, 290.0),
            edges,
            draw,
        ),
        Scene::new("projects/threads", "Many threads are done", THREADS, |look| many_threads(look, 17, false), draw),
        Scene::new(
            "projects/threads-open",
            "The same, with those in sight",
            THREADS,
            |look| many_threads(look, 17, true),
            draw,
        ),
        Scene::new("projects/threads-none", "No thread is done", THREADS, |look| many_threads(look, 0, false), draw),
        Scene::new("projects/threads-asks", "One needs the user while many are done", THREADS, asks_among_many, draw),
        Scene::new(
            "projects/threads-phone",
            "Many threads are done, on a phone",
            (390.0, 844.0),
            |look| asks_among_many(look.for_touch()),
            list,
        ),
        Scene::new(
            "projects/threads-phone-open",
            "The same, with those in sight",
            (390.0, 844.0),
            |look| many_threads(look.for_touch(), 17, true),
            list,
        ),
        Scene::new("projects/home", "What waits, what went wrong, what ended, and the lists", WINDOW, start, draw),
        Scene::new("projects/home-quiet", "Home when nothing needs the user and nothing is new", WINDOW, quiet, draw),
        Scene::new("projects/home-busy", "Home with 13 projects and much of everything", WINDOW, busy, draw),
        Scene::new("projects/home-one", "Home with one project, after a night", WINDOW, one_night, draw),
        Scene::new("projects/home-denied", "What was denied while the user was away", WINDOW, denied, draw),
        Scene::new("projects/home-denied-phone", "The same on a phone", (390.0, 844.0), denied_on_a_phone, page),
        Scene::new("projects/denied-here", "The same above a text box", (760.0, 300.0), denied_here, above),
        Scene::new("projects/denied-here-narrow", "In a narrow column", (320.0, 320.0), denied_here, above),
        Scene::new("projects/home-narrow", "Home in a narrow window", (700.0, 900.0), start, draw),
        Scene::new("projects/home-phone", "Home on a phone", (390.0, 844.0), at_night_on_a_phone, page),
        Scene::new("projects/home-works", "Home with what works now opened", WINDOW, works_opened, draw),
        Scene::new("projects/home-tasks", "The tasks behind Home", WINDOW, |look| on(start(look), List::Tasks), draw),
        Scene::new(
            "projects/home-happened",
            "What happened, behind Home",
            WINDOW,
            |look| on(start(look), List::Happened),
            draw,
        ),
        Scene::new("projects/home-reports", "The reports behind Home, one of them opened", WINDOW, reports, draw),
        Scene::new("projects/home-wrong", "Home after much went wrong", WINDOW, went_wrong, draw),
        Scene::new(
            "projects/home-tasks-phone",
            "The tasks behind Home on a phone",
            (390.0, 844.0),
            |look| on(at_night_on_a_phone(look), List::Tasks),
            page,
        ),
        Scene::new(
            "projects/early",
            "A request is here before the conversation that it comes from",
            (900.0, 520.0),
            early,
            draw,
        ),
        Scene::new("projects/first", "Nothing was written yet, and there is no project", (900.0, 520.0), first, draw),
        Scene::new("projects/work", "Tasks to start, and reports to ask for", (1300.0, 1300.0), work, draw),
        Scene::new("projects/many", "Home with 13 projects", (1400.0, 1500.0), many, draw),
        Scene::new("projects/one", "Home with one project", (1400.0, 900.0), one, draw),
        Scene::new("projects/answer", "A thread whose Worker asked the user something", (1300.0, 500.0), answer, draw),
        Scene::new("projects/running", "Commands that an agent left running", (1300.0, 700.0), running, draw),
        Scene::new("projects/done", "The thread of a task that is done", (1300.0, 500.0), done, draw),
        Scene::new("projects/failed", "One that failed, with all about it", (1300.0, 700.0), failed, draw),
        Scene::new("projects/held", "A Worker that is held back after a missed change", (1300.0, 640.0), held, draw),
        Scene::new("projects/held-phone", "The same on Home of a phone", (375.0, 700.0), held_on_home, page),
        Scene::new(
            "projects/held-long",
            "The same with a long goal that nobody agreed to",
            (640.0, 500.0),
            held_long,
            draw,
        ),
        Scene::new("projects/renaming", "The name of a thread is written in place", (1300.0, 520.0), renaming, draw),
        Scene::new("projects/channel-menu", "The menu of a thread", (1300.0, 520.0), channel_menu, draw),
        Scene::new(
            "projects/afresh",
            "The main channel can't start afresh while threads need it",
            (1300.0, 620.0),
            afresh,
            draw,
        ),
        Scene::new("projects/proposals", "Many tasks that one agent proposes", (1300.0, 620.0), proposals, draw),
        Scene::new("projects/moved", "Words of a conversation that was deleted", (1300.0, 700.0), moved, draw),
        Scene::new("projects/happened", "What happened in a night", (1000.0, 620.0), morning, happened),
        Scene::new("projects/earlier", "What happened in a night, and before", (1000.0, 620.0), earlier, happened),
        Scene::new("projects/next", "What needs the user next, after an answer", (1300.0, 420.0), next_one, draw),
        Scene::new("projects/new-task", "The dialog for a new task", (1100.0, 720.0), new_task, draw),
        Scene::new("projects/task", "Tasks that ended, one with all its details", (1300.0, 1100.0), opened, draw),
        Scene::new("projects/task-phone", "The same on a phone", (390.0, 1100.0), opened, page),
        Scene::new("projects/stopped", "Tasks that were stopped", (1300.0, 1500.0), stopped, draw),
        Scene::new("projects/away", "Home while the work tracker is away", (1300.0, 700.0), away, draw),
        Scene::new("projects/asked", "A question with its answers, in a note and on Home", WINDOW, asked, draw),
        Scene::new(
            "projects/night",
            "The timeline after a night with 200 events in three projects",
            (1300.0, 2600.0),
            night,
            draw,
        ),
        Scene::new("projects/usage", "Limits, banked resets, tokens and cost", (1300.0, 900.0), usage, draw),
        Scene::new("projects/usage-phone", "The same on a phone", (375.0, 1100.0), usage_on_a_phone, page),
        Scene::new("projects/old-limits", "Limits that couldn't be read again", (1300.0, 500.0), old_limits, draw),
        Scene::new("projects/settings", "The settings: the list, and the first section", WIDE, settings, draw),
        Scene::new("projects/settings-agents", "The section for agents", WIDE, |look| section(look, "agents"), draw),
        Scene::new("projects/settings-explained", "The same with its explanations shown", WIDE, explained, draw),
        Scene::new(
            "projects/settings-projects",
            "The projects as a table",
            WIDE,
            |look| section(look, "projects"),
            draw,
        ),
        Scene::new("projects/settings-one", "The same with one project", WIDE, one_project, draw),
        Scene::new(
            "projects/settings-notifications",
            "Notifications and sounds",
            WIDE,
            |look| section(look, "notifications"),
            draw,
        ),
        Scene::new(
            "projects/settings-versions",
            "Versions, one of them newer",
            WIDE,
            |look| section(look, "versions"),
            draw,
        ),
        Scene::new("projects/settings-wide", "The settings in a very wide window", (2400.0, 900.0), settings, draw),
        Scene::new("projects/settings-narrow", "A narrow window has the list first", NARROW, settings, draw),
        Scene::new(
            "projects/settings-narrow-agents",
            "And then the section, with the way back",
            NARROW,
            |look| section(look, "agents"),
            draw,
        ),
        Scene::new(
            "projects/settings-narrow-projects",
            "The table without its headings",
            NARROW,
            |look| section(look, "projects"),
            draw,
        ),
        Scene::new("projects/settings-phone", "The list on a phone", PHONE, |look| settings(look.for_touch()), page),
        Scene::new(
            "projects/settings-phone-general",
            "A section on a phone",
            PHONE,
            |look| section(look.for_touch(), "general"),
            page,
        ),
        Scene::new(
            "projects/settings-phone-projects",
            "The projects on a phone",
            PHONE,
            |look| section(look.for_touch(), "projects"),
            page,
        ),
        Scene::new("projects/settings-found", "What fits the words of a search", (1300.0, 600.0), found, draw),
        Scene::new("projects/palette", "The command palette", (1300.0, 800.0), palette, draw),
        Scene::new("projects/waiting", "The palette while a question waits", (1300.0, 600.0), waiting, draw),
        Scene::new("projects/search", "The search", (1300.0, 800.0), search, draw),
        Scene::new("projects/add", "A folder is looked for by its name", (1300.0, 700.0), adds, draw),
        Scene::new("projects/without-git", "A folder without Git was added", (1300.0, 700.0), without_git, draw),
        Scene::new("projects/gone", "The folder of a project was moved", WINDOW, folder_gone, draw),
        Scene::new("projects/joining", "It would go to the folder of another project", WINDOW, joining, draw),
        Scene::new("projects/left-behind", "The new folder was opened by its name", WINDOW, left_behind, draw),
        Scene::new("projects/gone-home", "The same on Home", WINDOW, folder_gone_home, draw),
        Scene::new(
            "projects/clones",
            "Two clones of one repository, and a chat in a worktree of one",
            WINDOW,
            clones,
            draw,
        ),
        Scene::new("projects/loading", "It isn't known yet in which clone some agents work", WINDOW, loading, draw),
        Scene::new(
            "projects/removed",
            "A project was taken off the list while agents work there",
            WINDOW,
            taken_off,
            draw,
        ),
        Scene::new("projects/project-menu", "What can be done with a project", (1300.0, 700.0), project_menu, draw),
        Scene::new("projects/rename", "A project gets another name", (1300.0, 500.0), renames, draw),
        Scene::new(
            "projects/first-provider",
            "The first steps, and no provider is connected",
            (900.0, 620.0),
            one_folder,
            |s, _| {
                view_page(s, Places { provider: Provider::Missing, ..Places::default() })
                    .w_full()
                    .h_full()
                    .fill(s.look.chat)
            },
        ),
        Scene::new("projects/first-ready", "The same, and one is connected", (900.0, 620.0), one_folder, |s, _| {
            view_page(s, Places { provider: Provider::Connected, ..Places::default() })
                .w_full()
                .h_full()
                .fill(s.look.chat)
        }),
        Scene::new("projects/notes", "Notes in the window, and a menu", (1300.0, 700.0), notes, draw),
    ]
}

/// The window on the Coordinator of the first project, with two of the others in a folder.
pub(crate) fn project(look: Look) -> Window {
    let place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    let mut stage = Stage::new(State::default(), look, &sample::told(), place);
    stage.store.arrange(&[]);
    let known = stage.store.projects.order().to_vec();
    let looked = stage.now - 6 * bits::HOUR;
    let timeline = kept::Looked { last: looked, line: looked - bits::DAY, ..Default::default() };
    let kept = Kept { since: stage.now - bits::HOUR, timeline, ..Kept::default() };
    stage.kept.insert(kept::PART.into(), serde_json::to_value(&kept).unwrap());
    stage.part.attach(std::sync::Arc::new(|| {}));
    // The tracker answered, and has nothing yet.
    hear_tracker(&mut stage, &tracker::Update::All(Vec::new()), &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    // What it says to the harness at its start.
    stage.done.clear();
    assert!(stage.part.pictures.wait(), "a scene's picture can be read");
    // Now it counts as there, whether or not it was ready the first time.
    poll(&mut stage, &mut Tx::default());
    let harbor = Dragged::Project(sample::folder("Harbor"));
    keep(&mut stage, |kept| {
        kept.put(&known, &harbor, &Target::With(sample::folder("Garden")), 1);
        kept.folder(1, |folder| folder.name = "Outside".into());
    });
    stage
}

/// So low that a project and a channel that wait are below the edge.
pub(crate) fn edges(look: Look) -> Window {
    let mut stage = project(look);
    for session in ["ses_museum", "ses_land", "ses_night_sky", "ses_player_guide", "ses_stairs"] {
        let request =
            types::Request { id: format!("per_{session}"), session: Some(session.into()), ..recordings::approval() };
        stage.hear(Update::Asked(request));
    }
    // A picture is the first frame, and the lists say how tall they are only after it.
    let first = Some(bits::Scrolled { top: 0.0, height: 170.0 });
    (stage.part.strip_at, stage.part.channels_at) = (first, first);
    stage
}

/// A day with several agents at once, of which `done` are done.
pub(crate) fn many_threads(look: Look, done: usize, open: bool) -> Window {
    let mut stage = project(look);
    for thread in ["ses_first_room", "ses_land", "ses_night_sky", "ses_player_guide", "ses_stairs"] {
        stage.hear(Update::Gone(thread.into()));
    }
    for id in stage.store.requests().iter().map(|request| request.id.clone()).collect::<Vec<_>>() {
        stage.hear(Update::Answered(id));
    }
    let (told, records) = sample::busy(done);
    told.into_iter().for_each(|update| stage.hear(update));
    let all = tracker::Update::All(records);
    stage.hear_tracker(all.clone());
    hear_tracker(&mut stage, &all, &mut Tx::default());
    if open {
        keep(&mut stage, |kept| _ = kept.turned.insert(format!("done-{LIGHTHOUSE_COORDINATOR}")));
    }
    poll(&mut stage, &mut Tx::default());
    stage
}

fn asks_among_many(look: Look) -> Window {
    let mut stage = many_threads(look, 17, false);
    let session = Some("ses_stone_path".into());
    stage.hear(Update::Asked(types::Request { id: "per_path".into(), session, ..recordings::approval() }));
    stage
}

/// The strip and the channels, as the phone puts them beside each other.
fn list(s: &Window, _: &mut Cx<Window>) -> El {
    let channels = col().grow(1.0).min_w(0.0).h_full().child(crate::channels(s).w_full());
    row().w_full().h_full().fill(s.look.side).child(strip(s)).child(look::line_down(&s.look)).child(channels)
}

fn swapped(look: Look) -> Window {
    let mut stage = project(look);
    let at = stage.store.session("ses_player_guide").unwrap().active();
    keep(&mut stage, |kept| {
        kept.folder(1, |folder| folder.open = false);
        kept.settled.insert("ses_player_guide".into(), Settled { away: true, at });
        kept.turned.insert("away".into());
        kept.swapped = true;
    });
    stage
}

fn dragging(look: Look) -> Window {
    let mut stage = project(look);
    let what = Dragged::Project(sample::folder("Museum"));
    let (above, below) = (Some(sample::folder("Garden")), Some(sample::folder("Harbor")));
    let over = Some(Target::Within { folder: 1, above, below });
    stage.part.drag = Some(strip::Drag { what, over });
    stage
}

pub(crate) fn start(look: Look) -> Window {
    let mut stage = project(look);
    stage.hear_tracker(tracker::Update::All(sample::night()));
    stage.place = Place::Home;
    poll(&mut stage, &mut Tx::default());
    stage
}

/// The user has seen what failed, and no report asks for anything.
pub(crate) fn nothing_wrong(stage: &mut Window) {
    let seen: Vec<String> = crate::wrong::all(stage).iter().map(|wrong| wrong.id().to_owned()).collect();
    seen.iter().for_each(|id| crate::wrong::sees(stage, id));
    let reports = stage.store.records.iter().filter(|record| matches!(record.content, tracker::Content::Report(_)));
    let reports: Vec<tracker::Record> = reports.cloned().collect();
    for mut record in reports {
        if let tracker::Content::Report(report) = &mut record.content {
            report.waits.clear();
        }
        record.revision += 1;
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    }
}

/// Everything was answered, nobody works, and the user has seen what happened.
pub(crate) fn quiet(look: Look) -> Window {
    let mut stage = start(look);
    let asked: Vec<String> = stage.store.requests().iter().map(|request| request.id.clone()).collect();
    asked.into_iter().for_each(|request| stage.hear(Update::Answered(request)));
    stage.hear(Update::Waits(types::Waits::Known));
    for session in ["ses_land", "ses_night_sky"] {
        stage.hear(Update::Works { session: session.into(), works: false });
    }
    let records = stage.store.records.iter().cloned().map(|mut record| {
        if let tracker::Content::Task(task) = &mut record.content
            && matches!(task.state, tracker::TaskState::NeedsUser | tracker::TaskState::Working)
        {
            task.state = tracker::TaskState::Done;
        }
        record
    });
    let records = records.collect();
    stage.hear_tracker(tracker::Update::All(records));
    let now = stage.now;
    keep(&mut stage, |kept| (kept.timeline.last, kept.timeline.line) = (now, now));
    nothing_wrong(&mut stage);
    poll(&mut stage, &mut Tx::default());
    stage
}

/// `stage` with one of the lists behind Home open.
pub(crate) fn on(mut stage: Window, list: List) -> Window {
    crate::shelf::show(&mut stage, list);
    stage
}

/// More failed than Home shows at once, and one report asks for something.
fn went_wrong(look: Look) -> Window {
    let mut stage = start(look);
    let task = stage.store.records.iter().find(|record| matches!(record.content, tracker::Content::Task(_)));
    let task = task.expect("the night has tasks").clone();
    for (at, goal) in
        ["Draw the cellar", "Count the stairs", "Translate the signs", "Measure the lamp", "Light the yard"]
            .into_iter()
            .enumerate()
    {
        let mut record = tracker::Record { id: format!("task_wrong_{at}"), ..task.clone() };
        if let tracker::Content::Task(task) = &mut record.content {
            (task.goal, task.state, task.session) = (goal.into(), tracker::TaskState::Failed, None);
        }
        record.changed.at = stage.now - at as i64 * bits::HOUR;
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    }
    stage
}

fn works_opened(look: Look) -> Window {
    let mut stage = start(look);
    stage.part.shelf.works = true;
    stage
}

fn reports(look: Look) -> Window {
    let mut stage = on(start(look), List::Reports);
    let is_report = |record: &&tracker::Record| matches!(record.content, tracker::Content::Report(_));
    let report = stage.store.records.iter().find(is_report).expect("a project has one").id.clone();
    crate::shelf::unfold(&mut stage, report);
    stage
}

/// Puts back what happened in the night, which [`work`] leaves out.
fn with_the_night(stage: &mut Window) {
    let events = sample::night().into_iter().filter(|record| matches!(record.content, tracker::Content::Event(_)));
    let ours = |record: &tracker::Record| {
        record.content.project().is_some_and(|project| stage.store.records.get(project).is_some())
    };
    let events: Vec<_> = events.filter(ours).collect();
    events.into_iter().for_each(|event| stage.hear_tracker(tracker::Update::Record(Box::new(event))));
}

/// Many projects, several requests, a dozen proposals, and a night with 200 events.
pub(crate) fn busy(look: Look) -> Window {
    let mut stage = many(look);
    with_the_night(&mut stage);
    for session in ["ses_garden", "ses_harbor", "ses_museum"] {
        let id = format!("per_{session}");
        stage.hear(Update::Asked(types::Request { id, session: Some(session.into()), ..recordings::approval() }));
    }
    proposes(&mut stage, 12);
    poll(&mut stage, &mut Tx::default());
    stage
}

pub(crate) fn one_night(look: Look) -> Window {
    let mut stage = one(look);
    with_the_night(&mut stage);
    poll(&mut stage, &mut Tx::default());
    stage
}

/// What the Worker in `session` wanted, as it stands after nobody answered.
pub(crate) fn one_denied(id: &str, session: &str, about: &str, at: types::Time) -> types::Denied {
    let (session, root) = (session.to_owned(), session.to_owned());
    let (action, folder, about) = ("shell".into(), "/work/lighthouse".into(), about.to_owned());
    types::Denied { id: id.into(), session, root, action, folder, about, why: String::new(), at, same: true }
}

/// Two agents wanted something in the night. One of them waits for three answers.
fn denied_in(mut stage: Window) -> Window {
    let hour = 60 * 60 * 1000;
    let at = |ago: i64| stage.now - ago * hour / 2;
    let long = "cat > notes.md <<'END'\nThe lamp turns once a minute.\nThe horn sounds in fog.\nThe boat comes on Mondays.\nThe key hangs by the door.\nEND";
    let denied = vec![
        one_denied("per_push", "ses_player_guide", "git push origin player-guide", at(9)),
        one_denied("per_land", "ses_land", "bun run build && bun run preview --port 4000", at(8)),
        types::Denied { same: false, ..one_denied("per_script", "ses_player_guide", "bash tools/pictures.sh", at(7)) },
        one_denied("per_notes", "ses_player_guide", long, at(6)),
    ];
    stage.hear(Update::Overdue(types::Overdue { waits: Vec::new(), denied }));
    poll(&mut stage, &mut Tx::default());
    stage
}

pub(crate) fn denied(look: Look) -> Window {
    denied_in(one_night(look))
}

fn denied_on_a_phone(look: Look) -> Window {
    denied_in(at_night_on_a_phone(look))
}

pub(crate) fn denied_here(look: Look) -> Window {
    let mut stage = denied_in(one_night(look));
    stage.place = Place::Session("ses_player_guide".into());
    stage
}

/// What stands above the text box, alone.
fn above(s: &Window, _: &mut Cx<Window>) -> El {
    col().fill(s.look.chat).justify_end().children(crate::denied(s, "ses_player_guide"))
}

fn at_night_on_a_phone(look: Look) -> Window {
    start(look.for_touch())
}

/// The user wrote something in a conversation of the project Garden, which was deleted while they were elsewhere.
fn renaming(look: Look) -> Window {
    let mut stage = project(look);
    crate::rename::begin(&mut stage, "ses_player_guide", crate::rename::At::Channels, None, &mut Tx::default());
    stage
}

fn afresh(look: Look) -> Window {
    let mut stage = project(look);
    let tx = &mut Tx::default();
    stage.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    assert!(!general::may_begin_afresh(&mut stage, &sample::folder("Lighthouse"), tx));
    let from = format!("channel-{LIGHTHOUSE_COORDINATOR}");
    menu::open(&mut stage, menu::Of::Channel(LIGHTHOUSE_COORDINATOR.into()), from, rune::Side::Bottom, tx);
    stage
}

/// A Worker proposes `count` tasks for the project "Lighthouse".
pub(crate) fn proposes(stage: &mut Window, count: usize) {
    let records = &stage.store.records;
    let is_ours = |record: &&tracker::Record| matches!(&record.content, tracker::Content::Project(project) if project.directory == sample::folder("Lighthouse"));
    let project = records.iter().find(is_ours).expect("the tracker knows it").id.clone();
    let goals = ["Paint the door", "Count the gulls", "Oil the lamp", "Sweep the stairs", "Draw the map again"];
    for at in 0..count {
        let task = tracker::Task {
            project: project.clone(),
            issue: None,
            goal: format!("{}, part {}", goals[at % goals.len()], at / goals.len() + 1),
            agent: Some("builder".into()),
            model: None,
            permissions: Some(PermissionMode::AskFirst),
            place: types::agents::Place::Folder(sample::folder("Lighthouse")),
            check: "It is done".into(),
            state: tracker::TaskState::NeedsUser,
            session: None,
            commits: Vec::new(),
            pull_requests: Vec::new(),
            position: 100.0 + at as f64,
        };
        let made = tracker::Mark { at: stage.now, by: tracker::Author::Agent("ses_land".into()) };
        let record = tracker::Record {
            id: format!("task_proposed_{at:03}"),
            revision: 1,
            changed_from: Some(0),
            content: tracker::Content::Task(Box::new(task)),
            changed: made.clone(),
            made,
        };
        stage.hear_tracker(tracker::Update::Record(record.into()));
    }
}

fn proposals(look: Look) -> Window {
    let mut stage = start(look);
    proposes(&mut stage, 12);
    stage
}

fn channel_menu(look: Look) -> Window {
    let mut stage = project(look);
    let of = crate::menu::Of::Channel("ses_player_guide".into());
    crate::menu::open(&mut stage, of, "channel-ses_player_guide".into(), rune::Side::Bottom, &mut Tx::default());
    stage
}

pub(crate) fn moved(look: Look) -> Window {
    let mut stage = start(look);
    stage.drafts.push(types::Draft {
        session: "ses_instead".into(),
        directory: sample::folder("Garden"),
        words: Some("Plant the roses beside the gate, and not".into()),
        unsent: false,
        was_in: Some(types::Deleted { name: Some("rose-bed".into()) }),
        replaces: true,
        afresh: false,
    });
    stage
}

fn first(look: Look) -> Window {
    let mut stage = Stage::new(State::default(), look, &[], Place::Home);
    stage.store.waits = types::Waits::Known;
    stage
}

fn night(look: Look) -> Window {
    let mut stage = start(look);
    stage.part.timeline.show_all();
    stage
}

pub(crate) fn usage(look: Look) -> Window {
    let mut stage = project(look);
    let model = |provider: &str, provider_name: &str, id: &str, name: &str| types::Model {
        provider: provider.into(),
        provider_name: provider_name.into(),
        id: id.into(),
        name: name.into(),
        ..types::Model::default()
    };
    let models = vec![
        model("claude", "Claude", "large", "Large 5.1"),
        model("claude-api", "Claude through a key", "large", "Large 5.1"),
        model("chatgpt", "ChatGPT", "wide", "Wide 7"),
    ];
    let catalog = Ok(types::Catalog { models, ..types::Catalog::default() });
    stage.hear(Update::Catalog { directory: sample::folder("Lighthouse"), catalog });
    recordings::usage().into_iter().for_each(|told| match told.update {
        update @ Update::Limits(_) => stage.hear(update),
        Update::Usage { spent, .. } => {
            turn_to(&mut stage, Place::Usage);
            for ticket in stage.part.usage.waiting() {
                hear(&mut stage, &Update::Usage { ticket, spent: spent.clone() }, &mut Tx::default());
            }
        }
        _ => {}
    });
    stage.place = Place::Usage;
    stage
}

fn usage_on_a_phone(look: Look) -> Window {
    let mut stage = usage(look.for_touch());
    let mut plans = stage.store.plans.clone().expect("the recording has limits");
    plans.retain(|plan| plan.provider != "garden");
    // Nothing is used up, and the longest limit lasts.
    for (limit, percent) in plans[0].limits.iter_mut().zip([42.0, 38.0, 55.0]) {
        (limit.percent, limit.used_up) = (Some(percent), false);
    }
    stage.hear(Update::Limits(plans));
    stage
}

fn old_limits(look: Look) -> Window {
    let mut stage = usage(look);
    let tx = &mut Tx::default();
    let plans = stage.store.plans.clone().expect("the recording has limits");
    hear(&mut stage, &Update::Limits(plans), tx);
    hear(&mut stage, &Update::Connected, tx);
    stage.now += 12 * bits::MINUTE;
    poll(&mut stage, tx);
    let ticket = types::Ticket(stage.done.len() as u64);
    let why = types::Refusal::Failed("The agents are busy.".into());
    hear(&mut stage, &Update::Refused { ticket, why }, tx);
    stage
}

pub(crate) fn settings(look: Look) -> Window {
    let mut stage = project(look);
    recordings::usage().into_iter().for_each(|told| {
        if let update @ Update::Versions(_) = told.update {
            hear(&mut stage, &update, &mut Tx::default());
        }
    });
    stage.settings.muted.insert(sample::folder("Orchard"));
    turn_to(&mut stage, Place::Settings);
    stage.place = Place::Settings;
    poll(&mut stage, &mut Tx::default());
    stage
}

/// The sizes of the scenes of the settings.
const WIDE: (f32, f32) = (1300.0, 900.0);
const NARROW: (f32, f32) = (700.0, 900.0);
const PHONE: (f32, f32) = (390.0, 800.0);

/// The settings with the section `key` open.
fn section(look: Look, key: &str) -> Window {
    let mut stage = settings(look);
    settings::open_at(&mut stage, Some(key));
    stage
}

fn explained(look: Look) -> Window {
    let mut stage = section(look, "agents");
    settings::explain(&mut stage);
    stage
}

/// Somebody with one project.
fn one_project(look: Look) -> Window {
    let mut stage = Stage::new(State::default(), look, &recordings::lighthouse(), Place::Settings);
    stage.store.arrange(&[]);
    stage.part.attach(std::sync::Arc::new(|| {}));
    turn_to(&mut stage, Place::Settings);
    settings::open_at(&mut stage, Some("projects"));
    poll(&mut stage, &mut Tx::default());
    stage
}

fn found(look: Look) -> Window {
    let mut stage = settings(look);
    settings::look_for(&mut stage, "sound");
    stage
}

/// As in the first moments after a start.
pub(crate) fn early(look: Look) -> Window {
    let mut stage = start(look);
    let asks = types::Request { id: "req_early".into(), session: Some(EARLY.into()), ..types::recordings::approval() };
    stage.hear(Update::Asked(asks));
    stage
}

/// The conversation of that request.
pub(crate) const EARLY: &str = "ses_early";

/// A question has the place of the text box, so its commands can't do anything.
fn waiting(look: Look) -> Window {
    let mut stage = project(look);
    stage.part.no_text_box = true;
    finder::open(&mut stage, Mode::Commands, &mut Tx::default());
    finder::write(&mut stage, "/");
    stage
}

pub(crate) fn palette(look: Look) -> Window {
    let mut stage = project(look);
    finder::open(&mut stage, Mode::Commands, &mut Tx::default());
    stage
}

fn search(look: Look) -> Window {
    let mut stage = start(look);
    stage.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    finder::open(&mut stage, Mode::Search, &mut Tx::default());
    finder::write(&mut stage, "room");
    stage
}

/// The first use of a note with answers.
pub(crate) fn question() -> Note {
    let choice = |id: &str, label: &str| Choice { id: id.into(), label: label.into() };
    Note {
        key: "talk between ses_harbor ses_garden".into(),
        title: "Agents write to each other a lot".into(),
        words: "\"Harbor\" and \"Garden\" set each other to work 20 times within an hour, without a word from you."
            .into(),
        mark: look::Mark::Waits,
        opens: Place::Session("ses_harbor".into()),
        choices: vec![choice("go_on", "Let them continue"), choice("stop", "Stop them")],
    }
}

/// As the plugin for tasks words it.
const GIVES: &str = "This task gives everything without asking, in a separate copy (Git worktree), and an agent wrote that or may have \
    changed it. When it was last known to be your own word, it gave edits without asking, in a separate copy (Git worktree). Start it \
    again if you want it like that.";

/// A morning with a task that is done, one that failed, and a duel that was decided.
pub(crate) fn morning(look: Look) -> Window {
    let mut stage = work(look);
    let now = stage.now;
    let mut keep = |id: &str, by: tracker::Author, content: tracker::Content| {
        let record = Box::new(tracker::sample(id, by, now - bits::MINUTE, content));
        stage.hear_tracker(tracker::Update::Record(record));
    };
    let agent = |id: &str| tracker::Author::Agent(id.into());
    let task = |goal: &str, session: &str, state, model: Option<&str>| {
        let model = model.map(|id| types::ModelChoice { provider: "pond".into(), id: id.into(), effort: None });
        tracker::Content::Task(Box::new(tracker::Task {
            project: "project_lighthouse".into(),
            issue: None,
            goal: goal.into(),
            agent: Some("builder".into()),
            model,
            permissions: None,
            place: types::agents::Place::Folder("/work/lighthouse".into()),
            check: "The tests pass.".into(),
            state,
            session: Some(session.into()),
            commits: Vec::new(),
            pull_requests: Vec::new(),
            position: 90.0,
        }))
    };
    let event = |task: &str, by: &str, what, text: String, why: Option<&str>, before: i64| {
        let event = tracker::Event {
            project: "project_lighthouse".into(),
            task: Some(task.into()),
            who: agent(by),
            what,
            text,
            why: why.map(str::to_owned),
            asks: None,
            leads_to: None,
            at: now - before * bits::MINUTE,
        };
        tracker::Content::Event(event)
    };
    use tracker::{Happened, TaskState};
    let lamp = "Make the harbor lamp brighter, so that ships see it from the outer buoy";
    let bell = "Replace the parser for the bell schedule, which fails on leap days";
    keep("task_lamp", agent("ses_land"), task(lamp, "ses_land", TaskState::Done, None));
    keep("task_bell", agent("ses_first_room"), task(bell, "ses_first_room", TaskState::Failed, None));
    let done = format!(
        "{lamp}: The lamp is twice as bright now. I left the timer as it was, because it belongs to another file."
    );
    keep(
        "event_lamp_1",
        agent("ses_land"),
        event("task_lamp", "ses_land", Happened::Started, format!("Started: {lamp}"), None, 50),
    );
    keep(
        "event_lamp_2",
        agent("ses_land"),
        event("task_lamp", "ses_land", Happened::Finished, done, Some("I ran the tests: 14 pass."), 4),
    );
    let failed = format!("{bell}: The schedule comes from a program that isn't in this repository.");
    keep(
        "event_bell",
        agent("ses_first_room"),
        event("task_bell", "ses_first_room", Happened::Failed, failed, None, 6),
    );
    let goal = "Light the lamp in the tower";
    let given = task(goal, "", TaskState::Done, None);
    keep("task_given", tracker::Author::User, given);
    let attempts = ["heron", "wagtail", "osprey"];
    for (at, model) in attempts.into_iter().enumerate() {
        let state = if at == 0 { TaskState::Done } else { TaskState::Failed };
        let (id, session) = (format!("task_try_{at}"), format!("ses_duel_{at}"));
        keep(&id, tracker::Author::User, task(goal, &session, state, Some(model)));
        let what = if at == 0 { Happened::Finished } else { Happened::Failed };
        let ends = event(&id, &session, what, format!("{goal}: It is lit."), None, 9);
        keep(&format!("event_try_{at}"), agent("tasks"), ends);
        let was = format!("Attempt {} was pond/{model}", types::blind::letter(at));
        let was = event(&id, "ses_land", Happened::Decided, was, Some("It took less than a minute."), 3);
        keep(&format!("event_was_{at}"), agent("tasks"), was);
    }
    let duel = tracker::Duel {
        project: "project_lighthouse".into(),
        task: "task_given".into(),
        attempts: (0..3).map(|at| format!("task_try_{at}")).collect(),
        kind_of_work: "other".into(),
        choice: Some(tracker::Verdict::Winner("task_try_0".into())),
    };
    keep("duel_lamp", tracker::Author::User, tracker::Content::Duel(duel));
    stage
}

/// Something was answered here, and two more wait elsewhere.
fn next_one(look: Look) -> Window {
    let mut stage = project(look);
    for (id, session) in [("per_garden", "ses_garden"), ("per_more", "ses_garden")] {
        let approval = recordings::approval();
        stage.hear(Update::Asked(types::Request { id: id.into(), session: Some(session.into()), ..approval }));
    }
    stage.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    let tx = &mut Tx::default();
    poll(&mut stage, tx);
    let here = stage.store.requests().iter().filter(|request| request.session.as_deref() != Some("ses_garden"));
    let here: Vec<String> = here.map(|request| request.id.clone()).collect();
    here.into_iter().for_each(|request| stage.hear(Update::Answered(request)));
    poll(&mut stage, tx);
    stage
}

/// The same, without what stands above it on Home.
/// The user looked after the first of it, and wants to see that again.
fn earlier(look: Look) -> Window {
    let mut stage = morning(look);
    let (last, line) = (stage.now, stage.now - 5 * bits::MINUTE);
    keep(&mut stage, |kept| (kept.timeline.last, kept.timeline.line) = (last, line));
    stage.part.timeline.show_all();
    stage
}

fn happened(s: &Window, _: &mut Cx<Window>) -> El {
    let page = timeline::view(s).expect("something happened");
    col().w_full().h_full().fill(s.look.chat).padding(look::space::XL).child(page)
}

/// The dialog for a new task.
fn new_task(look: Look) -> Window {
    let mut stage = work(look);
    task::add(&mut stage, &mut Tx::default());
    let form = task::form(&mut stage).expect("it was just opened");
    form.0.insert("Paint the door of the lighthouse, and leave the hinges as they are");
    stage
}

/// The rows of tasks that ended, one of them with all its details.
fn opened(look: Look) -> Window {
    let mut stage = stopped(look);
    for (task, session) in [("task_next_1", "ses_land"), ("task_next_3", "ses_first_room")] {
        let mut record = stage.store.records.get(task).unwrap().clone();
        let tracker::Content::Task(content) = &mut record.content else { panic!("it is a task") };
        (content.state, content.session) = (tracker::TaskState::Failed, Some(session.into()));
        (record.changed.at, record.revision) = (stage.now, record.revision + 1);
        let why = "The motor of the lamp has no gear for so slow a turn, and the one that is in the drawer belongs to the \
                   bell. Somebody has to say whether the bell can do without it, or order another one. Until then the lamp \
                   can turn once every four seconds.";
        let event = tracker::Event {
            project: content.project.clone(),
            task: Some(task.into()),
            who: tracker::Author::Agent(session.into()),
            what: tracker::Happened::Failed,
            text: format!("{}: It turns too fast.", content.goal),
            why: Some(why.into()),
            asks: None,
            leads_to: None,
            at: stage.now,
        };
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
        let author = tracker::Author::Agent(session.into());
        let event = tracker::sample(&format!("event_ends_{task}"), author, stage.now, tracker::Content::Event(event));
        stage.hear_tracker(tracker::Update::Record(Box::new(event)));
    }
    task::show_all(&mut stage, "task_next_3", true);
    stage
}

/// Home with a task that the user stopped, one that is being stopped, and one that failed.
fn stopped(look: Look) -> Window {
    let mut stage = work(look);
    let words = [("task_next_1", "ses_land"), ("task_next_2", "ses_first_room")];
    for (task, session) in words {
        let mut record = stage.store.records.get(task).unwrap().clone();
        let tracker::Content::Task(content) = &mut record.content else { panic!("it is a task") };
        (content.state, content.session) = (tracker::TaskState::Failed, Some(session.into()));
        record.changed.at = stage.now;
        record.revision += 1;
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
        stage.hear_tracker(tracker::Update::Record(Box::new(sample::stopped(task))));
    }
    stage.hear(Update::Works { session: "ses_first_room".into(), works: false });
    // An agent gives another task more than the user agreed to.
    let coordinator = tracker::Author::Agent(LIGHTHOUSE_COORDINATOR.into());
    for (by, mode) in [(tracker::Author::User, PermissionMode::AskFirst), (coordinator, PermissionMode::FullAccess)] {
        let mut record = stage.store.records.get("task_next_3").expect("it is in the sample").clone();
        let tracker::Content::Task(task) = &mut record.content else { unreachable!("it is a task") };
        task.permissions = Some(mode);
        (record.revision, record.changed) = (record.revision + 1, tracker::Mark { by, at: stage.now - bits::HOUR });
        let update = tracker::Update::Record(Box::new(record));
        stage.hear_tracker(update.clone());
        hear_tracker(&mut stage, &update, &mut Tx::default());
    }
    poll(&mut stage, &mut Tx::default());
    stage
}

/// Home with the tasks that can be started, and projects whose coordinator can be asked for a report.
pub(crate) fn work(look: Look) -> Window {
    let mut stage = start(look);
    let few = sample::night().into_iter().filter(|record| !matches!(record.content, tracker::Content::Event(_)));
    let few = few.chain([sample::gives("task_next_0", 0, GIVES)]);
    let few = few.map(|mut record| {
        if let tracker::Content::Task(task) = &mut record.content
            && record.id == "task_next_0"
        {
            task.session = None;
            task.permissions = Some(PermissionMode::FullAccess);
            task.model = Some(types::ModelChoice { provider: "family".into(), id: "large".into(), effort: None });
            task.place = types::agents::Place::NewWorktree { of: sample::folder("Lighthouse"), branch: None };
        }
        record
    });
    stage.hear_tracker(tracker::Update::All(few.collect()));
    let command = types::Shortcut {
        id: format!("command:{REPORT}"),
        name: REPORT.into(),
        description: "Writes a report".into(),
        kind: types::ShortcutKind::Command,
        from: types::ShortcutFrom::User,
    };
    let catalog = types::Catalog { shortcuts: vec![command], ..Default::default() };
    for project in ["Lighthouse", "Harbor"] {
        stage.hear(Update::Catalog { directory: sample::folder(project), catalog: Ok(catalog.clone()) });
    }
    record_removed(&mut stage, sample::folder("Museum"));
    // Harbor has a coordinator and no report. Garden has a report and nobody who could write another.
    for id in ["ses_harbor", LIGHTHOUSE_COORDINATOR] {
        let info = stage.store.session(id).unwrap().clone();
        stage.hear(Update::Session(Box::new(types::Session { agent: Some("coordinator".into()), ..info })));
    }
    poll(&mut stage, &mut Tx::default());
    stage
}

/// Those of the sample.
fn projects() -> Vec<types::Project> {
    let told = sample::told().into_iter().rev().find_map(|told| match told.update {
        Update::Projects(projects) => Some(projects),
        _ => None,
    });
    told.expect("the sample names them")
}

/// The same work with eight more projects, in which little goes on.
pub(crate) fn many(look: Look) -> Window {
    let mut stage = work(look);
    let names = ["Mill", "Bridge", "Bakery", "Forge", "Theater", "Library", "Quarry", "Ferry"];
    let more = names.map(|name| types::Project {
        id: format!("prj_{}", name.to_lowercase()),
        name: name.into(),
        directory: sample::folder(name),
        ..Default::default()
    });
    let mut all = stage.store.projects.order().to_vec();
    all.extend(more.iter().map(|project| project.directory.clone()));
    stage.hear(Update::Projects(projects().into_iter().chain(more).collect()));
    stage.store.arrange(&all);
    poll(&mut stage, &mut Tx::default());
    stage
}

/// What the user begins with.
pub(crate) fn one(look: Look) -> Window {
    let mut stage = work(look);
    let first: Vec<types::Project> = projects().into_iter().take(1).collect();
    let ours = |record: &&tracker::Record| {
        let project = record.content.project().and_then(|id| stage.store.records.get(id));
        match &project.unwrap_or(record).content {
            tracker::Content::Project(project) => project.directory == first[0].directory,
            _ => false,
        }
    };
    let records = stage.store.records.iter().filter(ours).cloned().collect();
    stage.hear_tracker(tracker::Update::All(records));
    let sessions = stage.store.sessions().filter(|info| info.directory != first[0].directory);
    let others: Vec<String> = sessions.map(|info| info.id.clone()).collect();
    others.into_iter().for_each(|id| stage.hear(Update::Gone(id)));
    let order = vec![first[0].directory.clone()];
    stage.store.projects = Default::default();
    stage.hear(Update::Projects(first));
    stage.store.arrange(&order);
    poll(&mut stage, &mut Tx::default());
    stage
}

/// The user started it as one that asks first. A change was missed, and it has all rights now.
pub(crate) fn held(look: Look) -> Window {
    let mut stage = answer(look);
    let mut agreed = stage.store.records.get("task_next_0").expect("it is in the sample").clone();
    let tracker::Content::Task(task) = &mut agreed.content else { unreachable!("it is a task") };
    task.permissions = Some(PermissionMode::AskFirst);
    let agreed = asks::parts(task);
    keep(&mut stage, |kept| _ = kept.agreed.insert("task_next_0".into(), agreed));
    let mut asks = sample::asks("task_next_0", "ses_player_guide");
    asks.id = "event_held".into();
    let tracker::Content::Event(event) = &mut asks.content else { unreachable!("it is an event") };
    event.asks = Some(tracker::Asks::GoOn);
    event.why = Some("A change of this task was missed.".into());
    stage.hear_tracker(tracker::Update::Record(Box::new(asks)));
    poll(&mut stage, &mut Tx::default());
    stage
}

pub(crate) fn held_on_home(look: Look) -> Window {
    Window { place: Place::Home, ..held(look.for_touch()) }
}

/// Only the page, as the phone draws it.
pub(crate) fn page(s: &Window, _: &mut Cx<Window>) -> El {
    crate::view_page(s, crate::Places::default()).w_full().h_full().fill(s.look.chat)
}

/// A Coordinator started it with a long goal, and the user never touched it.
pub(crate) fn held_long(look: Look) -> Window {
    let mut stage = answer(look);
    let mut record = stage.store.records.get("task_next_0").expect("it is in the sample").clone();
    record.revision += 1;
    let tracker::Content::Task(task) = &mut record.content else { unreachable!("it is a task") };
    task.goal = [&*task.goal, &["The light has to reach every corner of the room."; 40].join(" ")].join(". ");
    let mut asks = sample::asks("task_next_0", "ses_player_guide");
    asks.id = "event_held".into();
    let tracker::Content::Event(event) = &mut asks.content else { unreachable!("it is an event") };
    event.asks = Some(tracker::Asks::GoOn);
    event.why = Some("A change of this task was missed.".into());
    for record in [record, asks] {
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    }
    poll(&mut stage, &mut Tx::default());
    stage
}

fn away(look: Look) -> Window {
    let mut stage = project(look);
    let asked: Vec<String> = stage.store.requests().iter().map(|request| request.id.clone()).collect();
    asked.into_iter().for_each(|request| stage.hear(Update::Answered(request)));
    stage.hear_tracker(tracker::Update::Offline("Nobody answers at its address.".into()));
    stage.place = Place::Home;
    stage
}

pub(crate) fn answer(look: Look) -> Window {
    const THREAD: &str = "ses_player_guide";
    let mut stage = work(look);
    let mut record = stage.store.records.get("task_next_0").expect("it is in the sample").clone();
    let tracker::Content::Task(task) = &mut record.content else { unreachable!("it is a task") };
    task.session = Some(THREAD.into());
    record.revision += 1;
    // A thread has one task, and in the sample many name this one.
    let others = stage.store.records.iter().filter(|other| other.id != record.id).cloned();
    let others = others.filter_map(|mut other| {
        let tracker::Content::Task(task) = &mut other.content else { return None };
        task.session.take_if(|session| session == THREAD)?;
        task.session = Some("ses_land".into());
        other.revision += 1;
        Some(other)
    });
    let others: Vec<_> = others.collect();
    for record in others.into_iter().chain([record, sample::asks("task_next_0", THREAD)]) {
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    }
    stage.place = Place::Session(THREAD.into());
    poll(&mut stage, &mut Tx::default());
    stage
}

/// What the commands of the scene wrote.
pub(crate) const WROTE: &str = "  ready in 312 ms\n\n  Local:   http://localhost:3000/\n  page reload src/lamp.ts";

/// Two commands of the open conversation, with the output of the first.
pub(crate) fn running(look: Look) -> Window {
    let mut stage = project(look);
    let Place::Session(session) = stage.place() else { unreachable!("a conversation is open") };
    let command = |id: &str, command: &str| types::agents::Background {
        id: id.into(),
        session: session.clone(),
        command: command.into(),
        started: 1,
    };
    let runs = vec![command("sh_1", "bun run dev --port 3000"), command("sh_2", "cargo watch -x test\n# all night")];
    tell(&mut stage, Update::Background(runs));
    stage.part.background.open(&session, "sh_1");
    poll(&mut stage, &mut Tx::default());
    let asked = stage.part.background.asked("sh_1").expect("it is read");
    tell(&mut stage, Update::BackgroundOutput { ticket: asked, text: WROTE.into(), cut: true });
    stage
}

/// Tells the store and this part.
pub(crate) fn tell(stage: &mut Window, update: Update) {
    stage.hear(update.clone());
    hear(stage, &update, &mut Tx::default());
}

fn done(look: Look) -> Window {
    ended(look, tracker::TaskState::Done)
}

fn failed(look: Look) -> Window {
    let mut stage = ended(look, tracker::TaskState::Failed);
    stage.part.asks.turn("head-task_next_0");
    stage
}

/// The Worker of the thread that is open has ended its task.
pub(crate) fn ended(look: Look, state: tracker::TaskState) -> Window {
    let mut stage = answer(look);
    let mut record = stage.store.records.get("task_next_0").expect("it is in the sample").clone();
    let tracker::Content::Task(task) = &mut record.content else { unreachable!("it is a task") };
    task.state = state;
    let goal = task.goal.clone();
    let (what, came, why) = if state == tracker::TaskState::Done {
        let came = "The lamp with the brass foot. It fits on the table, and its light reaches the door.";
        (tracker::Happened::Finished, came, "Put all three lamps into the room and looked at a picture of each.")
    } else {
        let came = "No lamp fits. The table is narrower than the foot of every lamp in the catalog.";
        (tracker::Happened::Failed, came, "Measured the table and the three lamps, twice.")
    };
    record.revision += 1;
    let mut said = sample::asks("task_next_0", "ses_player_guide");
    said.id = "event_ended".into();
    let tracker::Content::Event(event) = &mut said.content else { unreachable!("it is an event") };
    (event.what, event.text, event.why) = (what, format!("{goal}: {came}"), Some(why.into()));
    for record in [record, said] {
        stage.hear_tracker(tracker::Update::Record(Box::new(record)));
    }
    poll(&mut stage, &mut Tx::default());
    stage
}

fn asked(look: Look) -> Window {
    let mut stage = start(look);
    show_note(&mut stage, question());
    stage
}

fn unfolded(look: Look) -> Window {
    let mut stage = project(look);
    beside(&stage, 700.0);
    stage.part.channels_over = Some(stage.place());
    stage
}

fn adds(look: Look) -> Window {
    let mut stage = project(look);
    finder::open(&mut stage, crate::Mode::Folder, &mut Tx::default());
    finder::write(&mut stage, "har");
    finder::offers(
        &mut stage,
        &["/home/me/code/harp"],
        &["/home/me/harbor", "/home/me/code/harvest", "/work/the-harbor"],
    );
    stage
}

fn without_git(look: Look) -> Window {
    let mut stage = project(look);
    list::add(&mut stage, "/work/notes");
    stage.place = Place::Project("/work/notes".into());
    list::say_without_git(&mut stage, "/work/notes");
    stage
}

pub(crate) fn folder_gone(look: Look) -> Window {
    let mut stage = project(look);
    stage.part.folders.insert(sample::folder("Lighthouse"), crate::OnDisk::Gone);
    stage
}

/// The user picked the folder of another project for it.
fn joining(look: Look) -> Window {
    let mut stage = folder_gone(look);
    let what = crate::moves::of(&stage, &sample::folder("Lighthouse"));
    finder::ask(&mut stage, &what, "/work/garden".into(), &mut Tx::default());
    stage
}

/// The harness counts its channels to the new folder, and what its agents may do still stands under the old one.
pub(crate) fn left_behind(look: Look) -> Window {
    let mut stage = folder_gone(look);
    let (old, new) = (sample::folder("Lighthouse"), "/work/beacon".to_owned());
    stage.part.rules.push(old);
    stage.part.folders.insert(new.clone(), crate::OnDisk::There { git: true });
    let known = stage.store.projects.order().to_vec();
    let mut projects: Vec<types::Project> =
        known.iter().filter_map(|home| stage.store.projects.at(home)).cloned().collect();
    let moved = projects.iter_mut().find(|project| project.name == "Lighthouse").expect("it is in the sample");
    moved.directory.clone_from(&new);
    stage.hear(types::Update::Projects(projects));
    stage.arrange();
    stage.place = Place::Session(LIGHTHOUSE_COORDINATOR.into());
    stage
}

fn folder_gone_home(look: Look) -> Window {
    let mut stage = start(look);
    stage.part.folders.insert(sample::folder("Lighthouse"), crate::OnDisk::Gone);
    stage
}

/// The harness has one project for both, in the folder of the first one.
pub(crate) fn clones(look: Look) -> Window {
    let mut stage = start(look);
    let of = stage.store.sessions().find(|info| info.directory == "/work/garden").expect("it is in the sample").clone();
    let at = |id: &str, title: &str, directory: &str| types::Session {
        id: id.into(),
        title: title.into(),
        directory: directory.into(),
        checkout: types::Checkout::In("/copies/garden".into()),
        ..of.clone()
    };
    stage.hear(Update::Session(Box::new(at("ses_copy", "coordinator", "/copies/garden"))));
    stage.hear(Update::Session(Box::new(at("ses_tree", "paths", "/trees/garden-paths"))));
    stage.arrange();
    stage.place = Place::Session("ses_tree".into());
    poll(&mut stage, &mut Tx::default());
    stage
}

/// The server started anew, and hasn't said yet where the conversations in worktrees belong.
pub(crate) fn loading(look: Look) -> Window {
    let mut stage = clones(look);
    let mut tree = stage.store.session("ses_tree").expect("it was just told").clone();
    tree.checkout = types::Checkout::Unknown;
    stage.hear(Update::Session(Box::new(tree)));
    stage.place = Place::Session("ses_copy".into());
    stage.arrange();
    stage
}

fn taken_off(look: Look) -> Window {
    let mut stage = start(look);
    list::remove(&mut stage, &sample::folder("Lighthouse"), &mut Tx::default());
    stage
}

/// The menu of a project with a name and a picture that the user chose.
fn project_menu(look: Look) -> Window {
    let mut stage = project(look);
    let garden = sample::folder("Garden");
    list::rename(&mut stage, &garden, "Orchid house");
    keep(&mut stage, |kept| _ = kept.pictures.insert(garden.clone(), "a picture".into()));
    menu::open(
        &mut stage,
        menu::Of::Project(garden),
        "project-/work/garden".into(),
        rune::Side::Right,
        &mut Tx::default(),
    );
    stage
}

fn renames(look: Look) -> Window {
    let mut stage = project_menu(look);
    let garden = menu::Of::Name(sample::folder("Garden"));
    menu::open(&mut stage, garden, "project-/work/garden".into(), rune::Side::Right, &mut Tx::default());
    stage
}

fn one_folder(look: Look) -> Window {
    let mut stage = first(look);
    list::add(&mut stage, "/work/lamp");
    stage
}

fn notes(look: Look) -> Window {
    let mut stage = project(look);
    let tx = &mut Tx::default();
    let note = |key: &str, title: &str, words: &str, mark, opens: &str| {
        let (key, title, words) = (key.to_owned(), title.to_owned(), words.to_owned());
        Note { key, title, words, mark, opens: Place::Session(opens.into()), choices: Vec::new() }
    };
    let asks = "#first-room\nWants to run: git push origin lamp";
    show_note(&mut stage, note("request", "Needs you in Lighthouse", asks, look::Mark::Waits, "ses_first_room"));
    show_note(
        &mut stage,
        note("done", "Finished in Lighthouse", "#player-guide", look::Mark::Done, "ses_player_guide"),
    );
    show_note(&mut stage, question());
    let garden = menu::Of::Project(sample::folder("Garden"));
    menu::open(&mut stage, garden, "project-/work/garden".into(), rune::Side::Right, tx);
    stage
}

pub(crate) fn draw(s: &Window, cx: &mut Cx<Window>) -> El {
    s.part.less_motion(cx.is_reduced_motion());
    s.pages.room(cx.window_size().0 - look::size::STRIP - look::size::LINE);
    let room = crate::beside(s, cx.window_size().0);
    let look = &s.look;
    let empty = |words: &str| {
        let words = rune::text(words.to_owned()).font(text::BODY).color(look.muted);
        col().w_full().grow(1.0).min_h(0.0).fill(look.chat).center().child(words)
    };
    let beside = match s.place() {
        Place::Session(session) => {
            let text_box = bits::pressable(look, "text-box", "The text box").landmark_entry().w_full().h(44.0);
            let foot = if s.store.family.parent(&session).is_some() && !answers(s, &session) {
                thread_foot(s, &session)
            } else {
                {
                    let gap = look::space::S;
                    col()
                        .w_full()
                        .padding(gap)
                        .gap(gap)
                        .children(crate::folder_note(s, &session))
                        .children(asked_here(s, &session))
                        .child(text_box)
                }
            };
            let alone = room < BOTH;
            let to_display = alone.then_some((|_, _| {}) as fn(&mut Window, &mut Tx));
            let above =
                col().w_full().child(heading(s, &session, to_display, !alone)).children(crate::head(s, &session));
            let chat = col().child(above).child(empty("The chat"));
            let chat = chat.children(still_running(s, &session)).children(next_line(s, &session)).child(foot);
            let chat = chat.h_full();
            if alone { chat } else { columns(s, room, chat, empty("The display")) }
        }
        _ => view_page(s, Places::default()),
    };
    row().w_full().h_full().fill(look.chat).child(side(s)).child(beside.grow(1.0).min_w(0.0).h_full())
}
