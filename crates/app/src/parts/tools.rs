//! The "Tools and project setups" part: the pages, `setups.json`, and what they write into a project's `AGENTS.md`.

use std::time::{Duration, Instant};

use host::{Beside, Host as _};
use rune::{El, Tx};
use tools::{Block, Differs, Run, SetupsFile, State, ToolsHost};
use types::agents::DisplayRefusal;
use types::{Command, Item, Refusal, Setup, Setups, Ticket, Update};

use crate::app::{App, Page};

const AGENTS: &str = "AGENTS.md";
/// How often the window looks whether `setups.json` changed.
const LOOK: Duration = Duration::from_secs(1);
/// The timer for the next look. No other part of the window has one with this number.
const NEXT: rune::WakeKey = rune::WakeKey::new(1);

pub struct Part {
    state: State,
    file: SetupsFile,
    looked: Option<Instant>,
    /// The project of the page, by its folder. `None`: the page for all of them.
    pub home: Option<String>,
    writings: Vec<Writing>,
    /// What the user set and the plugin hasn't stored yet, and what they set after that.
    saving: Option<(Ticket, Setups)>,
    next: Option<Setups>,
    /// The project that goes from the one folder to the other once `saving` is stored.
    moves: Option<Moves>,
    /// What the projects of the last move brought to others that they joined, so that it can be taken back.
    joined: Vec<Joined>,
    /// Waits for the display of this session to say whether it is there: without it, nobody would see the terminal.
    runs: Option<(Ticket, String, Run)>,
}

struct Moves {
    plan: projects::Plan,
    joined: Vec<Joined>,
}

struct Joined {
    old: String,
    new: String,
    /// The setup of the project in `new`.
    before: Option<Setup>,
    after: Option<Setup>,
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
        Part {
            state: State::default(),
            file,
            looked: None,
            home: None,
            writings: Vec::new(),
            saving: None,
            next: None,
            moves: None,
            joined: Vec::new(),
            runs: None,
        }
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

    /// What to say when the window opens, wherever the user is: they decide whether it is taken over.
    pub fn trouble(&self) -> Option<String> {
        let says = &self.file.differs()?.says;
        Some(format!("{says} The page \"Environment\" asks what to do with it."))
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
        let Part { file, saving, next, .. } = &self.tools;
        next.as_ref().or(saving.as_ref().map(|(_, setups)| setups)).unwrap_or(file.setups())
    }
    fn change_setups(&mut self, setups: Setups) {
        self.tools.file.look();
        if let Some(differs) = self.tools.file.differs() {
            let first = "Decide about that first, on the page \"Environment\".";
            let why = format!("{} {first}", differs.says);
            return self.say(why);
        }
        if self.tools.saving.is_some() {
            self.tools.next = Some(setups);
        } else {
            let before = self.tools.file.setups().clone();
            save(self, &before, setups);
        }
    }
    fn differs(&self) -> Option<Differs> {
        self.tools.file.differs().cloned()
    }
    fn put_back(&mut self) {
        let command = asked(self, "leave_setups", serde_json::json!({}));
        let ticket = self.ask(command);
        self.tools.saving = Some((ticket, self.tools.file.setups().clone()));
    }
    fn keep_it(&mut self) {
        let Some(outside) = self.tools.file.outside().cloned() else { return };
        let before = self.tools.file.setups().clone();
        save(self, &before, outside);
    }
    fn back(&mut self, tx: &mut Tx) {
        crate::back::back(self, tx);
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

/// A call to the plugin about what counts everywhere, so any folder does.
fn asked(s: &App, method: &str, input: serde_json::Value) -> Command {
    Command::Setups { directory: s.home().to_owned(), method: method.into(), input }
}

/// Has the plugin store `setups`, which the user made out of `before`. Only it writes the file.
fn save(s: &mut App, before: &Setups, setups: Setups) {
    let command = asked(s, "take_setups", serde_json::json!({ "before": before, "setups": setups }));
    let ticket = s.ask(command);
    s.tools.saving = Some((ticket, setups));
}

/// The folders of the projects with a setup of their own.
pub fn projects_with_setups(s: &App) -> Vec<String> {
    s.setups().projects.keys().cloned().collect()
}

const NOTHING_MOVED: &str = "Nothing was moved.";

/// Has the setup of each project that moves hold in its new folder. Its agents must not work there before: they could do what
/// the user forbade them. See [`projects::ProjectsHost::permissions_move`].
pub fn project_moves(s: &mut App, plan: &projects::Plan) -> Result<bool, String> {
    s.tools.file.look();
    if let Some(differs) = s.tools.file.differs() {
        return Err(format!("{} Decide about that first, on the page \"Environment\".", differs.says));
    }
    if s.tools.saving.is_some() {
        return Err("What agents have to work with is still being saved. Try again in a moment.".into());
    }
    let before = s.tools.file.setups().clone();
    let mut setups = before.clone();
    // What it brought to a project that it joined by mistake goes from there, unless the user changed that one since.
    let back = plan.steps.iter().filter(|_| plan.what.wrong.is_some());
    for joined in back.filter_map(|step| s.tools.joined.iter().find(|joined| joined.old == step.part.home)) {
        if setups.projects.get(&joined.new) == joined.after.as_ref() {
            match &joined.before {
                Some(own) => _ = setups.projects.insert(joined.new.clone(), own.clone()),
                None => _ = setups.projects.remove(&joined.new),
            }
        }
    }
    let mut joined = Vec::new();
    for step in &plan.steps {
        let (old, new) = (&step.part.home, &step.to);
        // It comes back from another project, and its setup never left.
        if old == new {
            continue;
        }
        let was = setups.projects.get(new).cloned();
        setups = setups.moved(old, new, step.joins, tools::limit).unwrap_or(setups);
        if step.joins {
            let after = setups.projects.get(new).cloned();
            joined.push(Joined { old: old.clone(), new: new.clone(), before: was, after });
        }
    }
    if setups == before {
        s.tools.joined = joined;
        forget_refusal(s);
        return Ok(true);
    }
    let input = serde_json::json!({ "before": before, "setups": setups });
    // The old folder is gone, and nothing answers from there.
    let ticket = s.ask(Command::Setups { directory: plan.to.clone(), method: "take_setups".into(), input });
    s.tools.saving = Some((ticket, setups));
    s.tools.moves = Some(Moves { plan: plan.clone(), joined });
    Ok(false)
}

/// It is moved now, so what kept it from that doesn't count any more.
fn forget_refusal(s: &mut App) {
    s.problem.take_if(|problem| problem.starts_with(NOTHING_MOVED));
}

/// The plugin stored it, or says why not.
fn saved(s: &mut App, stored: Setups, problem: Option<String>) {
    s.tools.file.look();
    tools::changed(s);
    match (problem, s.tools.next.take()) {
        (None, Some(next)) => save(s, &stored, next),
        (None, None) => {}
        // What was set after that began from something that isn't so.
        (Some(problem), _) => s.say(problem),
    }
}

pub fn view(s: &App) -> El {
    tools::view(s, s.tools.home.as_deref())
}

/// Opens the terminal once its display answered.
fn open(s: &mut App, session: String, run: Run, answer: &Result<serde_json::Value, DisplayRefusal>, tx: &mut Tx) {
    if *answer == Err(DisplayRefusal::NoPlugin) {
        let why = "The display is missing here, so a terminal can't be shown";
        return s.say(format!("{why}. Instead, {}.", run.by_hand));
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
    if let Update::Setups { ticket: Some(ticket), .. } | Update::Refused { ticket, .. } = update
        && let Some((_, stored)) = s.tools.saving.take_if(|(asked, _)| asked == ticket)
    {
        // Whoever is refused hears it from the window already.
        let problem = match update {
            Update::Setups { answer: Err(refusal), .. } => Some(tools::why(refusal)),
            _ => None,
        };
        let moves = s.tools.moves.take();
        let is_stored = problem.is_none() && !matches!(update, Update::Refused { .. });
        if matches!(update, Update::Refused { .. }) {
            s.tools.next = None;
        }
        let problem = problem.map(|why| if moves.is_some() { format!("{NOTHING_MOVED} {why}") } else { why });
        saved(s, stored, problem);
        if let Some(Moves { plan, joined }) = moves.filter(|_| is_stored) {
            s.tools.joined = joined;
            forget_refusal(s);
            projects::finish_move(s, &plan, tx);
        }
        return;
    }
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
                s.unsays();
                put(s, writing, "", None);
            }
            // Somebody else changed it meanwhile, so it is read again, with their change.
            (Step::Change, Refusal::Changed(_)) => {
                s.unsays();
                s.write(&writing.home, writing.block, writing.text);
            }
            (Step::Make, Refusal::Changed(_)) => {
                s.unsays();
                s.say(format!("{AGENTS} can't be read, so nothing was written into it."));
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
    // It takes the place of the one that was asked for before.
    tx.wake_after_key(NEXT, LOOK.saturating_sub(s.tools.looked.map_or(LOOK, |at| at.elapsed())));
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

    /// Each look asked for the next one a second later, beside those that were asked for already. So every piece of an agent's
    /// answer began a chain of its own, and the window woke 57 times a second for minutes afterwards.
    #[test]
    fn a_window_that_was_busy_comes_to_rest() {
        let app = crate::app::tests::app();
        let size = (900.0, 600.0);
        let spec = rune::AppSpec {
            fonts: look::FONTS,
            families: look::FAMILIES,
            poll: Some(App::poll),
            ..rune::AppSpec::new("test", size, || unreachable!("the state is made above"), crate::view::view)
        };
        let mut drawn = spec.with_state(app).headless_runtime(size, rune::Env::new(true, 1.0));
        (0..60).for_each(|_| _ = drawn.frame(0.013));
        let (mut passed, mut wakes) = (0.0, 0);
        while passed < 5.0 {
            // Several that are asked for the same moment come together.
            let wait = drawn.next_wake().expect("it looks after a file").as_secs_f64().max(0.001);
            drawn.frame(wait);
            (passed, wakes) = (passed + wait, wakes + 1);
        }
        assert!(wakes <= 15, "it woke {wakes} times in 5 seconds");
    }
}
