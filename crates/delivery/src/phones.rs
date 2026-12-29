//! The phones that were just paired. The program for phones (`crates/phone`) says that there is one, the user says whether
//! it is theirs, and that program is told through its own socket in the data folder: a line of JSON there, and one back.
//! `format/phone.json` has an example of each.

use std::ffi::CStr;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use types::Time;

use crate::letters::{line, shorten};
use crate::notices::{Choice, Kind, Notice, Opens};
use crate::policy;

/// The socket of the program for phones, in the data folder.
pub const SOCKET: &str = "phone.sock";
/// How long it may take to answer. It saves first, and cuts connections.
const PATIENCE: Duration = Duration::from_secs(10);
/// The longest answer, in bytes.
const ANSWER: u64 = 4096;

/// The answers of the user.
pub const REMOVE: &str = "remove";
pub const KEEP: &str = "keep";
/// Read what became of it.
pub const SEEN: &str = "seen";

/// A phone that isn't dealt with yet. It sees and does nothing until the user said that it is theirs, here or with a command
/// of the program for phones.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pairing {
    /// What the phone calls itself, in one short line.
    pub name: String,
    pub at: Time,
    pub stage: Stage,
    /// That command let it in.
    #[serde(default)]
    pub let_in: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// The user hasn't answered.
    Asks,
    /// The user did, and the program for phones hasn't confirmed it.
    Keeps,
    Removes,
    /// It ended before it was let in.
    Ended,
}

impl Pairing {
    pub fn new(name: &str, at: Time, let_in: bool, now: Time) -> Pairing {
        // Characters that nobody sees, or that turn the text around, could make the note say something else.
        let plain = |c: &char| {
            !c.is_control()
                && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        };
        let name: String = line(name).chars().filter(plain).collect();
        let name = shorten(&name, policy::DEVICE);
        let mut pairing = Pairing {
            name: if name.is_empty() { "no name".into() } else { name },
            at: at.min(now),
            stage: Stage::Asks,
            let_in,
        };
        pairing.end(now);
        pairing
    }

    /// The command let it in, so nothing ends by itself any more.
    pub fn comes_in(&mut self) {
        self.let_in = true;
        if self.stage == Stage::Ended {
            self.stage = Stage::Asks;
        }
    }

    /// Without an answer it ends by itself. Whether it did.
    pub fn end(&mut self, now: Time) -> bool {
        let ends = self.until().is_some_and(|until| now >= until);
        if ends {
            self.stage = Stage::Ended;
        }
        ends
    }

    /// When it ends by itself, if it does.
    pub fn until(&self) -> Option<Time> {
        (self.stage == Stage::Asks && !self.let_in).then_some(self.at + policy::PAIRING)
    }

    /// How the user is asked, and told what became of the answer. `trouble` is why that didn't work yet.
    pub fn notice(&self, id: &str, trouble: Option<&str>) -> Notice {
        let choice = |id: &str, label: &str| Choice { id: id.into(), label: label.into() };
        let device = format!("\"{}\", paired {}", self.name, day_and_time(self.at));
        let now = if self.let_in { "It can see and do everything." } else { "It sees and does nothing." };
        let (title, text, choices) = match (self.stage, trouble) {
            (Stage::Ended, _) => (
                "A device wasn't let in",
                format!(
                    "{device}: that ended before you said it's yours, so nothing got in. If it is yours, pair it again."
                ),
                vec![choice(SEEN, "OK")],
            ),
            (Stage::Keeps, Some(why)) => (
                "Your device isn't let in yet",
                format!("{device}. {why} The app keeps trying."),
                vec![choice(REMOVE, "Remove it"), choice(KEEP, "Try now")],
            ),
            (Stage::Removes, Some(why)) => (
                "A device isn't removed yet",
                format!("{device}. {now} {why} The app keeps trying."),
                vec![choice(REMOVE, "Try now")],
            ),
            _ if self.let_in => (
                "Is this device yours?",
                format!(
                    "{device}. A command in a terminal let it in, so it can see and do everything. If that wasn't you, remove it."
                ),
                vec![choice(REMOVE, "Remove it"), choice(KEEP, "It's mine")],
            ),
            _ => (
                "Is this device yours?",
                format!(
                    "{device}. It sees and does nothing until you say that it's yours. If you didn't pair it, remove it."
                ),
                vec![choice(REMOVE, "Remove it"), choice(KEEP, "It's mine")],
            ),
        };
        Notice {
            key: key(id),
            kind: Kind::Question,
            title: title.into(),
            text_when_locked: text.clone(),
            text,
            opens: Opens::Home,
            session: None,
            home: None,
            choices,
        }
    }
}

pub fn key(id: &str) -> String {
    format!("phone {id}")
}

/// By the clock on this computer's wall, such as "December 28 at 14:32".
pub fn day_and_time(at: Time) -> String {
    let seconds: libc::time_t = at.div_euclid(1000);
    let mut text = [0_u8; 64];
    // SAFETY: both get valid places for what they write, and the length of the text. The format ends with a zero.
    let known = unsafe {
        let mut parts = std::mem::zeroed::<libc::tm>();
        !libc::localtime_r(&raw const seconds, &raw mut parts).is_null()
            && libc::strftime(text.as_mut_ptr().cast(), text.len(), c"%B %-d at %H:%M".as_ptr(), &raw const parts) > 0
    };
    assert!(known, "{at} is a time that a clock can show");
    CStr::from_bytes_until_nul(&text).expect("strftime ends it").to_str().expect("the names are English").to_owned()
}

/// What the program for phones is told.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Asked {
    /// The user said that this phone is theirs.
    Keep(String),
    Remove(String),
}

/// What it says back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// Whether it is let in now. It isn't when its pairing ended or it was removed.
    Kept(bool),
    /// Whether there was one to remove.
    Removed(bool),
    /// It didn't work, in words for the user.
    Problem(String),
}

/// What became of an [`Asked`]: whether that phone was there, or why it isn't known.
pub type Done = Result<bool, String>;

pub trait Phones {
    /// The answer comes later, also when there is none.
    fn ask(&mut self, what: Asked);
}

/// The real one.
pub struct Program {
    socket: PathBuf,
    tell: Arc<dyn Fn(Asked, Done) + Send + Sync>,
}

impl Program {
    pub fn new(folder: &Path, tell: impl Fn(Asked, Done) + Send + Sync + 'static) -> Program {
        Program { socket: folder.join(SOCKET), tell: Arc::new(tell) }
    }
}

impl Phones for Program {
    fn ask(&mut self, what: Asked) {
        let (socket, tell) = (self.socket.clone(), self.tell.clone());
        thread::spawn(move || {
            let done = ask(&socket, &what);
            tell(what, done);
        });
    }
}

fn ask(socket: &Path, what: &Asked) -> Done {
    let answer = say(socket, what).map_err(|problem| match problem.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => "The program for phones isn't running.".into(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => "The program for phones doesn't answer.".into(),
        _ => format!("The program for phones can't be asked: {problem}."),
    })?;
    match (what, serde_json::from_str(&answer)) {
        (Asked::Keep(_), Ok(Answer::Kept(there))) | (Asked::Remove(_), Ok(Answer::Removed(there))) => Ok(there),
        (_, Ok(Answer::Problem(why))) => Err(shorten(&line(&why), policy::BODY)),
        _ => Err("The program for phones gave an answer that this version doesn't know.".into()),
    }
}

fn say(socket: &Path, what: &Asked) -> io::Result<String> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all((serde_json::to_string(what).expect("it is text") + "\n").as_bytes())?;
    let mut answer = String::new();
    BufReader::new(stream.take(ANSWER)).read_line(&mut answer)?;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn the_program_for_phones_is_asked_and_each_answer_is_understood() {
        let folder = std::env::temp_dir().join(format!("delivery-phones-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (tell, told) = channel();
        let mut program = Program::new(&folder, move |what, done| tell.send((what, done)).unwrap());
        let mut done = |what: &Asked| {
            program.ask(what.clone());
            let (about, done) = told.recv_timeout(Duration::from_secs(20)).unwrap();
            assert_eq!(about, *what);
            done
        };
        let (keep, remove) = (Asked::Keep("a".into()), Asked::Remove("a".into()));
        assert_eq!(done(&keep), Err("The program for phones isn't running.".into()));

        let listener = UnixListener::bind(folder.join(SOCKET)).unwrap();
        let unknown = "The program for phones gave an answer that this version doesn't know.";
        let cases = [
            (&keep, "{\"kept\":true}\n", Ok(true)),
            (&keep, "{\"kept\":false}\n", Ok(false)),
            (&remove, "{\"removed\":true}\n", Ok(true)),
            (&remove, "{\"removed\":false}\n", Ok(false)),
            (&remove, "{\"problem\":\"The disk\\nis full.\"}\n", Err("The disk is full.")),
            // Nothing here says that this phone was removed.
            (&remove, "{\"kept\":true}\n", Err(unknown)),
            (&keep, "{\"removed\":true}\n", Err(unknown)),
            (&keep, "", Err(unknown)),
        ];
        let answers = cases.each_ref().map(|(_, answer, _)| *answer);
        let phone = thread::spawn(move || {
            answers.map(|answer| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut asked = String::new();
                BufReader::new(stream.try_clone().unwrap()).read_line(&mut asked).unwrap();
                stream.write_all(answer.as_bytes()).unwrap();
                asked
            })
        });
        for (what, answer, expected) in &cases {
            assert_eq!(done(what), expected.map_err(str::to_owned), "{answer}");
        }
        let asked = phone.join().unwrap();
        assert_eq!((&*asked[0], &*asked[2]), ("{\"keep\":\"a\"}\n", "{\"remove\":\"a\"}\n"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_name_is_one_short_line_that_everybody_sees() {
        let name = |given: &str| Pairing::new(given, 0, false, 0).name;
        assert_eq!(name("  My\nphone "), "My phone");
        assert_eq!(name("My\u{202e}enohp\u{200b}"), "My enohp");
        assert_eq!(name("\u{200b}\n"), "no name");
        assert_eq!(name(&"x".repeat(500)).chars().count(), policy::DEVICE + 1);
    }

    /// The examples in `format/` are what both programs say.
    #[test]
    fn the_examples_are_the_format() {
        #[derive(Deserialize)]
        struct Examples {
            asked: Vec<serde_json::Value>,
            answers: Vec<serde_json::Value>,
        }
        let examples: Examples = serde_json::from_str(include_str!("../format/phone.json")).unwrap();
        let asked = [Asked::Keep("pairing_1".into()), Asked::Remove("pairing_1".into())];
        assert_eq!(examples.asked, asked.map(|what| serde_json::to_value(what).unwrap()));
        let problem = Answer::Problem("The list of devices can't be saved: the disk is full.".into());
        let answers = [Answer::Kept(true), Answer::Kept(false), Answer::Removed(true), Answer::Removed(false), problem];
        assert_eq!(examples.answers, answers.map(|what| serde_json::to_value(what).unwrap()));
    }
}
