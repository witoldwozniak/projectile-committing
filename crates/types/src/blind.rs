//! Keeps a duel blind: until the user has chosen, nobody who draws or tells something hears whose an attempt is.
//!
//! [`Blind`] stands between what the harness and the tracker say and the [`Store`](crate::Store), so no view has to know of
//! it. It takes out of everything about an attempt what could tell one from another: the model, the provider, tokens, cost,
//! times, which one is through first, and the names of the models in texts. The real data stays here, and goes out when the
//! choice is in the tracker. Every program that has a store uses it: the window, the one that delivers to agents, the phone and
//! its server.
//!
//! Whoever has no duel open never notices the filter, and errors reach the person. Only what is about an attempt is held back,
//! or about a conversation that nobody has told of yet while a duel may be open. It is told whole as soon as it is known to be
//! harmless ([`Blind::is_sure`]), and with the choice at the latest. In a text about nothing in particular, the name of a model
//! that takes part is replaced ([`SOMEONE`]).
//!
//! The session of an attempt begins with [`SESSION`]. So it is also hidden while the tracker can't be heard.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use serde_json::Value;

use crate::agents::Place;
use crate::tracker::{
    self, Author, Content, Duel, Event, Happened, LeadsTo, Record, Records, Task, TaskState, Verdict,
};
use crate::{
    Answer, Ask, Command, Family, Halt, Message, ModelChoice, Notice, Questions, Refusal, Request, Runs, Session,
    Spent, Store, Ticket, Update, UsageOf,
};

/// How the id of an attempt's session begins (`team/config/tasks/duels.ts`).
pub const SESSION: &str = "ses_duel";
/// What stands in place of a name.
pub const HIDDEN: &str = "[hidden]";
/// What the use of all attempts is called in a sum, in place of a model.
pub const RUNS: &str = "A duel that runs";
/// The same in a text that is about no conversation in particular.
const SOMEONE: &str = "the model of an attempt";
/// What stands in place of a tool's use that isn't known to be harmless.
pub const HELD: &str = "something that can't be shown yet, because it could tell whose an attempt in a duel is";
/// And in place of a question.
pub const HELD_QUESTION: &str =
    "a question that can't be shown yet, because it could tell whose an attempt in a duel is";
/// The end of a sentence about an attempt whose reason could tell the model.
const LATER: &str = "The reason is hidden until you have chosen in the duel.";
/// A shorter part of a name stands in too many other words.
const SHORTEST: usize = 3;

/// The letter of the attempt at `at`.
pub fn letter(at: usize) -> char {
    char::from(b'A' + u8::try_from(at).expect("a duel has few attempts"))
}

/// Whether the session is that of an attempt, as its id says.
pub fn is_attempt(session: &str) -> bool {
    session.starts_with(SESSION)
}

/// Whether the program for tasks says it. Every agent can write an event about any task, also in an attempt's name, but none can sign
/// it with this (`#tell` in `team/config/tasks/duels.ts`).
pub fn is_told(record: &Record) -> bool {
    record.made.by == Author::Agent("tasks".into())
}

/// Whether the duel runs or waits for the choice. One that an agent made is a suggestion, and nothing of it has begun.
pub fn is_open(record: &Record, duel: &Duel) -> bool {
    record.made.by == Author::User && duel.choice.is_none()
}

/// Whether `record`, a task, really is a part of `duel`. Every agent can write a duel that names somebody else's task, and
/// that must change nothing about it. So only the user's own duel counts, and for a suggestion only what whoever made it
/// wrote for it and nobody started.
pub fn is_part(duel: &Record, record: &Record) -> bool {
    let Content::Task(task) = &record.content else { return false };
    let own = duel.made.by == record.made.by;
    own && (duel.made.by == Author::User || task.state == TaskState::Next)
}

/// What each task of a duel is in it, by its id, also of one that is only suggested. The winner of a decided one
/// is a task like any other then, and not in here.
pub fn parts(records: &Records) -> HashMap<&str, Role> {
    let duels = records.iter().filter_map(|record| match &record.content {
        Content::Duel(duel) => Some((record, duel)),
        _ => None,
    });
    let named =
        duels.flat_map(|(record, duel)| std::iter::once(&duel.task).chain(&duel.attempts).map(move |id| (record, id)));
    named.filter_map(|(duel, id)| Some((id.as_str(), role_in(duel, records.get(id)?)?))).collect()
}

fn role_in(duel: &Record, record: &Record) -> Option<Role> {
    let Content::Duel(known) = &duel.content else { return None };
    if !is_part(duel, record) {
        return None;
    }
    if known.task != record.id && !known.attempts.contains(&record.id) {
        return None;
    }
    if let Some(choice) = &known.choice {
        let lost = *choice != Verdict::Winner(record.id.clone());
        return (lost && duel.made.by == Author::User).then_some(Role::Lost);
    }
    match () {
        () if known.task == record.id => Some(Role::Given),
        () if known.attempts.contains(&record.id) => Some(Role::Attempt),
        () => None,
    }
}

/// The user's duel in which the task `record` is an attempt, and its place there. The winner stays one after the choice.
pub fn duel_of<'a>(records: &'a Records, record: &Record) -> Option<(&'a Duel, usize)> {
    records.iter().find_map(|duel| {
        let Content::Duel(known) = &duel.content else { return None };
        let at = known.attempts.iter().position(|attempt| *attempt == record.id)?;
        (duel.made.by == Author::User && is_part(duel, record)).then_some((known, at))
    })
}

/// Whether the program for tasks says after the user's choice that the attempt `record` ran on the model that its task names. It
/// had taken that out of the task for as long as the duel was open, and puts it back then.
pub fn is_model_told(records: &Records, record: &Record) -> bool {
    let Content::Task(task) = &record.content else { return false };
    let Some(model) = &task.model else { return false };
    let Some((_, at)) = duel_of(records, record).filter(|(duel, _)| duel.choice.is_some()) else { return false };
    let model: Vec<&str> = [&*model.provider, &*model.id].into_iter().chain(model.effort.as_deref()).collect();
    let said = format!("Attempt {} was {}", letter(at), model.join("/"));
    records.iter().filter(|other| is_told(other)).any(|other| {
        matches!(&other.content, Content::Event(event)
            if event.what == Happened::Decided && event.task.as_ref() == Some(&record.id) && event.text == said)
    })
}

/// The name under which a phone is told that a duel waits for the choice, or an attempt for the user. It goes with that name too.
pub fn note_name(duel: &Record, attempt: Option<usize>) -> String {
    let attempt = attempt.map(|at| format!("/{}", letter(at))).unwrap_or_default();
    format!("duel/{}{attempt}", duel.id)
}

/// What waits for the user in their duels, apart from the requests, which stand for themselves: the choice (`None`), or an
/// attempt that can't go on without them, by its place among the attempts. Each with the record of its duel.
pub fn waiting(store: &Store) -> Vec<(&Record, Option<usize>)> {
    let mut all = Vec::new();
    for record in store.records.iter() {
        let Content::Duel(duel) = &record.content else { continue };
        let tasks = duel.attempts.iter().map(|id| match &store.records.get(id)?.content {
            Content::Task(task) => Some(&**task),
            _ => None,
        });
        // One without all its tasks isn't written down as a whole yet.
        let Some(tasks) = tasks.collect::<Option<Vec<&Task>>>().filter(|_| is_open(record, duel)) else { continue };
        if tasks.iter().all(|task| matches!(task.state, TaskState::Done | TaskState::Failed)) {
            all.push((record, None));
            continue;
        }
        let asks = |task: &Task| store.requests().iter().any(|request| request.session == task.session);
        let stands = |task: &Task| task.state == TaskState::NeedsUser && !asks(task);
        all.extend(tasks.iter().enumerate().filter(|(_, task)| stands(task)).map(|(at, _)| (record, Some(at))));
    }
    all
}

/// Whether the request only says that something waits, because it isn't known yet whether it could tell whose an attempt is.
/// Then this is how it can be refused. It has no questions, so nobody can allow or answer it unseen.
pub fn held(request: &Request) -> Option<Answer> {
    match &request.ask {
        Ask::Questions(Questions { title, questions }) if questions.is_empty() => match &**title {
            HELD => Some(Answer::Reject),
            HELD_QUESTION => Some(Answer::Dismiss),
            _ => None,
        },
        _ => None,
    }
}

/// Whether what the session did last is no news: it was an attempt then, and the user has compared it and chosen since.
pub fn is_compared(records: &Records, session: &Session) -> bool {
    let theirs = |id: &String| match records.get(id).map(|record| &record.content) {
        Some(Content::Task(task)) => task.session.as_deref() == Some(&*session.id),
        _ => false,
    };
    is_attempt(&session.id)
        && records.iter().any(|record| match &record.content {
            Content::Duel(duel) if record.made.by == Author::User && duel.choice.is_some() => {
                duel.attempts.iter().any(theirs) && session.idle.is_none_or(|idle| idle <= record.changed.at)
            }
            _ => false,
        })
}

#[derive(Default)]
pub struct Blind {
    duels: BTreeMap<String, Record>,
    /// All tasks, as the tracker has them.
    tasks: BTreeMap<String, Record>,
    /// The tasks for which the program's events ([`is_told`]) name the conversation of an attempt. The task itself names another one
    /// when the winner's Worker was replaced since.
    named: HashMap<String, HashSet<String>>,
    family: Family,
    /// The sessions of attempts and what they started, as the harness has them.
    sessions: HashMap<String, Session>,
    works: HashSet<String>,
    /// What the window was told last about who works.
    said: HashMap<String, bool>,
    /// All that wait, as the harness has them, each with how it was told last.
    requests: Vec<(Request, Request)>,
    /// What the attempts run on, by task and by session. The plugin takes it out of the record, and a session can go.
    models: HashMap<String, ModelChoice>,
    /// The harness has listed every conversation, and the tracker every record.
    listed: bool,
    recorded: bool,
    /// The tracker can't be reached. Without it there is no duel but those that are known.
    alone: bool,
    /// What may be out of date or missing, whole and as it was told.
    trouble: (Vec<String>, Vec<String>),
    /// The attempts that nothing is hidden of any more.
    shown: HashSet<String>,
    /// What the conversations are called that are no attempts.
    titles: HashMap<String, String>,
    /// What each model and its provider are called.
    names: HashMap<(String, String), [String; 2]>,
    /// The models that the harness has no name for.
    nameless: HashSet<(String, String)>,
    /// The folders whose models were asked for because of a duel.
    catalogs: HashSet<String>,
    /// What can only be told once it is sure what has to be hidden in it.
    held: Vec<Update>,
    /// What went wrong with an attempt, whole, each with its session.
    problems: Vec<(String, String)>,
    /// The sessions whose messages arrive.
    open: HashSet<String>,
    asked: HashMap<Ticket, Asked>,
    /// The questions about parts of a sum, with that of the sum.
    parts: HashMap<Ticket, Ticket>,
    later: Vec<Command>,
}

/// What a task is in a duel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The one that was given to several.
    Given,
    Attempt,
    /// What is over with the user's choice: the attempts that they didn't choose, and what was given. Nobody goes on with it.
    Lost,
}

/// How much of a request may be shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sight {
    Whole,
    /// Without the names of models.
    Masked,
    /// Only that something waits.
    Held,
}

/// An answer that has to be changed.
enum Asked {
    /// The use of an attempt alone.
    Use,
    /// What changed in the folder of an attempt.
    Changes,
    /// Anything else that was asked of an attempt.
    Attempt,
    /// Something that was asked of another conversation.
    Known,
    /// The use of all, or of a project with a duel in it.
    Sum { left: usize, all: Option<Vec<Spent>>, theirs: Vec<Spent>, refused: Option<Refusal> },
}

impl Blind {
    // What the harness says

    /// What may be known of `update`, in its place.
    pub fn hear(&mut self, update: Update) -> Vec<Update> {
        // Asked for again only when something else happens, not in a circle.
        let unread = matches!(update, Update::Catalog { catalog: Err(_), .. });
        let mut told = self.told(update);
        told.extend(self.settle());
        if !unread {
            self.want_names();
        }
        told
    }

    fn told(&mut self, update: Update) -> Vec<Update> {
        match update {
            Update::Session(session) => self.session(*session),
            Update::Gone(session) => {
                // It may never have been told of. Then nobody will say who started it, and what it asked for can't wait for that.
                if self.family.unknown(&session) == Some(&*session) {
                    self.family.learn(&session, None);
                }
                self.sessions.remove(&session);
                self.titles.remove(&session);
                self.works.remove(&session);
                self.said.remove(&session);
                vec![Update::Gone(session)]
            }
            Update::Works { session, works } => {
                if works {
                    self.works.insert(session.clone());
                } else {
                    self.works.remove(&session);
                }
                if self.hides(&session) { self.turn() } else { vec![Update::Works { session, works }] }
            }
            Update::Messages { session, older, messages } => {
                if !self.hides(&session) {
                    return vec![Update::Messages { session, older, messages }];
                }
                let text = "This is an attempt in a duel. What is said here stays hidden until you have chosen, and so \
                            do its model, its time and its cost. What it needs from you and what came out stand in the \
                            duel.";
                let notice =
                    Notice { id: format!("duel-{session}"), text: text.into(), for_user: true, ..Notice::default() };
                vec![Update::Messages { session, older: false, messages: vec![Message::Notice(notice)] }]
            }
            Update::Older { ref session, .. }
            | Update::Message { ref session, .. }
            | Update::Text { ref session, .. }
            | Update::Part { ref session, .. }
            | Update::MessageGone { ref session, .. }
            | Update::Queue { ref session, .. }
            | Update::Context { ref session, .. }
                if self.hides(session) =>
            {
                Vec::new()
            }
            Update::Connected => {
                // The list comes anew, and with it what began meanwhile.
                self.listed = false;
                vec![Update::Connected]
            }
            Update::AllSessions => {
                self.listed = true;
                vec![Update::AllSessions]
            }
            Update::Asked(request) => {
                self.requests.retain(|(known, _)| known.id != request.id);
                let told = self.request(&request);
                self.requests.push((request, told.clone()));
                vec![Update::Asked(told)]
            }
            Update::Answered(request) => {
                self.requests.retain(|(known, _)| known.id != request);
                vec![Update::Answered(request)]
            }
            Update::Overdue(mut overdue) => {
                let names = self.all_names();
                let theirs = |one: &&mut crate::Denied| self.hides(&one.session) || self.hides(&one.root);
                for one in overdue.denied.iter_mut().filter(theirs) {
                    (one.about, one.why) = (hide(&one.about, &names), hide(&one.why, &names));
                }
                vec![Update::Overdue(overdue)]
            }
            Update::AskedChange { request, path, patch } => {
                let known = self.requests.iter().find(|(known, _)| known.id == request).map(|(known, _)| known);
                match known.map(|known| self.sight(known)) {
                    Some(Sight::Held) => {
                        self.held.push(Update::AskedChange { request, path, patch });
                        Vec::new()
                    }
                    Some(Sight::Masked) => {
                        let names = self.all_names();
                        let (path, patch) = (hide(&path, &names), hide(&patch, &names));
                        vec![Update::AskedChange { request, path, patch }]
                    }
                    Some(Sight::Whole) | None => vec![Update::AskedChange { request, path, patch }],
                }
            }
            Update::Problem(text) => vec![Update::Problem(self.problem(text))],
            Update::Trouble(all) => {
                let told: Vec<String> = all.iter().map(|text| self.unnamed_text(text)).collect();
                self.trouble = (all, told.clone());
                vec![Update::Trouble(told)]
            }
            Update::MessagesFailed { session, .. } if self.hides(&session) => {
                let why = format!("The messages didn't load. {LATER}");
                vec![Update::MessagesFailed { session, why }]
            }
            Update::NotSent { session, message, text, files, why } if self.hides(&session) => {
                vec![Update::NotSent { session, message, text, files, why: self.neutral(why) }]
            }
            Update::Terminals { ref session, .. } if self.hides(session) => Vec::new(),
            Update::RanWith { ticket, model } => {
                let theirs = matches!(self.asked.get(&ticket), Some(Asked::Attempt));
                if theirs {
                    self.asked.remove(&ticket);
                }
                vec![Update::RanWith { ticket, model: model.filter(|_| !theirs) }]
            }
            Update::Done(ticket) => {
                self.asked.remove(&ticket);
                vec![Update::Done(ticket)]
            }
            Update::Catalog { directory, catalog } => {
                for model in catalog.iter().flat_map(|catalog| &catalog.models) {
                    let names = [model.name.clone(), model.provider_name.clone()];
                    self.names.insert((model.provider.clone(), model.id.clone()), names);
                }
                let asked = self.catalogs.remove(&directory);
                if asked && catalog.is_ok() {
                    self.nameless.extend(self.unnamed());
                }
                vec![Update::Catalog { directory, catalog }]
            }
            Update::Usage { ticket, spent } => self.usage(ticket, Ok(spent)),
            Update::Refused { ticket, why } => {
                let theirs = matches!(self.asked.get(&ticket), Some(Asked::Attempt | Asked::Changes));
                let why = match self.asked.get(&ticket) {
                    _ if theirs => self.neutral(why),
                    Some(Asked::Known) => why,
                    _ => reworded(why, |text| self.unnamed_text(&text)),
                };
                self.usage(ticket, Err(why))
            }
            Update::Changes { ticket, mut changes } => {
                if matches!(self.asked.get(&ticket), Some(Asked::Changes)) && !self.is_sure() {
                    self.held.push(Update::Changes { ticket, changes });
                    return Vec::new();
                }
                if let Some(Asked::Changes) = self.asked.remove(&ticket) {
                    let names = self.all_names();
                    for change in &mut changes {
                        change.patch = change.patch.take().map(|patch| hide(&patch, &names));
                    }
                }
                vec![Update::Changes { ticket, changes }]
            }
            other => vec![other],
        }
    }

    fn session(&mut self, session: Session) -> Vec<Update> {
        self.family.learn(&session.id, session.parent.as_deref().or(session.forked_from.as_deref()));
        let Some(attempt) = self.attempt(&session.id) else {
            self.titles.insert(session.id.clone(), session.title.clone());
            return vec![Update::Session(Box::new(session))];
        };
        let hidden = self.hides(&session.id);
        if let Some(model) = &session.model {
            self.models.insert(session.id.clone(), model.clone());
        }
        self.sessions.insert(session.id.clone(), session.clone());
        if !hidden {
            self.shown.insert(attempt);
            return vec![Update::Session(Box::new(session))];
        }
        if attempt != session.id {
            // A subagent would show how far it is. What it asks comes as the attempt's.
            return Vec::new();
        }
        let mut said = vec![Update::Session(Box::new(self.masked(&session)))];
        said.extend(self.turn());
        said
    }

    fn masked(&self, session: &Session) -> Session {
        Session {
            // It has no text box: who writes there would choose a model.
            parent: session.parent.clone().or_else(|| Some("duel".into())),
            model: None,
            cost: 0.0,
            idle: None,
            viewed: None,
            outcome: None,
            halted: session.halted.clone().filter(|halted| halted.why == Halt::Restart),
            title: hide(&session.title, &self.all_names()),
            ..session.clone()
        }
    }

    /// How much of a request may be shown now.
    fn sight(&self, request: &Request) -> Sight {
        let hidden = match &request.session {
            Some(session) if self.attempt(session).is_some() => self.hides(session),
            // Nobody has told yet whether an attempt started it.
            Some(session) if self.family.root(session).is_none() => {
                // At the start, each of these says whether there is an attempt at all.
                let nobody = !self.hides_any() && (self.recorded || self.listed || self.alone);
                return if nobody { Sight::Whole } else { Sight::Held };
            }
            Some(_) => false,
            None => request.directory.as_ref().is_some_and(|directory| {
                self.sessions.values().any(|session| session.directory == *directory && self.hides(&session.id))
            }),
        };
        match hidden {
            false => Sight::Whole,
            true if self.is_sure() => Sight::Masked,
            true => Sight::Held,
        }
    }

    /// The request as it may be shown now.
    fn request(&self, request: &Request) -> Request {
        let mut request = request.clone();
        let sight = self.sight(&request);
        if sight == Sight::Whole {
            return request;
        }
        let names = self.all_names();
        let hide = |text: &mut String| *text = hide(text, &names);
        request.session = request.session.map(|session| self.attempt(&session).unwrap_or(session));
        if sight == Sight::Held {
            let title = if matches!(request.ask, Ask::Questions(_)) { HELD_QUESTION } else { HELD };
            request.ask = Ask::Questions(Questions { title: title.into(), questions: Vec::new() });
            return request;
        }
        match &mut request.ask {
            Ask::Approval(approval) => {
                hide(&mut approval.action);
                hide(&mut approval.message);
                let paths = approval.cut.iter_mut().chain(&mut approval.uncompared).chain(&mut approval.replaces);
                paths
                    .chain(&mut approval.resources)
                    .chain(&mut approval.always)
                    .chain(&mut approval.folder)
                    .for_each(hide);
                approval.moves.iter_mut().flat_map(|moved| [&mut moved.from, &mut moved.to]).for_each(hide);
                approval.input.iter_mut().for_each(|(_, text)| hide(text));
                if let Some(automation) = &mut approval.automation {
                    hide(&mut automation.name);
                    automation.when.iter_mut().for_each(hide);
                    if let Some(Runs::Command(text) | Runs::Code(text) | Runs::Prompt(text)) = &mut automation.runs {
                        hide(text);
                    }
                }
                if let Some(step) = &mut approval.step {
                    hide(&mut step.tool);
                    hide(&mut step.title);
                    hide(&mut step.output);
                    hide_in(&mut step.input, &names);
                    for change in &mut step.changes {
                        hide(&mut change.path);
                        change.patch.iter_mut().for_each(hide);
                    }
                }
            }
            Ask::Questions(questions) => {
                hide(&mut questions.title);
                for question in &mut questions.questions {
                    hide(&mut question.title);
                    hide(&mut question.text);
                    for option in &mut question.options {
                        hide(&mut option.label);
                        hide(&mut option.description);
                    }
                }
            }
        }
        request
    }

    /// Tells again what may be shown otherwise now: more of it, because it is known by now whose it is, or less.
    fn settle(&mut self) -> Vec<Update> {
        let now: Vec<Request> = self.requests.iter().map(|(request, _)| self.request(request)).collect();
        let mut said = Vec::new();
        for ((_, told), now) in self.requests.iter_mut().zip(now) {
            if *told != now {
                *told = now.clone();
                said.push(Update::Asked(now));
            }
        }
        for update in std::mem::take(&mut self.held) {
            said.extend(self.told(update));
        }
        let trouble: Vec<String> = self.trouble.0.iter().map(|text| self.unnamed_text(text)).collect();
        if trouble != self.trouble.1 {
            self.trouble.1 = trouble.clone();
            said.push(Update::Trouble(trouble));
        }
        for (attempt, text) in std::mem::take(&mut self.problems) {
            if self.hides(&attempt) {
                self.problems.push((attempt, text));
            } else {
                said.push(Update::Problem(text));
            }
        }
        said
    }

    /// What may be said of something that went wrong. With an attempt, the reason comes after the choice.
    fn problem(&mut self, text: String) -> String {
        // The adapter begins with the title when it is about a conversation. Of two that fit, the longer one is meant.
        let ours = self.sessions.values().map(|session| (&session.title, Some(&session.id)));
        let titles = ours.chain(self.titles.values().map(|title| (title, None)));
        let begins = |title: &str| {
            let rest = text.strip_prefix(title).filter(|_| !title.is_empty());
            rest.is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
        };
        // An attempt goes first when both are called the same.
        let about = titles.filter(|(title, _)| begins(title)).max_by_key(|(title, ours)| (title.len(), ours.is_some()));
        let attempt = match about {
            Some((_, Some(session))) => self.attempt(session).filter(|attempt| self.hides(attempt)),
            Some((_, None)) => None,
            None => return self.unnamed_text(&text),
        };
        // One of a decided duel is a conversation like any other.
        let Some(attempt) = attempt else { return text };
        let title = self.sessions.get(&attempt).map_or("An attempt", |session| &session.title);
        let said = format!("{}: something went wrong. {LATER}", hide(title, &self.all_names()));
        self.problems.push((attempt, text));
        said
    }

    /// A text about no conversation in particular, without the names of the models that take part in a duel.
    fn unnamed_text(&self, text: &str) -> String {
        hide(text, &self.all_names()).replace(HIDDEN, SOMEONE)
    }

    /// A refusal that is about an attempt, without what could tell its model.
    fn neutral(&self, why: Refusal) -> Refusal {
        let names = self.all_names();
        match why {
            // The provider may speak in these.
            Refusal::Failed(_) => Refusal::Failed(format!("It didn't work. {LATER}")),
            Refusal::Unsure(_) => Refusal::Unsure(format!("It didn't work. {LATER}")),
            why => reworded(why, |text| hide(&text, &names)),
        }
    }

    // What the tracker says

    /// What may be known of `update`, and what that changes about sessions.
    pub fn hear_tracker(&mut self, update: tracker::Update) -> (Vec<tracker::Update>, Vec<Update>) {
        use tracker::Update as Told;
        let told = match update {
            Told::All(records) => {
                self.recorded = true;
                self.duels.clear();
                self.tasks.clear();
                records.iter().for_each(|record| self.keep(record));
                vec![Told::All(records.into_iter().map(|record| self.record(record)).collect())]
            }
            Told::Record(record) => {
                self.keep(&record);
                // What is said of an attempt hangs on the others, and on the duel.
                let with: Vec<String> = match &record.content {
                    Content::Duel(duel) => duel.attempts.clone(),
                    Content::Task(_) => {
                        let others = self.duel_of(&record.id).map(|(_, duel, _)| duel.attempts.clone());
                        others.unwrap_or_default().into_iter().filter(|id| *id != record.id).collect()
                    }
                    _ => Vec::new(),
                };
                let with: Vec<Record> = with.iter().filter_map(|id| self.tasks.get(id)).cloned().collect();
                let all = std::iter::once(*record).chain(with);
                all.map(|record| Told::Record(Box::new(self.record(record)))).collect()
            }
            Told::Removed { id, revision } => {
                self.duels.remove(&id);
                self.tasks.remove(&id);
                vec![Told::Removed { id, revision }]
            }
            other => {
                self.alone |= matches!(other, Told::Offline(_));
                vec![other]
            }
        };
        let mut said = self.reveal();
        said.extend(self.turn());
        said.extend(self.settle());
        self.want_names();
        (told, said)
    }

    fn keep(&mut self, record: &Record) {
        let kept = match &record.content {
            Content::Duel(_) => &mut self.duels,
            Content::Task(_) => &mut self.tasks,
            Content::Event(Event { task: Some(task), leads_to: Some(LeadsTo::Session(session)), .. })
                if is_attempt(session) && is_told(record) =>
            {
                self.named.entry(session.clone()).or_default().insert(task.clone());
                return;
            }
            _ => return,
        };
        if let Content::Task(task) = &record.content
            && let Some(model) = &task.model
        {
            self.models.insert(record.id.clone(), model.clone());
        }
        // An answer can be older than a change that came before it.
        if kept.get(&record.id).is_none_or(|known| known.revision <= record.revision) {
            kept.insert(record.id.clone(), record.clone());
        }
    }

    fn duels(&self) -> impl Iterator<Item = (&Record, &Duel)> {
        self.duels.values().filter_map(|record| match &record.content {
            Content::Duel(duel) => Some((record, duel)),
            _ => None,
        })
    }

    fn state(&self, task: &str) -> Option<TaskState> {
        match &self.tasks.get(task)?.content {
            Content::Task(task) => Some(task.state),
            _ => None,
        }
    }

    /// The open duel that the task is an attempt in, and its place there.
    fn duel_of(&self, task: &str) -> Option<(&Record, &Duel, usize)> {
        let mut open = self.duels().filter(|(record, duel)| is_open(record, duel));
        open.find_map(|(record, duel)| Some((record, duel, duel.attempts.iter().position(|id| id == task)?)))
    }

    /// Whether every attempt is through. Until then nobody hears which ones are.
    fn is_through(&self, duel: &Duel) -> bool {
        duel.attempts.iter().all(|task| matches!(self.state(task), Some(TaskState::Done | TaskState::Failed)))
    }

    fn record(&self, mut record: Record) -> Record {
        let Some((_, duel, _)) = self.duel_of(&record.id) else { return record };
        let through = self.is_through(duel);
        record.changed.at = record.made.at;
        if let Content::Task(task) = &mut record.content {
            task.model = None;
            if !through && matches!(task.state, TaskState::Done | TaskState::Failed) {
                task.state = TaskState::Working;
            }
        }
        record
    }

    /// Says everything about the attempts of duels that were decided.
    fn reveal(&mut self) -> Vec<Update> {
        let attempts = self.sessions.keys().filter(|id| is_attempt(id) && !self.shown.contains(*id));
        let new: Vec<String> = attempts.filter(|id| !self.hides(id)).cloned().collect();
        let mut said = Vec::new();
        for attempt in new {
            let mut line: Vec<Session> =
                self.sessions.values().filter(|session| self.family.descends(&session.id, &attempt)).cloned().collect();
            line.sort_by_key(|session| (session.id != attempt, session.created));
            for session in line {
                let id = session.id.clone();
                self.said.remove(&id);
                said.push(Update::Session(Box::new(session)));
                said.push(Update::Works { session: id.clone(), works: self.works.contains(&id) });
                if self.open.contains(&id) {
                    self.later.push(Command::Reload { session: id });
                }
            }
            self.shown.insert(attempt);
        }
        said
    }

    /// Says who works, as far as that may be known: all that aren't seen to need the user, as long as one really does.
    fn turn(&mut self) -> Vec<Update> {
        let mut said = Vec::new();
        let hidden = self.sessions.keys().filter(|id| is_attempt(id) && self.hides(id));
        let mut hidden: Vec<String> = hidden.cloned().collect();
        hidden.sort_unstable();
        let runs = |session: &String| self.works.iter().any(|id| self.attempt(id).as_ref() == Some(session));
        let of = |session: String| {
            let task = self.tasks.values().find(
                |record| matches!(&record.content, Content::Task(task) if task.session.as_deref() == Some(&*session)),
            );
            let works = match task.map(|record| self.record(record.clone()).content) {
                Some(Content::Task(found)) if found.state == TaskState::Working => {
                    let id = &task.expect("found above").id;
                    let all = self.duel_of(id).map(|(_, duel, _)| duel.attempts.iter()).into_iter().flatten();
                    let sessions = all.filter_map(|id| match &self.tasks.get(id)?.content {
                        Content::Task(task) => task.session.clone(),
                        _ => None,
                    });
                    sessions.collect::<Vec<_>>().iter().any(runs)
                }
                Some(_) => false,
                // The tracker can't be heard, so nobody knows who belongs together.
                None => self.works.iter().any(|id| self.hides(id)),
            };
            (session, works)
        };
        let now: Vec<(String, bool)> = hidden.into_iter().map(of).collect();
        for (session, works) in now {
            if self.said.insert(session.clone(), works) != Some(works) {
                said.push(Update::Works { session, works });
            }
        }
        said
    }

    // Whose it is

    /// The attempt that a session is, or that started it.
    fn attempt(&self, session: &str) -> Option<String> {
        let mut at = Some(session);
        for _ in 0..32 {
            let here = at?;
            if is_attempt(here) {
                return Some(here.to_owned());
            }
            at = self.family.parent(here);
        }
        None
    }

    /// Whether nothing may be known of the session yet.
    pub fn hides(&self, session: &str) -> bool {
        let Some(attempt) = self.attempt(session) else { return false };
        let has = |duel: &Duel| {
            duel.attempts.iter().any(|task| {
                let task = self.tasks.get(task).map(|record| &record.content);
                matches!(task, Some(Content::Task(task)) if task.session.as_deref() == Some(&*attempt))
            })
        };
        let named = |duel: &Duel| {
            self.named.get(&*attempt).is_some_and(|tasks| duel.attempts.iter().any(|task| tasks.contains(task)))
        };
        let decided = self.duels().any(|(_, duel)| duel.choice.is_some() && (has(duel) || named(duel)));
        // An agent can write any session into the task of an older duel.
        !decided || self.duels().any(|(record, duel)| is_open(record, duel) && has(duel))
    }

    /// What the task is in a duel that isn't decided, as [`parts`] says it.
    pub fn role(&self, task: &str) -> Option<Role> {
        let record = self.tasks.get(task)?;
        self.duels.values().find_map(|duel| role_in(duel, record))
    }

    /// Whether the attempt stands still because its provider refuses to go on. Which limit it is could tell the model.
    pub fn stands_still(&self, session: &str) -> bool {
        let halted = self.sessions.get(session).and_then(|session| session.halted.as_ref());
        halted.is_some_and(|halted| halted.until.is_none() && matches!(halted.why, Halt::UsedUp(_)))
    }

    /// The models of an open duel, in the order of their names, which says nothing about the attempts.
    pub fn models(&self, duel: &str) -> Vec<ModelChoice> {
        let Some(Content::Duel(duel)) = self.duels.get(duel).map(|record| &record.content) else { return Vec::new() };
        let tasks = duel.attempts.iter().filter_map(|task| match &self.tasks.get(task)?.content {
            Content::Task(task) => Some(task),
            _ => None,
        });
        let of = |session: &String| self.sessions.get(session)?.model.clone();
        let models = tasks.filter_map(|task| task.model.clone().or_else(|| task.session.as_ref().and_then(of)));
        let mut models: Vec<ModelChoice> = models.collect();
        models.sort_by(|a, b| (&a.id, &a.provider, &a.effort).cmp(&(&b.id, &b.provider, &b.effort)));
        models
    }

    /// What the attempts that are hidden run on, and what they started.
    fn hidden_models(&self) -> HashSet<(String, String)> {
        let open = self.duels().filter(|(record, duel)| is_open(record, duel));
        let tasks = open.flat_map(|(_, duel)| &duel.attempts);
        let run = self.sessions.keys().filter(|id| self.hides(id));
        let models = tasks.chain(run).filter_map(|id| self.models.get(id));
        models.map(|model| (model.provider.clone(), model.id.clone())).collect()
    }

    /// Those of them of which it isn't known what people call them.
    fn unnamed(&self) -> Vec<(String, String)> {
        let known = |model: &(String, String)| self.names.contains_key(model) || self.nameless.contains(model);
        self.hidden_models().into_iter().filter(|model| !known(model)).collect()
    }

    /// Whether an attempt is known of which nothing may be said yet.
    fn hides_any(&self) -> bool {
        self.duels().any(|(record, duel)| is_open(record, duel)) || self.sessions.keys().any(|id| self.hides(id))
    }

    /// Whether it is known what has to be hidden: on what each attempt runs, and what people call that.
    fn is_sure(&self) -> bool {
        let mut open = self.duels().filter(|(record, duel)| is_open(record, duel)).flat_map(|(_, duel)| &duel.attempts);
        let session = |task: &String| match self.tasks.get(task).map(|record| &record.content) {
            Some(Content::Task(task)) => task.session.as_ref(),
            _ => None,
        };
        let told = |task: &String| {
            self.models.contains_key(task) || session(task).is_some_and(|session| self.sessions.contains_key(session))
        };
        // Without the tracker's records, a list of all conversations has all attempts. It also ends the wait for one whose
        // conversation was deleted, which would never be told.
        (self.listed || self.recorded && open.all(told)) && self.unnamed().is_empty()
    }

    /// Asks what the models of the attempts are called. No other part has to have done that.
    fn want_names(&mut self) {
        if self.unnamed().is_empty() {
            return;
        }
        let of = |record: &Record| match &record.content {
            Content::Task(task) => match &task.place {
                Place::Folder(folder) | Place::NewWorktree { of: folder, .. } => Some(folder.clone()),
            },
            _ => None,
        };
        let open = self.duels().filter(|(record, duel)| is_open(record, duel)).flat_map(|(_, duel)| &duel.attempts);
        let folders = open.filter_map(|task| of(self.tasks.get(task)?));
        // Without the tracker, only the attempts themselves say where they are.
        let own = self.sessions.values().filter(|session| self.hides(&session.id) && !session.directory.is_empty());
        let mut folders: Vec<String> = folders.collect();
        if folders.is_empty() {
            folders.extend(own.map(|session| session.directory.clone()));
        }
        let folders: BTreeSet<String> = folders.into_iter().collect();
        for directory in folders {
            if self.catalogs.insert(directory.clone()) {
                self.later.push(Command::Catalog { directory });
            }
        }
    }

    /// Every name of a model that takes part in an open duel.
    fn all_names(&self) -> Vec<String> {
        let mut names = BTreeSet::new();
        for model in self.hidden_models() {
            names.extend(self.names.get(&model).into_iter().flatten().cloned());
            names.extend([model.0, model.1]);
        }
        names.into_iter().collect()
    }

    // What the window asks for

    /// Hears of a command that was sent, before its answer. What comes back has to be sent too, and their tickets go to
    /// [`Self::parts`].
    pub fn asked(&mut self, ticket: Ticket, command: &Command) -> Vec<Command> {
        match command {
            Command::Open { session, .. } => _ = self.open.insert(session.clone()),
            Command::Close { session } => _ = self.open.remove(session),
            Command::Usage { of: UsageOf::Session(session), .. } if self.hides(session) => {
                self.asked.insert(ticket, Asked::Use);
            }
            Command::Usage { of: of @ (UsageOf::All | UsageOf::Project(_)), from, to } => {
                let there = |session: &&Session| match of {
                    UsageOf::Project(project) => session.project.as_ref().is_none_or(|theirs| theirs == project),
                    _ => true,
                };
                let theirs = self.sessions.values().filter(|session| self.hides(&session.id)).filter(there);
                let theirs = theirs.map(|session| UsageOf::Session(session.id.clone()));
                let theirs: Vec<Command> = theirs.map(|of| Command::Usage { of, from: *from, to: *to }).collect();
                if !theirs.is_empty() {
                    let sum = Asked::Sum { left: theirs.len(), all: None, theirs: Vec::new(), refused: None };
                    self.asked.insert(ticket, sum);
                }
                return theirs;
            }
            Command::Changes { directory, .. } | Command::Within { directory, .. }
                if self.sessions.values().any(|session| session.directory == *directory && self.hides(&session.id)) =>
            {
                self.asked.insert(ticket, Asked::Changes);
            }
            Command::Answer { request, .. } | Command::AskedChange { request, .. } => {
                let known = self.requests.iter().find(|(known, _)| known.id == *request);
                if let Some((known, _)) = known.filter(|_| self.hides_any()) {
                    let whole = self.sight(known) == Sight::Whole;
                    self.asked.insert(ticket, if whole { Asked::Known } else { Asked::Attempt });
                }
            }
            other => {
                let there = |folder: &String| {
                    self.sessions.values().any(|session| session.directory == *folder && self.hides(&session.id))
                };
                if about(other).is_some_and(|session| self.hides(session)) || folder(other).is_some_and(there) {
                    self.asked.insert(ticket, Asked::Attempt);
                } else if self.hides_any() && about(other).is_some_and(|session| self.titles.contains_key(session)) {
                    self.asked.insert(ticket, Asked::Known);
                }
            }
        }
        Vec::new()
    }

    /// The tickets of what [`Self::asked`] gave for `whole`.
    pub fn parts(&mut self, whole: Ticket, parts: impl IntoIterator<Item = Ticket>) {
        self.parts.extend(parts.into_iter().map(|part| (part, whole)));
    }

    /// What has to be asked for now, because something isn't hidden any more.
    pub fn commands(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.later)
    }

    /// An answer about what was used, or a refusal of anything.
    fn usage(&mut self, ticket: Ticket, answer: Result<Vec<Spent>, Refusal>) -> Vec<Update> {
        let plain = |ticket, answer| match answer {
            Ok(spent) => vec![Update::Usage { ticket, spent }],
            Err(why) => vec![Update::Refused { ticket, why }],
        };
        let (whole, part) = match self.parts.remove(&ticket) {
            Some(whole) => (whole, true),
            None => (ticket, false),
        };
        match self.asked.get_mut(&whole) {
            Some(Asked::Use) => {
                self.asked.remove(&whole);
                let why = "It is hidden until you have chosen in the duel, and counts in the sum above.";
                plain(whole, Err(Refusal::NotSupported(why.into())))
            }
            Some(Asked::Changes | Asked::Attempt | Asked::Known) => {
                self.asked.remove(&whole);
                plain(whole, answer)
            }
            Some(Asked::Sum { left, all, theirs, refused }) => {
                match answer {
                    Ok(spent) if part => theirs.extend(spent),
                    Ok(spent) => *all = Some(spent),
                    Err(why) => *refused = Some(why),
                }
                *left -= usize::from(part);
                if *left > 0 || (all.is_none() && refused.is_none()) {
                    return Vec::new();
                }
                let Some(Asked::Sum { all, theirs, refused, .. }) = self.asked.remove(&whole) else { unreachable!() };
                // Without a part, the sum would say how much each model used.
                plain(whole, refused.map_or_else(|| Ok(together(all.unwrap_or_default(), &theirs)), Err))
            }
            // The answer to a part of a sum that was refused already.
            None if part => Vec::new(),
            None => plain(ticket, answer),
        }
    }
}

/// `why` with other words. The paths of files stay, unless they are those of a request, which are hidden in it too.
fn reworded(why: Refusal, words: impl Fn(String) -> String) -> Refusal {
    match why {
        Refusal::NotSupported(text) => Refusal::NotSupported(words(text)),
        Refusal::Failed(text) => Refusal::Failed(words(text)),
        Refusal::Unsure(text) => Refusal::Unsure(words(text)),
        Refusal::NoRepository(text) => Refusal::NoRepository(words(text)),
        Refusal::Changed(text) => Refusal::Changed(words(text)),
        Refusal::NoFile { why, path } => Refusal::NoFile { why: words(why), path },
        Refusal::Overwrites { why, files, unclear, stays, nothing } => {
            Refusal::Overwrites { why: words(why), files, unclear, stays, nothing }
        }
        Refusal::Outdated { why, files } => {
            Refusal::Outdated { why: words(why), files: files.into_iter().map(words).collect() }
        }
    }
}

/// The conversation that a command is about, for those whose answer could name its model.
fn about(command: &Command) -> Option<&String> {
    match command {
        Command::Reload { session }
        | Command::Older { session }
        | Command::LookUp { session }
        | Command::Terminals { session }
        | Command::StartTerminal { session, .. }
        | Command::StopBackground { session, .. }
        | Command::BackgroundOutput { session, .. }
        | Command::Send { session, .. }
        | Command::Move { session, .. }
        | Command::Order { session, .. }
        | Command::Rewrite { session, .. }
        | Command::Withdraw { session, .. }
        | Command::Stop { session }
        | Command::GoOn { session, .. }
        | Command::Tell { session, .. }
        | Command::RanWith { session, .. }
        | Command::Fork { session, .. }
        | Command::Rewind { session, .. }
        | Command::UndoRewind { session, .. }
        | Command::Compact { session }
        | Command::Rename { session, .. }
        | Command::Archive { session, .. }
        | Command::Delete { session }
        | Command::WorkIn { session, .. }
        | Command::Viewed { session, .. } => Some(session),
        _ => None,
    }
}

/// The folder that a command is about.
fn folder(command: &Command) -> Option<&String> {
    match command {
        Command::Find { directory, .. }
        | Command::List { directory, .. }
        | Command::Read { directory, .. }
        | Command::Write { directory, .. }
        | Command::Watch { directory, .. }
        | Command::StartGit { directory } => Some(directory),
        _ => None,
    }
}

/// What all used, with the use of the attempts in one line that names no model.
fn together(mut all: Vec<Spent>, theirs: &[Spent]) -> Vec<Spent> {
    let mut one = Spent { model: ModelChoice { id: RUNS.into(), ..ModelChoice::default() }, ..Spent::default() };
    one.subscription = theirs.iter().any(|spent| spent.subscription);
    let fields = |tokens: &mut crate::Tokens, other: &crate::Tokens, how: fn(u64, u64) -> u64| {
        tokens.input = how(tokens.input, other.input);
        tokens.output = how(tokens.output, other.output);
        tokens.cache_read = how(tokens.cache_read, other.cache_read);
        tokens.cache_write = how(tokens.cache_write, other.cache_write);
        tokens.reasoning = how(tokens.reasoning, other.reasoning);
    };
    for spent in theirs {
        let same = |known: &&mut Spent| known.model == spent.model && known.subscription == spent.subscription;
        if let Some(known) = all.iter_mut().find(same) {
            fields(&mut known.tokens, &spent.tokens, u64::saturating_sub);
            known.cost = known.cost.map(|cost| (cost - spent.cost.unwrap_or(0.0)).max(0.0));
        }
        fields(&mut one.tokens, &spent.tokens, u64::saturating_add);
        one.cost = spent.cost.map(|cost| cost + one.cost.unwrap_or(0.0)).or(one.cost);
    }
    // What is left of a cent isn't a use.
    all.retain(|spent| spent.tokens != crate::Tokens::default() || spent.cost.is_some_and(|cost| cost > 1e-9));
    if one.tokens != crate::Tokens::default() || one.cost.is_some_and(|cost| cost > 0.0) {
        all.push(one);
    }
    all
}

// Names

/// Words in names that mean something else too. The plugin reads the same file.
static PLAIN: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let text = include_str!("../../../team/config/tasks/plain-words.json");
    let file: Value = serde_json::from_str(text).expect("the list of words is JSON");
    let words = file["words"].as_array().expect("it has words");
    words.iter().map(|word| word.as_str().expect("each is a text").to_owned()).collect()
});

fn words(name: &str) -> Vec<String> {
    let words = name.split(|letter: char| !letter.is_alphanumeric()).filter(|word| !word.is_empty());
    words.map(str::to_lowercase).collect()
}

fn is_plain(word: &str) -> bool {
    PLAIN.contains(word) || !word.chars().any(char::is_alphabetic)
}

/// `text` without `names`: each whole, however its words are put together, and each word of it that is no ordinary one.
/// `team/config/tasks/names.ts` does the same.
pub fn hide(text: &str, names: &[String]) -> String {
    let mut found: BTreeSet<Vec<String>> = BTreeSet::new();
    for name in names {
        let parts = words(name);
        let own = parts.iter().filter(|part| part.chars().count() >= SHORTEST && !is_plain(part));
        found.extend(own.map(|part| vec![part.clone()]));
        if parts.iter().any(|part| !is_plain(part)) {
            found.insert(parts);
        }
    }
    // The longest first, so that a whole name goes at once.
    let mut found: Vec<Vec<char>> = found.into_iter().map(|parts| parts.join("\0").chars().collect()).collect();
    found.sort_by_key(|name| std::cmp::Reverse(name.iter().filter(|c| **c == '\0').count() * 20 + name.len()));
    let letters: Vec<char> = text.chars().collect();
    let mut hidden = String::with_capacity(text.len());
    let mut at = 0;
    while at < letters.len() {
        let begins = at == 0 || !letters[at - 1].is_alphanumeric();
        match found.iter().filter(|_| begins).find_map(|name| ends(&letters, at, name)) {
            Some(end) => {
                hidden.push_str(HIDDEN);
                at = end;
            }
            None => {
                hidden.push(letters[at]);
                at += 1;
            }
        }
    }
    hidden
}

/// Where `name` ends that begins at `at`, when it stands there. Between its words can be up to three other signs.
fn ends(letters: &[char], mut at: usize, name: &[char]) -> Option<usize> {
    for wanted in name {
        if *wanted == '\0' {
            let signs = letters[at..].iter().take_while(|letter| !letter.is_alphanumeric()).count();
            if signs > 3 {
                return None;
            }
            at += signs;
        } else if letters.get(at)?.to_lowercase().eq(std::iter::once(*wanted)) {
            at += 1;
        } else {
            return None;
        }
    }
    letters.get(at).is_none_or(|next| !next.is_alphabetic()).then_some(at)
}

fn hide_in(value: &mut Value, names: &[String]) {
    match value {
        Value::String(text) => *text = hide(text, names),
        Value::Array(all) => all.iter_mut().for_each(|one| hide_in(one, names)),
        Value::Object(all) => all.values_mut().for_each(|one| hide_in(one, names)),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
