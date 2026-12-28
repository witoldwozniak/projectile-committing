//! The dialog that starts a duel. It says beforehand what the duel uses up, and nothing starts without its button.

use std::hash::{DefaultHasher, Hash, Hasher};

use look::{Look, corner, size, space, text};
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row};
use rune_kit::{TextArea, TextInput};
use types::agents::{PermissionMode, Place};
use types::tracker::{Author, Change, Content, Duel, Event, Happened, Task, TaskState, new_id};
use types::{Catalog, Command, Model, ModelChoice};

use crate::{DuelHost, bits, list, stands, task, was_read};

/// As many as the plugin takes (`team/config/opencode.json`).
const MOST: usize = 6;
/// What most duels are about. The user can write another one.
const KINDS: [&str; 5] = ["interface", "bug", "tests", "new feature", "documentation"];
/// The role that does the work, unless a suggestion names another one.
const ROLE: &str = "builder";
const NAME: &str = "duel-start";

pub struct Form {
    /// The folder of the project.
    home: String,
    goal: TextEdit,
    check: TextEdit,
    kind: TextEdit,
    role: String,
    permissions: Option<PermissionMode>,
    place: Place,
    issue: Option<String>,
    models: Vec<ModelChoice>,
    /// The ids of what is saved are chosen here, so a second click makes no second duel.
    ids: Ids,
    /// The suggestion that it came from.
    from: Option<String>,
    problem: Option<String>,
}

struct Ids {
    duel: String,
    task: String,
    /// For any number of models.
    seed: String,
}

/// Always the same for the same words, and nothing that anybody could read a model out of.
fn hashed(kind: &str, seed: &str, what: &str) -> String {
    let part = |salt: u8| {
        let mut hasher = DefaultHasher::new();
        (salt, seed, what).hash(&mut hasher);
        hasher.finish()
    };
    format!("{kind}_{:016x}{:016x}", part(1), part(2))
}

impl Ids {
    /// Two windows that start the same suggestion make the same duel, and the tracker takes one.
    fn from(seed: String) -> Ids {
        Ids { duel: hashed("duel", &seed, "duel"), task: hashed("task", &seed, "given"), seed }
    }

    fn attempt(&self, model: &ModelChoice) -> String {
        hashed("task", &self.seed, &format!("{}/{}/{:?}", model.provider, model.id, model.effort))
    }
}

/// A number that nobody can guess.
fn random() -> String {
    let duel = Duel {
        project: String::new(),
        task: String::new(),
        attempts: Vec::new(),
        kind_of_work: String::new(),
        choice: None,
    };
    new_id(&Content::Duel(duel))
}

/// Opens the dialog for the project that is open.
pub fn open<H: DuelHost>(s: &mut H, _: &mut Tx) {
    let Some(home) = s.project().or_else(|| s.store().projects.order().first().cloned()) else {
        return s.say("Open a project first. A duel belongs to one.".into());
    };
    let form = Form {
        place: Place::NewWorktree { of: home.clone(), branch: None },
        goal: TextEdit::new(""),
        check: TextEdit::new(""),
        kind: TextEdit::new(""),
        role: ROLE.into(),
        permissions: None,
        issue: None,
        models: Vec::new(),
        ids: Ids::from(random()),
        from: None,
        problem: None,
        home,
    };
    show(s, form);
}

/// Opens it with what an agent suggested, for the user to read and change.
pub fn from_suggestion<H: DuelHost>(s: &mut H, id: &str) {
    let Some((record, duel)) = crate::duel(s, id) else { return };
    let project = s.store().records.get(&duel.project).map(|record| &record.content);
    let (Some(Content::Project(project)), Some((_, given))) = (project, task(s, &duel.task)) else { return };
    let form = Form {
        home: project.directory.clone(),
        goal: TextEdit::new(given.goal.clone()),
        check: TextEdit::new(given.check.clone()),
        kind: TextEdit::new(duel.kind_of_work.clone()),
        role: given.agent.clone().unwrap_or_else(|| ROLE.into()),
        permissions: given.permissions,
        place: given.place.clone(),
        issue: given.issue.clone(),
        models: duel.attempts.iter().filter_map(|id| task(s, id)?.1.model.clone()).collect(),
        ids: Ids::from(record.id.clone()),
        from: Some(record.id.clone()),
        problem: None,
    };
    show(s, form);
}

fn show<H: DuelHost>(s: &mut H, form: Form) {
    let directory = form.home.clone();
    let state = s.duels_mut();
    state.since.remove(NAME);
    state.start = Some(form);
    // The models, and how much of each limit is left now.
    s.send(Command::Catalog { directory });
    s.send(Command::Limits);
}

fn form<H: DuelHost>(s: &mut H) -> &mut Form {
    s.duels_mut().start.as_mut().expect("it is drawn only while it is open")
}

/// Why it can't start as it is.
fn missing(form: &Form) -> Option<&'static str> {
    if form.goal.text.trim().is_empty() {
        Some("Say what to do.")
    } else if form.models.len() < 2 {
        Some("Pick at least two models.")
    } else if form.kind.text.trim().is_empty() {
        Some("Say what kind of work it is. The table counts by it.")
    } else {
        None
    }
}

fn begin<H: DuelHost>(s: &mut H, tx: &mut Tx) {
    if !was_read(s, NAME) {
        return;
    }
    let Some(form) = s.duels().start.as_ref().filter(|form| missing(form).is_none()) else { return };
    let records = &s.store().records;
    let Some(project) = records.project_at(&form.home).map(|record| record.id.clone()) else {
        let why = "The tracker doesn't know this project, so nothing was started.";
        self::form(s).problem = Some(why.into());
        return;
    };
    let last = records.of_project(&project).filter_map(|record| match &record.content {
        Content::Task(task) => Some(task.position),
        _ => None,
    });
    let given = Task {
        position: last.fold(0.0, f64::max) + 1.0,
        project: project.clone(),
        issue: form.issue.clone(),
        goal: form.goal.text.trim().to_owned(),
        agent: Some(form.role.clone()),
        model: None,
        permissions: form.permissions,
        place: form.place.clone(),
        check: form.check.text.trim().to_owned(),
        state: TaskState::Working,
        session: None,
        commits: Vec::new(),
        pull_requests: Vec::new(),
    };
    // The lot: which model is A has nothing to do with the order in which they were picked.
    let lot = random();
    let mut models = form.models.clone();
    models.sort_by_key(|model| hashed("lot", &lot, &format!("{}/{}/{:?}", model.provider, model.id, model.effort)));
    let attempts: Vec<String> = models.iter().map(|model| form.ids.attempt(model)).collect();
    let duel = Duel {
        project: project.clone(),
        task: form.ids.task.clone(),
        attempts: attempts.clone(),
        kind_of_work: form.kind.text.trim().to_owned(),
        choice: None,
    };
    let (id, home, from) = (form.ids.duel.clone(), form.home.clone(), form.from.clone());
    let event = Event {
        project,
        task: Some(form.ids.task.clone()),
        who: Author::User,
        what: Happened::Started,
        text: format!("Started a duel of {} models: {}", models.len(), bits::line(&given.goal)),
        why: None,
        leads_to: None,
        at: s.now(),
    };
    let event_id = hashed("event", &form.ids.seed, "started");
    let task_id = form.ids.task.clone();
    // The duel comes first: without it, the others would be tasks like any other. The plugin begins when all are there.
    let new = |id: String, content| Change::Save { id, content, revision: 0 };
    s.save(new(id.clone(), Content::Duel(duel)));
    s.save(new(task_id, Content::Task(Box::new(given.clone()))));
    for (id, model) in attempts.into_iter().zip(models) {
        s.save(new(id, Content::Task(Box::new(Task { model: Some(model), ..given.clone() }))));
    }
    s.save(new(event_id, Content::Event(event)));
    if let Some(from) = from {
        list::remove(s, &from);
    }
    s.duels_mut().start = None;
    s.open_duel(&id, &home, tx);
}

/// The dialog, over the whole window.
pub fn layer<H: DuelHost>(s: &H) -> Option<El> {
    let look = s.look();
    let form = s.duels().start.as_ref()?;
    let close = |s: &mut H, _: &mut Tx| s.duels_mut().start = None;
    let project = s.store().projects.name(&form.home).to_owned();
    let title = rune::text("A duel").role("heading").font(text::TITLE).color(look.text);
    let about = "Each model does the same task, in a worktree of its own and without seeing the others. You compare the \
                 results without knowing whose they are, and the one that you choose goes on to review.";
    let fields = [
        labeled(look, "What to do", goal(s, form)),
        labeled(look, "When it is done", check(s, form)),
        labeled(look, "Kind of work", kind(s, form)),
        labeled(look, "Models", models(s, form)),
        labeled(look, "What the agents may do", rights(s, form)),
    ];
    let wrong = form.problem.clone().or_else(|| missing(form).map(str::to_owned));
    let start = look::button(look, "duel-begin", &format!("Start {} attempts", form.models.len()));
    let start = match missing(form) {
        None => start.fill(look.accent).on_press(begin::<H>),
        Some(_) => start.opacity(0.5).disabled(true),
    };
    let foot = row()
        .w_full()
        .items_center()
        .gap(space::S)
        .child(rune::text(wrong.unwrap_or_default()).font(text::SMALL).color(look.waits).wrap().grow(1.0).min_w(0.0))
        .child(look::button(look, "duel-cancel", "Cancel").on_press(close))
        .child(start);
    let foot = stands::<H>(foot, NAME.to_owned());
    let content = col()
        .key("duel-form")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(rune::ScrollSpec::default())
        .padding(space::XL)
        .gap(space::L)
        .child(col().gap(space::XS).child(title).child(bits::note(look, project)))
        .child(bits::body(look, about).wrap())
        .children(fields);
    let dialog = col()
        .key("duel-dialog")
        .role("dialog")
        .label("A duel")
        .modal_tx(true, close)
        .on_key(|s: &mut H, ev: &KeyEvent, _: &mut Tx| {
            let leaves = ev.key == Key::Escape;
            if leaves {
                s.duels_mut().start = None;
            }
            leaves
        })
        .w_full()
        .max_w(720.0)
        .h_full()
        .max_h(980.0)
        .fill(look.chat)
        .radius(corner::MENU)
        .clip_rounded(corner::MENU)
        .border(size::LINE, look.line)
        .transition(look::motion::arrive())
        .child(content)
        .child(look::line_across(look))
        // Where it is seen before the button, however small the window is.
        .child(col().w_full().shrink_by(0.0).padding(space::L).gap(space::M).child(uses(s, form)).child(foot));
    let ground = col().key("duel-ground").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center();
    Some(ground.padding(space::XL).fill(rune::Color::BLACK.alpha(0.6)).child(dialog))
}

fn labeled(look: &Look, words: &str, field: El) -> El {
    col().w_full().gap(space::XS).child(rune::text(words.to_owned()).font(text::NAME).color(look.text)).child(field)
}

fn goal<H: DuelHost>(s: &H, form: &Form) -> El {
    let area = TextArea::new(&form.goal).label("What to do").width(None).auto_grow(3, 10);
    let area = area.placeholder("The files that matter, and the limits. The models see nothing else");
    area.on_edit(|s: &mut H| &mut self::form(s).goal).build(&s.look().kit()).key("duel-goal").w_full()
}

fn check<H: DuelHost>(s: &H, form: &Form) -> El {
    let area = TextArea::new(&form.check).label("When it is done").width(None).auto_grow(1, 5);
    let area = area.placeholder("Such as: the tests pass");
    area.on_edit(|s: &mut H| &mut self::form(s).check).build(&s.look().kit()).key("duel-check").w_full()
}

fn kind<H: DuelHost>(s: &H, form: &Form) -> El {
    let look = s.look();
    let input = TextInput::new(&form.kind)
        .label("Kind of work")
        .placeholder("Another one")
        .width(None)
        .on_edit(|s: &mut H| &mut self::form(s).kind)
        .build(&look.kit())
        .key("duel-kind");
    let options = KINDS.map(|kind| {
        let here = form.kind.text.trim().eq_ignore_ascii_case(kind);
        let button = look::button(look, &format!("duel-kind-{kind}"), kind).role("radio").checked(here);
        let button = if here { button.fill(look.selected) } else { button };
        button.on_press(move |s: &mut H, _: &mut Tx| self::form(s).kind = TextEdit::new(kind))
    });
    let input = row().w(180.0).child(input.w_full());
    row().w_full().flex_wrap().items_center().gap(space::XS).children(options).child(input)
}

fn rights<H: DuelHost>(s: &H, form: &Form) -> El {
    let look = s.look();
    let all = [
        (None, "As the project's Coordinator"),
        (Some(PermissionMode::AskFirst), "Ask first"),
        (Some(PermissionMode::AcceptEdits), "Accept edits"),
        (Some(PermissionMode::FullAccess), "Full access"),
    ];
    let options = all.into_iter().enumerate().map(|(at, (mode, words))| {
        let here = form.permissions == mode;
        let button = look::button(look, &format!("duel-mode-{at}"), words).role("radio").checked(here);
        let button = if here { button.fill(look.selected) } else { button };
        button.on_press(move |s: &mut H, _: &mut Tx| self::form(s).permissions = mode)
    });
    let options = row().w_full().flex_wrap().gap(space::XS).children(options);
    let from = match &form.place {
        Place::NewWorktree { branch: Some(branch), .. } => format!(" Each begins at {}.", bits::line(branch)),
        _ => " Each begins at the commit that is checked out in the project's folder.".to_owned(),
    };
    let role = format!("All of them have the role \"{}\" and the same rights.{from}", bits::line(&form.role));
    col().w_full().gap(space::XS).child(options).child(bits::note(look, role).wrap())
}

fn is(model: &Model, choice: &ModelChoice) -> bool {
    model.provider == choice.provider && model.id == choice.id
}

fn models<H: DuelHost>(s: &H, form: &Form) -> El {
    let look = s.look();
    let catalog: &Catalog = match s.store().catalog(&form.home) {
        Some(Ok(catalog)) => catalog,
        Some(Err(why)) => return bits::note(look, format!("The models didn't load: {why}")).wrap(),
        None => return bits::note(look, "The models are still loading."),
    };
    let gone = form.models.iter().filter(|choice| catalog.model(choice).is_none());
    let gone = gone.map(|choice| {
        let choice = choice.clone();
        let words = format!("{}/{} isn't there. Take it off", choice.provider, choice.id);
        look::button(look, &format!("duel-gone-{}/{}", choice.provider, choice.id), &words)
            .on_press(move |s: &mut H, _: &mut Tx| self::form(s).models.retain(|other| *other != choice))
    });
    // The favorites first, as in the text box.
    let favorite = |model: &Model| s.settings().favorites.iter().any(|choice| is(model, choice));
    let mut all: Vec<&Model> = catalog.models.iter().collect();
    all.sort_by_key(|model| !favorite(model));
    let rows: Vec<El> = all.into_iter().map(|model| pick(s, form, model)).collect();
    col()
        .key("duel-models")
        .w_full()
        .max_h(230.0)
        .scroll(rune::ScrollSpec::default())
        .padding(space::XS)
        .radius(corner::ROW)
        .fill(look.sunken)
        .children(gone)
        .children(rows)
}

fn pick<H: DuelHost>(s: &H, form: &Form, model: &Model) -> El {
    let look = s.look();
    let picked = form.models.iter().find(|choice| is(model, choice));
    let plain = ModelChoice { provider: model.provider.clone(), id: model.id.clone(), effort: None };
    let on = picked.is_some();
    let full = form.models.len() >= MOST && !on;
    let mark = if on { "☑" } else { "☐" };
    let key = format!("duel-model-{}/{}", model.provider, model.id);
    let toggled = plain.clone();
    let line = row()
        .key(key.clone())
        .role("checkbox")
        .checked(on)
        .label(format!("{}, {}", model.name, model.provider_name))
        .focusable(true)
        .focus_ring(2.0, -2.0, look.accent)
        .h(look.row)
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .gap(space::S)
        .px(space::S)
        .radius(corner::ROW)
        .child(rune::text(mark).font(text::BODY).color(if on { look.link } else { look.muted }))
        .child(bits::body(look, model.name.clone()).truncate())
        .child(bits::note(look, model.provider_name.clone()).nowrap());
    let line = if full {
        line.opacity(0.5)
    } else {
        line.hover(look.hover).on_press(move |s: &mut H, _: &mut Tx| {
            let models = &mut self::form(s).models;
            let same = |other: &ModelChoice| other.provider == toggled.provider && other.id == toggled.id;
            if models.iter().any(same) {
                models.retain(|other| !same(other));
            } else {
                models.push(toggled.clone());
            }
        })
    };
    // Each click on it takes the next effort.
    let effort = picked.filter(|_| !model.efforts.is_empty()).map(|choice| {
        let now = choice.effort.as_ref();
        let next = match now {
            None => model.efforts.first(),
            Some(now) => model.efforts.iter().skip_while(|effort| *effort != now).nth(1),
        };
        let words = format!("Effort: {}", now.map_or("default", String::as_str));
        let (choice, next) = (choice.clone(), next.cloned());
        look::button(look, &format!("{key}-effort"), &words).on_press(move |s: &mut H, _: &mut Tx| {
            if let Some(found) = self::form(s).models.iter_mut().find(|other| **other == choice) {
                found.effort.clone_from(&next);
            }
        })
    });
    row().w_full().items_center().gap(space::S).child(line).children(effort)
}

/// What it uses up.
fn uses<H: DuelHost>(s: &H, form: &Form) -> El {
    let look = s.look();
    let n = form.models.len();
    let head = if n < 2 {
        "It uses your limits once for each model.".to_owned()
    } else {
        format!("This does the same work {n} times, so it uses your limits {n} times as much as one task.")
    };
    let mut providers: Vec<(&str, Vec<String>)> = Vec::new();
    for model in &form.models {
        let name =
            s.store().catalog(&form.home).and_then(|catalog| Some(catalog.as_ref().ok()?.model(model)?.name.clone()));
        let name = name.unwrap_or_else(|| model.id.clone());
        match providers.iter_mut().find(|(provider, _)| *provider == model.provider) {
            Some((_, names)) => names.push(name),
            None => providers.push((&model.provider, vec![name])),
        }
    }
    let catalog = s.store().catalog(&form.home).and_then(|catalog| catalog.as_ref().ok());
    let lines = providers.into_iter().map(|(provider, names)| {
        let known = catalog.and_then(|catalog| catalog.providers.iter().find(|known| known.id == provider));
        let name = known.map_or(provider, |known| &known.name);
        let left = match known.map(|known| known.subscription) {
            Some(false) => "paid by use, so this costs money".to_owned(),
            _ => left(s, provider),
        };
        bits::body(look, format!("{name} for {}: {left}", bits::listed(&names))).wrap()
    });
    col()
        .key("duel-uses")
        .w_full()
        .gap(space::XS)
        .padding(space::M)
        .radius(corner::ROW)
        .fill(look.raised)
        .child(rune::text(head).font(text::NAME).color(look.waits).wrap())
        .children(lines)
}

/// How much is left of what the provider allows.
fn left<H: DuelHost>(s: &H, provider: &str) -> String {
    let plan = s.store().plans.iter().flatten().find(|plan| plan.provider == provider);
    let limits = plan.map_or(&[][..], |plan| &plan.limits);
    let told = limits.iter().filter_map(|limit| {
        let left = if limit.used_up { 0.0 } else { (100.0 - limit.percent?).clamp(0.0, 100.0) };
        Some(format!("{left:.0}% of \"{}\" is left", limit.name))
    });
    let told: Vec<String> = told.collect();
    if told.is_empty() { "how much is left of its limits is unknown".to_owned() } else { bits::listed(&told) }
}
