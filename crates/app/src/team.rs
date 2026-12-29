//! The team that opened this window (`team/start.ts`). When its process is killed, its server ends with it, and the next
//! team has a server with another password. This window doesn't get that one, so that nothing hands it out to whoever asks.
//! That keeps nobody out who looks for it: an agent's command runs as the same user, and can read the password in
//! `/proc/<number>/environ`. So the window stays for what was written in it, and says so.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ::text_box::Connects;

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

/// What connects a model provider: the team's own command, or OpenCode's for a server that somebody else started.
pub fn connects() -> Connects {
    let named = |name| std::env::var(name).ok().filter(|value: &String| !value.is_empty());
    if let Some(command) = named("PROJECTILE_COMMITTING_CONNECT") {
        return Connects { command, reopens: true, password: false };
    }
    let command = login(named("OPENCODE_SERVER_URL").as_deref());
    Connects { command, reopens: false, password: opencode::password().is_some_and(|word| !word.is_empty()) }
}

/// OpenCode's command for the server at `url`. A name and a password in the address don't show, and it stays one word for
/// a shell.
fn login(url: Option<&str>) -> String {
    let Some(url) = url else { return "opencode auth login".into() };
    let url = opencode::shown(url);
    let plain = |c: char| c.is_ascii_alphanumeric() || "-._~:/[]".contains(c);
    let url = if url.chars().all(plain) { url } else { format!("'{}'", url.replace('\'', "'\\''")) };
    format!("opencode auth login --server {url}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Runs,
    Ended,
    /// Another one runs.
    Again,
}

pub struct Team {
    process: u32,
    /// Where a team listens for the next start.
    control: PathBuf,
    state: State,
    /// The process that started this one. The system names another when that has ended.
    parent: fn() -> u32,
}

impl Team {
    /// The one that this window's variables name. A window that was started by itself has none.
    pub fn new() -> Option<Team> {
        let process = std::env::var("PROJECTILE_COMMITTING_TEAM").ok()?.parse().ok()?;
        let control = std::env::var_os("PROJECTILE_COMMITTING_CONTROL")?.into();
        let team = Team { process, control, state: State::Runs, parent: std::os::unix::process::parent_id };
        // Something in between, such as a script, would look like a team that has ended.
        ((team.parent)() == process).then_some(team)
    }

    /// Returns whether something changed.
    pub fn look(&mut self) -> bool {
        let state = if (self.parent)() == self.process {
            State::Runs
        } else if UnixStream::connect(&self.control).is_ok() {
            State::Again
        } else {
            State::Ended
        };
        std::mem::replace(&mut self.state, state) != state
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
        Team { process: 7, control, state: State::Runs, parent: || 1 }
    }
}

/// Without an answer the team may end.
fn says_no(control: &Path) -> bool {
    let ask = || {
        let mut team = UnixStream::connect(control)?;
        team.set_read_timeout(Some(ANSWERS))?;
        team.set_write_timeout(Some(ANSWERS))?;
        // Its number, because two windows can close at the same time.
        writeln!(team, "{{\"kind\":\"ends\",\"window\":{}}}", std::process::id())?;
        let mut answer = String::new();
        // All of it, or the team's end of the socket breaks.
        team.read_to_string(&mut answer)?;
        Ok::<_, std::io::Error>(answer)
    };
    ask().is_ok_and(|answer| answer == "no\n")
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

    #[test]
    fn the_command_is_one_line_for_a_shell_and_shows_no_password() {
        assert_eq!(login(None), "opencode auth login");
        assert_eq!(login(Some("http://127.0.0.1:4096")), "opencode auth login --server http://127.0.0.1:4096");
        assert_eq!(login(Some("http://me:secret@host:1")), "opencode auth login --server http://host:1");
        assert_eq!(login(Some("http://host/a&b'c")), r"opencode auth login --server 'http://host/a&b'\''c'");
    }
}
