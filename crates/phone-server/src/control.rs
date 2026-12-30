//! How the commands `pair`, `phones` and `remove`, and the program that delivers (`crates/delivery`), reach the
//! program that serves the phones: a socket in the data folder that only the user can open. One line of JSON goes there, and
//! one comes back.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use types::Time;

use crate::delivery::{self, Turn};
use crate::harness::now;
use crate::phones::{Phone, Phones};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    Pair,
    Phones,
    /// The user said that the phone with this id is theirs, on the note about it. No command of ours says it, because an
    /// agent has the same commands as the user.
    Keep(String),
    Remove(String),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub paired: Time,
    /// The user has said that it's theirs.
    pub mine: bool,
    /// Whether it gets notifications.
    pub push: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    /// The code, and the address to open.
    Code {
        code: String,
        address: String,
    },
    Phones(Vec<Listed>),
    /// `false`: that pairing has ended.
    Kept(bool),
    Removed(bool),
    Problem(String),
}

fn socket(folder: &Path) -> PathBuf {
    folder.join("phone.sock")
}

/// Asks the program that runs.
pub fn ask(folder: &Path, ask: &Ask) -> Result<Said, String> {
    let nobody = |_| {
        let log = folder.join("phone.log");
        let known = "The phone's side isn't running. After `setup`, stop the team and open the app again.";
        if log.exists() {
            format!("{known} If it still isn't, the reason is in {}.", log.display())
        } else {
            known.into()
        }
    };
    let mut stream = sockets::connect(&socket(folder)).map_err(nobody)?;
    let line = serde_json::to_string(ask).expect("all keys are text") + "\n";
    stream.write_all(line.as_bytes()).map_err(|problem| problem.to_string())?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).map_err(|problem| problem.to_string())?;
    serde_json::from_str(&answer).map_err(|_| "The program for the phones is another version. Restart it.".to_owned())
}

/// Answers from now on, in a thread of its own. There can be only one program for the phones.
pub fn listen(folder: &Path, phones: Arc<Mutex<Phones>>, turn: Turn, address: String) -> Result<(), String> {
    let path = socket(folder);
    if sockets::connect(&path).is_ok() {
        return Err("The program for the phones is running already.".into());
    }
    let problem = |problem: std::io::Error| format!("{} can't be used: {problem}", path.display());
    // One that crashed leaves it behind.
    match std::fs::remove_file(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(problem(error)),
        _ => {}
    }
    let listener = sockets::bind(&path).map_err(problem)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(problem)?;
    let folder = folder.to_owned();
    let serve = move || {
        for stream in listener.incoming() {
            let done = stream.map_err(|problem| problem.to_string());
            if let Err(problem) = done.and_then(|stream| answer(stream, &folder, &phones, &turn, &address)) {
                eprintln!("A command wasn't answered: {problem}");
            }
        }
    };
    let started = std::thread::Builder::new().name("commands".into()).spawn(serve);
    started.map(drop).map_err(problem)
}

fn answer(
    mut stream: UnixStream,
    folder: &Path,
    phones: &Mutex<Phones>,
    turn: &Turn,
    address: &str,
) -> Result<(), String> {
    let text = |problem: std::io::Error| problem.to_string();
    stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(text)?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).map_err(text)?;
    if line.is_empty() {
        // Somebody only looked whether anybody is here.
        return Ok(());
    }
    let ask: Ask = serde_json::from_str(&line).map_err(|problem| problem.to_string())?;
    let _turn =
        matches!(ask, Ask::Keep(_) | Ask::Remove(_)).then(|| turn.lock().expect("nobody panics while holding it"));
    let mut phones = phones.lock().expect("nobody panics while holding it");
    let said = match ask {
        // Nobody could say that the phone is theirs.
        Ask::Pair if !delivery::runs(folder) => {
            Said::Problem("Open the app first. It asks whether the phone is yours.".into())
        }
        Ask::Pair => Said::Code { code: phones.new_code(now()), address: address.to_owned() },
        Ask::Phones => {
            let listed = |phone: &Phone| Listed {
                id: phone.id.clone(),
                name: phone.name.clone(),
                paired: phone.paired,
                mine: phone.mine,
                push: phone.push.is_some(),
            };
            let current = phones.end_old(now());
            current.map_or_else(Said::Problem, |()| Said::Phones(phones.all().iter().map(listed).collect()))
        }
        Ask::Keep(id) => phones.keep(&id, now()).map_or_else(Said::Problem, Said::Kept),
        Ask::Remove(id) => phones.remove(&id).map_or_else(Said::Problem, Said::Removed),
    };
    let line = serde_json::to_string(&said).expect("all keys are text") + "\n";
    stream.write_all(line.as_bytes()).map_err(text)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    /// What the program that delivers says, in its words.
    #[test]
    fn a_phone_is_kept_and_removed_by_its_id() {
        let folder = crate::phones::tests::Folder::new();
        let phones = Arc::new(Mutex::new(Phones::read(&folder.0).unwrap()));
        listen(&folder.0, phones.clone(), Turn::default(), "https://home.example/".into()).unwrap();
        let ids: Vec<String> = (0..2)
            .map(|_| {
                let mut phones = phones.lock().unwrap();
                let code = phones.new_code(now());
                let secrets = phones.pair(&code, "iPhone", now()).unwrap().unwrap();
                phones.who(&secrets).unwrap().id.clone()
            })
            .collect();
        let say = |line: String| {
            let mut stream = UnixStream::connect(socket(&folder.0)).unwrap();
            stream.write_all((line + "\n").as_bytes()).unwrap();
            let mut answer = String::new();
            BufReader::new(stream).read_line(&mut answer).unwrap();
            answer
        };
        assert!(say("\"pair\"".into()).contains("Open the app first."));
        let _app = UnixListener::bind(folder.0.join(delivery::SOCKET)).unwrap();
        assert!(say("\"pair\"".into()).contains("https://home.example/"));
        let keep = |id: &str| say(format!(r#"{{"keep":"{id}"}}"#));
        let remove = |id: &str| say(format!(r#"{{"remove":"{id}"}}"#));
        assert_eq!([keep(&ids[0]), keep(&ids[0])], ["{\"kept\":true}\n", "{\"kept\":true}\n"]);
        assert_eq!([remove(&ids[1]), remove(&ids[1])], ["{\"removed\":true}\n", "{\"removed\":false}\n"]);
        assert_eq!([keep(&ids[1]), keep("iPhone")], ["{\"kept\":false}\n", "{\"kept\":false}\n"]);
        std::fs::create_dir(folder.0.join("phones.new")).unwrap();
        assert!(remove(&ids[0]).starts_with("{\"problem\":\""));
    }
}
