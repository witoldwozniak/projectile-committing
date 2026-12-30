//! What a phone is told while nobody looks at it: what waits for the user, what failed and what finished, as the settings
//! of the window say.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;
use types::Notifications;
use types::tracker::{Author, Content, Event, Record};
use types::{Outcome, Settings, Store, Time};

use crate::files;
use crate::phones::Phone;
use crate::questions::Question;

/// What is dealt with this soon needs no notification: the user is at the computer.
pub const GRACE: i64 = 4_000;
/// How long to wait before a message that didn't get to the push service is sent again, and how often that is done.
const AGAIN: i64 = 15_000;
const TRIES: u8 = 5;
/// How many of those that were sent are remembered.
const REMEMBERED: usize = 2_000;
/// The longest title and text, in letters. No phone shows more.
const TITLE: usize = 80;
const TEXT: usize = 240;

/// A notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// Names what it is about. Nobody is told of the same thing twice.
    pub about: String,
    title: String,
    text: String,
    /// The place in the app that a touch opens, as the page knows it (`crates/phone/src/place.rs`).
    opens: String,
}

impl Note {
    /// What the page's worker gets (`crates/phone/page/worker.js`).
    pub fn message(&self) -> String {
        json!({ "about": self.about, "title": self.title, "text": self.text, "opens": self.opens }).to_string()
    }
}

/// That agents wait until the user says whether they go on. `None` where the settings want no notification.
pub fn asked(question: &Question, settings: &Settings) -> Option<Note> {
    let muted = question.home.as_ref().is_some_and(|home| settings.muted.contains(home));
    (settings.notifications != Notifications::Off && !muted).then(|| Note {
        about: format!("talk/{}", question.id),
        title: question.title.into(),
        text: short(&question.text, TEXT),
        opens: "home".into(),
    })
}

/// That another phone was paired. It comes whatever the settings say, because it may be a stranger's.
pub fn paired(phone: &Phone) -> Note {
    Note {
        about: format!("paired/{}", phone.id),
        title: format!("{} was paired", phone.name),
        text: "It would answer approvals and write to your agents. If it isn't yours, open the app and remove it."
            .into(),
        opens: "home".into(),
    }
}

fn short(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    line.chars().take(most - 1).collect::<String>() + "…"
}

/// All there is to tell right now. `since`: what happened before doesn't count, because no phone listened yet.
pub fn wanted(store: &Store, settings: &Settings, since: Time, now: Time) -> Vec<Note> {
    if settings.notifications == Notifications::Off {
        return Vec::new();
    }
    let note = |about: String, home: Option<&str>, title: String, text: String, opens: String| {
        let title = match home {
            Some(home) => format!("{}: {title}", store.projects.name(home)),
            None => title,
        };
        Note { about, title: short(&title, TITLE), text: short(&text, TEXT), opens }
    };
    let loud = |home: &Option<&str>| home.is_none_or(|home| !settings.muted.contains(home));

    let requests = store.requests().iter().filter(|request| !store.answering(&request.id));
    let requests = requests.map(|request| (request, store.home_of_request(request))).filter(|(_, home)| loud(home));
    let requests = requests.map(|(request, home)| {
        let opens = format!("request/{}", request.id);
        note(format!("request/{}", request.id), home, "waits for you".into(), request.words(), opens)
    });

    let limits = store.used_up().into_iter().filter_map(|by| {
        let heard = by.sessions.iter().find(|session| loud(&store.home(&session.id)))?;
        let (provider, limit) = (&by.used_up.provider, by.used_up.limit.as_deref().unwrap_or("limit"));
        let about = format!("limit/{provider}/{limit}/{}", by.used_up.renews.unwrap_or_default());
        let text = match by.sessions.len() {
            1 => "One thread waits until you say how to go on.".to_owned(),
            count => format!("{count} threads wait until you say how to go on."),
        };
        let opens = format!("session/{}", heard.id);
        Some(note(about, None, format!("{provider}: the {limit} is used up"), text, opens))
    });

    let duels = types::blind::waiting(store).into_iter().filter_map(|(record, attempt)| {
        let Content::Duel(duel) = &record.content else { return None };
        let home = store.records.get(&duel.project).and_then(|record| match &record.content {
            Content::Project(project) => Some(project.directory.as_str()),
            _ => None,
        });
        let about = types::blind::note_name(record, attempt);
        let text = match attempt.map(types::blind::letter) {
            Some(letter) => format!("Attempt {letter} in a duel needs you."),
            None => "All attempts in a duel are through, and you choose.".to_owned(),
        };
        loud(&home).then(|| note(about, home, "waits for you".into(), text, "home".into()))
    });

    let tasks = questions(store).into_iter().filter_map(|(record, event, session)| {
        let home = store.records.get(&event.project).and_then(|record| match &record.content {
            Content::Project(project) => Some(project.directory.as_str()),
            _ => None,
        });
        let opens = session.map_or_else(|| "home".to_owned(), |session| format!("session/{session}"));
        let about = format!("task/{}", record.id);
        loud(&home).then(|| note(about, home, "waits for you".into(), event.text.clone(), opens))
    });

    // A thread reports to its coordinator, which tells the user.
    let ended = store.all_conversations().into_iter().filter(|session| session.unread() && !store.works(&session.id));
    // The user has just compared the attempts of a duel, and the choice shows them as conversations like any other.
    let ended = ended.filter(|session| !types::blind::is_compared(&store.records, session));
    let ended = ended.filter_map(|session| {
        let idle = session.idle.filter(|idle| *idle >= since)?;
        let title = match session.outcome? {
            Outcome::Failed => "failed",
            Outcome::Succeeded if settings.notifications == Notifications::Everything => "finished",
            Outcome::Succeeded | Outcome::Stopped => return None,
        };
        let home = store.home(&session.id);
        let about = format!("{title}/{}/{idle}", session.id);
        loud(&home).then(|| note(about, home, title.into(), session.title.clone(), format!("session/{}", session.id)))
    });

    // The user asked for these, so a muted project doesn't keep them back. The program that delivers marks one as done
    // when it told the user on the computer, which says nothing about the phone.
    let reminders = store.records.iter().filter_map(|record| match &record.content {
        Content::Reminder(reminder) if (since..=now).contains(&reminder.at) => Some((record, reminder)),
        _ => None,
    });
    let reminders = reminders.map(|(record, reminder)| {
        let session = &reminder.on.session;
        let title = store.session(session).map_or("Reminder", |session| &session.title);
        let about = format!("reminder/{}/{}", record.id, reminder.at);
        let text = if reminder.note.is_empty() { "You wanted to be reminded of a message." } else { &reminder.note };
        let opens = format!("message/{session}/{}", reminder.on.message);
        note(about, store.home(session), title.to_owned(), text.to_owned(), opens)
    });
    requests.chain(limits).chain(duels).chain(tasks).chain(ended).chain(reminders).collect()
}

/// The newest question about each task that waits for a word of the user, as the event that asks, and the conversation that the answer
/// goes to. Requests, limits and duels aren't among them.
fn questions(store: &Store) -> Vec<(&Record, &Event, Option<&str>)> {
    let duels = types::blind::parts(&store.records);
    let mut asked: HashMap<&str, (&Record, &Event)> = HashMap::new();
    // They come in the order they were made. The user knows what they wrote down themselves.
    for record in store.records.iter().filter(|record| record.made.by != Author::User) {
        if let Content::Event(event) = &record.content
            && let Some(id) = event.task.as_deref().filter(|id| !duels.contains_key(id))
            && let Some(Content::Task(task)) = store.records.get(id).map(|record| &record.content)
            && event.asks_user(task)
        {
            asked.insert(id, (record, event));
        }
    }
    let mut asked: Vec<_> = asked
        .into_values()
        .map(|(record, event)| {
            let task = event.task.as_ref().and_then(|task| store.records.get(task));
            let session = task.and_then(|record| match &record.content {
                Content::Task(task) => task.session.as_deref(),
                _ => None,
            });
            (record, event, session)
        })
        .collect();
    // One that works was answered, and the tracker hears of that later.
    asked.retain(|(_, _, session)| session.is_none_or(|session| !store.works(session) && !store.is_gone(session)));
    asked.sort_by_key(|(record, ..)| record.revision);
    asked
}

/// What each phone was told, kept for the next start.
#[derive(Default, Serialize, Deserialize)]
struct Sent {
    /// When the first phone began to listen.
    since: Option<Time>,
    /// The phone's address at the push service and what it was told of, the oldest first.
    told: Vec<(String, String)>,
}

/// A message that a phone should get now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    pub phone: String,
    pub note: Note,
}

pub struct Notes {
    file: PathBuf,
    sent: Sent,
    told: HashSet<(String, String)>,
    /// What is wanted and wasn't sent: when to send it, and how often that failed.
    waits: HashMap<(String, String), (Time, u8)>,
}

impl Notes {
    pub fn read(folder: &Path) -> Result<Notes, String> {
        let file = folder.join("phone-told.json");
        let sent: Sent = files::read(&file)?.unwrap_or_default();
        let told = sent.told.iter().cloned().collect();
        Ok(Notes { file, sent, told, waits: HashMap::new() })
    }

    /// What to send now to `phones`, which are addresses at push services, each with what only that phone is told. Call it again and again: something is due
    /// only after it was wanted for [`GRACE`], and not any more once it was dealt with.
    pub fn due(
        &mut self,
        store: &Store,
        settings: &Settings,
        phones: &[(String, Vec<Note>)],
        now: Time,
    ) -> Result<Vec<Due>, String> {
        if phones.is_empty() {
            self.waits.clear();
            return if self.sent.since.take().is_some() { self.save() } else { Ok(()) }.map(|()| Vec::new());
        }
        if self.sent.since.is_none() {
            self.sent.since = Some(now);
            self.save()?;
        }
        let wanted = wanted(store, settings, self.sent.since.expect("set above"), now);
        let wanted = &wanted;
        let all = phones.iter().flat_map(|(phone, own)| own.iter().chain(wanted).map(move |note| (phone, note)));
        let new: Vec<(&String, &Note)> =
            all.filter(|(phone, note)| !self.told.contains(&((*phone).clone(), note.about.clone()))).collect();
        let before = std::mem::take(&mut self.waits);
        let mut due = Vec::new();
        for (phone, note) in new {
            let key = (phone.clone(), note.about.clone());
            let (at, failed) = before.get(&key).copied().unwrap_or((now + GRACE, 0));
            if now >= at {
                due.push(Due { phone: phone.clone(), note: note.clone() });
            }
            self.waits.insert(key, (at, failed));
        }
        Ok(due)
    }

    /// The push service has it, or it was given up.
    pub fn done(&mut self, due: &Due) -> Result<(), String> {
        let key = (due.phone.clone(), due.note.about.clone());
        self.waits.remove(&key);
        self.told.insert(key.clone());
        self.sent.told.push(key);
        let extra = self.sent.told.len().saturating_sub(REMEMBERED);
        self.sent.told.drain(..extra).for_each(|old| {
            self.told.remove(&old);
        });
        self.save()
    }

    /// The push service doesn't have it. Returns whether it is tried again.
    pub fn failed(&mut self, due: &Due, now: Time) -> Result<bool, String> {
        let key = (due.phone.clone(), due.note.about.clone());
        let failed = self.waits.get(&key).map_or(0, |(_, failed)| *failed) + 1;
        if failed >= TRIES {
            return self.done(due).map(|()| false);
        }
        self.waits.insert(key, (now + AGAIN, failed));
        Ok(true)
    }

    fn save(&self) -> Result<(), String> {
        files::write(&self.file, &self.sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phones::{Phones, tests::Folder};
    use types::{Request, Session, Update, recordings};

    const PHONE: &str = "https://web.push.apple.com/a";

    fn ended(id: &str, idle: Time, outcome: Outcome) -> Update {
        let title = format!("About {id}");
        let (idle, outcome, directory) = (Some(idle), Some(outcome), "/work/lamp".to_owned());
        Update::Session(Box::new(Session { id: id.into(), title, idle, outcome, directory, ..Session::default() }))
    }

    fn asked() -> Request {
        Request { session: None, directory: Some("/work/lamp".into()), ..recordings::approval() }
    }

    fn abouts(due: &[Due]) -> Vec<&str> {
        due.iter().map(|due| due.note.about.as_str()).collect()
    }

    #[test]
    fn a_question_about_agents_is_told_as_the_settings_say() {
        let home = Some("/work/lamp".to_owned());
        let question =
            Question { id: "1f".into(), title: "A lot", text: "Go on?".into(), session: "ses_a".into(), home };
        let told = |notifications, muted: &[&str]| {
            let muted = muted.iter().map(|home| (*home).to_owned()).collect();
            super::asked(&question, &Settings { notifications, muted, ..Settings::default() })
        };
        assert_eq!(told(Notifications::Everything, &["/work/other"]).unwrap().about, "talk/1f");
        assert_eq!(told(Notifications::Off, &[]), None);
        assert_eq!(told(Notifications::Everything, &["/work/lamp"]), None);
    }

    #[test]
    fn a_request_is_told_once_also_after_a_restart() {
        let folder = Folder::new();
        let (mut store, settings, phones) = (Store::default(), Settings::default(), [(PHONE.to_owned(), Vec::new())]);
        store.apply(Update::Asked(asked()));
        let mut notes = Notes::read(&folder.0).unwrap();
        assert_eq!(notes.due(&store, &settings, &phones, 0), Ok(Vec::new()));
        assert_eq!(notes.due(&store, &settings, &phones, GRACE - 1), Ok(Vec::new()));
        let due = notes.due(&store, &settings, &phones, GRACE).unwrap();
        assert_eq!(abouts(&due), [format!("request/{}", asked().id)]);
        assert!(due[0].note.message().contains("lamp: waits for you"));
        notes.done(&due[0]).unwrap();
        assert_eq!(notes.due(&store, &settings, &phones, 9 * GRACE), Ok(Vec::new()));
        let mut notes = Notes::read(&folder.0).unwrap();
        assert_eq!(notes.due(&store, &settings, &phones, 10 * GRACE), Ok(Vec::new()));
        assert_eq!(notes.due(&store, &settings, &phones, 12 * GRACE), Ok(Vec::new()));
    }

    #[test]
    fn what_was_answered_is_not_told() {
        let folder = Folder::new();
        let (mut store, settings, phones) = (Store::default(), Settings::default(), [(PHONE.to_owned(), Vec::new())]);
        let mut notes = Notes::read(&folder.0).unwrap();
        store.apply(Update::Asked(asked()));
        assert_eq!(notes.due(&store, &settings, &phones, 0), Ok(Vec::new()));
        store.apply(Update::Answering { request: asked().id, sent: true });
        assert_eq!(notes.due(&store, &settings, &phones, GRACE), Ok(Vec::new()));
        store.apply(Update::Answered(asked().id));
        assert_eq!(notes.due(&store, &settings, &phones, 2 * GRACE), Ok(Vec::new()));
    }

    #[test]
    fn a_message_that_does_not_get_through_is_sent_again_and_then_given_up() {
        let folder = Folder::new();
        let (mut store, settings, phones) = (Store::default(), Settings::default(), [(PHONE.to_owned(), Vec::new())]);
        store.apply(Update::Asked(asked()));
        let mut notes = Notes::read(&folder.0).unwrap();
        notes.due(&store, &settings, &phones, 0).unwrap();
        let mut now = GRACE;
        for turn in 1..=TRIES {
            let due = notes.due(&store, &settings, &phones, now).unwrap();
            assert_eq!(due.len(), 1, "try {turn}");
            assert_eq!(notes.failed(&due[0], now), Ok(turn < TRIES));
            assert_eq!(notes.due(&store, &settings, &phones, now + 1), Ok(Vec::new()));
            now += AGAIN;
        }
        assert_eq!(notes.due(&store, &settings, &phones, now), Ok(Vec::new()));
    }

    #[test]
    fn a_new_phone_is_told_once_to_the_one_before_it_whatever_the_settings_are() {
        let folder = Folder::new();
        let settings = Settings { notifications: Notifications::Off, ..Settings::default() };
        let mut all = Phones::read(&folder.0).unwrap();
        let code = all.new_code(0);
        all.pair(&code, "iPhone", 7).unwrap().unwrap();
        let (new, about) = (paired(&all.all()[0]), format!("paired/{}", all.all()[0].id));
        let phones = [(PHONE.to_owned(), vec![new]), ("https://web.push.apple.com/b".into(), Vec::new())];
        let mut notes = Notes::read(&folder.0).unwrap();
        notes.due(&Store::default(), &settings, &phones, 0).unwrap();
        let due = notes.due(&Store::default(), &settings, &phones, GRACE).unwrap();
        assert_eq!((abouts(&due), &*due[0].phone), (vec![&*about], PHONE));
        notes.done(&due[0]).unwrap();
        assert_eq!(notes.due(&Store::default(), &settings, &phones, 9 * GRACE), Ok(Vec::new()));
    }

    #[test]
    fn the_settings_say_what_is_told() {
        let mut store = Store::default();
        store.apply(Update::Asked(asked()));
        store.apply(ended("failed", 5, Outcome::Failed));
        store.apply(ended("good", 5, Outcome::Succeeded));
        store.apply(ended("stopped", 5, Outcome::Stopped));
        store.apply(ended("old", 1, Outcome::Failed));
        let mut settings = Settings::default();
        let told = |settings: &Settings| -> Vec<String> {
            let mut told: Vec<String> = wanted(&store, settings, 2, 9).into_iter().map(|note| note.about).collect();
            told.sort();
            told
        };
        let request = format!("request/{}", asked().id);
        assert_eq!(told(&settings), ["failed/failed/5".to_owned(), request.clone()]);
        settings.notifications = Notifications::Everything;
        assert_eq!(told(&settings), ["failed/failed/5".to_owned(), "finished/good/5".to_owned(), request]);
        settings.muted.insert("/work/lamp".into());
        assert!(told(&settings).is_empty());
        settings.muted.clear();
        settings.notifications = Notifications::Off;
        assert!(told(&settings).is_empty());
    }

    #[test]
    fn a_reminder_is_told_when_it_is_due_unless_all_is_off() {
        use types::tracker::{self, Author, Mark, MessageRef, Record, Reminder};
        let mark = Mark { by: Author::User, at: 1 };
        let on = MessageRef { session: "ses_a".into(), message: "msg_b".into() };
        let content = Content::Reminder(Reminder { on, at: 50, note: "Look at the lamp".into(), done: true });
        let record = Record {
            id: "reminder_1".into(),
            revision: 1,
            changed_from: None,
            made: mark.clone(),
            changed: mark,
            content,
        };
        let mut store = Store::default();
        store.records.apply(tracker::Update::Record(Box::new(record)));
        let mut settings = Settings::default();
        assert!(wanted(&store, &settings, 2, 49).is_empty());
        let told = wanted(&store, &settings, 2, 50);
        assert_eq!((&*told[0].text, &*told[0].opens), ("Look at the lamp", "message/ses_a/msg_b"));
        assert!(wanted(&store, &settings, 51, 60).is_empty(), "it was due before the phone listened");
        settings.notifications = Notifications::Off;
        assert!(wanted(&store, &settings, 2, 50).is_empty());
    }

    #[test]
    fn a_long_text_is_cut_between_letters() {
        assert_eq!(short("a  b\nc", 9), "a b c");
        assert_eq!(short("żółwżółw", 5), "żółw…");
    }

    #[test]
    fn a_worker_that_asks_waits_for_the_user_until_it_works_again() {
        use types::agents::{Place, Update};
        use types::tracker::{self, Asks, Happened, Task, TaskState, sample};
        let worker = || Author::Agent("ses_w".into());
        let task = |state, session: Option<&str>| {
            Content::Task(Box::new(Task {
                project: "project_1".into(),
                issue: None,
                goal: "Light it".into(),
                agent: None,
                model: None,
                permissions: None,
                place: Place::Folder("/work/lamp".into()),
                check: String::new(),
                state,
                session: session.map(str::to_owned),
                commits: Vec::new(),
                pull_requests: Vec::new(),
                position: 1.0,
            }))
        };
        let event = |text: &str, asks| {
            Content::Event(Event {
                project: "project_1".into(),
                task: Some("task_1".into()),
                who: worker(),
                what: Happened::Asked,
                text: text.into(),
                why: None,
                asks,
                leads_to: None,
                at: 1,
            })
        };
        let store = |state, session, asks| {
            let mut store = Store::default();
            let events = [("event_1", "Light it: Red?"), ("event_2", "Light it: Or blue?")];
            let events =
                events.into_iter().zip(2..).map(|((id, text), at)| sample(id, worker(), at, event(text, asks)));
            for record in std::iter::once(sample("task_1", worker(), 1, task(state, session))).chain(events) {
                store.records.apply(tracker::Update::Record(Box::new(record)));
            }
            store
        };
        let told = |store: &Store| -> Vec<(String, String)> {
            wanted(store, &Settings::default(), 0, 10).into_iter().map(|note| (note.text, note.opens)).collect()
        };
        let mut waits = store(TaskState::NeedsUser, Some("ses_w"), Some(Asks::Answer));
        assert_eq!(told(&waits), [("Light it: Or blue?".to_owned(), "session/ses_w".to_owned())], "only the newest");
        waits.apply(Update::Works { session: "ses_w".into(), works: true });
        assert_eq!(told(&waits), [], "it was answered");
        let agrees = store(TaskState::NeedsUser, None, None);
        assert_eq!(told(&agrees), [("Light it: Or blue?".to_owned(), "home".to_owned())]);
        assert_eq!(told(&store(TaskState::NeedsUser, Some("ses_w"), None)), [], "an approval says it itself");
        assert_eq!(told(&store(TaskState::Done, Some("ses_w"), Some(Asks::Answer))), []);
        let off = Settings { notifications: Notifications::Off, ..Settings::default() };
        assert!(wanted(&store(TaskState::NeedsUser, None, None), &off, 0, 10).is_empty());
    }

    #[test]
    fn a_duel_says_that_it_waits_and_not_whose_an_attempt_is() {
        use types::agents::Place;
        use types::tracker::{self, Author, Duel, Task, TaskState, sample};
        let mut store = Store::default();
        let mut blind = types::Blind::default();
        let model = |id: &str| types::ModelChoice { provider: "pond".into(), id: id.into(), effort: None };
        let duel = Duel {
            project: "project_1".into(),
            task: "task_given".into(),
            attempts: vec!["task_a".into(), "task_b".into()],
            kind_of_work: "tests".into(),
            choice: None,
        };
        let task = |state, session: &str| {
            Content::Task(Box::new(Task {
                project: "project_1".into(),
                issue: None,
                goal: "Light it".into(),
                agent: None,
                model: None,
                permissions: None,
                place: Place::Folder("/work/lamp".into()),
                check: String::new(),
                state,
                session: Some(session.into()),
                commits: Vec::new(),
                pull_requests: Vec::new(),
                position: 1.0,
            }))
        };
        let mut hear = |store: &mut Store, id: &str, content| {
            let record = sample(id, Author::User, 1, content);
            let (told, _) = blind.hear_tracker(tracker::Update::Record(Box::new(record)));
            told.into_iter().for_each(|update| store.records.apply(update));
        };
        hear(&mut store, "duel_1", Content::Duel(duel.clone()));
        hear(&mut store, "task_a", task(TaskState::Done, "ses_duel_a"));
        hear(&mut store, "task_b", task(TaskState::NeedsUser, "ses_duel_b"));
        let failed = Session { model: Some(model("heron-2")), title: "Attempt A".into(), ..Session::default() };
        let failed = Session { id: "ses_duel_a".into(), idle: Some(5), outcome: Some(Outcome::Failed), ..failed };
        for update in blind.hear(Update::Session(Box::new(failed))) {
            store.apply(update);
        }
        let texts = |store: &Store| -> Vec<String> {
            wanted(store, &Settings::default(), 0, 10).into_iter().map(|note| note.text).collect()
        };
        assert_eq!(texts(&store), ["Attempt B in a duel needs you."], "nothing of one that is through already");
        let through = sample("task_b", Author::User, 2, task(TaskState::Done, "ses_duel_b"));
        let (told, _) = blind.hear_tracker(tracker::Update::Record(Box::new(through)));
        told.into_iter().for_each(|update| store.records.apply(update));
        assert_eq!(texts(&store), ["All attempts in a duel are through, and you choose."]);
        // After the choice they are conversations like any other, and the user knows how they ended.
        let decided = Duel { choice: Some(tracker::Verdict::Tie), ..duel };
        let (told, said) = blind.hear_tracker(tracker::Update::Record(Box::new(sample(
            "duel_1",
            Author::User,
            9,
            Content::Duel(decided),
        ))));
        told.into_iter().for_each(|update| store.records.apply(update));
        said.into_iter().for_each(|update| store.apply(update));
        assert!(store.session("ses_duel_a").unwrap().unread());
        assert_eq!(texts(&store), [""; 0]);
    }
}
