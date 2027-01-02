//! The team that opened this window (`team/start.ts`). When its process is killed, its server ends with it, and the next
//! team has a server with another password. This window doesn't get that one, so that nothing hands it out to whoever asks.
//! That keeps nobody out who looks for it: an agent's command runs as the same user, and can read the password in
//! `/proc/<number>/environ`. So the window stays for what was written in it, and says so.

use std::fs::File;
use std::io::{BufRead as _, BufReader, Read, Write};
use std::os::fd::{FromRawFd as _, RawFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use rune::Waker;
use setup::Missing;

/// How many seconds pass between two looks at whether there is another team.
pub const LOOK: f64 = 2.0;

/// How long the team may take for an answer. The window waits for it.
const ANSWERS: Duration = Duration::from_millis(300);

const ENDED: &str = "The team ended. Open the app again. What you wrote here can still be copied.";
const AGAIN: &str =
    "The team was started again, in a window of its own. Copy what you still need from this one, then close it.";

/// What went wrong while the team started, in words for the person.
pub fn says() -> Option<String> {
    std::env::var("PROJECTILE_COMMITTING_SAYS").ok().filter(|says| !says.is_empty())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Runs,
    Ended,
    /// Another one runs.
    Again,
}

/// Names the number of the open file in which the team says [`CLOSE`].
const ASKS: &str = "PROJECTILE_COMMITTING_ASKS";
/// The team stops, and asks the window to close as if the person had closed it. That way it can ask them something first.
const CLOSE: &str = "close";
/// Begins the line that says what is missing of what agents sign in with, as JSON, or `null`.
const TOKENS: &str = "tokens ";

/// Takes the file in which the team asks this window to close, so that no program that is started from here gets it.
///
/// # Safety
///
/// No other thread may run yet, and nothing else may have taken the file.
pub unsafe fn take_line() -> Option<File> {
    let number: RawFd = std::env::var(ASKS).ok()?.parse().ok()?;
    // SAFETY: there is no other thread, as this function asks for. The flag is all that is changed on the file, and that fails
    // when it isn't open.
    unsafe {
        std::env::remove_var(ASKS);
        (libc::fcntl(number, libc::F_SETFD, libc::FD_CLOEXEC) == 0).then(|| File::from_raw_fd(number))
    }
}

pub struct Team {
    process: u32,
    /// Where a team listens for the next start.
    control: PathBuf,
    state: State,
    /// The process that started this one. The system names another when that has ended.
    parent: fn() -> u32,
    line: Option<File>,
    /// It asked the window to close, and nobody has seen that yet.
    asks: Arc<AtomicBool>,
    /// The newest word about the tokens that nobody has seen yet.
    tokens: Arc<Mutex<Option<Option<Missing>>>>,
    /// It waits for this window.
    waits: bool,
}

impl Team {
    /// The one that this window's variables name. A window that was started by itself has none.
    pub fn new(line: Option<File>) -> Option<Team> {
        let process = std::env::var("PROJECTILE_COMMITTING_TEAM").ok()?.parse().ok()?;
        let control = std::env::var_os("PROJECTILE_COMMITTING_CONTROL")?.into();
        let team = Team {
            process,
            control,
            state: State::Runs,
            parent: std::os::unix::process::parent_id,
            line,
            asks: Arc::default(),
            tokens: Arc::default(),
            waits: false,
        };
        // Something in between, such as a script, would look like a team that has ended.
        ((team.parent)() == process).then_some(team)
    }

    /// Returns whether something changed.
    pub fn look(&mut self) -> bool {
        let state = if (self.parent)() == self.process {
            State::Runs
        } else if sockets::connect(&self.control).is_ok() {
            State::Again
        } else {
            State::Ended
        };
        std::mem::replace(&mut self.state, state) != state
    }

    /// Hears from now on when the team asks the window to close, and what it says of the tokens.
    pub fn listen(&mut self, waker: Waker) {
        let Some(line) = self.line.take() else { return };
        let (asks, tokens) = (self.asks.clone(), self.tokens.clone());
        // It ends with the team, which closes its end.
        thread::spawn(move || {
            for said in BufReader::new(line).lines().map_while(Result::ok) {
                if said == CLOSE {
                    asks.store(true, Ordering::Relaxed);
                    waker();
                } else if let Some(said) = said.strip_prefix(TOKENS) {
                    let said = serde_json::from_str(said).expect("the team writes lines that this window knows");
                    *tokens.lock().unwrap_or_else(PoisonError::into_inner) = Some(said);
                    waker();
                }
            }
        });
    }

    /// Whether the team asks the window to close, and didn't before.
    pub fn asks_to_close(&mut self) -> bool {
        let asks = self.asks.swap(false, Ordering::Relaxed);
        self.waits |= asks;
        asks
    }

    /// What the team said of the tokens since this was asked last. `Some(None)`: none is missing.
    pub fn missing(&mut self) -> Option<Option<Missing>> {
        self.tokens.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Has the team ask Proton Pass again.
    pub fn try_again(&self) -> Result<(), String> {
        let problem = "The app can't be asked to try again. Close it and open it again";
        match tell(&self.control, "tokens") {
            Ok(said) if said == "ok\n" => Ok(()),
            Ok(_) => Err(format!("{problem}.")),
            Err(why) => Err(format!("{problem}: {why}")),
        }
    }

    /// The person keeps the window open. The team doesn't stop then, if it waits for that.
    pub fn stays(&mut self) -> Result<(), String> {
        if !std::mem::take(&mut self.waits) || self.state != State::Runs {
            return Ok(());
        }
        let said = tell(&self.control, "stays");
        said.map(drop)
            .map_err(|why| format!("The app may still end, because it didn't hear that this window stays: {why}"))
    }

    /// Whether the team ends once this window is closed, and all that runs in terminals with it. Not when another window is
    /// open, or when somebody started it in a terminal of their own.
    pub fn ends_with_the_window(&self) -> bool {
        self.state == State::Runs && !says_no(&self.control)
    }

    /// What the person has to know, once it isn't there any more.
    pub fn trouble(&self) -> Option<&'static str> {
        match self.state {
            State::Runs => None,
            State::Ended => Some(ENDED),
            State::Again => Some(AGAIN),
        }
    }

    #[cfg(test)]
    pub fn gone(control: PathBuf) -> Team {
        Team {
            process: 7,
            control,
            state: State::Runs,
            parent: || 1,
            line: None,
            asks: Arc::default(),
            tokens: Arc::default(),
            waits: false,
        }
    }

    /// One that asks by `line`.
    #[cfg(test)]
    pub fn asking(control: PathBuf, line: File) -> Team {
        Team { line: Some(line), ..Team::gone(control) }
    }
}

/// Without an answer the team may end.
fn says_no(control: &Path) -> bool {
    tell(control, "ends").is_ok_and(|answer| answer == "no\n")
}

/// Says something about this window, and returns the answer.
fn tell(control: &Path, kind: &str) -> std::io::Result<String> {
    let mut team = sockets::connect(control)?;
    team.set_read_timeout(Some(ANSWERS))?;
    team.set_write_timeout(Some(ANSWERS))?;
    // Its number, because two windows can close at the same time.
    writeln!(team, "{{\"kind\":\"{kind}\",\"window\":{}}}", std::process::id())?;
    let mut answer = String::new();
    // All of it, or the team's end of the socket breaks.
    team.read_to_string(&mut answer)?;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words are those of `team/control.ts`.
    #[test]
    fn the_team_says_whether_it_ends_with_the_window() {
        let folder = crate::kept::tests::nowhere();
        std::fs::create_dir_all(&folder).unwrap();
        for (answer, ends) in [(Some("yes\n"), true), (Some("no\n"), false), (Some(""), true), (None, true)] {
            let control = folder.join(format!("{ends}-{}.sock", answer.map_or(9, str::len)));
            let team = std::os::unix::net::UnixListener::bind(&control).unwrap();
            let answers = std::thread::spawn(move || {
                let (mut window, _) = team.accept().unwrap();
                let mut asks = String::new();
                std::io::BufRead::read_line(&mut std::io::BufReader::new(&window), &mut asks).unwrap();
                match answer {
                    Some(answer) => window.write_all(answer.as_bytes()).unwrap(),
                    None => std::thread::sleep(2 * ANSWERS),
                }
                asks
            });
            assert_eq!(Team::gone(control).ends_with_the_window(), ends, "{answer:?}");
            let asks = format!("{{\"kind\":\"ends\",\"window\":{}}}\n", std::process::id());
            assert_eq!(answers.join().unwrap(), asks);
        }
        assert!(Team::gone(folder.join("nobody.sock")).ends_with_the_window());
    }
}
