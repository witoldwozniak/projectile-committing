//! Where a link opens, as in "Where links open" in docs/plan.md. An agent wrote most of them, so they lead to the web, to
//! mail or into the project, and nowhere else: any other could start a program or show a file that isn't the project's.

use host::Beside;
use rune::Tx;
use types::{FileLinks, Item, Profile, WebLinks};

use crate::DisplayHost;

/// Where a link leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leads {
    Web(String),
    Mail(String),
    File {
        path: String,
        lines: Option<(u32, u32)>,
    },
    Folder(String),
    /// To another place in the same file.
    Here,
    /// Out of the web and the project.
    Out,
}

/// Follows a link in something of `session`, which works in `directory`. A relative link starts at the folder of
/// `in_file`, or at the project's in a message.
pub fn leads(link: &str, in_file: Option<&str>, directory: &str) -> Leads {
    let link = link.trim();
    let scheme = link.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase());
    match scheme.as_deref() {
        Some("http" | "https") if link.contains("://") => return Leads::Web(link.to_owned()),
        Some("mailto") => return Leads::Mail(link.to_owned()),
        _ => {}
    }
    if link.is_empty() || link.starts_with('#') {
        return Leads::Here;
    }
    // A scheme only counts as one when no path comes before its colon.
    let (path, lines) = lines(link.strip_prefix("file://").unwrap_or(link));
    let Some(path) = decoded(path) else { return Leads::Out };
    if path.contains([':', '\\', '\0']) || path.starts_with('~') {
        return Leads::Out;
    }
    let root = directory.trim_end_matches('/');
    let path = match path.strip_prefix('/') {
        Some(_) => match path.strip_prefix(root) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => rest.to_owned(),
            _ => return Leads::Out,
        },
        None => match in_file.and_then(|file| file.rsplit_once('/')) {
            Some((folder, _)) => format!("{folder}/{path}"),
            None => path,
        },
    };
    let folder = path.is_empty()
        || path.ends_with(['/', '.']) && path.rsplit('/').next().is_some_and(|last| matches!(last, "" | "." | ".."));
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.pop().is_none() => return Leads::Out,
            ".." => {}
            part => parts.push(part),
        }
    }
    let path = parts.join("/");
    if folder || path.is_empty() { Leads::Folder(path) } else { Leads::File { path, lines } }
}

/// Takes the lines off the end: `lamp.rs:12`, `lamp.rs:12-20`, `lamp.rs:12:5`, `lamp.rs#L12-L20`. Another place in the file
/// after a `#` is left out.
fn lines(link: &str) -> (&str, Option<(u32, u32)>) {
    let range = |text: &str| {
        let (first, last) = text.split_once('-').unwrap_or((text, text));
        let number = |text: &str| text.trim_start_matches('L').parse::<u32>().ok().filter(|line| *line > 0);
        let (first, last) = (number(first)?, number(last)?);
        Some((first, last.max(first)))
    };
    if let Some((path, place)) = link.split_once('#') {
        return (path, range(place));
    }
    let Some((path, end)) = link.rsplit_once(':') else { return (link, None) };
    let Some(found) = range(end) else { return (link, None) };
    // A line with a column.
    match path.rsplit_once(':').and_then(|(path, line)| Some((path, range(line)?))) {
        Some((path, line)) => (path, Some(line)),
        None => (path, Some(found)),
    }
}

/// `%20` and the like as the characters they stand for.
fn decoded(path: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
        bytes.push((digit(rest.next())? * 16 + digit(rest.next())?) as u8);
    }
    String::from_utf8(bytes).ok()
}

/// Opens the link that the user clicked in something of `session`. `other` is for Ctrl and a click.
pub fn follow<H: DisplayHost>(s: &mut H, session: &str, link: &str, in_file: Option<&str>, other: bool, tx: &mut Tx) {
    let directory = s.directory(session).unwrap_or_default();
    let (web, file) = (s.settings().web_links, s.settings().file_links);
    // Out of a file on the display it opens there too. The setting is about links in messages, where a dialog leaves the display
    // as it is.
    let on_display = in_file.is_some() && !s.display().has_dialog();
    let how = match file {
        FileLinks::Dialog if !on_display => Beside::Over,
        FileLinks::Dialog | FileLinks::Display => Beside::Tab,
    };
    match leads(link, in_file, &directory) {
        // The user clicked, so the page gets the user's own sign-ins.
        Leads::Web(address) if (web == WebLinks::Display) != other && s.display().web.works() => {
            crate::show_from(s, session, Item::Web { address, profile: Profile::User }, Beside::Tab, tx);
        }
        Leads::Web(address) | Leads::Mail(address) => s.open_outside(&address, tx),
        Leads::File { path, lines } => crate::show_from(s, session, Item::File { path, lines }, how, tx),
        Leads::Folder(path) => crate::show_from(s, session, Item::Folder { path }, how, tx),
        Leads::Here => {}
        Leads::Out => {
            s.say(format!("This link was left alone, because it leads outside the web and the project: {link}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "/work/lighthouse";

    fn file(path: &str, lines: Option<(u32, u32)>) -> Leads {
        Leads::File { path: path.into(), lines }
    }

    #[test]
    fn links_lead_to_the_web_to_mail_and_into_the_project() {
        for (link, wanted) in [
            ("https://example.org/a#b", Leads::Web("https://example.org/a#b".into())),
            ("HTTP://example.org", Leads::Web("HTTP://example.org".into())),
            ("mailto:keeper@example.org", Leads::Mail("mailto:keeper@example.org".into())),
            ("rooms.md", file("docs/rooms.md", None)),
            ("../src/lamp.rs:12", file("src/lamp.rs", Some((12, 12)))),
            ("../src/lamp.rs:12:5", file("src/lamp.rs", Some((12, 12)))),
            ("../src/lamp.rs#L12-L20", file("src/lamp.rs", Some((12, 20)))),
            ("rooms.md#the-first", file("docs/rooms.md", None)),
            ("a%20room.md", file("docs/a room.md", None)),
            ("/work/lighthouse/src/lamp.rs", file("src/lamp.rs", None)),
            ("file:///work/lighthouse/src/lamp.rs", file("src/lamp.rs", None)),
            ("..", Leads::Folder(String::new())),
            ("../src/", Leads::Folder("src".into())),
            ("#here", Leads::Here),
        ] {
            assert_eq!(leads(link, Some("docs/guide.md"), ROOT), wanted, "{link}");
        }
        assert_eq!(leads("docs/rooms.md", None, ROOT), file("docs/rooms.md", None));
    }

    #[test]
    fn links_lead_nowhere_else() {
        for link in [
            "javascript:alert(1)",
            "vscode://file/etc/passwd",
            "file:///etc/passwd",
            "/etc/passwd",
            "/work/lighthouse-secrets/key",
            "../../key",
            "%2e%2e/%2e%2e/key",
            "~/.ssh/id",
            "C:\\key",
            "ssh:host",
            "data:text/html,hi",
            "a%zz",
        ] {
            assert_eq!(leads(link, Some("docs/guide.md"), ROOT), Leads::Out, "{link}");
        }
    }
}
