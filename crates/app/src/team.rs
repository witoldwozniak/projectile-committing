//! The team that opened this window (`team/start.ts`). When its process is killed, its server ends with it, and the next
//! team has a server with another password. This window doesn't get that one, so that nothing hands it out to whoever asks.
//! That keeps nobody out who looks for it: an agent's command runs as the same user, and can read the password in
//! `/proc/<number>/environ`. So the window stays for what was written in it, and says so.

use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use ::text_box::Connects;

/// How many seconds pass between two looks at whether there is another team.
pub const LOOK: f64 = 2.0;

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
        return Connects { command, reopens: true };
    }
    let server = named("OPENCODE_SERVER_URL").map_or(String::new(), |url| format!(" --server {url}"));
    Connects { command: format!("opencode auth login{server}"), reopens: false }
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
