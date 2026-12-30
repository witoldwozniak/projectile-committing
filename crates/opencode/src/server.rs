//! Finds the OpenCode server and the folder on it. All of it runs before the window opens, so a server that can't be
//! reached is said in the terminal instead of in an empty window.

use std::path::Path;
use std::sync::OnceLock;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use opencode_kit::client::Server;
use opencode_kit::local_service::discover_local_server;

use crate::reasons::of_system;

/// Where a server listens when nothing says otherwise.
const DEFAULT_SERVER: &str = "http://127.0.0.1:4096";

/// The variable with the server's password.
pub const PASSWORD: &str = "OPENCODE_SERVER_PASSWORD";

/// Says that the password comes as the first line of the input instead. Every program of the same user can read the variables
/// that another one was started with, for as long as that runs, and nobody finds in a pipe what was read from it.
pub const COMES_BY_INPUT: &str = "PROJECTILE_COMMITTING_PASSWORD_BY_INPUT";

/// What the program was given at its start.
static KEPT: OnceLock<Option<String>> = OnceLock::new();

/// Takes the server's password from the input or out of the variables, so that no program that is started from here gets it. One
/// that needs it is given [`password`] by name.
///
/// # Safety
///
/// It has to be the first thing that a program does: no other thread may read or change the variables meanwhile.
pub unsafe fn take_password() {
    let kept = if std::env::var_os(COMES_BY_INPUT).is_some() {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).expect("the password comes by the input");
        let password = line.trim_end_matches('\n');
        assert!(!password.is_empty(), "the input ended before the password came");
        Some(password.to_owned())
    } else {
        std::env::var(PASSWORD).ok()
    };
    assert!(KEPT.set(kept).is_ok(), "it was taken already");
    // SAFETY: there is no other thread, as this function asks for.
    unsafe {
        std::env::remove_var(PASSWORD);
        std::env::remove_var(COMES_BY_INPUT);
    }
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
    // A browser has no variables, so there is no password to choose for.
    #[cfg(target_arch = "wasm32")]
    let _ = password;
    #[cfg(not(target_arch = "wasm32"))]
    let found = choose(found, DEFAULT_SERVER, password);
    found
}

/// How long a service that is registered may take to answer. One that hangs must not hold up the start, and one that is only
/// slow must not lose its place to another server.
#[cfg(not(target_arch = "wasm32"))]
const QUICK: Duration = Duration::from_secs(2);
/// The same for the server on the usual port, behind which there is no other to try.
#[cfg(not(target_arch = "wasm32"))]
const SLOW: Duration = Duration::from_secs(5);

/// `found`, or the server at the `usual` address when `found` doesn't answer. OpenCode's client looks for the password in
/// the variables, where it isn't any more, so it can't try that one with it. The password goes only to a server that asks
/// for one.
#[cfg(not(target_arch = "wasm32"))]
fn choose(found: Server, usual: &str, password: Option<&str>) -> Server {
    let answer = |server: &Server, patience: Duration| {
        let asked = server.plugin_request("GET", "/api/info", None, None, &[], Some(patience));
        let asked = || opencode_kit::async_task::block_on_fast(asked).ok();
        server.reachable().then(asked).flatten().map(|(status, ..)| status)
    };
    let plain = Server::anonymous(usual);
    // Whoever reads that there is no server should look at the usual place, not at the one of a service that is gone.
    let or_usual = |found: Server| if found.reachable() { found } else { Server::anonymous(usual) };
    let Some(password) = password else { return or_usual(found) };
    let is_usual = found.base == plain.base;
    if !is_usual && answer(&found, QUICK) == Some(200) {
        return found;
    }
    match answer(if is_usual { &found } else { &plain }, SLOW) {
        Some(401) => plain.with_password(password),
        Some(_) if !is_usual => plain,
        _ => or_usual(found),
    }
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
    let full = path.canonicalize().map_err(|e| format!("{} can't be opened: {}.", path.display(), of_system(&e)))?;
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

    /// A server that answers with `status`, or doesn't answer. Says who signed in.
    fn plays(status: Option<u16>) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let signed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = signed.clone();
        std::thread::spawn(move || {
            let mut silent = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let Some(status) = status else {
                    silent.push(stream);
                    continue;
                };
                let lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
                let head: Vec<String> = lines.take_while(|line| !line.is_empty()).collect();
                let is_sign = |line: &&String| line.to_lowercase().starts_with("authorization:");
                kept.lock().unwrap().extend(head.iter().find(is_sign).cloned());
                let head = "content-type: application/json\r\nconnection: close\r\ncontent-length: 2";
                write!(stream, "HTTP/1.1 {status} X\r\n{head}\r\n\r\n{{}}").ok();
            }
        });
        (address, signed)
    }

    #[test]
    fn the_password_goes_only_to_a_server_that_asks_for_one() {
        let nobody = "http://127.0.0.1:9";
        for (status, gets) in [(Some(401), true), (Some(500), false), (Some(200), false)] {
            // OpenCode's client found this one, or a service that is gone.
            for found in [None, Some(nobody)] {
                let (usual, signed) = plays(status);
                let chosen = choose(Server::anonymous(found.unwrap_or(&usual)), &usual, Some("secret"));
                assert_eq!((&*chosen.base, chosen.auth_header().is_some()), (&*usual, gets), "{status:?} {found:?}");
                assert!(signed.lock().unwrap().is_empty(), "it was only asked so far");
            }
        }
        let (service, _) = plays(Some(200));
        let (usual, _) = plays(Some(401));
        let found = Server::anonymous(&service).with_password("its own");
        let own = found.auth_header().map(str::to_owned);
        let chosen = choose(found, &usual, Some("secret"));
        assert_eq!((&*chosen.base, chosen.auth_header()), (&*service, own.as_deref()), "it works, so it stays");
    }

    #[test]
    fn a_service_that_hangs_or_is_gone_does_not_stand_in_the_way() {
        let (hangs, _) = plays(None);
        let (usual, _) = plays(Some(401));
        let began = std::time::Instant::now();
        let chosen = choose(Server::anonymous(&hangs), &usual, Some("secret"));
        assert!(*chosen.base == *usual && began.elapsed() < SLOW, "{:?}", began.elapsed());
        let (gone, usual) = ("http://127.0.0.1:9", "http://127.0.0.1:7");
        for password in [None, Some("secret")] {
            assert_eq!(
                &*choose(Server::anonymous(gone), usual, password).base,
                usual,
                "that is what a person looks at"
            );
        }
    }
}
