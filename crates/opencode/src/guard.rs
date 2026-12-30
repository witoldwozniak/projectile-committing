//! Keeps what the settings and an agent deny in force for every session with a permission mode. OpenCode puts a session's
//! rules behind both and lets the last one win, so they have to be repeated there, and kept up to date.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use opencode_kit::async_task::sleep_async;
use opencode_kit::client::Server;
use opencode_kit::integration::location_query;
use opencode_kit::wire_error::{WireError, WireKind};
use rune_core::time::Instant;
use serde_json::{Value, json};
use types::Author;
use types::agents::{PermissionMode, Refusal};

use crate::authors;
use crate::calls::{Heard, refusal};
use crate::display;
use crate::going_back::Lost;
use crate::outdated;
use crate::permissions;
use crate::reasons::plain;
use crate::server::encode;

/// The part of OpenCode that puts the settings into its agents. Before it stands on the list of plugins, the server
/// answers with agents that nothing was put into.
const SETTINGS: &str = "opencode.config.agent";
/// The names of the files with settings.
const NAMES: [&str; 2] = ["opencode.json", "opencode.jsonc"];
/// How often, and how far apart, a server that isn't ready is asked again.
const TRIES: usize = 30;
const TRY_AGAIN: Duration = Duration::from_millis(200);
/// How long a server may take to load a folder. A slow computer needs several seconds after a start of the server.
pub const STARTING: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 30 });
/// How long a message in an older conversation waits at most to learn which agent the server takes by itself.
pub const QUICK: Duration = Duration::from_secs(1);
/// How long the first message of a new one does, once the server has loaded the folder. Without its agent the conversation
/// isn't known as whose it is, for good once it is answered, and a computer that just started is slow.
const PATIENT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 });
/// How long the settings may name another agent than the server's list. Then they name one that isn't there.
const UNSETTLED: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 2 });
/// After this the person hears what their message waits for.
const NOTICED: Duration = Duration::from_secs(1);
/// A file that is being saved can be read a moment later.
const SAVING: usize = 4;

/// Why something wasn't done.
pub enum Stopped {
    Wire(WireError),
    /// What the agent may not do couldn't be read, so its permission mode can't be set safely.
    Rules(String),
    /// Full access was asked for while these files of the settings can't be read.
    Unreadable(Vec<String>),
    /// The person stopped it while it was on its way.
    ByPerson,
    /// The server doesn't have this agent. These files switch it off, or can't be read and may describe it.
    Agent {
        agent: String,
        off: Vec<String>,
        unreadable: Vec<String>,
    },
    /// The server doesn't have this model now.
    Model(String),
    /// The server didn't get done with loading the folder.
    Starting,
}

impl From<WireError> for Stopped {
    fn from(error: WireError) -> Stopped {
        Stopped::Wire(error)
    }
}

pub const STOPPED: &str = "You stopped it before the agent read it.";

impl Stopped {
    pub fn why(&self) -> Refusal {
        match self {
            Stopped::Wire(error) => refusal(error),
            Stopped::Rules(why) => Refusal::Failed(format!(
                "Nothing was started, because what the settings forbid the agent isn't known for sure: {}.",
                why.trim_end_matches('.')
            )),
            Stopped::Unreadable(files) => Refusal::Failed(format!(
                "Full access has to wait: {} can't be read, so what it forbids isn't known.",
                files.join(" and ")
            )),
            Stopped::ByPerson => Refusal::Failed(STOPPED.into()),
            Stopped::Agent { agent, off, unreadable } => {
                let files = |files: &[String]| files.join(" and ");
                let (why, how) = if !off.is_empty() {
                    (format!("is switched off ({})", files(off)), "Pick another one, or switch it on")
                } else if !unreadable.is_empty() {
                    (
                        format!("isn't there, and {} can't be read", files(unreadable)),
                        "Pick another one, or mend the file",
                    )
                } else {
                    ("isn't there".to_owned(), "Pick another one")
                };
                Refusal::Failed(format!("Nobody would answer: the agent \"{agent}\" {why}. {how}."))
            }
            Stopped::Model(model) => Refusal::Failed(format!("The model {model} isn't available right now.")),
            Stopped::Starting => {
                Refusal::Failed("The agents are still starting after half a minute. Try again in a moment.".into())
            }
        }
    }

    /// The same for the session `title`, which wasn't told anything: only its rules couldn't be brought up to date.
    pub fn why_not_new(&self, title: &str, works: bool) -> String {
        let why = match self {
            Stopped::Rules(why) => {
                format!("what the settings forbid now isn't known for sure: {}.", why.trim_end_matches('.'))
            }
            other => other.why().words().to_owned(),
        };
        if works {
            format!("{title} works on under the rules it had, because {why} Stop it if something was forbidden since.")
        } else {
            format!("{title} keeps the rules it had for now, because {why}")
        }
    }
}

/// What the server says about the agents of a folder.
#[derive(Clone)]
struct Facts {
    agents: Value,
    /// Files of the settings that are there, but not in what the server read.
    unreadable: Vec<String>,
    read: Instant,
}

/// A folder and an agent in it. `None` stands for the one that OpenCode takes by itself.
type Place = (String, Option<String>);

/// What the calls of all sessions share.
#[derive(Default)]
pub struct Shared {
    /// By folder.
    facts: Mutex<HashMap<String, Facts>>,
    /// The rules of each agent, by folder and agent, when all settings could be read the last time.
    known: Mutex<HashMap<Place, Vec<Value>>>,
    /// Messages on their way that the person stopped, also those that tell an agent to go on.
    stopped: Mutex<HashSet<String>>,
    /// Sessions whose agent the person stopped, until they want it to work again. What waits must not wake it.
    halted: Mutex<HashSet<String>>,
    /// Tells the window something while a call goes on.
    aside: Option<Box<dyn Fn(Heard) + Send + Sync>>,
    /// What the person was told last that a step back or forward would overwrite, by session, with the message to go back
    /// to. None for a step forward.
    named: Mutex<HashMap<String, (Option<String>, Lost)>>,
    /// The files of requests that wait.
    pub asked: outdated::Asked,
    /// How many looks at something were begun.
    looks: AtomicU64,
    /// The folders in which the server found a repository, so that an empty list of changes means that there are none.
    pub repositories: Mutex<HashSet<String>>,
    /// The folder in which each command in the background was found, by its id. Its conversation can move to another one.
    pub shells: Mutex<HashMap<String, String>>,
    /// Those that the server lists as running, and that it doesn't run.
    pub ended: Mutex<HashSet<String>>,
}

pub(crate) fn hold<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().expect("nobody panics while holding it")
}

impl Shared {
    /// With somebody to tell something to while a call goes on.
    pub fn telling(aside: impl Fn(Heard) + Send + Sync + 'static) -> Shared {
        Shared { aside: Some(Box::new(aside)), ..Shared::default() }
    }

    /// Tells the window `heard` before the call is done.
    pub fn say(&self, heard: Heard) {
        if let Some(tell) = &self.aside {
            tell(heard);
        }
    }

    /// The number of a look that begins now. What a later one brings is newer: every change is followed by another look.
    pub fn look(&self) -> u64 {
        self.looks.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Whether the step may be done although it overwrites `lost`. When not, the person is told of `lost`, and a later
    /// `overwrite` covers that and nothing else.
    pub fn may_overwrite(&self, session: &str, to: Option<&str>, overwrite: bool, lost: &Lost) -> bool {
        let mut named = hold(&self.named);
        let told = named.get(session).filter(|(step, _)| step.as_deref() == to).map(|(_, told)| told);
        if lost.is_empty() || overwrite && told.is_some_and(|told| lost.is_known(told)) {
            return true;
        }
        named.insert(session.to_owned(), (to.map(str::to_owned), lost.clone()));
        false
    }

    /// The step was done, so the next one is asked about anew.
    pub fn went(&self, session: &str) {
        hold(&self.named).remove(session);
    }

    pub fn stop(&self, message: &str) {
        hold(&self.stopped).insert(message.to_owned());
    }

    /// It is wanted again.
    pub fn begin(&self, message: &str) {
        hold(&self.stopped).remove(message);
    }

    pub fn halt(&self, session: &str) {
        hold(&self.halted).insert(session.to_owned());
    }

    pub fn wake(&self, session: &str) {
        hold(&self.halted).remove(session);
    }

    pub fn is_halted(&self, session: &str) -> bool {
        hold(&self.halted).contains(session)
    }

    pub fn is_stopped(&self, message: &str) -> bool {
        hold(&self.stopped).contains(message)
    }
}

impl Shared {
    /// What the agents of `directory` may do, when nothing about it is in doubt.
    fn learn(&self, directory: &str, agents: &Value) {
        let mut known = hold(&self.known);
        known.retain(|(folder, _), _| folder != directory);
        let rows = agents.as_array().into_iter().flatten();
        let names = rows.filter_map(|row| row["id"].as_str()).map(Some).chain([None]);
        for agent in names {
            if let Ok(rules) = permissions::of_agent(agents, agent) {
                known.insert((directory.to_owned(), agent.map(str::to_owned)), rules);
            }
        }
    }
}

/// What the window has to say about a folder's settings.
pub struct Looked {
    pub directory: String,
    /// Files that couldn't be read. Empty when all is well.
    pub unreadable: Vec<String>,
    /// Whether a session there has full access now.
    pub full: bool,
}

/// Waits while the server loads a folder.
pub struct Loading<'a> {
    shared: &'a Shared,
    directory: &'a str,
    /// The message that can't be sent before that.
    message: Option<&'a str>,
    began: Instant,
    is_told: bool,
}

impl<'a> Loading<'a> {
    pub fn new(shared: &'a Shared, directory: &'a str, message: Option<&'a str>) -> Loading<'a> {
        Loading { shared, directory, message, began: Instant::now(), is_told: false }
    }

    /// A moment, unless it took too long already or the person doesn't want the message sent any more.
    pub async fn wait(&mut self) -> Result<(), Stopped> {
        if self.message.is_some_and(|message| self.shared.is_stopped(message)) {
            return Err(Stopped::ByPerson);
        }
        if self.began.elapsed() >= STARTING {
            return Err(Stopped::Starting);
        }
        if self.message.is_some() && !self.is_told && self.began.elapsed() >= NOTICED {
            self.is_told = true;
            self.tell(true);
        }
        sleep_async(TRY_AGAIN).await;
        Ok(())
    }

    fn tell(&self, loads: bool) {
        self.shared.say(Heard::Loads { directory: self.directory.to_owned(), loads });
    }
}

impl Drop for Loading<'_> {
    fn drop(&mut self) {
        if self.is_told {
            self.tell(false);
        }
    }
}

/// Whether the server is still loading a folder with these `plugins`. It lists them, its own among them, only when all are
/// there, and has no models before that.
fn loads(plugins: &Value) -> bool {
    plugins["data"].as_array().is_some_and(Vec::is_empty)
}

pub async fn is_loading(server: &Server, directory: &str) -> Result<bool, WireError> {
    server.get_ready(&format!("/api/plugin{}", location_query(Some(directory)))).await.map(|plugins| loads(&plugins))
}

/// Who answers in a folder when nobody picks an agent.
#[derive(Clone, Debug, PartialEq)]
pub enum Answers {
    Agent(String),
    /// These files with settings can't be read, and may name another one.
    Unreadable(Vec<String>),
    /// The settings name one that isn't there, or can't answer the person. Another one does.
    Unfit,
    /// None can answer the person. These files switch some off.
    Nobody(Vec<String>),
    /// The folder isn't there any more.
    NoFolder,
    /// The server didn't say in time.
    Unknown,
}

/// Why it can't be told now which agent the server takes by itself.
enum Untold {
    /// The server still loads the folder.
    Loading,
    /// It didn't answer, or not with what was asked for.
    Silent,
    /// Nothing listens there.
    Gone,
    /// Its settings and its agents don't fit together. When that stays so, this is what it means.
    Unsettled(Answers),
    NoFolder,
    /// The person doesn't want the message sent any more.
    Stopped,
}

/// Several questions in a row, and how long to wait for their answers.
struct Questions<'a> {
    /// For all of them.
    end: Instant,
    /// For a single one.
    each: Duration,
    /// The message that waits for them. When the person stops it, nothing more is asked.
    message: Option<(&'a Shared, &'a str)>,
    /// What was answered, by path. After one that fails only the rest is asked again.
    kept: HashMap<String, Value>,
}

impl Questions<'_> {
    fn until(end: Instant) -> Questions<'static> {
        Questions { end, each: Duration::MAX, message: None, kept: HashMap::new() }
    }

    async fn get(&mut self, server: &Server, path: String) -> Result<Value, Untold> {
        if let Some(known) = self.kept.get(&path) {
            return Ok(known.clone());
        }
        let answer = ask(server, "GET", &path, None, self.left()?).await?;
        self.kept.insert(path, answer.clone());
        Ok(answer)
    }

    /// For the next one.
    fn left(&self) -> Result<Duration, Untold> {
        if self.message.is_some_and(|(shared, message)| shared.is_stopped(message)) {
            return Err(Untold::Stopped);
        }
        let left = self.end.checked_duration_since(Instant::now()).ok_or(Untold::Silent)?;
        Ok(left.min(self.each))
    }
}

async fn ask(
    server: &Server,
    method: &'static str,
    path: &str,
    body: Option<Value>,
    most: Duration,
) -> Result<Value, Untold> {
    match server.plugin_request(method, path, body, None, &[], Some(most)).await {
        Ok((status, body, _)) if (200..300).contains(&status) => Ok(body.unwrap_or_default()),
        // It says so while it starts itself.
        Ok((503, ..)) => Err(Untold::Loading),
        Ok((_, Some(body), _)) if body["_tag"] == NO_FOLDER => Err(Untold::NoFolder),
        Ok(_) => Err(Untold::Silent),
        Err(why) => {
            let kind = WireError::parse(&why).map(|error| error.kind);
            Err(if matches!(kind, Some(WireKind::Unreachable(_))) { Untold::Gone } else { Untold::Silent })
        }
    }
}

/// Asks something that can be done without. `None` when there was no good answer by `end`, so that it holds up nobody.
pub async fn quick(
    server: &Server,
    method: &'static str,
    path: &str,
    body: Option<Value>,
    end: Instant,
) -> Option<Value> {
    ask(server, method, path, body, Questions::until(end).left().ok()?).await.ok()
}

/// The agent that OpenCode takes by itself in `directory`, before `message` begins a conversation there. It waits until the
/// server has loaded the folder, and tries again what fails.
pub async fn agent_for_new(
    server: &Server,
    shared: &Shared,
    directory: &str,
    message: &str,
) -> Result<Answers, Stopped> {
    let mut loading = Loading::new(shared, directory, Some(message));
    // Of the folder, as far as anybody knows.
    let mut loaded = Instant::now();
    let mut unsettled = None;
    // The person can stop the message only between two questions, so they are short at first.
    let mut questions =
        Questions { each: QUICK, message: Some((shared, message)), ..Questions::until(loaded + PATIENT) };
    loop {
        questions.end = loaded + PATIENT;
        match told(server, directory, &mut questions).await {
            Ok(answers) => return Ok(answers),
            // The message can't be sent either, and that says why.
            Err(Untold::Gone) => return Ok(Answers::Unknown),
            Err(Untold::NoFolder) => return Ok(Answers::NoFolder),
            Err(Untold::Loading) => {
                questions.kept.clear();
                loaded = Instant::now();
            }
            Err(Untold::Silent) => questions.each *= 2,
            Err(Untold::Stopped) => return Err(Stopped::ByPerson),
            Err(Untold::Unsettled(answers)) => {
                questions.kept.clear();
                if unsettled.get_or_insert_with(Instant::now).elapsed() >= UNSETTLED {
                    return Ok(answers);
                }
            }
        }
        if loaded.elapsed() >= PATIENT {
            return Ok(Answers::Unknown);
        }
        match loading.wait().await {
            Err(Stopped::Starting) => return Ok(Answers::Unknown),
            waited => waited?,
        }
    }
}

/// The same for a conversation that is there already, by `end`.
pub async fn default_agent(server: &Server, directory: &str, end: Instant) -> Option<String> {
    match told(server, directory, &mut Questions::until(end)).await {
        Ok(Answers::Agent(agent)) => Some(agent),
        _ => None,
    }
}

async fn told(server: &Server, directory: &str, questions: &mut Questions<'_>) -> Result<Answers, Untold> {
    let query = location_query(Some(directory));
    // Until then the list has only the agents that OpenCode brings.
    if loads(&questions.get(server, format!("/api/plugin{query}")).await?) {
        return Err(Untold::Loading);
    }
    let agents = questions.get(server, format!("/api/agent{query}")).await?;
    let settings = questions.get(server, format!("/api/config{query}")).await?;
    let files = all_left_out(server, directory, &settings, questions).await?;
    if !files.is_empty() {
        return Ok(Answers::Unreadable(files));
    }
    let agents = &agents["data"];
    permissions::default_agent(agents, &settings).map(Answers::Agent).ok_or_else(|| {
        let is_anybody = permissions::can_anybody_answer(agents);
        Untold::Unsettled(if is_anybody {
            Answers::Unfit
        } else {
            Answers::Nobody(permissions::switching_off(&settings, None))
        })
    })
}

/// Refuses `message` when the server doesn't have the `agent` that is to answer it: it would take the message, and nobody
/// would answer. When the server doesn't say so for sure, the message goes.
pub async fn is_there(
    server: &Server,
    shared: &Shared,
    directory: &str,
    agent: &str,
    message: &str,
) -> Result<(), Stopped> {
    let mut loading = Loading::new(shared, directory, Some(message));
    let query = location_query(Some(directory));
    let get =
        async |what: &str| quick(server, "GET", &format!("/api/{what}{query}"), None, Instant::now() + QUICK).await;
    let mut missing: Option<Instant> = None;
    loop {
        let Some(agents) = get("agent").await else { return Ok(()) };
        let Some(agents) = agents["data"].as_array() else { return Ok(()) };
        if agents.iter().any(|known| known["id"] == *agent) {
            return Ok(());
        }
        match get("plugin").await {
            None => return Ok(()),
            Some(plugins) if loads(&plugins) => missing = None,
            // For a moment they are gone too while the server takes new settings.
            Some(_) if missing.get_or_insert_with(Instant::now).elapsed() >= UNSETTLED => {
                let settings = get("config").await.unwrap_or_default();
                let off = permissions::switching_off(&settings, Some(agent));
                let mut questions = Questions::until(Instant::now() + QUICK);
                let unreadable = all_left_out(server, directory, &settings, &mut questions).await.unwrap_or_default();
                return Err(Stopped::Agent { agent: agent.to_owned(), off, unreadable });
            }
            Some(_) => {}
        }
        match loading.wait().await {
            Err(Stopped::Starting) => return Ok(()),
            waited => waited?,
        }
    }
}

/// Who would answer now in `directory`, where that wasn't known a moment ago.
pub async fn who_answers_now(server: &Server, directory: &str) -> Answers {
    match told(server, directory, &mut Questions::until(Instant::now() + QUICK * 4)).await {
        Ok(answers) | Err(Untold::Unsettled(answers)) => answers,
        Err(Untold::NoFolder) => Answers::NoFolder,
        Err(_) => Answers::Unknown,
    }
}

/// The facts about `directory`, read after `since`. `message` is the one that waits for them, if any.
async fn facts(
    server: &Server,
    shared: &Shared,
    directory: &str,
    since: Instant,
    message: Option<&str>,
) -> Result<Facts, Stopped> {
    let known = hold(&shared.facts).get(directory).filter(|facts| facts.read >= since).cloned();
    if let Some(facts) = known {
        return Ok(facts);
    }
    let query = location_query(Some(directory));
    let mut loading = Loading::new(shared, directory, message);
    let mut why = String::new();
    for again in 0..TRIES {
        if again > 0 {
            sleep_async(TRY_AGAIN).await;
        }
        let get = async |what: &str| server.get_ready(&format!("/api/{what}{query}")).await;
        let mut plugins = get("plugin").await;
        while plugins.as_ref().is_ok_and(loads) {
            loading.wait().await?;
            plugins = get("plugin").await;
        }
        let read = Instant::now();
        let found = match (plugins, get("agent").await, get("config").await) {
            (Ok(plugins), Ok(agents), Ok(settings)) => {
                is_ready(&plugins["data"], &agents["data"], &settings).map(|()| (agents["data"].clone(), settings))
            }
            (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) if is_folder_gone(&error) => {
                return Err(error.into());
            }
            (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => Err(plain(&error)),
        };
        let (agents, settings) = match found {
            Ok(found) => found,
            Err(error) => {
                why = error;
                continue;
            }
        };
        let (mut unreadable, closed) = unreadable(server, directory, &settings).await;
        if !unreadable.is_empty() && again < SAVING {
            continue;
        }
        unreadable.extend(closed);
        if unreadable.is_empty() {
            shared.learn(directory, &agents);
        }
        let facts = Facts { agents, unreadable, read };
        hold(&shared.facts).insert(directory.to_owned(), facts.clone());
        return Ok(facts);
    }
    Err(Stopped::Rules(why))
}

/// OpenCode's name for it.
const NO_FOLDER: &str = "LocationNotFoundError";

/// Whether the server says that there is no such folder.
pub fn is_folder_gone(error: &WireError) -> bool {
    matches!(&error.kind, WireKind::Status { tag: Some(tag), .. } if tag == NO_FOLDER)
}

/// Whether the server says that there is no such file or folder. Anything else that goes wrong leaves that open.
pub fn is_no_file(error: &WireError) -> bool {
    matches!(&error.kind, WireKind::Status { status: 404, tag: Some(tag), .. } if tag == "FileNotFoundError")
}

/// Whether the server's agents have everything that its settings say. The error says what is missing.
fn is_ready(plugins: &Value, agents: &Value, settings: &Value) -> Result<(), String> {
    let plugin = plugins.as_array().into_iter().flatten().find(|plugin| plugin["id"] == SETTINGS);
    match plugin.map(|plugin| &plugin["state"]["status"]) {
        None => return Err("the settings aren't read yet".into()),
        Some(state) if state != "active" => return Err("the settings couldn't be given to the agents".into()),
        Some(_) => {}
    }
    // The settings can be newer than the agents for a moment.
    let mut denied: Vec<(Option<&str>, &Value)> = Vec::new();
    for info in settings.as_array().into_iter().flatten().map(|document| &document["info"]) {
        denied.extend(denials(&info["permissions"]).map(|rule| (None, rule)));
        for (id, agent) in info["agents"].as_object().into_iter().flatten() {
            if agent["disabled"] == true {
                // A later file that names it again begins with a new agent.
                denied.retain(|(of, _)| *of != Some(id));
            } else {
                denied.extend(denials(&agent["permissions"]).map(|rule| (Some(id.as_str()), rule)));
            }
        }
    }
    let rows = || agents.as_array().into_iter().flatten();
    let has =
        |row: &Value, rule: &Value| row["permissions"].as_array().is_some_and(|all| all.iter().any(|r| is(r, rule)));
    let there = |(id, rule): &(Option<&str>, &Value)| match id {
        // The server gives it to all agents at once, but not to those that a plugin adds later.
        None => rows().any(|row| has(row, rule)),
        Some(id) => rows().any(|row| row["id"] == *id && has(row, rule)),
    };
    if denied.iter().all(there) { Ok(()) } else { Err("the agents don't have the settings yet".into()) }
}

/// Without those about the home folder, which the server writes out.
fn denials(rules: &Value) -> impl Iterator<Item = &Value> {
    let rules = rules.as_array().into_iter().flatten().filter(|rule| rule["effect"] == "deny");
    rules.filter(|rule| !rule["resource"].as_str().is_some_and(|text| text.starts_with(['~', '$'])))
}

fn is(a: &Value, b: &Value) -> bool {
    ["action", "resource", "effect"].iter().all(|key| a[key] == b[key])
}

/// The files with settings that lie where the server looks for them, and that it didn't take: it leaves out what it can't
/// read without a word. And the folders that couldn't be looked into, where there may be more.
async fn unreadable(server: &Server, directory: &str, settings: &Value) -> (Vec<String>, Vec<String>) {
    let (mut files, mut closed) = (Vec::new(), Vec::new());
    for folder in folders(directory, settings) {
        let listed = match server.get(&listing(directory, folder)).await {
            Ok(listed) => listed,
            Err(error) if is_no_file(&error) => continue,
            Err(_) => {
                closed.push(format!("the folder {folder}"));
                continue;
            }
        };
        files.extend(left_out(folder, &listed, directory, settings));
    }
    (files, closed)
}

/// The files with settings that the server shows and didn't take, if it says so in time. A folder that it
/// won't show doesn't count: that stays so, and no conversation there would ever get an agent.
async fn all_left_out(
    server: &Server,
    directory: &str,
    settings: &Value,
    questions: &mut Questions<'_>,
) -> Result<Vec<String>, Untold> {
    let mut files = Vec::new();
    for folder in folders(directory, settings) {
        let path = listing(directory, folder);
        let listed = match questions.kept.get(&path) {
            Some(known) => known.clone(),
            None => {
                let left = questions.left()?;
                let answer = server.plugin_request("GET", &path, None, None, &[], Some(left)).await;
                let (status, listed, _) = answer.map_err(|_| Untold::Silent)?;
                let listed = listed.filter(|_| status == 200).unwrap_or_default();
                questions.kept.insert(path, listed.clone());
                listed
            }
        };
        files.extend(left_out(folder, &listed, directory, settings));
    }
    Ok(files)
}

/// Of the server's computer, which may be one with Windows.
fn slash(directory: &str) -> char {
    if directory.contains('\\') { '\\' } else { '/' }
}

fn paths<'a>(settings: &'a Value, kind: &'static str) -> impl Iterator<Item = &'a str> {
    let entries = settings.as_array().into_iter().flatten().filter(move |entry| entry["type"] == kind);
    entries.filter_map(|entry| entry["path"].as_str())
}

/// Where the server looks for settings.
fn folders<'a>(directory: &'a str, settings: &'a Value) -> BTreeSet<&'a str> {
    let slash = slash(directory);
    let above = std::iter::successors(Some(directory.trim_end_matches(slash)), move |path| {
        path.rsplit_once(slash).map(|(above, _)| above).filter(|above| !above.is_empty())
    });
    above.chain(paths(settings, "directory")).filter(|path| !path.is_empty()).collect()
}

fn listing(directory: &str, folder: &str) -> String {
    format!("/api/fs/list{}&path={}", location_query(Some(directory)), encode(folder))
}

/// The files with settings in `folder`, by what the server `listed` there, that aren't among the `settings` that it read.
fn left_out(folder: &str, listed: &Value, directory: &str, settings: &Value) -> Vec<String> {
    let rows = listed["data"].as_array().into_iter().flatten().filter(|row| row["type"] == "file");
    let names: HashSet<&str> = rows.filter_map(|row| row["path"].as_str()?.rsplit(['/', '\\']).next()).collect();
    let slash = slash(directory);
    let there = NAMES.iter().filter(|name| names.contains(**name)).map(|name| format!("{folder}{slash}{name}"));
    there.filter(|file| !paths(settings, "document").any(|read| read == file)).collect()
}

/// The rules for a new session with `mode` in `directory`.
pub async fn for_new(
    server: &Server,
    shared: &Shared,
    directory: &str,
    mode: PermissionMode,
    agent: Option<&str>,
    message: &str,
) -> Result<(Vec<Value>, Looked), Stopped> {
    let facts = facts(server, shared, directory, Instant::now(), Some(message)).await?;
    let now = permissions::of_agent(&facts.agents, agent).map_err(Stopped::Rules)?;
    let place = (directory.to_owned(), agent.map(str::to_owned));
    if facts.unreadable.is_empty() {
        let full = mode == PermissionMode::FullAccess;
        let looked = Looked { directory: directory.to_owned(), unreadable: Vec::new(), full };
        return Ok((permissions::rules(mode, &now), looked));
    }
    if mode == PermissionMode::FullAccess {
        return Err(Stopped::Unreadable(facts.unreadable));
    }
    let known = hold(&shared.known).get(&place).cloned().unwrap_or(now);
    Ok((
        permissions::rules(mode, &known),
        Looked { directory: directory.to_owned(), unreadable: facts.unreadable, full: false },
    ))
}

/// Gives `session` the rules of `mode`, or of the one it has, together with what `agent`, or the one it has, may not do. A
/// session without a mode keeps what it has. What was read before `since` doesn't count. `message` is the one that is sent
/// after this, if any.
pub async fn guard(
    server: &Server,
    shared: &Shared,
    session: &str,
    mode: Option<PermissionMode>,
    agent: Option<&str>,
    since: Instant,
    message: Option<&str>,
) -> Result<Option<Looked>, Stopped> {
    let path = format!("/api/session/{session}");
    let info = server.get(&path).await?["data"].take();
    let before = permissions::mode(&info);
    let Some(mode) = mode.or(before) else { return Ok(None) };
    let directory = info["location"]["directory"].as_str().unwrap_or_default();
    let agent = agent.or(info["agent"].as_str());
    let facts = facts(server, shared, directory, since, message).await?;
    let now = permissions::of_agent(&facts.agents, agent).map_err(Stopped::Rules)?;
    let rules = if facts.unreadable.is_empty() {
        permissions::replaced(&info, mode, &now)
    } else {
        // The denials that are in the session already are the last that were known.
        if mode == PermissionMode::FullAccess && before != Some(mode) {
            return Err(Stopped::Unreadable(facts.unreadable));
        }
        permissions::replaced_beside(&info, mode, &now)
    };
    let mut change = json!({});
    if info["permissions"].as_array() != Some(&rules) {
        change["permissions"] = rules.into();
    }
    // The server takes the metadata only as a whole, so writing it could bring back what another window took out of it
    // this moment, such as going on later.
    if before != Some(mode) {
        change["metadata"] = permissions::keep(&info, mode);
    }
    if change != json!({}) {
        server.write("PATCH", &path, Some(change)).await?;
    }
    let full = mode == PermissionMode::FullAccess;
    Ok(Some(Looked { directory: directory.to_owned(), unreadable: facts.unreadable, full }))
}

/// Gives a session that began this moment what was known last about its agent, before anything is asked: the agent may be
/// at work already. `created` is what the server said about it.
pub async fn at_once(server: &Server, shared: &Shared, session: &str, created: &Value) -> Result<(), WireError> {
    let Some(mode) = permissions::mode(created) else { return Ok(()) };
    let directory = created["location"]["directory"].as_str().unwrap_or_default();
    let place = (directory.to_owned(), created["agent"].as_str().map(str::to_owned));
    let known = hold(&shared.known).get(&place).cloned();
    let rules = known.map(|known| permissions::replaced_beside(created, mode, &known));
    let mut change = json!({});
    if permissions::is_adopted(created) {
        // Neither is on the server yet.
        change = json!({"metadata": created["metadata"], "permissions": created["permissions"]});
    }
    if let Some(rules) = rules.filter(|rules| created["permissions"].as_array() != Some(rules)) {
        change["permissions"] = rules.into();
    }
    if change != json!({}) {
        server.write("PATCH", &format!("/api/session/{session}"), Some(change)).await?;
    }
    Ok(())
}

/// `session` has no mode. When an agent made it, out of one that has a mode, it gets the one that its rules are from. That
/// is needed when nobody listened as it began. OpenCode names the maker with its first message.
pub async fn adopt(server: &Server, shared: &Shared, session: &str, since: Instant) -> Result<(), Stopped> {
    let path = format!("/api/session/{session}");
    let info = server.get(&path).await?["data"].take();
    let Some(mode) = permissions::looks_inherited(&info) else { return Ok(()) };
    let first = server.get(&format!("{path}/message?limit=1&order=asc")).await?;
    let Author::Agent(maker) = authors::named(&first["data"][0]["metadata"]) else { return Ok(()) };
    let maker = match server.get(&format!("/api/session/{maker}")).await {
        Ok(maker) => maker,
        Err(error) if error.is_session_not_found() => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if permissions::mode(&maker["data"]).is_none() {
        return Ok(());
    }
    // The mode and what its own agent may not do in one: whoever sees the mode may rely on both.
    let directory = info["location"]["directory"].as_str().unwrap_or_default();
    let facts = facts(server, shared, directory, since, None).await?;
    let agent = info["agent"].as_str();
    let mut agents = permissions::of_agent(&facts.agents, agent).map_err(Stopped::Rules)?;
    if !facts.unreadable.is_empty() {
        // What stands in the file that can't be read may be known from before.
        let place = (directory.to_owned(), agent.map(str::to_owned));
        agents = hold(&shared.known).get(&place).cloned().unwrap_or(agents);
    }
    let adopted = permissions::adopted(&info, mode);
    let rules = permissions::replaced_beside(&adopted, mode, &agents);
    server.write("PATCH", &path, Some(json!({"metadata": adopted["metadata"], "permissions": rules}))).await?;
    Ok(())
}

/// Whether the plugin for tools and project setups (`team/config/setups`) runs in `directory`. It holds what is forbidden
/// also for the threads that an agent starts, and while no window is open. `None`: the server didn't say.
pub async fn holds(server: &Server, directory: &str) -> Option<bool> {
    let path = format!("/api/rpc/{}/version{}", display::SETUPS, location_query(Some(directory)));
    let mut patience = display::Patience::default();
    loop {
        match server.write("POST", &path, Some(json!({"input": {}}))).await {
            Ok(_) => return Some(true),
            Err(error) if display::is_unavailable(&error) => {
                if !patience.wait(server, directory).await {
                    return Some(false);
                }
            }
            Err(_) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    use serde_json::json;

    use super::*;
    use crate::calls::tests::{careful, played};

    /// A server whose agent is `lead`. `trouble` can answer in its place, or take its time.
    fn led(trouble: impl Fn(&str) -> Option<(u16, Value)> + Send + 'static) -> Server {
        let answers = move |_: usize, words: &str| {
            let path = words.split(['?', ' ']).nth(1).unwrap();
            trouble(path).or_else(|| match path {
                "/api/agent" => Some((200, json!({"data": [{"id": "lead", "mode": "primary"}]}))),
                _ => careful(words),
            })
        };
        played(answers).0
    }

    fn lead_for_new(server: &Server, shared: &Shared) -> Result<Answers, Stopped> {
        opencode_kit::async_task::block_on_fast(agent_for_new(server, shared, "/work", "m"))
    }

    fn is_lead(answers: &Result<Answers, Stopped>) -> bool {
        matches!(answers, Ok(Answers::Agent(agent)) if agent == "lead")
    }

    /// Together the answers take longer than the first tries may, and each comes in time.
    #[test]
    fn the_agent_is_told_when_every_answer_takes_its_time() {
        let server = led(|_| {
            std::thread::sleep(PATIENT / 5);
            None
        });
        assert!(is_lead(&lead_for_new(&server, &Shared::default())));
    }

    /// Otherwise a slow server has to say everything again for each answer that is late.
    #[test]
    fn what_was_answered_is_not_asked_again() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (told, failed) = (asked.clone(), AtomicUsize::new(0));
        let server = led(move |path| {
            hold(&told).push(path.to_owned());
            let fails = path == "/api/config" && failed.fetch_add(1, Ordering::Relaxed) < 2;
            fails.then_some((500, Value::Null))
        });
        assert!(is_lead(&lead_for_new(&server, &Shared::default())));
        let settings = "/api/config";
        assert_eq!(*hold(&asked), ["/api/plugin", "/api/agent", settings, settings, settings, "/api/fs/list"]);
    }

    #[test]
    fn a_single_answer_may_take_longer_than_the_first_try_waits() {
        let server = led(|path| {
            if path == "/api/agent" {
                std::thread::sleep(QUICK + QUICK / 10);
            }
            None
        });
        assert!(is_lead(&lead_for_new(&server, &Shared::default())));
    }

    /// What fails after that has all of its time again.
    #[test]
    fn a_folder_that_loads_for_long_does_not_use_up_the_time_for_the_agent() {
        for still in [(503, Value::Null), (200, json!({"data": []}))] {
            let (began, failed) = (Instant::now(), AtomicBool::new(false));
            let case = format!("{still:?}");
            let server = led(move |path| match path {
                "/api/plugin" if began.elapsed() < PATIENT + QUICK / 5 => Some(still.clone()),
                "/api/agent" if !failed.swap(true, Ordering::Relaxed) => Some((500, Value::Null)),
                _ => None,
            });
            assert!(is_lead(&lead_for_new(&server, &Shared::default())), "{case}");
        }
    }

    #[test]
    fn an_agent_that_the_settings_name_and_that_is_not_there_is_told_from_no_answer() {
        let of = |path: &'static str, answer: (u16, Value)| led(move |asked| (asked == path).then(|| answer.clone()));
        let nobody = (200, json!([{"info": {"default_agent": "nobody"}}]));
        let off = |id: &str| json!({"type": "document", "path": format!("/{id}"), "info": {"agents": {id: {"disabled": true}}}});
        let all_off = (200, json!([off("build"), {"type": "document", "path": "/else", "info": {}}]));
        let only_helps = (200, json!({"data": [{"id": "helper", "mode": "subagent"}]}));
        let both = led(move |asked| match asked {
            "/api/config" => Some(all_off.clone()),
            "/api/agent" => Some(only_helps.clone()),
            _ => None,
        });
        let gone = (404, json!({"_tag": "LocationNotFoundError", "message": "No."}));
        for (server, told) in [
            (of("/api/config", nobody), Answers::Unfit),
            (both, Answers::Nobody(vec!["/build".into()])),
            (of("/api/plugin", gone), Answers::NoFolder),
            (of("/api/config", (500, Value::Null)), Answers::Unknown),
        ] {
            let answers = lead_for_new(&server, &Shared::default());
            assert!(matches!(&answers, Ok(answers) if *answers == told), "{told:?}");
            let now = opencode_kit::async_task::block_on_fast(who_answers_now(&server, "/work"));
            assert_eq!(now, told);
        }
    }

    #[test]
    fn a_message_is_refused_only_when_its_agent_is_missing_for_sure() {
        let others = || (200, json!({"data": [{"id": "build", "mode": "primary"}]}));
        let off = |id: &str| json!({"path": format!("/{id}.json"), "info": {"agents": {id: {"disabled": true}}}});
        let settings = json!([off("lead"), off("other")]);
        // How often the agent is missing at first, what else goes wrong, and whether the message is refused.
        for (missing, wrong, refused) in [
            (0, None, false),
            (2, None, false),
            (usize::MAX, None, true),
            (usize::MAX, Some(("/api/agent", (500, Value::Null))), false),
            (usize::MAX, Some(("/api/plugin", (500, Value::Null))), false),
            (usize::MAX, Some(("/api/plugin", (200, json!({"data": []})))), false),
        ] {
            let case = format!("{missing} {wrong:?}");
            // One that still loads is waited for, and nothing else for long.
            let loads = matches!(&wrong, Some((_, (200, _))));
            let (asked, settings) = (AtomicUsize::new(0), settings.clone());
            let server = led(move |path| match (&wrong, path) {
                (Some((what, answer)), path) if *what == path => Some(answer.clone()),
                (_, "/api/agent") if asked.fetch_add(1, Ordering::Relaxed) < missing => Some(others()),
                (_, "/api/config") => Some((200, settings.clone())),
                _ => None,
            });
            let shared = Shared::default();
            let began = Instant::now();
            let there = opencode_kit::async_task::block_on_fast(is_there(&server, &shared, "/work", "lead", "m"));
            assert!(loads || began.elapsed() < UNSETTLED * 2, "{case} {:?}", began.elapsed());
            match there {
                Ok(()) => assert!(!refused, "{case}"),
                Err(stopped) => {
                    assert!(refused, "{case}");
                    let words = "Nobody would answer: the agent \"lead\" is switched off (/lead.json). \
                                 Pick another one, or switch it on.";
                    assert_eq!(stopped.why().words(), words);
                }
            }
        }
        for (unreadable, words) in [
            (Vec::new(), "isn't there. Pick another one."),
            (vec!["/a.json".into()], "isn't there, and /a.json can't be read. Pick another one, or mend the file."),
        ] {
            let gone = Stopped::Agent { agent: "lead".into(), off: Vec::new(), unreadable };
            assert_eq!(gone.why().words(), format!("Nobody would answer: the agent \"lead\" {words}"));
        }
    }

    #[test]
    fn a_stop_is_heard_between_two_questions() {
        let shared = Arc::new(Shared::default());
        let asked = Arc::new(AtomicUsize::new(0));
        let (person, count) = (shared.clone(), asked.clone());
        let server = led(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
            person.stop("m");
            None
        });
        assert!(matches!(lead_for_new(&server, &shared), Err(Stopped::ByPerson)));
        assert_eq!(asked.load(Ordering::Relaxed), 1);
    }

    /// The message can't be sent either, and nobody should wait to hear that.
    #[test]
    fn a_server_that_is_not_there_is_not_waited_for() {
        let (server, began) = (Server::new("http://127.0.0.1:9"), Instant::now());
        let shared = Shared::default();
        let agent = agent_for_new(&server, &shared, "/work", "m");
        assert!(matches!(opencode_kit::async_task::block_on_fast(agent), Ok(Answers::Unknown)));
        assert!(began.elapsed() < PATIENT / 2, "{:?}", began.elapsed());
    }

    #[test]
    fn no_agent_is_named_while_a_file_of_the_settings_can_not_be_read() {
        let file = |path: &str| json!({"type": "file", "path": path});
        let lead = || Answers::Agent("lead".into());
        for (listed, read, told) in [
            (Some((200, json!({"data": []}))), json!([]), lead()),
            (
                Some((200, json!({"data": [file("opencode.json")]}))),
                json!([]),
                Answers::Unreadable(vec!["/work/opencode.json".into()]),
            ),
            (Some((200, json!({"data": [file("opencode.json")]}))), json!(["/work/opencode.json"]), lead()),
            (Some((403, json!({}))), json!([]), lead()),
            (None, json!([]), Answers::Unknown),
        ] {
            let case = format!("{listed:?} {read}");
            let (server, _) = played(move |_, words| {
                let documents = read.as_array().unwrap().iter();
                let documents = documents.map(|path| json!({"type": "document", "path": path, "info": {}}));
                match words.split(['?', ' ']).nth(1).unwrap() {
                    "/api/agent" => Some((200, json!({"data": [{"id": "lead", "mode": "primary"}]}))),
                    "/api/config" => Some((200, documents.collect())),
                    "/api/fs/list" => listed.clone(),
                    _ => careful(words),
                }
            });
            let shared = Shared::default();
            let answers = opencode_kit::async_task::block_on_fast(agent_for_new(&server, &shared, "/work", "m"));
            assert!(answers.is_ok_and(|answers| answers == told), "{case}");
        }
    }

    /// "Overwrite" answers one question: about these files, in this session, for this step.
    #[test]
    fn overwriting_counts_for_the_step_that_was_asked_about_and_once() {
        let (shared, lost) = (Shared::default(), Lost::one("a", "1"));
        assert!(shared.may_overwrite("s", Some("m"), false, &Lost::default()), "nothing is lost");
        assert!(!shared.may_overwrite("s", Some("m"), false, &lost));
        assert!(!shared.may_overwrite("s", Some("m"), false, &lost), "nobody said yes");
        assert!(shared.may_overwrite("s", Some("m"), true, &lost));
        for (session, step) in [("s", Some("other")), ("s", None), ("t", Some("m"))] {
            let shared = Shared::default();
            assert!(!shared.may_overwrite("s", Some("m"), false, &lost));
            assert!(!shared.may_overwrite(session, step, true, &lost), "{session} {step:?}");
            assert!(shared.may_overwrite(session, step, true, &lost), "now it was named for this one");
        }
        shared.went("s");
        assert!(!shared.may_overwrite("s", Some("m"), true, &lost), "the step was done");
    }

    #[test]
    fn agents_are_ready_only_with_everything_that_the_settings_say() {
        let deny = |resource: &str| json!({"action": "edit", "resource": resource, "effect": "deny"});
        let plugins = json!([{"id": SETTINGS, "state": {"status": "active"}}]);
        let agents = |build: &[Value], other: &[Value]| json!([{"id": "build", "permissions": build}, {"id": "other", "permissions": other}]);
        let info = json!({"permissions": [deny("all")], "agents": {"build": {"permissions": [deny("one")]}}});
        let settings = json!([{"type": "document", "info": info}, {"type": "directory"}]);
        let whole = agents(&[deny("all"), deny("one")], &[deny("all")]);
        assert_eq!(is_ready(&plugins, &whole, &settings), Ok(()));
        assert!(is_ready(&json!([]), &whole, &settings).is_err(), "the plugins aren't loaded");
        let failed = json!([{"id": SETTINGS, "state": {"status": "failed"}}]);
        assert!(is_ready(&failed, &whole, &settings).is_err());
        assert!(is_ready(&plugins, &agents(&[deny("all")], &[deny("all")]), &settings).is_err(), "one agent's own");
        assert!(is_ready(&plugins, &agents(&[deny("one")], &[]), &settings).is_err(), "what all have");
        assert_eq!(is_ready(&plugins, &agents(&[deny("all"), deny("one")], &[]), &settings), Ok(()), "one of a plugin");
        let off = json!([{"info": info}, {"info": {"agents": {"build": {"disabled": true}}}}]);
        assert_eq!(is_ready(&plugins, &agents(&[deny("all")], &[]), &off), Ok(()), "its denials went with it");
    }
}
