//! What runs in the terminals of a conversation, and what to call them. The harness doesn't say when that changes, so the
//! window looks again from time to time while a name of one is on screen.
//!
//! A tab goes by the terminal's id. One that has only a name, because an agent showed it or it was just started, finds its
//! terminal once and keeps it: a program can call itself what it wants, and what somebody types for one terminal must not
//! arrive in another.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use look::unseen::spelled;
use rune::Tx;
use types::agents::Terminal;
use types::{Command, Item};

use crate::canvas::Ask;
use crate::{Asked, DisplayHost, Seen, offers, request, term};

/// Seconds between two looks.
const LOOK: f64 = 5.0;

/// Whose terminals were asked for last, and when they are again.
#[derive(Default)]
pub struct Looks {
    last: Option<(String, f64)>,
    /// Those of these sessions are known since the window is connected. The key for the terminal goes to one that runs, also
    /// when nothing on screen says so.
    known: HashSet<String>,
}

impl Looks {
    /// The connection was lost. What was asked before gets no answer.
    pub fn gap(&mut self) {
        *self = Looks::default();
    }
}

/// Which terminals the tabs mean that have only a name, by their session and that name.
#[derive(Default)]
pub struct Names {
    ids: HashMap<(String, String), String>,
    /// Those that were started here. The harness has their name as given.
    started: HashSet<(String, String)>,
}

/// The user shows `item`. A terminal that nobody knows was just started, so nothing that calls itself so later is it.
pub fn shows<H: DisplayHost>(s: &mut H, session: &str, item: &Item) {
    let Item::Terminal { name, id: None } = item else { return };
    if find(s, session, name, None).err() != Some(0) {
        return;
    }
    let key = (session.to_owned(), name.to_owned());
    let names = &mut s.display_mut().names;
    names.ids.remove(&key);
    names.started.insert(key);
}

/// The terminal that an item means. `Err`: how many it could be.
pub fn find<'a, H: DisplayHost>(s: &'a H, session: &str, name: &str, id: Option<&str>) -> Result<&'a Terminal, usize> {
    let all = s.store().talk(session).map(|talk| talk.terminals.as_slice()).unwrap_or_default();
    let (names, key) = (&s.display().names, (session.to_owned(), name.to_owned()));
    if let Some(id) = id.or(names.ids.get(&key).map(String::as_str)) {
        return all.iter().find(|one| one.id == id).ok_or(0);
    }
    let has_name = || all.iter().filter(|one| one.name == name);
    // What somebody named so comes before a program that says so.
    let given = names.started.contains(&key) || has_name().any(|one| one.named);
    let mut found = has_name().filter(|one| one.named || !given);
    match (found.next(), found.count()) {
        (Some(one), 0) => Ok(one),
        (first, more) => Err(usize::from(first.is_some()) + more),
    }
}

/// Whether two items are the same thing. One of them may not know the terminal's id yet.
pub fn is_same(a: &Item, b: &Item) -> bool {
    match (a, b) {
        (Item::Terminal { name, id }, Item::Terminal { name: other, id: of_other }) => {
            name == other && (id.is_none() || of_other.is_none() || id == of_other)
        }
        _ => a == b,
    }
}

/// Keeps which terminals the tabs on screen mean, here and on the server.
pub fn keep<H: DisplayHost>(s: &mut H, seen: &[Seen]) {
    for seen in seen {
        let Item::Terminal { name, id: None } = &seen.item else { continue };
        let key = (seen.session.clone(), name.clone());
        let Some(id) = find(s, &seen.session, name, None).ok().map(|one| one.id.clone()) else { continue };
        if s.display_mut().names.ids.insert(key, id.clone()).as_ref() == Some(&id) {
            continue;
        }
        if let Some(tab) = &seen.tab {
            crate::ask(s, &seen.session, Ask::Terminal { tab: tab.clone(), id });
        }
    }
}

/// Runs before each frame.
pub fn look<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    // The phone's server refuses all about terminals, which are only for the computer.
    if cfg!(target_arch = "wasm32") {
        return;
    }
    let session = s.here().filter(|session| {
        let is_terminal = |canvas: &crate::Canvas| canvas.tabs().any(|tab| matches!(tab.item, Item::Terminal { .. }));
        !s.display().looks.known.contains(session)
            || offers(s).is_some()
            || s.display().canvases.get(session).is_some_and(is_terminal)
    });
    let Some(session) = session.filter(|_| s.store().offline.is_none()) else {
        // The next one asks at once.
        s.display_mut().looks.last = None;
        if s.store().offline.is_some() {
            s.display_mut().looks.gap();
        }
        return;
    };
    let now = s.clock();
    if let Some((of, at)) = &s.display().looks.last
        && *of == session
        && now < *at
    {
        return tx.wake_after(Duration::from_secs_f64(at - now));
    }
    tx.wake_after(Duration::from_secs_f64(LOOK));
    s.display_mut().looks.last = Some((session.clone(), now + LOOK));
    s.display_mut().looks.known.insert(session.clone());
    // One that takes long isn't asked twice.
    let asked = Asked::Terminals(session.clone());
    if !s.display().asked.values().any(|one| *one == asked) {
        request(s, Command::Terminals { session }, asked);
    }
}

/// The terminals of `session`, and what each is called on the screen: "bun in lighthouse". One of which nothing is known
/// has the name from its start. Two of the same get a number.
pub fn called<'a, H: DisplayHost>(s: &'a H, session: &str) -> Vec<(&'a Terminal, String)> {
    let all = s.store().talk(session).map(|talk| talk.terminals.as_slice()).unwrap_or_default();
    let mut called: Vec<(&Terminal, String)> = Vec::new();
    for one in all {
        let words = spelled(&words(one, term::title(s, &one.id).as_deref()));
        let mut names = std::iter::once(words.clone()).chain((2..).map(|at| format!("{words} {at}")));
        let name = names.find(|name| called.iter().all(|(_, known)| known != name));
        called.push((one, name.expect("there is always another number")));
    }
    called
}

/// `title`: what the shell calls itself now, when the window is attached to it.
fn words(one: &Terminal, title: Option<&str>) -> String {
    let place = title.and_then(place).or_else(|| last(&one.folder)).filter(|_| one.runs);
    match (&one.program, place) {
        (Some(program), Some(place)) => format!("{program} in {place}"),
        (Some(program), None) => format!("{program} in {}", one.name),
        (None, Some(place)) => place.to_owned(),
        (None, None) => one.name.clone(),
    }
}

/// The folder out of the title of a shell. Many write "name@computer:~/Work/project", or only the folder. It is newer than the
/// one that the harness knows, which is where the terminal was started.
fn place(title: &str) -> Option<&str> {
    let who = |who: &str| who.contains('@') && !who.contains(char::is_whitespace);
    match title.split_once(':') {
        Some((before, place)) if who(before) => last(place.trim()),
        _ => last(title.trim()),
    }
}

/// The last part of the path to a folder.
fn last(path: &str) -> Option<&str> {
    if !path.starts_with(['/', '~']) {
        return None;
    }
    let last = path.trim_end_matches('/').rsplit('/').next().filter(|last| !last.is_empty());
    Some(last.unwrap_or(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_is_called_by_its_program_and_its_folder() {
        let terminal = |folder: &str, program: Option<&str>| Terminal {
            name: "Terminal 1".into(),
            folder: folder.into(),
            program: program.map(str::to_owned),
            runs: true,
            ..Terminal::default()
        };
        let work = "/home/keeper/lighthouse";
        for (folder, program, title, wanted) in [
            (work, None, None, "lighthouse"),
            (work, Some("bun"), None, "bun in lighthouse"),
            (work, None, Some("keeper@tower:~/Work/two words/"), "two words"),
            (work, Some("bun"), Some("keeper@tower: ~/docs"), "bun in docs"),
            (work, None, Some("~/docs"), "docs"),
            (work, None, Some("keeper@tower:~"), "~"),
            (work, None, Some("keeper@tower:/"), "/"),
            // The title of a program says nothing about the folder.
            (work, Some("vim"), Some("guide.md (~/docs) - VIM"), "vim in lighthouse"),
            (work, None, Some("mail me@example.org: hello"), "lighthouse"),
            (work, None, Some(""), "lighthouse"),
            ("", None, None, "Terminal 1"),
            ("", Some("bun"), None, "bun in Terminal 1"),
        ] {
            assert_eq!(words(&terminal(folder, program), title), wanted, "{folder}, {program:?}, {title:?}");
        }
        // One that has ended is known by its name.
        assert_eq!(words(&Terminal { runs: false, ..terminal(work, None) }, None), "Terminal 1");
    }
}
