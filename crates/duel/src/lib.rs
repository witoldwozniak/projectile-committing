//! One task given to several models, compared and chosen on the display ("Duel" in docs/plan.md).
//!
//! | File | What it holds |
//! |---|---|
//! | `start.rs` | The dialog that says what a duel uses up, and starts it |
//! | `compare.rs` | The attempts side by side, and the choice |
//! | `list.rs` | The duels on the start screen |
//! | `table.rs` | Which model won how often |
//!
//! Until the choice nothing here knows whose an attempt is: [`types::Blind`] has taken it out of everything that the window
//! hears. So the names, times and costs that `compare.rs` draws are there only once the user has chosen.

mod bits;
mod compare;
mod list;
mod scenes;
mod start;
mod table;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use host::{Field, Host};
use rune::{El, TextEdit, Tx};
use rune_kit::diff::DiffState;
use types::tracker::{self, Change, Content, Duel, Record, Task, Verdict};
use types::{Blind, Command, Ticket, Update};

pub use compare::view;
pub use list::{glance, view as list};
pub use scenes::scenes;
pub use start::{layer, open as open_start};
pub use table::words as won;

/// What this part keeps while the window is open.
#[derive(Default)]
pub struct State {
    start: Option<start::Form>,
    /// What was written in a dialog that was closed without a start, by the suggestion that it came from or the project's folder.
    kept: HashMap<String, start::Form>,
    /// The dialog that is open was drawn already.
    is_seen: bool,
    /// What is typed into a dialog that was closed just before.
    nowhere: TextEdit,
    begins: Option<start::Begins>,
    /// The duels that the user took back before the tracker had answered, by what it answers.
    dropped: HashMap<Ticket, String>,
    /// The duel that was written down just now, with the folder of its project. It is opened with the next frame.
    opens: Option<(String, String)>,
    /// What changed in the folder of each attempt, by its task.
    changes: HashMap<String, Changes>,
    /// Stands in for changes that went away before the window was drawn again.
    no_changes: DiffState,
    asked: HashMap<Ticket, Asked>,
    /// What the user is about to choose, by the duel.
    chooses: HashMap<String, Verdict>,
    /// The answers that are written for attempts, by their tasks.
    answers: HashMap<String, TextEdit>,
    /// What an earlier window left in a dialog that wasn't opened again yet, by what [`Self::kept`] has.
    left: HashMap<String, Vec<Field>>,
    /// What went wrong, by the task or the duel that it is about.
    problems: HashMap<String, String>,
    /// Since when something that can be pressed is on screen.
    since: HashMap<String, f64>,
    /// The table shows the work of this kind only.
    kind: Option<String>,
    table: bool,
    /// The duels that were on screen, for what has to be asked about them.
    seen: BTreeSet<String>,
    /// How wide each duel is on the screen, by its id.
    wide: HashMap<String, f32>,
}

enum Changes {
    Asked,
    Here(Box<DiffState>, (u32, u32)),
    Failed(String),
}

/// What a ticket is about.
enum Asked {
    /// The changes of the attempt with this task.
    Changes(String),
    /// Going on with it.
    GoOn(String),
}

/// The window, as this part sees it.
pub trait DuelHost: Host {
    fn duels(&self) -> &State;
    fn duels_mut(&mut self) -> &mut State;

    /// What keeps the duel blind. It alone knows which models take part.
    fn blind(&self) -> &Blind;

    /// Shows the duel on a display: that of the conversation that is open, or of the project in the folder `home`. The
    /// tracker may not have it yet.
    fn open_duel(&mut self, duel: &str, home: &str, tx: &mut Tx);

    /// Shows the duel on the whole page, to compare what came out.
    fn compare_duel(&mut self, duel: &str, tx: &mut Tx);

    /// Whether it has the whole page.
    fn is_whole(&self, duel: &str) -> bool;

    /// The folder of the project that is open, for a new duel.
    fn project(&self) -> Option<String>;
}

/// The duel with this id, with its record.
fn duel<'a, H: DuelHost>(s: &'a H, id: &str) -> Option<(&'a Record, &'a Duel)> {
    let record = s.store().records.get(id)?;
    match &record.content {
        Content::Duel(duel) => Some((record, duel)),
        _ => None,
    }
}

fn task<'a, H: Host>(s: &'a H, id: &str) -> Option<(&'a Record, &'a Task)> {
    let record = s.store().records.get(id)?;
    match &record.content {
        Content::Task(task) => Some((record, task)),
        _ => None,
    }
}

/// The newest event about a task that the program for tasks wrote and that `fits`.
fn event<'a, H: DuelHost>(s: &'a H, task: &str, fits: impl Fn(&tracker::Event) -> bool) -> Option<&'a tracker::Event> {
    let events = s.store().records.iter().filter_map(|record| match &record.content {
        Content::Event(event) if event.task.as_deref() == Some(task) && types::blind::is_told(record) => {
            Some((record.revision, event))
        }
        _ => None,
    });
    events.filter(|(_, event)| fits(event)).max_by_key(|(revision, _)| *revision).map(|(_, event)| event)
}

/// Shows the duel: on the whole page when there is something to compare, and on the display of its project while the
/// attempts work.
pub fn open<H: DuelHost>(s: &mut H, id: &str, tx: &mut Tx) {
    if crate::duel(s, id)
        .is_some_and(|(record, duel)| !types::blind::is_open(record, duel) || compare::are_through(s, duel))
    {
        return s.compare_duel(id, tx);
    }
    let project = crate::duel(s, id).and_then(|(_, duel)| s.store().records.get(&duel.project));
    let home = match project.map(|record| &record.content) {
        Some(Content::Project(project)) => project.directory.clone(),
        _ => String::new(),
    };
    s.open_duel(id, &home, tx);
}

/// The duel that the event `event` is about.
pub fn told_in<'a, H: Host>(s: &'a H, event: &str) -> Option<&'a str> {
    let records = &s.store().records;
    let Content::Event(event) = &records.get(event)?.content else { return None };
    let task = event.task.as_ref()?;
    records.iter().find_map(|record| match &record.content {
        Content::Duel(duel) if duel.task == *task || duel.attempts.contains(task) => Some(&*record.id),
        _ => None,
    })
}

/// Runs before each frame. Asks for what the duels on screen need by now.
pub fn poll<H: DuelHost>(s: &mut H, tx: &mut Tx) {
    if let Some((duel, home)) = s.duels_mut().opens.take() {
        s.open_duel(&duel, &home, tx);
    }
    for id in s.duels().seen.clone() {
        need_changes(s, &id);
    }
}

/// What is written in this part and went nowhere yet, for the next window.
pub fn fields(state: &State) -> Vec<Field> {
    let answers = state.answers.iter().filter_map(|(task, edit)| Field::new(&["answer", task], &edit.text));
    let left = state.left.values().flatten().cloned();
    answers.chain(state.start.iter().chain(state.kept.values()).flat_map(start::fields)).chain(left).collect()
}

/// Puts back what an earlier window left in a field. `Err`: this part has no such field.
pub fn take_field(state: &mut State, field: Field) -> Result<(), String> {
    match field.of()[..] {
        ["answer", task] => {
            let edit = state.answers.entry(task.to_owned()).or_insert_with(|| TextEdit::new(""));
            *edit = TextEdit::new(field.before(&edit.text));
        }
        [kind @ (start::GOAL | start::CHECK | start::KIND | start::PICKS), of, _] => {
            let is_picked = kind == start::PICKS;
            if is_picked {
                start::picks_in(&field)?;
            }
            // Somebody may have opened the dialog and written in it already.
            let mut forms = state.start.iter_mut().chain(state.kept.values_mut());
            if let Some(form) = forms.find(|form| form.has(&field)) {
                form.join(&field);
                return Ok(());
            }
            let left = state.left.entry(of.to_owned()).or_default();
            // Two windows can have left something for the same one.
            match left.iter_mut().find(|other| other.of == field.of) {
                // One of two things that were picked counts: that of the window that was opened last, which comes first.
                Some(_) if is_picked => {}
                Some(other) => other.words = other.before(&field.words),
                None => left.push(field),
            }
        }
        _ => return Err(format!("nobody knows the field {:?}", field.of)),
    }
    Ok(())
}

/// Takes in what the harness answered.
pub fn hear<H: DuelHost>(s: &mut H, update: &Update) {
    match update {
        Update::Changes { ticket, changes } => {
            if let Some(Asked::Changes(task)) = s.duels_mut().asked.remove(ticket) {
                let files = changes.iter().flat_map(|change| rune_kit::diff::parse(&bits::patch(change))).collect();
                let count = |(more, less), change: &types::Change| (more + change.added, less + change.removed);
                let count = changes.iter().fold((0, 0), count);
                s.duels_mut().changes.insert(task, Changes::Here(Box::new(DiffState::new(files)), count));
            }
        }
        Update::Refused { ticket, why } => match s.duels_mut().asked.remove(ticket) {
            Some(Asked::Changes(task)) => {
                s.duels_mut().changes.insert(task, Changes::Failed(why.words().to_owned()));
            }
            Some(Asked::GoOn(task)) => {
                s.duels_mut().problems.insert(task, why.words().to_owned());
            }
            None => {}
        },
        Update::Done(ticket) => _ = s.duels_mut().asked.remove(ticket),
        // An answer that didn't get there comes back into its field.
        Update::NotSent { session, text, why, .. } => {
            let Some(task) = attempt_with(s, session) else { return };
            let state = s.duels_mut();
            state.problems.insert(task.clone(), format!("Your answer wasn't sent. {}", why.words()));
            let field = state.answers.entry(task).or_insert_with(|| TextEdit::new(""));
            if field.text.is_empty() {
                *field = TextEdit::new(text.clone());
            }
        }
        _ => {}
    }
}

/// Whether this part says itself why the command `ticket` was refused.
pub fn shows_itself<H: DuelHost>(s: &H, update: &Update) -> bool {
    matches!(update, Update::Refused { ticket, .. } if s.duels().asked.contains_key(ticket))
}

/// Forgets what was about something else once the records say that it is over.
pub fn hear_tracker<H: DuelHost>(s: &mut H, update: &tracker::Update) {
    start::hear(s, update);
    let tracker::Update::Record(record) = update else { return };
    if let Content::Duel(Duel { choice: Some(_), attempts, .. }) = &record.content {
        let state = s.duels_mut();
        state.chooses.remove(&record.id);
        attempts.iter().for_each(|task| {
            state.answers.remove(task);
            // They are read again, without anything hidden.
            state.changes.remove(task);
            state.problems.remove(task);
        });
    }
}

/// The task of the open attempt that `session` does.
fn attempt_with<H: DuelHost>(s: &H, session: &str) -> Option<String> {
    let duels = s.store().records.iter().filter_map(|record| match &record.content {
        Content::Duel(duel) if types::blind::is_open(record, duel) => Some(duel),
        _ => None,
    });
    let mut tasks = duels.flat_map(|duel| &duel.attempts);
    tasks.find(|id| task(s, id).is_some_and(|(_, task)| task.session.as_deref() == Some(session))).cloned()
}

// What the user does

/// Notes when `el`, which has something to press, first stands on screen as `name`. It needs a name of its own for each
/// thing that can take its place: Rune tells only of what is new or has another size.
fn stands<H: DuelHost>(el: El, name: String) -> El {
    el.key(format!("stands-{name}")).on_layout_tx(move |s: &mut H, _, _| {
        let now = s.clock();
        s.duels_mut().since.entry(name.clone()).or_insert(now);
    })
}

/// Whether it stood there long enough for the user to have read it. A press that comes too soon begins that anew.
fn was_read<H: DuelHost>(s: &mut H, name: &str) -> bool {
    let now = s.clock();
    let Some(since) = s.duels_mut().since.get_mut(name) else { return false };
    let stood = Duration::from_secs_f64((now - *since).max(0.0));
    look::motion::press_counts(since, now, stood)
}

fn choose<H: DuelHost>(s: &mut H, id: &str, verdict: Verdict) {
    let Some((record, known)) = duel(s, id) else { return };
    // Another window may have chosen since. The tracker also refuses a second choice.
    if known.choice.is_some() {
        return;
    }
    let content = Content::Duel(Duel { choice: Some(verdict), ..known.clone() });
    let change = Change::Save { id: id.to_owned(), content, revision: record.revision };
    s.save(change);
}

/// Ends one attempt. The event comes first and is the user's own word, which no agent can take back
/// (`team/config/tasks/README.md`).
fn stop<H: DuelHost>(s: &mut H, id: &str, letter: char) {
    let Some((record, task)) = task(s, id) else { return };
    let (revision, task) = (record.revision, task.clone());
    let event = Content::Event(tracker::Event {
        project: task.project.clone(),
        task: Some(id.to_owned()),
        who: tracker::Author::User,
        what: tracker::Happened::Failed,
        text: format!("Stopped attempt {letter}: {}", bits::line(&task.goal)),
        why: None,
        asks: None,
        leads_to: task.session.clone().map(tracker::LeadsTo::Session),
        at: s.now(),
    });
    s.save(Change::Save { id: tracker::new_id(&event), content: event, revision: 0 });
    let content = Content::Task(Box::new(Task { state: tracker::TaskState::Failed, ..task }));
    s.save(Change::Save { id: id.to_owned(), content, revision });
}

/// Has an attempt go on that its provider refused.
fn go_on<H: DuelHost>(s: &mut H, id: &str) {
    let Some(session) = task(s, id).and_then(|(_, task)| task.session.clone()) else { return };
    let ticket = s.send(Command::GoOn { session, model: None, at: None });
    let state = s.duels_mut();
    state.problems.remove(id);
    state.asked.insert(ticket, Asked::GoOn(id.to_owned()));
}

/// Sends the user's answer to a question of an attempt. Returns whether there was one.
fn answer<H: DuelHost>(s: &mut H, id: &str) -> bool {
    // An empty one stays: a new one in its place wouldn't have the keyboard.
    if s.duels().answers.get(id).is_none_or(|field| field.text.trim().is_empty()) {
        return false;
    }
    let session = task(s, id).and_then(|(_, task)| task.session.clone());
    let place = session.and_then(|session| Some((s.store().session(&session)?.directory.clone(), session)));
    let Some((directory, session)) = place else {
        s.say("The answer wasn't sent, because the attempt's conversation isn't there. It stays in its field.".into());
        return false;
    };
    let field = s.duels_mut().answers.remove(id).expect("it was looked up");
    s.duels_mut().problems.remove(id);
    // The harness takes messages only in a conversation that is open.
    s.send(Command::Open { session: session.clone(), directory });
    let prompt = types::Prompt { id: s.message_id(), text: field.text.clone(), ..types::Prompt::default() };
    s.send(Command::Send { session, prompt, when: types::agents::When::Now });
    true
}

/// Asks what each attempt changed, once all are through. Before that, the first with changes would be seen to be the fastest.
fn need_changes<H: DuelHost>(s: &mut H, id: &str) {
    let Some((_, known)) = duel(s, id) else { return };
    let attempts = known.attempts.clone();
    if known.choice.is_none() && !compare::are_through(s, known) {
        return;
    }
    for id in attempts {
        if s.duels().changes.contains_key(&id) {
            continue;
        }
        let Some(session) = task(s, &id).and_then(|(_, task)| task.session.clone()) else { continue };
        let Some(directory) = s.store().session(&session).map(|session| session.directory.clone()) else { continue };
        let ticket = s.send(Command::Changes { directory, since: types::agents::Since::MainBranch });
        let state = s.duels_mut();
        state.changes.insert(id.clone(), Changes::Asked);
        state.asked.insert(ticket, Asked::Changes(id));
    }
}
