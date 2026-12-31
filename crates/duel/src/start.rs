//! The dialog that starts a duel. It says beforehand what the duel uses up, and nothing starts without its button.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use host::Field;
use look::{Look, Ringed, corner, size, space, text};
use rune::{El, TextEdit, Tx, col, row};
use rune_kit::{TextArea, TextInput};
use serde::{Deserialize, Serialize};
use types::agents::{PermissionMode, Place};
use types::tracker::{self, Author, Change, Content, Duel, Event, Happened, Task, TaskState, new_id};
use types::{Catalog, Command, Model, ModelChoice, Refusal, Ticket};

use crate::{DuelHost, bits, list, stands, task, was_read};

/// As many as the plugin takes (`team/config/opencode.json`).
const MOST: usize = 6;
/// What most duels are about. The user can write another one.
const KINDS: [&str; 6] = ["interface", "bug", "tests", "new feature", "documentation", OTHER];
/// What it is when the user picks nothing.
const OTHER: &str = "other";
/// The role that does the work, unless a suggestion names another one.
const ROLE: &str = "builder";
const NAME: &str = "duel-start";
/// The kinds of [`Field`] in the dialog.
pub(crate) const GOAL: &str = "goal";
pub(crate) const CHECK: &str = "check";
pub(crate) const KIND: &str = "kind";
pub(crate) const PICKS: &str = "picks";
/// In a window that is lower, a long text would be higher than what is seen of the form.
const LOW: f32 = 700.0;
/// So much of the form is always seen. What it uses up scrolls when both don't fit.
const FORM: f32 = 130.0;

pub struct Form {
    /// The folder of the project.
    home: String,
    pub(crate) goal: TextEdit,
    pub(crate) check: TextEdit,
    /// The kind of work in the user's own words. They count before the one that is `picked`.
    pub(crate) kind: TextEdit,
    picked: &'static str,
    role: String,
    pub(crate) permissions: Option<PermissionMode>,
    place: Place,
    issue: Option<String>,
    pub(crate) models: Vec<ModelChoice>,
    /// The suggestion that it came from.
    from: Option<String>,
    /// The revisions of that suggestion's records: the duel, its task and the attempts.
    given: Vec<u64>,
    /// The agent changed it after the user had opened it, so what the user wrote there belongs to another one.
    is_renewed: bool,
    /// The rights that an agent asked for and the project's Coordinator doesn't have. The user can give them.
    too_much: Option<PermissionMode>,
    problem: Option<String>,
    /// What was picked when it opened, by the agent or by nobody.
    first: Picks,
}

/// What is picked in the dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Picks {
    /// One of [`KINDS`]. `None`: the user wrote a kind of their own, which is a text.
    kind: Option<String>,
    permissions: Option<PermissionMode>,
    models: Vec<ModelChoice>,
}

/// What the user picked themselves. The next window gets it as the words of a [`Field`]. What an agent suggested isn't in
/// it: that is looked at anew each time, because the rights of the project's Coordinator can be others by then.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Own {
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    permissions: Option<Rights>,
    #[serde(skip_serializing_if = "Option::is_none")]
    models: Option<Vec<ModelChoice>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Rights {
    AsCoordinator,
    Own(PermissionMode),
}

/// A duel that is being written down. The tracker takes its record first, and each id once: when it refuses it, such as
/// because another window has started the same suggestion, nothing else is saved, and so nothing starts.
pub struct Begins {
    ticket: Ticket,
    duel: String,
    home: String,
    /// The tasks and what the timeline says, for when it was taken.
    rest: Vec<Change>,
    /// The suggestion, which is over then.
    from: Option<String>,
}

/// The id of the duel that a suggestion becomes. It is the same in every window, so the tracker takes one of them. Agents can
/// work it out too, so nothing else follows from it.
fn from_the(suggestion: &str) -> String {
    let part = |salt: u8| {
        let mut hasher = DefaultHasher::new();
        (salt, suggestion).hash(&mut hasher);
        hasher.finish()
    };
    format!("duel_{:016x}{:016x}", part(1), part(2))
}

/// Opens the dialog for the project that is open.
pub fn open<H: DuelHost>(s: &mut H, _: &mut Tx) {
    let Some(home) = s.project().or_else(|| s.store().projects.order().first().cloned()) else {
        return s.say("Open a project first. A duel belongs to one.".into());
    };
    if let Some(form) = s.duels_mut().kept.remove(&home) {
        return show(s, form);
    }
    let left = s.duels_mut().left.remove(&home).unwrap_or_default();
    let mut form = Form {
        place: Place::NewWorktree { of: home.clone(), branch: None },
        goal: TextEdit::new(""),
        check: TextEdit::new(""),
        kind: TextEdit::new(""),
        picked: OTHER,
        role: ROLE.into(),
        permissions: None,
        issue: None,
        models: Vec::new(),
        too_much: None,
        from: None,
        given: Vec::new(),
        is_renewed: false,
        problem: None,
        first: Picks { kind: Some(OTHER.into()), permissions: None, models: Vec::new() },
        home,
    };
    left.iter().for_each(|field| form.take(field));
    show(s, form);
}

/// What is written and picked in `form`. It belongs to the suggestion as the agent has it now, which [`from_suggestion`] looks at.
pub(crate) fn fields(form: &Form) -> Vec<Field> {
    let given = form.revisions();
    let of = form.from.as_ref().unwrap_or(&form.home);
    let texts = [(GOAL, &form.goal), (CHECK, &form.check), (KIND, &form.kind)];
    let texts = texts.into_iter().filter_map(|(kind, edit)| Field::new(&[kind, of, &given], &edit.text));
    let picks = Some(form.own()).filter(|own| *own != Own::default());
    let picks = picks.map(|picks| serde_json::to_string(&picks).expect("it has nothing that JSON can't say"));
    texts.chain(picks.and_then(|picks| Field::new(&[PICKS, of, &given], &picks))).collect()
}

/// Opens it with what an agent suggested, for the user to read and change.
pub fn from_suggestion<H: DuelHost>(s: &mut H, id: &str) {
    let Some((record, duel)) = crate::duel(s, id) else { return };
    let project = s.store().records.get(&duel.project).map(|record| &record.content);
    let (Some(Content::Project(project)), Some((_, given))) = (project, task(s, &duel.task)) else { return };
    let parts = [&record.id, &duel.task].into_iter().chain(&duel.attempts);
    let revisions = parts.filter_map(|id| s.store().records.get(id)).map(|record| record.revision).collect();
    // An agent can write anything into a suggestion.
    let fits = given.permissions.is_some_and(|asked| fits(s, &project.directory, asked));
    let picked = KINDS.into_iter().find(|kind| duel.kind_of_work.trim().eq_ignore_ascii_case(kind));
    let mut form = Form {
        home: project.directory.clone(),
        goal: TextEdit::new(given.goal.clone()),
        check: TextEdit::new(given.check.clone()),
        kind: TextEdit::new(if picked.is_some() { "" } else { &duel.kind_of_work }),
        picked: picked.unwrap_or(OTHER),
        role: given.agent.clone().unwrap_or_else(|| ROLE.into()),
        permissions: given.permissions.filter(|_| fits),
        too_much: given.permissions.filter(|_| !fits),
        place: given.place.clone(),
        issue: given.issue.clone(),
        models: duel.attempts.iter().filter_map(|id| task(s, id)?.1.model.clone()).collect(),
        from: Some(record.id.clone()),
        given: revisions,
        is_renewed: false,
        problem: None,
        first: Picks { kind: None, permissions: None, models: Vec::new() },
    };
    form.first = form.picks();
    // What they changed in it the last time, unless the agent suggests something else by now.
    let left = s.duels_mut().left.remove(id).unwrap_or_default();
    let mut form = match s.duels_mut().kept.remove(id) {
        Some(kept) if kept.given == form.given => {
            // What the agent asked for was looked at anew: the Coordinator can have other rights since.
            let is_own = kept.permissions != kept.first.permissions;
            let permissions = if is_own { kept.permissions } else { form.permissions };
            Form { permissions, too_much: form.too_much, first: form.first, ..kept }
        }
        Some(_) => Form { is_renewed: true, ..form },
        None => form,
    };
    // The same for what an earlier window left.
    for field in left {
        if field.of[2] == form.revisions() { form.take(&field) } else { form.is_renewed = true }
    }
    show(s, form);
}

/// How far the rights go.
fn far(mode: PermissionMode) -> u8 {
    match mode {
        PermissionMode::AskFirst => 0,
        PermissionMode::AcceptEdits => 1,
        PermissionMode::Auto => 2,
        PermissionMode::FullAccess => 3,
    }
}

/// Whether an agent may preset the rights `asked`: no more than the project's Coordinator has.
fn fits<H: DuelHost>(s: &H, home: &str, asked: PermissionMode) -> bool {
    far(asked) <= coordinator(s, home).map_or(0, far)
}

/// The rights of the project's Coordinator, when it has some of its own.
fn coordinator<H: DuelHost>(s: &H, home: &str) -> Option<PermissionMode> {
    s.store().coordinator(home)?.permissions
}

fn show<H: DuelHost>(s: &mut H, form: Form) {
    let directory = form.home.clone();
    let state = s.duels_mut();
    state.since.remove(NAME);
    state.is_seen = false;
    state.start = Some(form);
    // The models, and how much of each limit is left now.
    s.send(Command::Catalog { directory });
    s.send(Command::Limits);
}

/// The open form. Two presses can come before the window is drawn again, and the first may have closed it.
fn change<H: DuelHost>(s: &mut H, change: impl FnOnce(&mut Form)) {
    if let Some(form) = &mut s.duels_mut().start {
        change(form);
    }
}

/// A text in it, or one that nobody sees when it was closed just now.
fn text_in<H: DuelHost>(s: &mut H, which: fn(&mut Form) -> &mut TextEdit) -> &mut TextEdit {
    let state = s.duels_mut();
    match &mut state.start {
        Some(form) => which(form),
        None => &mut state.nowhere,
    }
}

/// Why it can't start as it is.
fn missing(form: &Form) -> Option<&'static str> {
    if form.goal.text.trim().is_empty() {
        Some("Say what to do.")
    } else if form.models.len() < 2 {
        Some("Pick at least two models.")
    } else {
        None
    }
}

fn begin<H: DuelHost>(s: &mut H, _: &mut Tx) {
    if !was_read(s, NAME) {
        return;
    }
    if s.duels().begins.is_some() {
        return;
    }
    let Some(form) = s.duels().start.as_ref().filter(|form| missing(form).is_none()) else { return };
    // The Coordinator may have fewer rights than when the dialog opened. Then it says so, and the user reads it first.
    let preset = form.first.permissions.filter(|preset| form.permissions == Some(*preset));
    if let Some(preset) = preset.filter(|preset| !fits(s, &form.home, *preset)) {
        change(s, |form| (form.permissions, form.first.permissions, form.too_much) = (None, None, Some(preset)));
        let now = s.clock();
        s.duels_mut().since.insert(NAME.to_owned(), now);
        return;
    }
    if s.store().records.offline.is_some() {
        change(s, |form| form.problem = Some("The duel couldn't be saved, so nothing was started.".into()));
        return;
    }
    let records = &s.store().records;
    let Some(project) = records.project_at(&form.home).map(|record| record.id.clone()) else {
        let why = "This project isn't in the list of projects with tasks, so nothing was started.";
        change(s, |form| form.problem = Some(why.into()));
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
    // The lot: which model is A has nothing to do with the order in which they were picked. The ids are random, so nobody
    // can work out from them whose an attempt is.
    let new = |content| Change::Save { id: new_id(&content), content, revision: 0 };
    let attempts = form.models.iter().map(|model| {
        let content = Content::Task(Box::new(Task { model: Some(model.clone()), ..given.clone() }));
        (new_id(&content), content)
    });
    let attempts: BTreeMap<String, Content> = attempts.collect();
    let content = Content::Task(Box::new(given.clone()));
    let task = new_id(&content);
    let duel = Content::Duel(Duel {
        project: project.clone(),
        task: task.clone(),
        attempts: attempts.keys().cloned().collect(),
        kind_of_work: form.kind_of_work().to_owned(),
        choice: None,
    });
    let event = Event {
        project,
        task: Some(task.clone()),
        who: Author::User,
        what: Happened::Started,
        text: format!("Started a duel of {} models: {}", attempts.len(), bits::line(&given.goal)),
        why: None,
        asks: None,
        leads_to: None,
        at: s.now(),
    };
    let id = form.from.as_deref().map_or_else(|| new_id(&duel), from_the);
    let mut rest = vec![Change::Save { id: task, content, revision: 0 }];
    rest.extend(attempts.into_iter().map(|(id, content)| Change::Save { id, content, revision: 0 }));
    rest.push(new(Content::Event(event)));
    let (home, from) = (form.home.clone(), form.from.clone());
    // One that was taken back leaves its number behind.
    let revision = s.store().records.removed(&id).unwrap_or(0);
    let ticket = s.save(Change::Save { id: id.clone(), content: duel, revision });
    change(s, |form| form.problem = None);
    s.duels_mut().begins = Some(Begins { ticket, duel: id, home, rest, from });
}

/// What is picked in a [`PICKS`]. `Err`: nobody can read it.
pub(crate) fn picks_in(field: &Field) -> Result<Own, String> {
    serde_json::from_str(&field.words).map_err(|why| format!("what was picked for a duel: {why}"))
}

impl Form {
    /// [`Self::given`] in one word.
    fn revisions(&self) -> String {
        self.given.iter().map(u64::to_string).collect::<Vec<_>>().join("-")
    }

    /// Whether `field` is one of this dialog's.
    pub(crate) fn has(&self, field: &Field) -> bool {
        field.of[1] == *self.from.as_ref().unwrap_or(&self.home) && field.of[2] == self.revisions()
    }

    fn text(&mut self, field: &Field) -> &mut TextEdit {
        match &*field.of[0] {
            GOAL => &mut self.goal,
            CHECK => &mut self.check,
            _ => &mut self.kind,
        }
    }

    /// Puts back what an earlier window left in one of the texts, in place of what the agent wrote there.
    fn take(&mut self, field: &Field) {
        if field.of[0] == PICKS {
            return self.pick(field);
        }
        *self.text(field) = TextEdit::new(field.words.clone());
    }

    /// The same when the user wrote something here since.
    pub(crate) fn join(&mut self, field: &Field) {
        if field.of[0] == PICKS {
            return self.pick(field);
        }
        let text = self.text(field);
        let is_focused = text.focused;
        *text = TextEdit::new(field.before(&text.text));
        text.focused = is_focused;
    }

    fn picks(&self) -> Picks {
        let kind = self.kind.text.trim().is_empty().then(|| self.picked.to_owned());
        Picks { kind, permissions: self.permissions, models: self.models.clone() }
    }

    fn own(&self) -> Own {
        let (now, first) = (self.picks(), &self.first);
        Own {
            kind: now.kind.filter(|kind| first.kind.as_ref() != Some(kind)),
            permissions: (now.permissions != first.permissions)
                .then(|| now.permissions.map_or(Rights::AsCoordinator, Rights::Own)),
            models: (now.models != first.models).then_some(now.models),
        }
    }

    /// Puts back what an earlier window left picked. What the user picked here since then stays.
    fn pick(&mut self, field: &Field) {
        let now = self.picks();
        let Ok(before) = picks_in(field) else { return };
        let known = before.kind.and_then(|before| KINDS.into_iter().find(|kind| *kind == before));
        if let Some(kind) = known.filter(|_| now.kind == self.first.kind) {
            (self.picked, self.kind) = (kind, TextEdit::new(""));
        }
        if let Some(rights) = before.permissions.filter(|_| now.permissions == self.first.permissions) {
            self.permissions = match rights {
                Rights::AsCoordinator => None,
                Rights::Own(mode) => Some(mode),
            };
        }
        if let Some(models) = before.models.filter(|_| now.models == self.first.models) {
            self.models = models;
            self.models.truncate(MOST);
        }
    }

    pub(crate) fn kind_of_work(&self) -> &str {
        let own = self.kind.text.trim();
        if own.is_empty() { self.picked } else { own }
    }

    /// Whether the user left nothing in it. A suggestion that was emptied opens as the agent wrote it, whatever rights are set.
    fn is_empty(&self) -> bool {
        let texts = [&self.goal, &self.check, &self.kind];
        let rights = self.from.is_none() && self.permissions.is_some();
        !rights
            && self.picked == OTHER
            && self.models.is_empty()
            && texts.iter().all(|field| field.text.trim().is_empty())
    }
}

/// Closes the dialog, and keeps what stands in it for the next time. A start that is on its way is taken back: its tasks aren't sent
/// yet, so nothing has begun.
pub(crate) fn close<H: DuelHost>(s: &mut H, _: &mut Tx) {
    let state = s.duels_mut();
    if let Some(form) = state.start.take().filter(|form| !form.is_empty()) {
        let of = form.from.clone().unwrap_or_else(|| form.home.clone());
        // A text remembers that it has the keyboard, and would take it from the first one the next time.
        let [goal, check, kind] = [&form.goal, &form.check, &form.kind].map(|field| TextEdit::new(field.text.clone()));
        state.kept.insert(of, Form { goal, check, kind, problem: None, ..form });
    }
    if let Some(begins) = state.begins.take() {
        state.dropped.insert(begins.ticket, begins.duel);
    }
}

/// The tracker has taken the duel's record, or not.
pub fn hear<H: DuelHost>(s: &mut H, update: &tracker::Update) {
    let ours = |ticket: &Ticket| s.duels().begins.as_ref().is_some_and(|begins| begins.ticket == *ticket);
    match update {
        tracker::Update::Done(ticket) if s.duels().dropped.contains_key(ticket) => {
            let id = s.duels_mut().dropped.remove(ticket).expect("it was looked up");
            let record = s.store().records.get(&id).filter(|record| record.made.by == Author::User);
            if let Some(revision) = record.map(|record| record.revision) {
                s.save(Change::Remove { id, revision });
            }
        }
        tracker::Update::Refused { ticket, .. } if s.duels().dropped.contains_key(ticket) => {
            s.duels_mut().dropped.remove(ticket);
        }
        tracker::Update::Done(ticket) if ours(ticket) => {
            let begins = s.duels_mut().begins.take().expect("it is ours");
            for change in begins.rest {
                s.save(change);
            }
            if let Some(from) = begins.from {
                list::remove(s, &from);
            }
            let state = s.duels_mut();
            state.start = None;
            state.opens = Some((begins.duel, begins.home));
        }
        tracker::Update::Refused { ticket, why } if ours(ticket) => {
            let begins = s.duels_mut().begins.take().expect("it is ours");
            // The refusal can come before the record that is there.
            let there = s.store().records.get(&begins.duel);
            let there = there.map_or(matches!(why, Refusal::Changed(_)), |record| record.made.by == Author::User);
            let why = if there {
                "It was started already, maybe in another window. Nothing more was started.".to_owned()
            } else {
                format!("The duel couldn't be saved, so nothing was started. {}", why.words())
            };
            match &mut s.duels_mut().start {
                Some(form) => form.problem = Some(why),
                None => s.say(why),
            }
        }
        _ => {}
    }
}

/// The dialog, over the whole window.
pub fn layer<H: DuelHost>(s: &H) -> Option<El> {
    let look = s.look();
    let form = s.duels().start.as_ref()?;
    let project = s.store().projects.name(&form.home).to_owned();
    let title = rune::text("A duel").role("heading").font(text::TITLE).color(look.text);
    let about = "Each model does the same task, in a separate copy of the project and without seeing the others. You compare the \
                 results without knowing whose they are, and the one that you choose goes on to review.";
    let fields = [
        labeled(look, "What to do", goal(s, form)),
        labeled(look, "When it is done", check(s, form)),
        explained(look, "Kind of work", "Home counts which model wins at what", kind(s, form)),
        labeled(look, "Permissions", rights(s, form)),
        // The last, because there can be many.
        labeled(look, "Models", models(s, form)),
    ];
    let wrong = form.problem.clone().or_else(|| missing(form).map(str::to_owned));
    let begins = s.duels().begins.is_some();
    let words = match form.models.len() {
        _ if begins => "Starting…".to_owned(),
        0 | 1 => "Start".to_owned(),
        n => format!("Start {n} attempts"),
    };
    let start = look::button(look, "duel-begin", &words);
    let start = match missing(form) {
        None if !begins => look::main(look, start).on_press(begin::<H>),
        _ => start.opacity(0.5).disabled(true),
    };
    let foot = row()
        .w_full()
        .items_center()
        .gap(space::S)
        .child(rune::text(wrong.unwrap_or_default()).font(text::SMALL).color(look.waits).wrap().grow(1.0).min_w(0.0))
        .child(look::button(look, "duel-cancel", "Cancel").on_press(close::<H>))
        .child(start);
    let foot = stands::<H>(foot, NAME.to_owned());
    let renewed = form.is_renewed.then(|| {
        let words = "The agent has changed its suggestion since you looked at it. This is the new one.";
        rune::text(words).font(text::BODY).color(look.waits).wrap()
    });
    let content = col()
        .key("duel-form")
        .w_full()
        .h(0.0)
        .grow(1.0)
        .min_h(FORM)
        .scroll(rune::ScrollSpec::default())
        .padding(space::XL)
        .gap(space::L)
        .child(col().gap(space::XS).child(title).child(bits::note(look, project)))
        .child(bits::body(look, about).wrap())
        .children(renewed)
        .children(fields)
        .on_layout_tx(|s: &mut H, _, tx: &mut Tx| {
            // When it opens, and when what stands below takes more room.
            let opens = !std::mem::replace(&mut s.duels_mut().is_seen, true);
            if opens || tx.focus_visible() {
                reveal(tx);
            }
        });
    let dialog = col()
        .key("duel-dialog")
        .role("dialog")
        .label("A duel")
        .modal_tx(true, close::<H>)
        .on_escape(close::<H>)
        .w_full()
        .max_w(800.0)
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
        .child(
            col()
                .w_full()
                .min_h(0.0)
                .shrink_by(1.0)
                .padding(space::L)
                .gap(space::M)
                .child(uses(s, form))
                .child(foot.shrink_by(0.0)),
        );
    let ground = col().key("duel-ground").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center();
    Some(ground.padding(space::XL).fill(rune::Color::BLACK.alpha(0.6)).child(dialog))
}

fn labeled(look: &Look, words: &str, field: El) -> El {
    let label = rune::text(words.to_owned()).font(text::NAME).color(look.text);
    col().w_full().gap(space::XS).child(label).child(field)
}

/// The same with a few words on what it is for, in the line of the label.
fn explained(look: &Look, words: &str, why: &str, field: El) -> El {
    let label = rune::text(words.to_owned()).font(text::NAME).color(look.text);
    let label = row().w_full().flex_wrap().items_baseline().gap(space::S).child(label).child(bits::note(look, why));
    col().w_full().gap(space::XS).child(label).child(field)
}

/// Scrolls the form to what has the keyboard. Rune does that by itself, but for a text field it scrolls only the inside of that.
fn reveal(tx: &mut Tx) {
    let Some(path) = tx.focused_path().map(str::to_owned) else { return };
    let field = ["duel-goal", "duel-check"].into_iter().find(|field| path.contains(field));
    tx.scroll_into_view(field.map_or(path, str::to_owned));
}

/// A text field that is in sight when it has the keyboard.
fn in_sight<H: DuelHost>(field: El) -> El {
    field.on_focus_within_change(|_: &mut H, has, tx: &mut Tx| {
        // Under the pointer nothing may move between the press and the release.
        if has && tx.focus_visible() {
            reveal(tx);
        }
    })
}

fn is_low() -> bool {
    rune::memo::window_size().is_some_and(|(_, high)| high < LOW)
}

fn goal<H: DuelHost>(s: &H, form: &Form) -> El {
    let area = TextArea::new(&form.goal).label("What to do").width(None).auto_grow(2, if is_low() { 3 } else { 10 });
    let area = area.placeholder("The files that matter, and the limits. The models see nothing else");
    let area = area.on_edit(|s: &mut H| text_in(s, |form| &mut form.goal)).build(&s.look().kit());
    in_sight::<H>(area.key("duel-goal").w_full())
}

fn check<H: DuelHost>(s: &H, form: &Form) -> El {
    let area = TextArea::new(&form.check).label("When it is done").width(None).auto_grow(1, 5);
    let area = area.placeholder("Such as: the tests pass");
    let area = area.on_edit(|s: &mut H| text_in(s, |form| &mut form.check)).build(&s.look().kit());
    in_sight::<H>(area.key("duel-check").w_full())
}

fn kind<H: DuelHost>(s: &H, form: &Form) -> El {
    let look = s.look();
    let input = TextInput::new(&form.kind)
        .label("Kind of work")
        .placeholder("In your own words")
        .width(None)
        .on_edit(|s: &mut H| text_in(s, |form| &mut form.kind))
        .build(&look.kit())
        .key("duel-kind");
    let options = KINDS.map(|kind| {
        let here = form.kind_of_work().eq_ignore_ascii_case(kind);
        look::choice(look, &format!("duel-kind-{kind}"), kind, here).on_press(move |s: &mut H, _: &mut Tx| {
            change(s, |form| (form.kind, form.picked) = (TextEdit::new(""), kind));
        })
    });
    let input = row().w(200.0).child(input.w_full());
    let options = look::choices(look, "duel-kinds", "Kind of work").children(options);
    row().w_full().flex_wrap().items_center().gap(space::S).child(options).child(input)
}

fn rights<H: DuelHost>(s: &H, form: &Form) -> El {
    let look = s.look();
    let all = [
        (None, "As the project's Coordinator"),
        (Some(PermissionMode::AskFirst), "Ask first"),
        (Some(PermissionMode::AcceptEdits), "Accept edits"),
        (Some(PermissionMode::Auto), "Auto"),
        (Some(PermissionMode::FullAccess), "Full access"),
    ];
    // One that isn't offered yet stands there only when the form has it already.
    let all =
        all.into_iter().filter(|(mode, _)| mode.is_none_or(PermissionMode::is_offered) || *mode == form.permissions);
    let options = all.enumerate().map(|(at, (mode, words))| {
        let here = form.permissions == mode;
        look::choice(look, &format!("duel-mode-{at}"), words, here)
            .on_press(move |s: &mut H, _: &mut Tx| change(s, |form| form.permissions = mode))
    });
    let options = row().w_full().child(look::choices(look, "duel-modes", "Permissions").children(options));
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
            .on_press(move |s: &mut H, _: &mut Tx| change(s, |form| form.models.retain(|other| *other != choice)))
    });
    // The favorites first, as in the text box.
    let favorite = |model: &Model| s.settings().favorites.iter().any(|choice| is(model, choice));
    let mut all: Vec<&Model> = catalog.models.iter().collect();
    all.sort_by_key(|model| !favorite(model));
    let rows: Vec<El> = all.into_iter().map(|model| pick(s, form, model)).collect();
    col().w_full().padding(space::XS).radius(corner::ROW).fill(look.sunken).children(gone).children(rows)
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
        .ring_inside(look)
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
            let Some(form) = &mut s.duels_mut().start else { return };
            let models = &mut form.models;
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
            let Some(form) = &mut s.duels_mut().start else { return };
            if let Some(found) = form.models.iter_mut().find(|other| **other == choice) {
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
        .role("group")
        .label("What it uses up")
        .w_full()
        .min_h(0.0)
        .shrink_by(1.0)
        // With the keyboard the arrows scroll it.
        .scroll(rune::ScrollSpec::default())
        .focusable(true)
        .ring(look)
        .gap(space::XS)
        .padding(space::M)
        .radius(corner::ROW)
        .fill(look.raised)
        .child(rune::text(head).font(text::NAME).color(look.waits).wrap())
        .children(lines)
        .child(may(s, form))
}

/// The rights that all of them get. An agent may have suggested them, so they stand where the user sees them before they start.
fn may<H: DuelHost>(s: &H, form: &Form) -> El {
    let look = s.look();
    let mode = form.permissions.or_else(|| coordinator(s, &form.home));
    let does = match mode {
        Some(PermissionMode::FullAccess) => "full access: they run commands and change files without asking",
        Some(PermissionMode::Auto) => {
            "auto: they work without asking, and a small model checks each command and what else could do harm"
        }
        Some(PermissionMode::AcceptEdits) => {
            "they change files by themselves, except secrets such as .env, and ask before other things"
        }
        Some(PermissionMode::AskFirst) => "they ask before commands and changes",
        None => "the default permissions",
    };
    let whose = if form.permissions.is_none() { "As the project's Coordinator, " } else { "" };
    let words = format!("Permissions: {whose}{does}. Role: {}.", bits::line(&form.role));
    let free = mode == Some(PermissionMode::FullAccess);
    let words = rune::text(words).font(text::BODY).color(if free { look.waits } else { look.text }).wrap();
    let asked = form.too_much.filter(|asked| form.permissions != Some(*asked)).map(|asked| {
        let asked = match asked {
            PermissionMode::FullAccess => "full access",
            PermissionMode::Auto => "the right to work without asking after a small model has checked",
            PermissionMode::AcceptEdits => "the right to change files without asking",
            PermissionMode::AskFirst => "the right to ask first",
        };
        let words = format!(
            "The agent asked for {asked}. The project's Coordinator isn't known to have that, so it isn't set."
        );
        rune::text(words).font(text::SMALL).color(look.waits).wrap()
    });
    col().key("duel-may").w_full().gap(space::XS).child(words).children(asked)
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
