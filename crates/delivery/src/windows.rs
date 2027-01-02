//! The windows, and whatever else on this computer talks to this program: through a socket in the data folder, a line of
//! JSON for each thing that is said. `format/` in this crate has an example of each.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;
use types::{Plan, Time, Versions};

use crate::harness;
use crate::notices::{Notice, Opens};

/// The socket in the data folder.
pub const SOCKET: &str = "delivery.sock";
/// How long somebody may take to read a line. After that the connection ends, so that nobody holds up the rest.
const PATIENCE: Duration = Duration::from_secs(1);
/// The sign of life, a line of its own. [`Connection`] keeps it to itself.
const ALIVE: &str = "alive";
/// How long the other end of a [`Connection`] may say nothing, at the start and once it has given a sign of life. That comes
/// every [`crate::policy::ALIVE`]. A program from before the sign may be silent for as long as it likes.
const SILENCE: Duration = Duration::from_secs(30);

/// What a window says, at its start and with each change. All of it is forgotten when the connection ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    /// Whether it has the focus, and which sessions are on screen in it.
    Window { focused: bool, shows: Vec<String> },
    /// Whether the user or an agent talks. The program for voice says it.
    Talks(bool),
    /// The user chose one of a note's `choices`.
    Chose { key: String, choice: String },
    /// Wants to know what is used of the limits, and gets [`Told::Looked`]. The plugin in `team/config/usage` says it.
    Limits,
    /// A phone was paired. The program for phones says it, again and again until it reads [`Told::Paired`]. `id` names the
    /// pairing and is never used again.
    Paired { id: String, name: String, at: Time },
    /// OpenCode's server ended by itself. The team says it (`team/start.ts`), because it starts the next one.
    Server(Server),
}

/// What became of OpenCode's server when it had ended by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Server {
    /// The next one is being started.
    Ended,
    /// The next one runs.
    Back,
    /// It ended too often. The user is asked.
    GivenUp,
    /// The next one can't be started. The user is asked.
    Fails,
}

/// What it is told.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Told {
    /// To show in the window, in place of a notification.
    Note(Notice),
    /// Take back the note with this key: it was dealt with elsewhere.
    NoteGone(String),
    /// The user clicked on a notification. `token` lets the window come to the front (`XDG_ACTIVATION_TOKEN`).
    Open {
        opens: Opens,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
    /// Whether to look for nothing that can wait, because the screen is locked or the computer saves power.
    Rests(bool),
    /// What was found the last time it was looked for.
    Versions(Versions),
    Limits(Vec<Plan>),
    /// The answer to [`Said::Limits`]. Only the one that said it is told.
    Looked(Looked),
    /// The pairing with this id is kept, and the user will be asked. Only the one that said it is told.
    Paired(String),
    /// What is wrong with this program now, in words for the user. Empty when all is well.
    Problems(Vec<String>),
    /// The same, with what each is about. It comes right after them: a window from before it knows only the words.
    Wrong(Vec<Problem>),
}

/// What is known of the limits, how old that is, and what couldn't be read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looked {
    /// `None`: they were never read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plans: Option<Vec<Plan>>,
    /// How long ago `plans` were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub age: Option<Time>,
    /// Why some plans aren't among them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
    /// Why nothing could be read since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub about: About,
    pub words: String,
}

/// What doesn't work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum About {
    /// OpenCode can't be reached, so nothing gets to an agent.
    Agents,
    /// OpenCode's server ended by itself, so there is none. That is why nobody reaches it.
    NoServer,
    /// It ended by itself, and the next one runs.
    NewServer,
    /// The tracker doesn't run or can't be reached, so nothing that is done with a message is heard of.
    Tracker,
    /// The tracker ends right after each start, or can't be started. The words say why, and follow a sentence about what doesn't
    /// work then.
    NoTracker,
    /// Single letters that were lost, wait, or have no clear answer. The words say which.
    Letters,
    /// Agents that started each other too often wait for the user. The note with the same words has the buttons.
    Held,
    /// The desktop's notifications.
    Notifications,
    Sounds,
    /// Keeping the computer awake.
    Sleep,
    /// Anything else, also what a newer program says.
    #[serde(other)]
    Other,
}

/// The number of a connection.
pub type Who = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Came(Who),
    Said(Who, Said),
    Left(Who),
}

pub trait Windows {
    fn tell(&mut self, who: Who, what: &Told);
    /// Says to every window that this program doesn't hang. Only whoever decides everything may call it, never a thread
    /// beside it, which would go on when that one hangs.
    fn alive(&mut self);
    /// Opens a window when there is none.
    fn start(&mut self, token: Option<&str>) -> Result<(), String>;
    /// Asks the team to start OpenCode's server again after it gave up, or to show `why` it did.
    fn server(&mut self, why: bool) -> Result<(), String>;
}

/// The real ones.
pub struct Listener {
    open: Arc<Mutex<HashMap<Who, UnixStream>>>,
    starter: Starter,
}

/// How a window is started.
pub enum Starter {
    /// By the team that runs (`team/control.ts`), which counts its windows.
    Team(PathBuf),
    /// By its command.
    Program,
}

/// When it can't be said, the reader of that connection hears of the end and says that it left.
fn say_or_end(stream: &mut UnixStream, what: &impl Serialize) {
    if say(stream, what).is_err() {
        stream.shutdown(std::net::Shutdown::Both).ok();
    }
}

impl Windows for Listener {
    fn tell(&mut self, who: Who, what: &Told) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(stream) = open.get_mut(&who) {
            say_or_end(stream, what);
        }
    }

    fn alive(&mut self) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.values_mut().for_each(|stream| say_or_end(stream, &ALIVE));
    }

    fn start(&mut self, token: Option<&str>) -> Result<(), String> {
        match &self.starter {
            Starter::Team(control) => {
                let mut request = json!({ "kind": "open", "fresh": false });
                if let Some(token) = token {
                    request["token"] = token.into();
                }
                ask_team(control, &request)
                    .map_err(|problem| format!("The team didn't open a window ({}): {problem}", control.display()))
            }
            Starter::Program => {
                let mut window = window(token, opencode::password());
                let window = window.stdin(std::process::Stdio::null()).spawn();
                let mut window =
                    window.map_err(|problem| format!("`projectile-committing` doesn't start: {problem}"))?;
                thread::spawn(move || window.wait());
                Ok(())
            }
        }
    }

    fn server(&mut self, why: bool) -> Result<(), String> {
        let Starter::Team(control) = &self.starter else {
            return Err("No team runs that could start it.".into());
        };
        ask_team(control, &json!({"kind": if why { "why" } else { "again" }}))
            .map_err(|problem| format!("The team didn't hear that ({}): {problem}", control.display()))
    }
}

/// A window. This program took the server's password out of its own variables, so the window gets it by name.
fn window(token: Option<&str>, password: Option<&str>) -> std::process::Command {
    let mut window = std::process::Command::new("projectile-committing");
    let more = [("XDG_ACTIVATION_TOKEN", token), (harness::PASSWORD, password)];
    window.envs(more.into_iter().filter_map(|(name, value)| Some((name, value?))));
    window
}

fn ask_team(control: &Path, request: &serde_json::Value) -> io::Result<()> {
    let mut team = sockets::connect(control)?;
    team.set_read_timeout(Some(PATIENCE * 10))?;
    team.write_all(format!("{request}\n").as_bytes())?;
    let mut answer = String::new();
    BufReader::new(team).read_line(&mut answer)?;
    if answer == "ok\n" { Ok(()) } else { Err(io::Error::other("it didn't take the request")) }
}

fn say(stream: &mut UnixStream, what: &impl Serialize) -> io::Result<()> {
    stream.write_all((serde_json::to_string(what).expect("all keys are text") + "\n").as_bytes())
}

/// Listens in `folder`, for this user only. Nobody else may listen there: this program runs once.
pub fn listen(
    folder: &Path,
    starter: Starter,
    tell: impl Fn(News) + Clone + Send + 'static,
    problem: impl Fn(String) + Clone + Send + 'static,
) -> Result<Listener, String> {
    let path = folder.join(SOCKET);
    // A crash leaves it behind.
    fs::remove_file(&path).ok();
    let failed = |problem| format!("{} can't be opened: {problem}", path.display());
    let listener = sockets::bind(&path).map_err(failed)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(failed)?;
    let open: Arc<Mutex<HashMap<Who, UnixStream>>> = Arc::default();
    let all = open.clone();
    thread::spawn(move || {
        for (who, stream) in (1..).zip(listener.incoming()) {
            let (all, tell, problem) = (all.clone(), tell.clone(), problem.clone());
            let read = stream.and_then(|stream| {
                stream.set_write_timeout(Some(PATIENCE))?;
                Ok((stream.try_clone()?, stream))
            });
            let (read, write) = match read {
                Ok(streams) => streams,
                Err(why) => {
                    problem(format!("A window couldn't connect: {why}"));
                    continue;
                }
            };
            all.lock().unwrap_or_else(PoisonError::into_inner).insert(who, write);
            thread::spawn(move || {
                tell(News::Came(who));
                for line in BufReader::new(read).lines() {
                    let Ok(line) = line else { break };
                    match serde_json::from_str(&line) {
                        Ok(said) => tell(News::Said(who, said)),
                        // A newer window can say what this program doesn't know.
                        Err(why) => problem(format!("A window said something unknown, {line:?}: {why}")),
                    }
                }
                all.lock().unwrap_or_else(PoisonError::into_inner).remove(&who);
                tell(News::Left(who));
            });
        }
    });
    Ok(Listener { open, starter })
}

/// The other end, for a window and for the program for voice.
pub struct Connection {
    stream: UnixStream,
    there: Arc<AtomicBool>,
}

impl Connection {
    /// Connects to the program that delivers, on the data in `folder`. The system does that for one that hangs too:
    /// [`Self::there`] says whether it answers. `tell` gets what it says, from another thread, and
    /// `None` when the connection is over, also when that program hangs. Then a window tries again after a moment.
    pub fn open(folder: &Path, tell: impl Fn(Option<Told>) + Send + 'static) -> io::Result<Connection> {
        Connection::open_with(folder, SILENCE, tell)
    }

    fn open_with(
        folder: &Path,
        silence: Duration,
        tell: impl Fn(Option<Told>) + Send + 'static,
    ) -> io::Result<Connection> {
        let stream = sockets::connect(&folder.join(SOCKET))?;
        stream.set_read_timeout(Some(silence))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let read = stream.try_clone()?;
        let there = Arc::new(AtomicBool::new(false));
        let answers = there.clone();
        thread::spawn(move || {
            let mut lives = false;
            for (number, line) in BufReader::new(&read).lines().enumerate() {
                let Ok(line) = line else { break };
                answers.store(true, Ordering::Relaxed);
                let sign = serde_json::from_str::<String>(&line).is_ok_and(|line| line == ALIVE);
                // A program from before the signs is silent for long, so none is expected until one came. One that hangs
                // between its first word and its first sign, ten seconds at most, is therefore not missed.
                if number == 0 || sign && !lives {
                    lives = sign;
                    // This fails only when the connection is over, which the next line says.
                    read.set_read_timeout(lives.then_some(silence)).ok();
                }
                // The sign of life and what a newer program says are skipped.
                if let Ok(told) = serde_json::from_str(&line) {
                    tell(Some(told));
                }
            }
            // One that hangs may still hold the other end.
            read.shutdown(std::net::Shutdown::Both).ok();
            answers.store(false, Ordering::Relaxed);
            tell(None);
        });
        Ok(Connection { stream, there })
    }

    /// Whether that program has said something and isn't gone. What is said to it before may be heard by nobody.
    pub fn there(&self) -> bool {
        self.there.load(Ordering::Relaxed)
    }

    pub fn say(&mut self, said: &Said) -> io::Result<()> {
        say(&mut self.stream, said)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.stream.shutdown(std::net::Shutdown::Both).ok();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use std::os::unix::net::UnixListener;

    use super::*;
    use crate::files::tests::nowhere;

    const LONG: Duration = Duration::from_secs(10);

    #[test]
    fn a_window_gets_the_password_of_the_server() {
        let window = super::window(None, Some("secret"));
        let given: Vec<_> = window.get_envs().collect();
        assert_eq!(given, [("OPENCODE_SERVER_PASSWORD".as_ref(), Some("secret".as_ref()))]);
        assert_eq!(super::window(None, None).get_envs().count(), 0);
    }

    #[test]
    fn a_window_is_heard_told_and_missed() {
        let folder = nowhere();
        let (news, heard) = channel();
        let (problem, problems) = channel();
        let news = move |what| news.send(what).unwrap();
        let mut listener = listen(&folder, Starter::Program, news, move |what| problem.send(what).unwrap()).unwrap();
        let (told, hears) = channel();
        let mut window = Connection::open(&folder, move |what| told.send(what).unwrap()).unwrap();
        assert_eq!(heard.recv_timeout(LONG), Ok(News::Came(1)));
        let said = Said::Window { focused: true, shows: vec!["ses_1".into()] };
        window.say(&said).unwrap();
        assert_eq!(heard.recv_timeout(LONG), Ok(News::Said(1, said)));
        listener.tell(1, &Told::Rests(true));
        assert_eq!(hears.recv_timeout(LONG), Ok(Some(Told::Rests(true))));
        window.stream.write_all(b"{\"dances\": true}\n").unwrap();
        assert!(problems.recv_timeout(LONG).unwrap().contains("dances"));
        drop(window);
        assert_eq!(heard.recv_timeout(LONG), Ok(News::Left(1)));
        assert_eq!(hears.recv_timeout(LONG), Ok(None));
        listener.tell(1, &Told::Rests(false));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_program_that_hangs_is_missed_and_one_that_only_has_nothing_to_say_is_not() {
        let folder = nowhere();
        let (news, heard) = channel();
        let mut listener =
            listen(&folder, Starter::Program, move |what| news.send(what).unwrap(), |why| panic!("{why}")).unwrap();
        let (told, hears) = channel();
        let silence = Duration::from_millis(600);
        let window = Connection::open_with(&folder, silence, move |what| drop(told.send(what))).unwrap();
        assert_eq!(heard.recv_timeout(LONG), Ok(News::Came(1)));
        assert!(!window.there(), "the system connected, and the program said nothing");
        // As one from before the sign of life: it may be silent after its first word.
        listener.tell(1, &Told::Rests(true));
        assert_eq!(hears.recv_timeout(LONG), Ok(Some(Told::Rests(true))));
        assert!(window.there());
        assert!(hears.recv_timeout(silence * 2).is_err(), "nobody expects a sign that never came");
        for _ in 0..12 {
            listener.alive();
            thread::sleep(silence / 6);
        }
        assert!(hears.try_recv().is_err(), "a sign of life is no news, and the connection lasts");
        assert_eq!(hears.recv_timeout(LONG), Ok(None), "nothing came for too long");
        assert!(!window.there());
        assert_eq!(heard.recv_timeout(LONG), Ok(News::Left(1)));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_team_is_asked_for_a_window() {
        let folder = nowhere();
        let control = folder.join("control.sock");
        let team = UnixListener::bind(&control).unwrap();
        let team = thread::spawn(move || {
            let (mut stream, _) = team.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
            stream.write_all(b"ok\n").unwrap();
            line
        });
        let open = Arc::default();
        Listener { open, starter: Starter::Team(control) }.start(Some("token")).unwrap();
        let asked: serde_json::Value = serde_json::from_str(&team.join().unwrap()).unwrap();
        assert_eq!(asked, serde_json::json!({ "kind": "open", "fresh": false, "token": "token" }));
        fs::remove_dir_all(folder).unwrap();
    }

    /// The examples in `format/` are what both ends say.
    #[test]
    fn the_examples_are_the_format() {
        fn same<T: Serialize + serde::de::DeserializeOwned>(example: &str) -> usize {
            let lines: Vec<serde_json::Value> = serde_json::from_str(example).unwrap();
            for line in &lines {
                let read: T = serde_json::from_value(line.clone()).unwrap_or_else(|why| panic!("{line}: {why}"));
                assert_eq!(&serde_json::to_value(read).unwrap(), line);
            }
            lines.len()
        }
        assert_eq!(same::<Said>(include_str!("../format/said.json")), 6);
        assert_eq!(same::<Told>(include_str!("../format/told.json")), 11);
        let newer: Problem = serde_json::from_str(r#"{"about": "weather", "words": "Rain"}"#).unwrap();
        assert_eq!(newer.about, About::Other);
    }
}
