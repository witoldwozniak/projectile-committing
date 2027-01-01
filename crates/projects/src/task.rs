//! A task as a thing of its own on Home: the dialog that makes or changes one, what its row shows when it is opened, and
//! what its menu does.

use std::collections::{BTreeMap, HashMap, HashSet};

use look::{Look, corner, motion, size, space, text};
use rune::{El, TextEdit, Tx, col, row};
use rune_kit::TextArea;
use types::Ticket;
use types::agents::{PermissionMode, Place};
use types::tracker::{self, Change, Content, Record, Task, TaskState};

use crate::{ProjectsHost, asks, bits, home_open, menu, settled, steady};

/// The rights that a task can give, in the words of the text box.
const RIGHTS: [(Option<PermissionMode>, &str); 5] = [
    (None, "Default permissions"),
    (Some(PermissionMode::AskFirst), "Ask first"),
    (Some(PermissionMode::AcceptEdits), "Accept edits"),
    (Some(PermissionMode::Auto), "Auto"),
    (Some(PermissionMode::FullAccess), "Full access"),
];

#[derive(Default)]
pub struct Tasks {
    form: Option<Form>,
    /// Those that were closed with something in them that isn't saved, for the next time, by the task that they change. A new one
    /// has none.
    drafts: HashMap<Option<String>, Vec<Form>>,
    /// The task whose menu was opened last, and what it gave then.
    saw: Option<(String, BTreeMap<String, String>)>,
    /// Those that were closed while they were saved.
    sent: Vec<Form>,
    /// The ids of those whose rows show all.
    open: HashSet<String>,
    /// The new ones that are started once the tracker has them.
    starts: HashSet<String>,
}

pub(crate) struct Form {
    /// The folder of its project.
    home: String,
    /// The task that is changed, as it was when the dialog opened.
    of: Option<Box<Record>>,
    pub(crate) goal: TextEdit,
    pub(crate) check: TextEdit,
    /// Whether it gets a copy of the project for itself.
    copy: bool,
    rights: Option<PermissionMode>,
    /// It is on its way to the tracker: its id, and whether it is to be started then.
    saves: Option<(Ticket, String, bool)>,
    problem: Option<String>,
}

pub fn is_open<H: ProjectsHost>(s: &H) -> bool {
    s.projects().tasks.form.is_some()
}

/// Whether the row of the task `id` shows all.
pub fn shows_all<H: ProjectsHost>(s: &H, id: &str) -> bool {
    s.projects().tasks.open.contains(id)
}

/// Has the row of the task show all, or what fits in a line again.
pub fn show_all<H: ProjectsHost>(s: &mut H, id: &str, all: bool) {
    let open = &mut s.projects_mut().tasks.open;
    _ = if all { open.insert(id.to_owned()) } else { open.remove(id) };
    steady::free(s, id);
}

/// The project that a new task is for by itself: the one that is open, or the first that can have tasks.
fn project<H: ProjectsHost>(s: &H) -> Option<String> {
    let records = &s.store().records;
    let mut can = s.store().projects.order().iter().filter(|home| records.project_at(home).is_some());
    home_open(s).filter(|home| records.project_at(home).is_some()).or_else(|| can.next().cloned())
}

/// Whether there is a project that can have tasks.
pub fn can_add<H: ProjectsHost>(s: &H) -> bool {
    project(s).is_some()
}

/// Opens the dialog for a new task.
pub fn add<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    let Some(home) = project(s) else {
        return s.say("Open a project first. A task belongs to one.".into());
    };
    let new = Form {
        home: home.clone(),
        of: None,
        goal: TextEdit::new(""),
        check: TextEdit::new(""),
        copy: true,
        rights: None,
        saves: None,
        problem: None,
    };
    let tasks = &mut s.projects_mut().tasks;
    tasks.form = Some(tasks.draft(&None).unwrap_or(new));
    // And not the first button.
    tx.focus("task-goal", true);
}

/// Whether the user can change what the task says. An agent that has it already doesn't hear of that.
pub fn can_change(task: &Task) -> bool {
    task.session.is_none() && matches!(task.state, TaskState::Next | TaskState::Failed)
}

/// Opens the dialog with what the task `id` says.
fn change<H: ProjectsHost>(s: &mut H, id: &str) {
    let Some((record, task)) = find(s, id) else { return };
    let (record, task) = (record.clone(), task.clone());
    let Some(home) = asks::home_of(s, &record).map(str::to_owned) else { return };
    if let Some(mut draft) = s.projects_mut().tasks.draft(&Some(record.id.clone())) {
        if draft.of.as_ref().is_some_and(|of| of.revision != record.revision) {
            draft.of = Some(Box::new(record));
            let words = "Somebody changed this task since you wrote this. Saving it replaces what they changed here.";
            draft.problem = Some(words.into());
        }
        s.projects_mut().tasks.form = Some(draft);
        return;
    }
    s.projects_mut().tasks.form = Some(Form {
        home,
        goal: TextEdit::new(task.goal.clone()),
        check: TextEdit::new(task.check.clone()),
        copy: matches!(task.place, Place::NewWorktree { .. }),
        rights: task.permissions,
        of: Some(Box::new(record)),
        saves: None,
        problem: None,
    });
}

fn find<'a, H: ProjectsHost>(s: &'a H, id: &str) -> Option<(&'a Record, &'a Task)> {
    let record = s.store().records.get(id)?;
    match &record.content {
        Content::Task(task) => Some((record, task)),
        _ => None,
    }
}

impl Tasks {
    /// What was written last about that task, or for a new one.
    fn draft(&mut self, of: &Option<String>) -> Option<Form> {
        let drafts = self.drafts.get_mut(of)?;
        let last = drafts.pop();
        if drafts.is_empty() {
            self.drafts.remove(of);
        }
        last
    }

    fn keep(&mut self, form: Form) {
        self.drafts.entry(form.id()).or_default().push(Form { problem: None, ..form.afresh() });
    }
}

/// Remembers what the task `id` gives while its menu opens.
pub fn sees<H: ProjectsHost>(s: &mut H, id: &str) {
    let parts = find(s, id).map(|(_, task)| (id.to_owned(), asks::parts(task)));
    s.projects_mut().tasks.saw = parts;
}

impl Form {
    /// The same, as it is opened the next time. A text remembers that it has the keyboard, and would take it from the first one
    /// then.
    fn afresh(self) -> Form {
        let [goal, check] = [&self.goal, &self.check].map(|field| TextEdit::new(field.text.clone()));
        Form { goal, check, saves: None, ..self }
    }

    fn id(&self) -> Option<String> {
        self.of.as_ref().map(|record| record.id.clone())
    }

    /// Whether something in it would be lost.
    fn is_written(&self) -> bool {
        let Some(record) = &self.of else {
            return [&self.goal, &self.check].iter().any(|field| !field.text.trim().is_empty());
        };
        let Content::Task(task) = &record.content else { unreachable!("only a task is changed") };
        let same = (self.goal.text == task.goal.as_str(), self.check.text == task.check.as_str()) == (true, true);
        !same || self.rights != task.permissions || self.copy != matches!(task.place, Place::NewWorktree { .. })
    }
}

/// Closes the dialog. What isn't saved is kept for the next time, and what is on its way goes on.
fn close<H: ProjectsHost>(s: &mut H, _: &mut Tx) {
    let tasks = &mut s.projects_mut().tasks;
    let Some(form) = tasks.form.take() else { return };
    if form.saves.is_some() {
        tasks.sent.push(form);
    } else if form.is_written() {
        tasks.keep(form);
    }
}

fn save<H: ProjectsHost>(s: &mut H, starts: bool) {
    let Some(form) = &s.projects().tasks.form else { return };
    let goal = form.goal.text.trim().to_owned();
    if goal.is_empty() || form.saves.is_some() {
        return;
    }
    let records = &s.store().records;
    let problem = if let Some(why) = &records.offline {
        Some(format!("It isn't saved. {why}"))
    } else if records.project_at(&form.home).is_none() {
        Some("It isn't saved, because this project has no tasks any more.".to_owned())
    } else {
        None
    };
    if problem.is_some() {
        s.projects_mut().tasks.form.as_mut().expect("it was there").problem = problem;
        return;
    }
    let project = records.project_at(&form.home).expect("it was looked up").id.clone();
    let places = records.of_project(&project).filter_map(|record| match &record.content {
        Content::Task(task) => Some(task.position),
        _ => None,
    });
    let last = places.fold(0.0, f64::max);
    let before = form.of.as_ref().map(|record| match &record.content {
        Content::Task(task) => (record.id.clone(), record.revision, (**task).clone()),
        _ => unreachable!("only a task is changed"),
    });
    let old = before.as_ref().map(|(.., task)| &task.place);
    let place = match (form.copy, old) {
        // The branch that it names stays.
        (true, Some(place @ Place::NewWorktree { .. })) | (false, Some(place @ Place::Folder(_))) => place.clone(),
        (true, _) => Place::NewWorktree { of: form.home.clone(), branch: None },
        (false, _) => Place::Folder(form.home.clone()),
    };
    let (check, permissions) = (form.check.text.trim().to_owned(), form.rights);
    let (task, id, revision) = match before {
        Some((id, revision, task)) => (Task { goal, check, permissions, place, ..task }, Some(id), revision),
        None => {
            let task = Task {
                position: last + 1.0,
                project,
                issue: None,
                goal,
                agent: None,
                model: None,
                permissions,
                place,
                check,
                state: TaskState::Next,
                session: None,
                commits: Vec::new(),
                pull_requests: Vec::new(),
            };
            (task, None, 0)
        }
    };
    let content = Content::Task(Box::new(task));
    let id = id.unwrap_or_else(|| tracker::new_id(&content));
    let ticket = s.save(Change::Save { id: id.clone(), content, revision });
    let form = s.projects_mut().tasks.form.as_mut().expect("it was there");
    (form.saves, form.problem) = (Some((ticket, id, starts)), None);
}

/// The tracker has taken the task, or not.
pub fn hear_tracker<H: ProjectsHost>(s: &mut H, update: &tracker::Update) {
    let (tracker::Update::Done(ticket) | tracker::Update::Refused { ticket, .. }) = update else { return };
    let tasks = &mut s.projects_mut().tasks;
    let ours = |form: &Form| form.saves.as_ref().is_some_and(|(saves, ..)| saves == ticket);
    let is_open = tasks.form.as_ref().is_some_and(ours);
    let form =
        if is_open { tasks.form.take() } else { tasks.sent.iter().position(ours).map(|at| tasks.sent.remove(at)) };
    let Some(mut form) = form else { return };
    let tracker::Update::Refused { why, .. } = update else {
        let (_, id, starts) = form.saves.expect("it is ours");
        if starts {
            tasks.starts.insert(id);
        }
        return;
    };
    form.saves = None;
    let problem = match why {
        types::Refusal::Changed(_) => {
            let then = if is_open { " Close this, and open it again." } else { "" };
            format!("It isn't saved, because somebody changed this task since.{then}")
        }
        why => format!("It isn't saved. {}", why.words()),
    };
    if is_open {
        form.problem = Some(problem);
        tasks.form = Some(form);
        return;
    }
    let goal = bits::flat(&form.goal.text);
    let again = if form.of.is_some() { "\"Change…\" in the menu of the task" } else { "\"New task\"" };
    tasks.keep(form);
    s.say(format!("{problem} What you wrote about “{goal}” is still there with {again}."));
}

/// Starts the new ones that the window has by now. Returns whether there was one.
pub fn poll<H: ProjectsHost>(s: &mut H) -> bool {
    let records = &s.store().records;
    let here: Vec<String> = s.projects().tasks.starts.iter().filter(|id| records.get(id).is_some()).cloned().collect();
    for id in &here {
        s.projects_mut().tasks.starts.remove(id);
        if let Some((record, task)) = find(s, id).map(|(record, task)| (record.clone(), task.clone())) {
            asks::start_now(s, &record, &task);
        }
    }
    !here.is_empty()
}

/// What the menu of a task offers.
pub fn offers<H: ProjectsHost>(s: &H, id: &str, item: &mut menu::Add<H>) {
    let Some((record, task)) = find(s, id) else { return };
    let own = |id: &str| id.to_owned();
    if let Some(session) = task.session.clone().filter(|session| s.store().session(session).is_some()) {
        let waits = task.state == TaskState::NeedsUser;
        let words = if waits { "Answer it in its thread" } else { "Open its thread" };
        item("open", words, Box::new(move |s, tx| s.go(host::Place::Session(session.clone()), tx)));
    }
    let (all, of) = (shows_all(s, id), own(id));
    let words = if all { "Hide the details" } else { "Show the details" };
    item("details", words, Box::new(move |s, _| show_all(s, &of, !all)));
    if asks::can_stop(s, record, task) {
        let (record, task) = (record.clone(), task.clone());
        item("stop", "Stop", Box::new(move |s, _| asks::stop_now(s, &record, &task)));
    }
    if asks::can_start(s, record, task) {
        let (record, task, knows) = (record.clone(), task.clone(), asks::knows(s, record, task) || all);
        // Whoever starts it has to see what it gives.
        let words = format!("{}{}", asks::starts_as(&task), if knows { "" } else { "…" });
        let act = move |s: &mut H, _: &mut Tx| {
            let id = &record.id;
            if !knows {
                return show_all(s, id, true);
            }
            // Somebody may have changed it while the menu was open.
            let same =
                s.projects().tasks.saw.as_ref().is_some_and(|(saw, parts)| saw == id && *parts == asks::parts(&task));
            if !same || !settled::read(s, id) || steady::hides(s, id, &asks::parts(&task)) {
                show_all(s, id, true);
                return settled::miss(s, id, &format!("start-{id}"));
            }
            asks::start_now(s, &record, &task);
        };
        item("start", &words, Box::new(act));
    }
    if can_change(task) {
        let of = own(id);
        item("change", "Change…", Box::new(move |s, _| change(s, &of)));
    }
    if let Some(result) = asks::came_out(s, record, task) {
        let words = if task.state == TaskState::Done { "Copy the result" } else { "Copy the reason" };
        item("copy", words, Box::new(move |_, tx| tx.copy(result.clone())));
    }
    if can_remove(s, record, task) {
        let (of, from) = (own(id), format!("more-{id}"));
        let act = move |s: &mut H, tx: &mut Tx| {
            menu::open(s, menu::Of::Remove(of.clone()), from.clone(), rune::Side::Bottom, tx);
        };
        item("remove", "Delete…", Box::new(act));
    }
}

/// One that an agent works on has to be stopped first.
fn can_remove<H: ProjectsHost>(s: &H, record: &Record, task: &Task) -> bool {
    !asks::runs(task) && !asks::starting(s, record) && !asks::stopping(s, record, task)
}

/// Asks once more, because nothing brings it back.
pub fn asks_to_remove<H: ProjectsHost>(s: &H, id: &str, item: &mut menu::Add<H>) {
    if find(s, id).is_none() {
        return;
    }
    item("keep", "Keep the task", Box::new(|_, _| {}));
    let of = id.to_owned();
    let act = move |s: &mut H, _: &mut Tx| {
        let Some((record, task)) = find(s, &of) else { return };
        // Somebody may have started it since.
        if !can_remove(s, record, task) {
            return s.say("It isn't deleted, because an agent works on it now.".into());
        }
        let revision = record.revision;
        s.save(Change::Remove { id: of.clone(), revision });
    };
    item("remove-sure", "Delete it for good", Box::new(act));
}

/// A text in the dialog, or one that nobody sees when it was closed just now.
fn field<H: ProjectsHost>(s: &mut H, which: fn(&mut Form) -> &mut TextEdit) -> &mut TextEdit {
    let state = s.projects_mut();
    match &mut state.tasks.form {
        Some(form) => which(form),
        None => &mut state.nowhere,
    }
}

/// The fields of the open dialog, for a scene.
pub fn form<H: ProjectsHost>(s: &mut H) -> Option<(&mut TextEdit, &mut TextEdit)> {
    s.projects_mut().tasks.form.as_mut().map(|form| (&mut form.goal, &mut form.check))
}

fn set<H: ProjectsHost>(s: &mut H, set: impl FnOnce(&mut Form)) {
    // Two presses can come before the window is drawn again, and the first may have closed it.
    if let Some(form) = s.projects_mut().tasks.form.as_mut().filter(|form| form.saves.is_none()) {
        set(form);
    }
}

fn labeled(look: &Look, words: &str, field: El) -> El {
    let label = rune::text(words.to_owned()).font(text::NAME).color(look.text);
    col().w_full().gap(space::XS).child(label).child(field)
}

/// The dialog, over the whole window.
pub fn layer<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let form = s.projects().tasks.form.as_ref()?;
    let is_new = form.of.is_none();
    let title = if is_new { "New task" } else { "Change the task" };
    let goal = TextArea::new(&form.goal)
        .label("What to do")
        .placeholder("One piece of work, and the files that matter")
        .width(None)
        .auto_grow(3, 10)
        .on_edit(|s: &mut H| field(s, |form| &mut form.goal))
        .build(&look.kit());
    let check = TextArea::new(&form.check)
        .label("Done when")
        .placeholder("Left empty: the project's own checks pass, and a pull request is open")
        .width(None)
        .auto_grow(1, 5)
        .on_edit(|s: &mut H| field(s, |form| &mut form.check))
        .build(&look.kit());
    let mut fields = Vec::new();
    let store = s.store();
    let homes: Vec<&String> =
        store.projects.order().iter().filter(|home| store.records.project_at(home).is_some()).collect();
    let name = store.projects.name(&form.home).to_owned();
    if is_new && homes.len() > 1 {
        let options = homes.into_iter().map(|home| {
            let here = *home == form.home;
            let button = look::choice(look, &format!("task-for-{home}"), store.projects.name(home), here);
            let home = home.clone();
            button.on_press(move |s: &mut H, _: &mut Tx| set(s, |form| form.home = home.clone()))
        });
        let options = look::choices(look, "task-for", "Project").self_start().children(options);
        fields.push(labeled(look, "Project", options));
    }
    fields.push(labeled(look, "What to do", goal.key("task-goal").w_full()));
    fields.push(labeled(look, "Done when", check.key("task-check").w_full()));
    let places = [(true, "A separate copy (Git worktree)"), (false, "The project's folder")];
    let places = bits::choice(look, ("task-place", "Works in"), &places, form.copy, |s: &mut H, copy, _| {
        set(s, |form| form.copy = copy)
    });
    fields.push(labeled(look, "Works in", places.self_start()));
    // One that isn't offered yet stands there only when the task has it already.
    let offered = |(mode, _): &(Option<PermissionMode>, &str)| {
        mode.is_none_or(PermissionMode::is_offered) || *mode == form.rights
    };
    let offered: Vec<_> = RIGHTS.into_iter().filter(offered).collect();
    let rights = bits::choice(look, ("task-rights", "Permissions"), &offered, form.rights, |s: &mut H, to, _| {
        set(s, |form| form.rights = to)
    });
    fields.push(labeled(look, "Permissions", rights.self_start()));

    let saves = form.saves.is_some();
    let ready = !form.goal.text.trim().is_empty() && !saves;
    let press = |button: El, starts: bool| {
        if ready {
            button.on_press(move |s: &mut H, _: &mut Tx| save(s, starts))
        } else {
            button.opacity(0.5).disabled(true)
        }
    };
    let words = if saves { "Saving…" } else { "Save" };
    let problem = rune::text(form.problem.clone().unwrap_or_default()).font(text::SMALL).color(look.failed);
    let foot = row()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(space::S)
        .child(problem.wrap().grow(1.0).min_w(0.0))
        .child(look::button(look, "task-cancel", "Cancel").on_press(close::<H>))
        .child(press(look::button(look, "task-save", words), false))
        .child(press(look::main(look, look::button(look, "task-save-start", "Save and start")), true));
    let about = (!is_new).then(|| bits::note(look, name));
    let content = col()
        .key("task-form")
        .w_full()
        .min_h(0.0)
        .shrink_by(1.0)
        .scroll(rune::ScrollSpec::default())
        .padding(space::XL)
        .gap(space::L)
        .child(col().gap(space::XS).child(bits::title(look, title)).children(about))
        .children(fields);
    let dialog = col()
        .key("task-dialog")
        .role("dialog")
        .label(title)
        .modal_tx(true, close::<H>)
        .on_escape(close::<H>)
        .w_full()
        .max_w(640.0)
        .max_h_frac(1.0)
        .fill(look.chat)
        .radius(corner::MENU)
        .clip_rounded(corner::MENU)
        .border(size::LINE, look.line)
        .transition(motion::arrive())
        .child(content)
        .child(look::line_across(look))
        .child(col().w_full().shrink_by(0.0).padding(space::L).child(foot));
    let ground = col().key("task-ground").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center();
    Some(ground.padding(space::XL).fill(rune::Color::BLACK.alpha(0.6)).child(dialog))
}
