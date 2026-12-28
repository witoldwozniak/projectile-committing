//! How the commands `pair`, `phones` and `remove` reach the program that serves the phones: a socket in the data folder that
//! only the user can open. One line of JSON goes there, and one comes back.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use types::Time;

use crate::harness::now;
use crate::phones::Phones;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    Pair,
    Phones,
    Remove(String),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    /// The code, and the address to open.
    Code {
        code: String,
        address: String,
    },
    /// The name of each, when it was paired, and whether it gets notifications.
    Phones(Vec<(String, Time, bool)>),
    Removed(bool),
    Problem(String),
}

fn socket(folder: &Path) -> PathBuf {
    folder.join("phone.sock")
}

/// Asks the program that runs.
pub fn ask(folder: &Path, ask: &Ask) -> Result<Said, String> {
    let nobody = |_| "The program for the phones isn't running. Start it with `projectile-committing-phone serve`.";
    let mut stream = UnixStream::connect(socket(folder)).map_err(nobody)?;
    let line = serde_json::to_string(ask).expect("all keys are text") + "\n";
    stream.write_all(line.as_bytes()).map_err(|problem| problem.to_string())?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).map_err(|problem| problem.to_string())?;
    serde_json::from_str(&answer).map_err(|_| "The program for the phones is another version. Restart it.".to_owned())
}

/// Answers from now on, in a thread of its own. There can be only one program for the phones.
pub fn listen(folder: &Path, phones: Arc<Mutex<Phones>>, address: String) -> Result<(), String> {
    let path = socket(folder);
    if UnixStream::connect(&path).is_ok() {
        return Err("The program for the phones is running already.".into());
    }
    let problem = |problem: std::io::Error| format!("{} can't be used: {problem}", path.display());
    // One that crashed leaves it behind.
    match std::fs::remove_file(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(problem(error)),
        _ => {}
    }
    let listener = UnixListener::bind(&path).map_err(problem)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(problem)?;
    let serve = move || {
        for stream in listener.incoming() {
            let done = stream.map_err(|problem| problem.to_string());
            if let Err(problem) = done.and_then(|stream| answer(stream, &phones, &address)) {
                eprintln!("A command wasn't answered: {problem}");
            }
        }
    };
    let started = std::thread::Builder::new().name("commands".into()).spawn(serve);
    started.map(drop).map_err(problem)
}

fn answer(mut stream: UnixStream, phones: &Mutex<Phones>, address: &str) -> Result<(), String> {
    let text = |problem: std::io::Error| problem.to_string();
    stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(text)?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).map_err(text)?;
    if line.is_empty() {
        // Somebody only looked whether anybody is here.
        return Ok(());
    }
    let ask: Ask = serde_json::from_str(&line).map_err(|problem| problem.to_string())?;
    let mut phones = phones.lock().expect("nobody panics while holding it");
    let said = match ask {
        Ask::Pair => Said::Code { code: phones.new_code(now()), address: address.to_owned() },
        Ask::Phones => {
            Said::Phones(phones.all().iter().map(|p| (p.name.clone(), p.paired, p.push.is_some())).collect())
        }
        Ask::Remove(name) => phones.remove(&name).map_or_else(Said::Problem, Said::Removed),
    };
    let line = serde_json::to_string(&said).expect("all keys are text") + "\n";
    stream.write_all(line.as_bytes()).map_err(text)
}
