//! What the command line asks for, and the server and conversation it leads to. All of it runs before the window opens,
//! so a server that can't be reached is said in the terminal instead of in an empty window.

use std::path::Path;

use opencode_kit::async_task::block_on_fast;
use opencode_kit::client::{self, Server};
use opencode_kit::local_service::discover_local_server;
use opencode_kit::model::SessionInfo;
use opencode_kit::plain_error::plain_error;

/// Where a server listens when nothing says otherwise.
const DEFAULT_SERVER: &str = "http://127.0.0.1:4096";

pub const USAGE: &str = "\
Usage: command-center [--new] [DIRECTORY]

Opens the start screen: what waits for you, and your projects on an OpenCode server. The project in DIRECTORY (the
current one by default) is always among them.

  --new   open a new conversation in DIRECTORY instead

The server is the OpenCode service running on this computer, or the one these name:
  OPENCODE_SERVER_URL, OPENCODE_SERVER_PASSWORD";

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
    /// It exists on the server.
    Open(Box<SessionInfo>),
    /// It gets created with its first message, so closing the window without writing leaves nothing behind.
    New { id: String },
}

pub struct Launch {
    pub server: Server,
    pub directory: String,
    pub conversation: Conversation,
    /// Whether the window opens on the start screen instead of the conversation.
    pub start: bool,
}

pub fn launch(options: &Options) -> Result<Launch, String> {
    let server = find_server()?;
    let directory = directory(&server, options.directory.as_deref())?;
    let latest = if options.new { None } else { latest_session(&server, &directory)? };
    let conversation = latest
        .map_or_else(|| Conversation::New { id: client::session_id() }, |info| Conversation::Open(Box::new(info)));
    Ok(Launch { server, directory, conversation, start: !options.new })
}

/// The server's address to show a person: without a name and password that may stand in it.
pub fn address(server: &Server) -> String {
    let Some((scheme, rest)) = server.base.split_once("://") else { return server.base.to_string() };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..end].rfind('@').map_or(rest, |at| &rest[at + 1..]);
    format!("{scheme}://{host}")
}

fn find_server() -> Result<Server, String> {
    let named = std::env::var("OPENCODE_SERVER_URL").ok().filter(|url| !url.is_empty());
    let server = match &named {
        Some(url) => Server::new(url),
        None => discover_local_server(&Server::new(DEFAULT_SERVER)),
    };
    if server.reachable() {
        return Ok(server);
    }
    let hint = if named.is_some() {
        "Check OPENCODE_SERVER_URL."
    } else {
        "Start one with `opencode serve`, or name a running one with OPENCODE_SERVER_URL and OPENCODE_SERVER_PASSWORD."
    };
    Err(format!("No OpenCode server answers at {}. {hint}", address(&server)))
}

/// The directory as the server knows it. Only a server on this computer shares our files, so a relative path means
/// nothing to any other.
fn directory(server: &Server, asked: Option<&str>) -> Result<String, String> {
    if !server.is_local() {
        return match asked {
            Some(path) if Path::new(path).is_absolute() => Ok(path.to_owned()),
            _ => Err(format!("{} is on another computer: give the full path of a directory there.", address(server))),
        };
    }
    let path = Path::new(asked.unwrap_or("."));
    let full = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
    if !full.is_dir() {
        return Err(format!("{} is not a directory.", full.display()));
    }
    full.into_os_string().into_string().map_err(|p| format!("{} is not UTF-8, which OpenCode can't take.", p.display()))
}

fn latest_session(server: &Server, directory: &str) -> Result<Option<SessionInfo>, String> {
    let path = format!("/api/session?parentID=null&archived=false&limit=1&order=desc&directory={}", encode(directory));
    let sessions = block_on_fast(server.fetch_sessions(&path));
    let sessions = sessions.map_err(|e| match e.status() {
        Some(401) => {
            format!("{} refused the password. Set OPENCODE_SERVER_PASSWORD to the one it runs with.", address(server))
        }
        _ => format!("{} didn't list its conversations: {}", address(server), plain_error(&e.to_string())),
    })?;
    Ok(sessions.into_iter().next())
}

/// `text` as a query value.
fn encode(text: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._~".contains(&b);
    text.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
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
    fn a_shown_address_keeps_no_password() {
        let shown = |base: &str| address(&Server::new(base));
        assert_eq!(shown("http://me:secret@host:4096"), "http://host:4096");
        assert_eq!(shown("http://127.0.0.1:4096"), "http://127.0.0.1:4096");
    }

    #[test]
    fn a_directory_survives_the_address() {
        assert_eq!(encode("/home/w/Żółw & co"), "%2Fhome%2Fw%2F%C5%BB%C3%B3%C5%82w%20%26%20co");
    }

    #[test]
    fn unknown_options_and_second_directories_are_refused() {
        assert!(parse(&args("--nwe")).unwrap_err().contains("--nwe"));
        assert!(parse(&args("/one /two")).unwrap_err().contains("/two"));
    }
}
