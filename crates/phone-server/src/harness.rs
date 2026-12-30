//! Listens to OpenCode for the phones that are locked: what there is to tell them, and which folders have work in them.
//! The page has its own connection, which goes through `server.rs`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use opencode::Opencode;
use types::tracker::{self, Tracker as _};
use types::{Agents as _, Blind, Command, Plan, Settings, Store, Ticket, Time, Update};

use crate::files;
use crate::notes::{self, Due, Notes, paired};
use crate::phones::Phones;
use crate::push::{Failure, Sender};
use crate::questions::Questions;

/// How often to look whether something is due, when nothing else happens.
const TICK: Duration = Duration::from_millis(500);
/// How often to look for OpenCode at another address while it doesn't answer.
const LOOK: Duration = Duration::from_secs(5);

/// How to reach OpenCode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstream {
    /// The host with its port.
    pub host: String,
    /// The `Authorization` header.
    pub auth: Option<String>,
}

/// What the program knows about OpenCode, for all of its threads.
/// Lets the program end only when it isn't between sending a notification and writing that down. Otherwise the phone would
/// get it again after the next start. After a crash in that moment it does.
#[derive(Default)]
pub struct Sending {
    now: Mutex<()>,
    ends: AtomicBool,
}

impl Sending {
    /// `None`: the program ends, and nothing more is sent.
    fn begin(&self) -> Option<MutexGuard<'_, ()>> {
        let sends = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        (!self.ends.load(Ordering::SeqCst)).then_some(sends)
    }

    /// Waits until the one that is being sent is written down. No other one begins after it.
    pub fn end(&self) {
        self.ends.store(true, Ordering::SeqCst);
        drop(self.now.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

pub struct Harness {
    upstream: RwLock<Upstream>,
    folders: RwLock<HashSet<String>>,
    /// Where OpenCode reads settings from.
    settings: RwLock<HashSet<String>>,
    limits: Mutex<Read>,
    /// Rings when the limits were read.
    read: Condvar,
}

/// The limits of the user's subscriptions. Programs on this computer tell them, so a phone can't ask by itself.
#[derive(Clone, Default)]
pub struct Limits {
    pub plans: Vec<Plan>,
    /// Why some may be missing.
    pub problem: Option<String>,
}

#[derive(Default)]
struct Read {
    limits: Limits,
    at: Option<Instant>,
    /// A phone wants to know them.
    wanted: bool,
}

/// The limits that were read this long ago are good enough. Reading them starts programs.
const FRESH: Duration = Duration::from_secs(60);
/// How long a phone waits for them.
const READING: Duration = Duration::from_secs(45);

pub fn now() -> Time {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.expect("the clock is before 1970").as_millis() as Time
}

/// Finds OpenCode, and connects to it.
fn find() -> Result<(Upstream, Opencode), String> {
    let server = opencode::find_server()?;
    let host = server.base.strip_prefix("http://").map(|rest| rest.rsplit('@').next().expect("one at least"));
    let host = host.filter(|host| !host.contains('/')).ok_or_else(|| {
        format!(
            "{} isn't an address like http://127.0.0.1:4096, and no other is supported.",
            opencode::address(&server)
        )
    })?;
    let upstream = Upstream { host: host.to_owned(), auth: server.auth_header().map(str::to_owned) };
    Ok((upstream, Opencode::new(server)))
}

/// The window's settings, read again when the file changes.
pub struct Chosen {
    file: PathBuf,
    changed: Option<SystemTime>,
    pub settings: Settings,
}

impl Chosen {
    pub fn read(file: &Path) -> Result<Chosen, String> {
        let settings = files::read(file)?.unwrap_or_default();
        Ok(Chosen { file: file.to_owned(), changed: changed(file), settings })
    }

    /// With a mistake in the file, the last ones that could be read stay, and the mistake is said once.
    pub fn refresh(&mut self) {
        let now = changed(&self.file);
        if now == self.changed {
            return;
        }
        self.changed = now;
        match files::read(&self.file) {
            Ok(settings) => self.settings = settings.unwrap_or_default(),
            Err(problem) => eprintln!("{problem}. The settings from before stay."),
        }
    }
}

fn changed(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|about| about.modified()).ok()
}

impl Harness {
    pub fn upstream(&self) -> Upstream {
        self.upstream.read().expect("nobody panics while holding it").clone()
    }

    /// Whether OpenCode has a project or a conversation in `folder`.
    pub fn knows(&self, folder: &str) -> bool {
        self.folders.read().expect("nobody panics while holding it").contains(folder)
    }

    /// `folder` was made just now.
    pub fn learn(&self, folder: String) {
        self.folders.write().expect("nobody panics while holding it").insert(folder);
    }

    /// OpenCode reads settings from `folders`.
    pub fn learn_settings(&self, folders: Vec<String>) {
        self.settings.write().expect("nobody panics while holding it").extend(folders);
    }

    pub fn has_settings(&self, folder: &str) -> bool {
        self.settings.read().expect("nobody panics while holding it").contains(folder)
    }

    /// The limits, read anew when they are old. Waits for them.
    pub fn limits(&self) -> Limits {
        let old = |read: &mut Read| read.at.is_none_or(|at| at.elapsed() > FRESH);
        let mut read = self.limits.lock().expect("nobody panics while holding it");
        if old(&mut read) {
            read.wanted = true;
            let waited = self.read.wait_timeout_while(read, READING, |read| old(read));
            read = waited.expect("nobody panics while holding it").0;
            if old(&mut read) {
                let problem = Some("The computer didn't read the limits in time.".to_owned());
                return Limits { problem, ..read.limits.clone() };
            }
        }
        read.limits.clone()
    }

    /// Connects, and listens in a thread of its own from then on.
    pub fn start(
        phones: Arc<Mutex<Phones>>,
        sender: Arc<Sender>,
        notes: Notes,
        chosen: Chosen,
        records: ::tracker::Connection,
        sending: Arc<Sending>,
        questions: Arc<Questions>,
    ) -> Result<Arc<Harness>, String> {
        let (upstream, opencode) = find()?;
        let harness = Arc::new(Harness {
            upstream: RwLock::new(upstream),
            folders: RwLock::default(),
            settings: RwLock::default(),
            limits: Mutex::default(),
            read: Condvar::new(),
        });
        let mut listener = Listener {
            harness: harness.clone(),
            blind: Blind::default(),
            store: Store::default(),
            records,
            asked: None,
            phones,
            sender,
            notes,
            chosen,
            sending,
            questions,
        };
        std::thread::Builder::new()
            .name("listener".into())
            .spawn(move || listener.listen(opencode))
            .map_err(|problem| format!("No thread to listen to OpenCode: {problem}"))?;
        Ok(harness)
    }
}

struct Listener {
    harness: Arc<Harness>,
    /// No notification says whose an attempt in a duel is before the user has chosen.
    blind: Blind,
    store: Store,
    records: ::tracker::Connection,
    /// The command that reads the limits, while it is on its way.
    asked: Option<Ticket>,
    phones: Arc<Mutex<Phones>>,
    sender: Arc<Sender>,
    notes: Notes,
    chosen: Chosen,
    sending: Arc<Sending>,
    questions: Arc<Questions>,
}

fn connect(opencode: &mut Opencode) -> Receiver<()> {
    let (ring, rings) = channel();
    // Nobody listens any more when another address was found.
    opencode.connect(Arc::new(move || ring.send(()).unwrap_or(())));
    rings
}

impl Listener {
    fn listen(&mut self, mut opencode: Opencode) {
        // A reminder is due by the clock, so nobody has to wake this thread for the records.
        self.records.connect(Arc::new(|| {}));
        let mut rings = connect(&mut opencode);
        let mut looked = Instant::now();
        loop {
            // A ring, or some time passed: both are a reason to look.
            rings.recv_timeout(TICK).ok();
            while rings.try_recv().is_ok() {}
            self.hear(opencode.poll());
            let records = self.records.poll();
            self.hear_records(records);
            for command in self.names() {
                opencode.send(command);
            }
            let wants = std::mem::take(&mut self.limits().wanted);
            if wants && self.asked.is_none() {
                self.asked = Some(opencode.send(Command::Limits));
            }
            if self.store.offline.is_some() && looked.elapsed() >= LOOK {
                looked = Instant::now();
                // It may have come back with another port or password. While it isn't there, the adapter tries on.
                if let Ok((upstream, found)) = find()
                    && upstream != self.harness.upstream()
                {
                    eprintln!("OpenCode is at {} now.", upstream.host);
                    *self.harness.upstream.write().expect("nobody panics while holding it") = upstream;
                    let records = std::mem::take(&mut self.store.records);
                    (self.store, opencode) = (Store::default(), found);
                    self.store.records = records;
                    self.asked = None;
                    rings = connect(&mut opencode);
                }
            }
            self.chosen.refresh();
            if let Err(problem) = self.tell() {
                eprintln!("{problem}");
            }
        }
    }

    fn hear_records(&mut self, updates: Vec<tracker::Update>) {
        for update in updates {
            let (told, said) = self.blind.hear_tracker(update);
            told.into_iter().for_each(|update| self.store.records.apply(update));
            said.into_iter().for_each(|update| self.store.apply(update));
        }
    }

    fn hear(&mut self, updates: Vec<Update>) {
        // A folder stays known after its last conversation is gone, as it does in OpenCode.
        let folders = updates.iter().flat_map(|update| match update {
            Update::Projects(projects) => projects.iter().map(|project| project.directory.clone()).collect(),
            Update::Session(session) => vec![session.directory.clone()],
            _ => Vec::new(),
        });
        self.harness.folders.write().expect("nobody panics while holding it").extend(folders);
        let mut read = false;
        for update in updates {
            if self.limits_in(&update) {
                // They are for the phone. In the store they would tell when a used-up limit renews, and a notification that was
                // sent without that would be sent again.
                read = true;
                continue;
            }
            self.blind.hear(update).into_iter().for_each(|update| self.store.apply(update));
        }
        if read {
            self.asked = None;
            self.limits().at = Some(Instant::now());
            self.harness.read.notify_all();
        }
    }

    /// Asks what the models in a duel are called, so that no notification says it. What else the filter wants would read a
    /// conversation again, which nobody looks at here.
    fn names(&mut self) -> Vec<Command> {
        let mut wanted = self.blind.commands();
        wanted.retain(|command| matches!(command, Command::Catalog { .. }));
        wanted
    }

    fn limits(&self) -> MutexGuard<'_, Read> {
        self.harness.limits.lock().expect("nobody panics while holding it")
    }

    /// Keeps the limits that a phone waits for. What couldn't be read is told after them, in the same go. Returns whether
    /// `update` was about them.
    fn limits_in(&mut self, update: &Update) -> bool {
        match update {
            Update::Limits(plans) => self.limits().limits = Limits { plans: plans.clone(), problem: None },
            Update::Refused { ticket, why } if self.asked == Some(*ticket) => {
                self.limits().limits.problem = Some(why.words().to_owned());
            }
            _ => return false,
        }
        true
    }

    fn tell(&mut self) -> Result<(), String> {
        let phones = || self.phones.lock().expect("nobody panics while holding it");
        phones().end_old(now())?;
        let listening: Vec<_> = phones().all().iter().filter(|phone| phone.push.is_some()).cloned().collect();
        let push = |phone: &crate::phones::Phone| phone.push.clone().expect("only those are listed");
        let asked = self.questions.open();
        let asked: Vec<_> = asked.iter().filter_map(|question| notes::asked(question, &self.chosen.settings)).collect();
        let own = |phone: &crate::phones::Phone| {
            phones().newer(phone).into_iter().map(paired).chain(asked.iter().cloned()).collect()
        };
        let addresses: Vec<_> = listening.iter().map(|phone| (push(phone).endpoint, own(phone))).collect();
        let due = self.notes.due(&self.store, &self.chosen.settings, &addresses, now())?;
        let mut gone = HashSet::new();
        for Due { phone: address, note } in due {
            if gone.contains(&address) {
                continue;
            }
            // Until the answer is written down.
            let Some(_sends) = self.sending.begin() else { return Ok(()) };
            let phone = listening.iter().find(|phone| push(phone).endpoint == address).expect("it is one of them");
            let topic = topic(&note.about);
            let sent = self.sender.send(&push(phone), &topic, &note.message(), now());
            let due = Due { phone: address, note };
            match sent {
                Ok(()) => self.notes.done(&due)?,
                Err(Failure::Gone) => {
                    eprintln!("{} doesn't take notifications any more.", phone.name);
                    phones().subscribe(phone, None)?;
                    gone.insert(due.phone);
                }
                Err(Failure::Other(problem)) => {
                    let again = if self.notes.failed(&due, now())? { "It is tried again." } else { "It is given up." };
                    eprintln!("A notification for {} wasn't sent. {problem} {again}", phone.name);
                }
            }
        }
        Ok(())
    }
}

/// The name of a message at the push service, which takes 32 letters at most. It says nothing about the content.
fn topic(about: &str) -> String {
    let hash = ring::digest::digest(&ring::digest::SHA256, about.as_bytes());
    hash.as_ref()[..16].iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use types::tracker::{Author, Content, Duel, sample};
    use types::{ModelChoice, Session};

    use super::*;
    use crate::phones::tests::Folder;

    fn listener(folder: &Path) -> Listener {
        let upstream = Upstream { host: "127.0.0.1:1".into(), auth: None };
        Listener {
            harness: Arc::new(Harness {
                upstream: RwLock::new(upstream),
                folders: RwLock::default(),
                settings: RwLock::default(),
                limits: Mutex::default(),
                read: Condvar::new(),
            }),
            blind: Blind::default(),
            store: Store::default(),
            records: ::tracker::Connection::new(folder.join("tracker.json")),
            asked: None,
            phones: Arc::new(Mutex::new(Phones::read(folder).unwrap())),
            sender: Arc::new(Sender::new(folder, None).unwrap()),
            notes: Notes::read(folder).unwrap(),
            sending: Arc::default(),
            questions: Arc::default(),
            chosen: Chosen::read(&folder.join("settings.json")).unwrap(),
        }
    }

    /// A notification about a used-up limit is known by when that renews, as the provider's refusal said it.
    #[test]
    fn a_limit_that_the_phone_asked_for_changes_no_notification() {
        let folder = Folder::new();
        let mut listener = listener(&folder.0);
        let used_up = types::UsedUp { provider: "pond".into(), limit: Some("Week".into()), renews: None };
        let halted = Some(types::Halted { why: types::Halt::UsedUp(used_up), until: None });
        listener.hear(vec![Update::Session(Box::new(Session { id: "ses_a".into(), halted, ..Session::default() }))]);
        let about = |listener: &Listener| {
            let all = notes::wanted(&listener.store, &types::Settings::default(), 0, 1);
            all.into_iter().map(|note| note.about).collect::<Vec<_>>()
        };
        let before = about(&listener);
        assert_eq!(before.len(), 1);
        let limit = types::Limit { name: "Week".into(), used_up: true, renews: Some(9), ..types::Limit::default() };
        let plan = types::Plan { provider: "pond".into(), limits: vec![limit], ..types::Plan::default() };
        listener.hear(vec![Update::Limits(vec![plan])]);
        assert_eq!(about(&listener), before);
        assert_eq!(listener.limits().limits.plans.len(), 1, "the phone gets them");
    }

    #[test]
    fn what_the_notes_are_made_of_doesnt_say_whose_an_attempt_is() {
        let folder = Folder::new();
        let mut listener = listener(&folder.0);
        let model = ModelChoice { provider: "pond".into(), id: "heron-2".into(), effort: None };
        let session = |id: &str| Session { id: id.into(), model: Some(model.clone()), ..Session::default() };
        let hear = |listener: &mut Listener, id: &str| {
            listener.hear(vec![Update::Session(Box::new(session(id)))]);
            format!("{:?}", listener.store.session(id).expect("it was told"))
        };
        assert!(hear(&mut listener, "ses_other").contains("heron"), "a conversation outside of a duel says it");
        assert!(!hear(&mut listener, "ses_duel_a").contains("heron"));
        // The records go the same way: an attempt's task names the model that the user gave it.
        let duel = Duel {
            project: "project_1".into(),
            task: "task_given".into(),
            attempts: vec!["task_a".into(), "task_b".into()],
            kind_of_work: "tests".into(),
            choice: None,
        };
        let task = tracker::Task {
            project: "project_1".into(),
            issue: None,
            goal: "Light it".into(),
            agent: None,
            model: Some(model.clone()),
            permissions: None,
            place: types::agents::Place::Folder("/work/lamp".into()),
            check: String::new(),
            state: tracker::TaskState::Working,
            session: Some("ses_duel_a".into()),
            commits: Vec::new(),
            pull_requests: Vec::new(),
            position: 1.0,
        };
        let record = |id, content| tracker::Update::Record(Box::new(sample(id, Author::User, 1, content)));
        listener
            .hear_records(vec![record("duel_1", Content::Duel(duel)), record("task_a", Content::Task(Box::new(task)))]);
        let told = format!("{:?}", listener.store.records.get("task_a").expect("it was told"));
        assert!(told.contains("Light it") && !told.contains("heron"), "{told}");
        assert_eq!(listener.names(), [Command::Catalog { directory: "/work/lamp".into() }]);
    }
}
