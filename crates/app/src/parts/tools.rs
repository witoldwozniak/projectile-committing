//! The "Tools and project setups" part: the pages, `setups.json`, and what they write into a project's `AGENTS.md`.

use std::time::{Duration, Instant};

use host::{Beside, Host as _};
use rune::{El, Tx};
use tools::{Block, Differs, Run, SetupsFile, State, ToolsHost};
use types::agents::DisplayRefusal;
use types::{Command, Item, Refusal, Setups, Ticket, Update};

use crate::app::{App, Page};

const AGENTS: &str = "AGENTS.md";
/// How often the window looks whether something else changed `setups.json`.
const LOOK: Duration = Duration::from_secs(1);

pub struct Part {
    state: State,
    file: SetupsFile,
    looked: Option<Instant>,
    /// The project of the page, by its folder. `None`: the page for all of them.
    pub home: Option<String>,
    writings: Vec<Writing>,
    /// Waits for the display of this session to say whether it is there: without it, nobody would see the terminal.
    runs: Option<(Ticket, String, Run)>,
}

/// A block on its way into a project's `AGENTS.md`.
struct Writing {
    /// Of the command that is carried out now.
    ticket: Ticket,
    step: Step,
    home: String,
    block: Block,
    text: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Read,
    /// Into a file that was read.
    Change,
    /// Into a new one, because it couldn't be read. The harness refuses that when there is one all the same.
    Make,
}

impl Part {
    pub fn new(folder: &std::path::Path) -> Part {
        let file = SetupsFile::read(folder.to_owned());
        Part { state: State::default(), file, looked: None, home: None, writings: Vec::new(), runs: None }
    }

    /// Whether a block is on its way into a file.
    #[cfg(test)]
    pub fn writes(&self) -> bool {
        !self.writings.is_empty()
    }

    /// The question to the display that a terminal waits for.
    #[cfg(test)]
    pub fn waits_for(&self) -> Option<Ticket> {
        self.runs.as_ref().map(|(ticket, ..)| *ticket)
    }

    /// What to say when the window opens, wherever the user is: until they decide, agents may do more than they think.
    pub fn trouble(&self) -> Option<String> {
        let says = &self.file.differs()?.says;
        Some(format!("{says} The page \"What agents have to work with\" can put it back."))
    }
}

impl ToolsHost for App {
    fn tools(&self) -> &State {
        &self.tools.state
    }
    fn tools_mut(&mut self) -> &mut State {
        &mut self.tools.state
    }
    fn setups(&self) -> &Setups {
        self.tools.file.setups()
    }
    fn change_setups(&mut self, setups: Setups) {
        let changed = self.tools.file.change(setups);
        said(self, changed);
    }
    fn differs(&self) -> Option<Differs> {
        self.tools.file.differs().cloned()
    }
    fn put_back(&mut self) {
        let put = self.tools.file.put_back();
        said(self, put);
    }
    fn keep_it(&mut self) {
        let kept = self.tools.file.keep();
        said(self, kept);
    }
    /// It opens beside a conversation of the page's project, because a terminal belongs to one: the open one, or the latest.
    /// Without any it is a new one, which the server takes once something is written there.
    fn terminal(&mut self, run: Run, _: &mut Tx) {
        let of_page = self.tools.home.clone().filter(|_| self.page == Page::Setup);
        let home = of_page.unwrap_or_else(|| self.home().to_owned());
        let open = self.info().filter(|_| self.home() == home).map(|session| session.id.clone());
        let latest = || self.store.conversations(&home).first().map(|session| session.id.clone());
        let session = open.or_else(latest).unwrap_or_else(|| self.new_in(&home));
        let directory = self.store.session(&session).map_or(home, |session| session.directory.clone());
        let input = serde_json::json!({"session": session});
        let read = Command::Display { session: session.clone(), directory, method: "read".into(), input };
        self.tools.runs = Some((self.ask(read), session, run));
    }
    fn write(&mut self, home: &str, block: Block, text: String) {
        let ticket = self.ask(Command::Read { directory: home.to_owned(), path: AGENTS.into() });
        self.tools.writings.push(Writing { ticket, step: Step::Read, home: home.to_owned(), block, text });
    }
    fn anywhere(&self) -> Option<String> {
        Some(self.writing().directory.clone())
    }
}

fn said(s: &mut App, result: Result<(), String>) {
    if let Err(problem) = result {
        s.say(problem);
    }
}

pub fn view(s: &App) -> El {
    tools::view(s, s.tools.home.as_deref())
}

/// Opens the terminal once its display answered.
fn open(s: &mut App, session: String, run: Run, answer: &Result<serde_json::Value, DisplayRefusal>, tx: &mut Tx) {
    if *answer == Err(DisplayRefusal::NoPlugin) {
        let why = "This server has no display, so a terminal can't be shown";
        return s.say(format!("{why}. Add the display's plugin to it, or {}.", run.by_hand));
    }
    let taken =
        |name: &str| s.store.talk(&session).is_some_and(|talk| talk.terminals.iter().any(|one| one.name == name));
    let mut names = std::iter::once(run.name.clone()).chain((2..).map(|at| format!("{} {at}", run.name)));
    let name = names.find(|name| !taken(name)).expect("there is always another number");
    s.open(&session, tx);
    s.ask(Command::StartTerminal { session, name: name.clone(), command: Some(run.command) });
    s.show(Item::Terminal { name, id: None }, Beside::Tab, tx);
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    tools::hear(s, update, tx);
    if let Update::Display { ticket: Some(ticket), answer, .. } = update
        && let Some((_, session, run)) = s.tools.runs.take_if(|(asked, ..)| asked == ticket)
    {
        return open(s, session, run, answer, tx);
    }
    let ticket = match update {
        Update::File { ticket, .. } | Update::Written { ticket, .. } | Update::Refused { ticket, .. } => ticket,
        _ => return,
    };
    let Some(at) = s.tools.writings.iter().position(|one| one.ticket == *ticket) else { return };
    let writing = s.tools.writings.remove(at);
    match update {
        Update::File { file, version, .. } => {
            let bytes = decoded(file.data.as_deref().unwrap_or_default());
            match String::from_utf8(bytes) {
                Ok(text) => put(s, writing, &text, Some(version.clone())),
                Err(_) => s.say(format!("{AGENTS} isn't text, so nothing was written into it.")),
            }
        }
        Update::Refused { why, .. } => match (writing.step, why) {
            // Maybe there is none yet.
            (Step::Read, _) => {
                s.problem = None;
                put(s, writing, "", None);
            }
            // Somebody else changed it meanwhile, so it is read again, with their change.
            (Step::Change, Refusal::Changed(_)) => {
                s.problem = None;
                s.write(&writing.home, writing.block, writing.text);
            }
            (Step::Make, Refusal::Changed(_)) => {
                s.problem = Some(format!("{AGENTS} can't be read, so nothing was written into it."));
            }
            // The window says why already.
            _ => {}
        },
        _ => tools::wrote(s, &writing.home, writing.block),
    }
}

/// The content of a file, from the base64 that the harness sends.
fn decoded(base64: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("the harness sent something else than base64"),
    };
    let digits: Vec<u8> = base64.trim_end_matches('=').bytes().map(value).collect();
    let group = |four: &[u8]| {
        let bits = four.iter().enumerate().fold(0_u32, |bits, (at, digit)| bits | u32::from(*digit) << (18 - 6 * at));
        bits.to_be_bytes()[1..four.len()].to_vec()
    };
    digits.chunks(4).flat_map(group).collect()
}

fn put(s: &mut App, writing: Writing, before: &str, from: Option<String>) {
    match tools::put(before, writing.block, &writing.text) {
        Err(problem) => s.say(problem),
        Ok(text) => {
            let step = if from.is_some() { Step::Change } else { Step::Make };
            let command = Command::Write { directory: writing.home.clone(), path: AGENTS.into(), text, from };
            let ticket = s.ask(command);
            s.tools.writings.push(Writing { ticket, step, ..writing });
        }
    }
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    if s.tools.looked.is_none_or(|at| at.elapsed() >= LOOK) {
        s.tools.looked = Some(Instant::now());
        changed = s.tools.file.look();
        if changed {
            tools::changed(s);
        }
    }
    tx.wake_after(LOOK);
    tools::poll(s, tx) | changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_the_usual_one() {
        for (base64, bytes) in [("", ""), ("bA==", "l"), ("bGE=", "la"), ("bGFt", "lam"), ("bGFtcHM/fg==", "lamps?~")] {
            assert_eq!(decoded(base64), bytes.as_bytes());
        }
        assert_eq!(decoded("+/8="), [0xfb, 0xff]);
    }
}
