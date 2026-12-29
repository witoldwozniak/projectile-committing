//! What the command line asks for, and the server and conversation it leads to. All of it runs before the window opens,
//! so a server that can't be reached is said in the terminal instead of in an empty window.

use std::path::Path;

use opencode::Opencode;
use tracker::Connection;
use types::Agents;
use types::tracker::Tracker;

use crate::kept::{self, Kept};

pub const USAGE: &str = "\
Usage: projectile-committing [--new] [DIRECTORY]

Opens the start screen: what waits for you, and your projects on an OpenCode server. The project in DIRECTORY (the
current one by default) is always among them, but for your home folder, which you have to name.

  --new   open a new conversation in DIRECTORY instead

The server is the OpenCode service running on this computer, or the one these name:
  OPENCODE_SERVER_URL, OPENCODE_SERVER_PASSWORD

The settings are in ~/.config/projectile-committing.";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub new: bool,
    pub directory: Option<String>,
}

pub fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    for arg in args {
        match arg.as_str() {
            "--new" => options.new = true,
            flag if flag.starts_with('-') => return Err(format!("There is no option {flag}.\n\n{USAGE}")),
            directory if options.directory.is_none() => options.directory = Some(directory.to_owned()),
            extra => return Err(format!("One directory at a time: {extra} is a second one.\n\n{USAGE}")),
        }
    }
    Ok(options)
}

/// The conversation that's ready in the folder the window was started in.
pub enum Conversation {
    /// It exists on the server, whatever the list says that comes later.
    Open(String),
    /// It gets created with its first message, so closing the window without writing leaves nothing behind. This is the id
    /// that it will have.
    New(String),
}

pub struct Launch {
    pub agents: Opencode,
    pub tracker: Box<dyn Tracker>,
    pub directory: String,
    pub conversation: Conversation,
    /// Whether the window opens on the start screen instead of the conversation.
    pub start: bool,
    /// Nobody named the folder, and it holds the home folder. It becomes no project by that: agents would work on all that
    /// the person has.
    pub by_chance: bool,
    pub kept: Kept,
}

/// What the server and the tracker's file say before the window opens.
struct Found {
    agents: Opencode,
    tracker: Box<dyn Tracker>,
    directory: String,
    conversation: Conversation,
}

pub fn launch(options: &Options) -> Result<Launch, String> {
    let found = launch_with(&kept::folder()?, !options.new, || {
        let tracker = Box::new(Connection::new(tracker::access_file()?));
        let server = opencode::find_server()?;
        let directory = opencode::directory(&server, options.directory.as_deref())?;
        let mut agents = Opencode::new(server);
        let latest = if options.new { None } else { agents.latest_session(&directory)? };
        let conversation = latest.map_or_else(|| Conversation::New(agents.session_id()), Conversation::Open);
        Ok(Found { agents, tracker, directory, conversation })
    })?;
    let here = found.agents.is_here() && host::holds_home(Path::new(&found.directory));
    Ok(Launch { by_chance: options.directory.is_none() && !options.new && here, ..found })
}

/// Reads what was kept last: the server can take its time, and another window writes there meanwhile.
fn launch_with(folder: &Path, start: bool, find: impl FnOnce() -> Result<Found, String>) -> Result<Launch, String> {
    let Found { agents, tracker, directory, conversation } = find()?;
    let kept = Kept::read(folder.to_owned())?;
    Ok(Launch { agents, tracker, directory, conversation, start, by_chance: false, kept })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn what_another_window_keeps_while_this_one_starts_is_there() {
        let folder = kept::tests::nowhere();
        let launch = launch_with(&folder, true, || {
            Kept::read(folder.clone())?.keep("text-box", "its last words".into())?;
            Ok(Found {
                agents: opencode::testing::opencode().0,
                tracker: Box::new(tracker::Nowhere::default()),
                directory: "/work".into(),
                conversation: Conversation::New("ses_new".into()),
            })
        });
        assert_eq!(launch.unwrap().kept.part("text-box"), Some(&"its last words".into()));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn no_arguments_open_the_start_screen_here() {
        assert_eq!(parse(&[]), Ok(Options { new: false, directory: None }));
    }

    #[test]
    fn the_order_of_arguments_does_not_matter() {
        let wanted = Ok(Options { new: true, directory: Some("/work".into()) });
        assert_eq!(parse(&args("--new /work")), wanted);
        assert_eq!(parse(&args("/work --new")), wanted);
    }

    #[test]
    fn unknown_options_and_second_directories_are_refused() {
        assert!(parse(&args("--nwe")).unwrap_err().contains("--nwe"));
        assert!(parse(&args("/one /two")).unwrap_err().contains("/two"));
    }
}
