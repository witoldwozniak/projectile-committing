//! The windows, and whatever else on this computer talks to this program: through a socket in the data folder, a line of
//! JSON for each thing that is said. `format/` in this crate has an example of each.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use types::{Plan, Versions};

use crate::notices::{Notice, Opens};

/// The socket in the data folder.
pub const SOCKET: &str = "delivery.sock";
/// How long somebody may take to read a line. After that the connection ends, so that nobody holds up the rest.
const PATIENCE: Duration = Duration::from_secs(1);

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
    /// What is wrong with this program now, in words for the user. Empty when all is well.
    Problems(Vec<String>),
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
    /// Opens a window when there is none.
    fn start(&mut self, token: Option<&str>) -> Result<(), String>;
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

impl Windows for Listener {
    fn tell(&mut self, who: Who, what: &Told) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(stream) = open.get_mut(&who) else { return };
        if say(stream, what).is_err() {
            // Its reader hears of the end and says that it left.
            stream.shutdown(std::net::Shutdown::Both).ok();
        }
    }

    fn start(&mut self, token: Option<&str>) -> Result<(), String> {
        match &self.starter {
            Starter::Team(control) => ask_team(control, token)
                .map_err(|problem| format!("The team didn't open a window ({}): {problem}", control.display())),
            Starter::Program => {
                let mut window = std::process::Command::new("projectile-committing");
                if let Some(token) = token {
                    window.env("XDG_ACTIVATION_TOKEN", token);
                }
                let window = window.stdin(std::process::Stdio::null()).spawn();
                let mut window =
                    window.map_err(|problem| format!("`projectile-committing` doesn't start: {problem}"))?;
                thread::spawn(move || window.wait());
                Ok(())
            }
        }
    }
}

fn ask_team(control: &Path, token: Option<&str>) -> io::Result<()> {
    let mut team = UnixStream::connect(control)?;
    team.set_read_timeout(Some(PATIENCE * 10))?;
    let mut request = serde_json::json!({ "kind": "open", "fresh": false });
    if let Some(token) = token {
        request["token"] = token.into();
    }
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
    let listener = UnixListener::bind(&path).map_err(failed)?;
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
}

impl Connection {
    /// Connects to the program that delivers, on the data in `folder`. `tell` gets what it says, from another thread, and
    /// `None` when the connection is over. Then a window tries again after a moment.
    pub fn open(folder: &Path, tell: impl Fn(Option<Told>) + Send + 'static) -> io::Result<Connection> {
        let stream = UnixStream::connect(folder.join(SOCKET))?;
        let read = stream.try_clone()?;
        thread::spawn(move || {
            for line in BufReader::new(read).lines() {
                let Ok(line) = line else { break };
                // What a newer program says is skipped.
                if let Ok(told) = serde_json::from_str(&line) {
                    tell(Some(told));
                }
            }
            tell(None);
        });
        Ok(Connection { stream })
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

    use super::*;
    use crate::files::tests::nowhere;

    const LONG: Duration = Duration::from_secs(10);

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
        ask_team(&control, Some("token")).unwrap();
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
        assert_eq!(same::<Said>(include_str!("../format/said.json")), 3);
        assert_eq!(same::<Told>(include_str!("../format/told.json")), 8);
    }
}
