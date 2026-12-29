//! Finds the OpenCode server and the folder on it. All of it runs before the window opens, so a server that can't be
//! reached is said in the terminal instead of in an empty window.

use std::path::Path;

use opencode_kit::client::Server;
use opencode_kit::local_service::discover_local_server;

/// Where a server listens when nothing says otherwise.
const DEFAULT_SERVER: &str = "http://127.0.0.1:4096";

/// The server's address to show a person: without a name and password that may stand in it.
pub fn address(server: &Server) -> String {
    let Some((scheme, rest)) = server.base.split_once("://") else { return server.base.to_string() };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..end].rfind('@').map_or(rest, |at| &rest[at + 1..]);
    format!("{scheme}://{host}")
}

/// [`address`] of the server at `url`.
pub fn shown(url: &str) -> String {
    address(&Server::new(url))
}

/// The OpenCode service running on this computer, or the one that `OPENCODE_SERVER_URL` names.
pub fn find_server() -> Result<Server, String> {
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
pub fn directory(server: &Server, asked: Option<&str>) -> Result<String, String> {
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

/// `text` as a query value.
pub(crate) fn encode(text: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._~".contains(&b);
    text.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
