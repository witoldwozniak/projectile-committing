//! What runs in the terminals of a conversation, and what to call them. The harness doesn't say when that changes, so the
//! window looks again from time to time while a name of one is on screen.

use std::time::Duration;

use look::unseen::spelled;
use rune::Tx;
use types::agents::Terminal;
use types::{Command, Item};

use crate::{Asked, DisplayHost, offers, request, term};

/// Seconds between two looks.
const LOOK: f64 = 5.0;

/// Whose terminals were asked for last, and when they are again.
#[derive(Default)]
pub struct Looks(Option<(String, f64)>);

impl Looks {
    /// The connection was lost. What was asked before gets no answer.
    pub fn gap(&mut self) {
        self.0 = None;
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
        offers(s).is_some() || s.display().canvases.get(session).is_some_and(is_terminal)
    });
    let Some(session) = session.filter(|_| s.store().offline.is_none()) else {
        // The next one asks at once.
        return s.display_mut().looks.gap();
    };
    let now = s.clock();
    if let Some((of, at)) = &s.display().looks.0
        && *of == session
        && now < *at
    {
        return tx.wake_after(Duration::from_secs_f64(at - now));
    }
    tx.wake_after(Duration::from_secs_f64(LOOK));
    s.display_mut().looks.0 = Some((session.clone(), now + LOOK));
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
