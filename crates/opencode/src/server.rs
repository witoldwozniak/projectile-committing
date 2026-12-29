//! Finds the OpenCode server and the folder on it. All of it runs before the window opens, so a server that can't be
//! reached is said in the terminal instead of in an empty window.

use std::path::Path;
use std::sync::OnceLock;

use opencode_kit::client::Server;
use opencode_kit::local_service::discover_local_server;

/// Where a server listens when nothing says otherwise.
const DEFAULT_SERVER: &str = "http://127.0.0.1:4096";

/// The variable with the server's password.
pub const PASSWORD: &str = "OPENCODE_SERVER_PASSWORD";

/// What it held when the program started.
static KEPT: OnceLock<Option<String>> = OnceLock::new();

/// Reads the server's password and takes it out of the variables, so that no program that is started from here gets it. One
/// that needs it is given [`password`] by name.
///
/// # Safety
///
/// It has to be the first thing that a program does: no other thread may read or change the variables meanwhile.
pub unsafe fn take_password() {
    let kept = std::env::var(PASSWORD).ok();
    assert!(KEPT.set(kept).is_ok(), "it was taken already");
    // SAFETY: there is no other thread, as this function asks for.
    unsafe { std::env::remove_var(PASSWORD) };
}

/// The password that [`take_password`] took.
pub fn password() -> Option<&'static str> {
    KEPT.get()?.as_deref()
}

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
    let server = match (&named, password()) {
        (Some(url), Some(password)) => Server::new(url).with_password(password),
        (Some(url), None) => Server::new(url),
        (None, password) => here(password),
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

/// The server of this computer. A service has its own password in a file, and `password` is for any other.
fn here(password: Option<&str>) -> Server {
    let found = discover_local_server(&Server::new(DEFAULT_SERVER));
    let Some(password) = password else { return found };
    // A browser has no variables, so it never comes here.
    #[cfg(target_arch = "wasm32")]
    let answers = |_: &Server| false;
    #[cfg(not(target_arch = "wasm32"))]
    let answers = |server: &Server| {
        server.reachable() && opencode_kit::async_task::block_on_fast(server.get("/api/info")).is_ok()
    };
    if answers(&found) {
        return found;
    }
    // OpenCode's client looks for the password in the variables, where it isn't any more.
    let given = Server::anonymous(DEFAULT_SERVER).with_password(password);
    if given.base == found.base || answers(&given) { given } else { found }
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
