//! The command palette (Ctrl+K) and the search (Ctrl+F): one field over the window, and what fits the words below it. The
//! same field asks for the folder of a new project.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use host::Place;
use host::keys::{self, Shortcut};
use look::{corner, motion, size, space, text};
use rune::{Align, Color, El, FileDialogOptions, Key, ScrollSpec, TextEdit, Tx, col, row};
use rune_kit::markdown::{Block, parse_cached};
use types::tracker::{Content, MessageRef};
use types::{Message, Part, Time};

use crate::bits;
use crate::doing::{is_away, rests, whole_words, words};
use crate::moves::{self, Move};
use crate::settings::{marked, plain, plainly, sought};
use crate::shelf::{self, List};
use crate::{ProjectsHost, channels, columns, general, home_open, list, menu, paths, settings, task, timeline, work};

/// The most that is listed of one kind.
const MOST: usize = 40;
const OPENED: &str = "Messages are searched in the channels that you opened since the window started.";
const NOTHING: &str =
    "Nothing fits. Messages are searched only in the channels that you opened since the window started.";
/// How much of a message a result shows.
const WORDS: usize = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Commands first, then places.
    Commands,
    /// What was said and what happened first.
    Search,
    /// Asks for the folder of a project.
    Folder,
}

/// It holds until something else is typed.
struct Problem {
    typed: String,
    why: String,
}

pub struct Finder {
    mode: Mode,
    pub(crate) query: TextEdit,
    /// The row that Enter takes.
    at: usize,
    /// The session that was open, which its commands are about.
    here: Option<String>,
    /// Why the folder can't be opened.
    problem: Option<Problem>,
    /// Whether the project shall go to this folder was asked at this time, on the window's clock.
    asked: Option<(String, f64)>,
    /// The project that is looked for: its folder is gone, and it gets the one that is picked.
    moves: Option<Move>,
    /// The user went to a row with the keyboard.
    went: bool,
    /// The system has no window for a folder.
    no_dialog: bool,
    index: Index,
    /// What fits the words in `searched`.
    found: Vec<Found>,
    searched: Option<String>,
}

/// Everything that can be found, read once when the field opens. A key only compares words.
#[derive(Default)]
struct Index {
    commands: Vec<Entry>,
    places: Vec<Entry>,
    settings: Vec<Entry>,
    /// Both the newest first.
    messages: Vec<Entry>,
    happened: Vec<Entry>,
    /// Something was heard since, and when to read again, on the window's clock.
    stale: bool,
    again: f64,
}

/// Something that can be found.
struct Entry {
    /// All that it says, in small letters.
    lower: String,
    /// Not cut yet. The title of what is found is the part around the words.
    found: Found,
    at: Time,
}

const HAPPENED: &str = "What happened";
const MESSAGES: &str = "Messages";
/// How long the index holds while messages come in, in seconds.
const HOLDS: f64 = 2.0;

/// What a row does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Go(Place),
    /// Opens the settings at the line with this key.
    Setting(String),
    /// A command of the text box in this session, by [`Offered::id`].
    Run(String, String),
    /// What this key does.
    Press(Shortcut),
    Put(String, bool),
    Mute(String, bool),
    /// Opens this folder as a project.
    Folder(String),
    /// Opens the dialog for a new task.
    AddTask,
    /// Opens this list of Home, for a report at the one with this id.
    List(List, Option<String>),
}

#[derive(Clone)]
pub struct Found {
    group: &'static str,
    pub title: String,
    pub note: String,
    pub act: Act,
    /// It can't be done right now, and `note` says why.
    pub off: bool,
}

/// A command that the text box offers after a `/`.
#[derive(Clone, Debug, PartialEq)]
pub struct Offered {
    /// Tells it from others with the same name.
    pub id: String,
    /// Without the slash.
    pub name: String,
    /// What it does, and where it comes from when it isn't the app's own.
    pub says: String,
    /// Why it can't do anything right now.
    pub why_not: Option<String>,
}

pub fn open<H: ProjectsHost>(s: &mut H, mode: Mode, _: &mut Tx) {
    let index = Index::of(s, mode);
    let here = match s.place() {
        Place::Session(here) => Some(here),
        _ => None,
    };
    let finder = Finder {
        mode,
        here,
        query: TextEdit::new(""),
        at: 0,
        problem: None,
        asked: None,
        moves: None,
        went: false,
        no_dialog: false,
        index,
        found: Vec::new(),
        searched: None,
    };
    s.projects_mut().menu = None;
    s.projects_mut().finder = Some(finder);
    search(s);
}

/// Asks for the folder of a new project: the system's window opens at once, and the field is there for whoever has none.
pub fn add<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    open(s, Mode::Folder, tx);
    if s.same_folders() {
        pick(s, tx);
    }
}

/// Asks where the project is now that was in the folder `home`.
pub fn find_again<H: ProjectsHost>(s: &mut H, what: Move, tx: &mut Tx) {
    open(s, Mode::Folder, tx);
    s.projects_mut().finder.as_mut().expect("it was just opened").moves = Some(what);
    pick(s, tx);
}

/// What was used before and what is on the disk, in a scene.
pub fn offers<H: ProjectsHost>(s: &mut H, used: &[&str], found: &[&str]) {
    if let Some(finder) = &mut s.projects_mut().finder {
        finder.found = used.iter().map(|path| folder(USED, path)).collect();
    }
    // What the disk of this computer has doesn't come in between.
    s.projects_mut().paths.written.clear();
    s.projects_mut().paths.found = found.iter().map(|path| (*path).to_owned()).collect();
    offer(s);
}

/// Writes into the field, as a person does.
pub fn write<H: ProjectsHost>(s: &mut H, words: &str) {
    if let Some(finder) = &mut s.projects_mut().finder {
        finder.query = TextEdit::new(words);
    }
    search(s);
}

/// The session is gone, and so is what could be done in it. The field stays with its words, and looks again for what fits in
/// the one that is open instead.
pub fn gone<H: ProjectsHost>(s: &mut H, session: &str) {
    let finder = s.projects_mut().finder.as_mut().filter(|finder| finder.here.as_deref() == Some(session));
    let Some(finder) = finder else { return };
    finder.here = None;
    // No row may lead to what is gone, not even until the next look.
    (finder.found, finder.searched) = (Vec::new(), None);
    finder.index = Index { stale: true, ..Index::default() };
}

/// Something was heard that may be found.
pub fn stirred<H: ProjectsHost>(s: &mut H) {
    if let Some(finder) = &mut s.projects_mut().finder {
        finder.index.stale = true;
    }
}

/// Looks for the words in the field when they changed, and reads again what came in since, but not for each word of it.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let clock = s.clock();
    let place = s.place();
    let came = s.projects_mut().paths.poll();
    if came {
        offer(s);
    }
    let Some(finder) = &mut s.projects_mut().finder else { return false };
    if let (None, Place::Session(here)) = (&finder.here, place) {
        finder.here = Some(here);
    }
    if finder.index.stale {
        if finder.index.again > clock {
            tx.wake_after(std::time::Duration::from_secs_f64(finder.index.again - clock));
        } else {
            let mode = finder.mode;
            let index = Index { again: clock + HOLDS, ..Index::of(s, mode) };
            let finder = s.projects_mut().finder.as_mut().expect("it is open");
            finder.index = index;
            if finder.searched.as_deref() == Some(finder.query.text.as_str()) {
                let found = finder.index.find(mode, &finder.query.text);
                finder.found = steady(std::mem::take(&mut finder.found), found);
                return true;
            }
        }
    }
    search(s) || came
}

/// What fits now, without moving a row that is there: the user may be about to press one. Each stays where it is, also when
/// it no longer fits, and what is new comes at the end. The next letter sorts all of it again.
fn steady(old: Vec<Found>, mut new: Vec<Found>) -> Vec<Found> {
    let mut all: Vec<Found> = Vec::new();
    for one in old {
        let now = new.iter().position(|known| known.same(&one));
        all.push(now.map(|at| new.remove(at)).unwrap_or(one));
    }
    all.extend(new);
    all
}

impl Found {
    /// Whether both are the same thing, which may have another name or state by now.
    fn same(&self, other: &Found) -> bool {
        // Many events lead to the same place.
        let event = self.group == HAPPENED && self.title != other.title;
        self.group == other.group && self.act == other.act && !event
    }
}

fn search<H: ProjectsHost>(s: &mut H) -> bool {
    let Some(finder) = &mut s.projects_mut().finder else { return false };
    if finder.searched.as_deref() == Some(finder.query.text.as_str()) {
        return false;
    }
    let query = finder.query.text.clone();
    finder.found = finder.index.find(finder.mode, &query);
    // Only other words lead back to the first row. The field is also asked for its text when nobody types.
    (finder.at, finder.went, finder.searched) = (0, false, Some(query.clone()));
    if finder.mode == Mode::Folder && s.same_folders() {
        let beside = beside(s);
        s.projects_mut().paths.look(query.trim(), beside);
        offer(s);
    }
    true
}

#[cfg(test)]
impl Finder {
    pub fn found(&self) -> &[Found] {
        &self.found
    }
}

impl Index {
    fn of<H: ProjectsHost>(s: &H, mode: Mode) -> Index {
        if mode == Mode::Folder {
            return Index { places: folders(s), ..Index::default() };
        }
        let entry = |found: Found| Entry { lower: plainly(&format!("{} {}", found.title, found.note)), found, at: 0 };
        let commands = commands(s).into_iter().map(entry).collect();
        let places = places(s).into_iter().map(entry).collect();
        let settings = settings::hits(s).into_iter().map(|hit| {
            let act = Act::Setting(hit.key);
            let found = Found { group: "Settings", title: hit.words, note: hit.section.into(), act, off: false };
            Entry { lower: hit.all, found, at: 0 }
        });
        let settings = settings.collect();
        Index { commands, places, settings, messages: messages(s), happened: happened(s), ..Index::default() }
    }

    fn find(&self, mode: Mode, query: &str) -> Vec<Found> {
        let query = plainly(query.trim());
        let words: Vec<&str> = query.split_whitespace().collect();
        let fits = |entry: &&Entry| words.iter().all(|word| entry.lower.contains(word));
        let named = |all: &[Entry]| {
            let mut found: Vec<Found> = all.iter().filter(fits).map(|entry| entry.found.clone()).collect();
            // What is called just that comes first, then what begins with the words, then what has them side by side.
            found.sort_by_cached_key(|found| {
                let title = plainly(found.title.trim_start_matches(['/', '#']));
                let query = query.trim_start_matches(['/', '#']);
                (title != query, !title.starts_with(query), !title.contains(query))
            });
            found.truncate(MOST);
            found
        };
        // These are only looked for: without words there would be far too many.
        let said = |all: &[Entry]| -> Vec<Found> {
            // What a message says and the steps behind it stand one after the other. All lead to it, so once is enough.
            let mut before = None;
            let all = all.iter().filter(|_| !words.is_empty()).filter(fits).filter(|entry| {
                let again = entry.found.group == MESSAGES && before == Some(&entry.found.act);
                before = Some(&entry.found.act);
                !again
            });
            let all = all.take(MOST);
            // Not from a copy of the whole entry, which can have a very long text.
            let cut = |entry: &Entry| {
                let Found { group, title, note, act, off } = &entry.found;
                let title = match *group {
                    MESSAGES => excerpt(title, &entry.lower, &query),
                    _ => around(title, &entry.lower, &query),
                };
                Found { group, title, note: note.clone(), act: act.clone(), off: *off }
            };
            all.map(cut).collect()
        };
        let (commands, places) = (named(&self.commands), named(&self.places));
        let (messages, happened) = (said(&self.messages), said(&self.happened));
        // There are many, so they are only looked for too.
        let settings = if words.is_empty() { Vec::new() } else { named(&self.settings) };
        match mode {
            Mode::Folder => places,
            Mode::Commands => [commands, places, settings, messages, happened].into_iter().flatten().collect(),
            Mode::Search => [messages, happened, places, commands, settings].into_iter().flatten().collect(),
        }
    }
}

/// Everything that fits, for whoever has no field open.
#[cfg(test)]
pub fn found<H: ProjectsHost>(s: &H, mode: Mode, query: &str) -> Vec<Found> {
    Index::of(s, mode).find(mode, query)
}

/// The folders that the harness knows and that are no project here, and those that were taken off the list.
fn folders<H: ProjectsHost>(s: &H) -> Vec<Entry> {
    let (projects, removed) = (&s.store().projects, &s.projects().kept().removed);
    let mut all: Vec<&str> = projects.known().chain(removed.keys().map(String::as_str)).collect();
    all.sort_unstable();
    all.dedup();
    let new = all.into_iter().filter(|home| !projects.order().iter().any(|shown| shown == home));
    let new = new.filter(|home| !s.same_folders() || !host::holds_home(Path::new(home)) && Path::new(home).is_dir());
    new.map(|home| Entry { lower: plainly(home), found: folder(USED, home), at: 0 }).collect()
}

const USED: &str = "Used before";

fn folder(group: &'static str, path: &str) -> Found {
    let title = paths::short(path, std::env::home_dir().as_deref());
    Found { group, title, note: String::new(), act: Act::Folder(path.to_owned()), off: false }
}

/// Where a folder is looked for by its name alone: in the home folder, and beside the projects.
fn beside<H: ProjectsHost>(s: &H) -> Vec<PathBuf> {
    let above = s.store().projects.order().iter().filter_map(|home| Path::new(home).parent()).map(Path::to_owned);
    let mut all: Vec<PathBuf> = std::env::home_dir().into_iter().chain(above).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Lists the folders of the disk that fit, below those that were used before.
fn offer<H: ProjectsHost>(s: &mut H) {
    let state = s.projects_mut();
    let Some(finder) = state.finder.as_mut().filter(|finder| finder.mode == Mode::Folder) else { return };
    finder.found.retain(|found| found.group == USED);
    let known = |path: &String| finder.found.iter().any(|found| found.act == Act::Folder(path.clone()));
    let new: Vec<Found> =
        state.paths.found.iter().filter(|path| !known(path)).map(|path| folder("Folders", path)).collect();
    finder.found.extend(new);
}

/// The keys whose work stands in the palette while a conversation is open.
const KEYS: [Shortcut; 9] = [
    keys::CHANGES,
    keys::FILES,
    keys::ADDRESS,
    keys::TERMINAL,
    keys::NEW_TERMINAL,
    keys::CLOSE,
    keys::REOPEN,
    keys::CHANNELS,
    keys::SWAP,
];

fn commands<H: ProjectsHost>(s: &H) -> Vec<Found> {
    let mut all = Vec::new();
    let mut add = |title: &str, note: &str, act: Act| {
        all.push(Found { group: "Commands", title: title.to_owned(), note: note.to_owned(), act, off: false });
    };
    if let Place::Session(here) = s.place() {
        for (key, says, _) in keys::ALL.into_iter().filter(|(key, ..)| KEYS.contains(key)) {
            add(says, &key.shown(), Act::Press(key));
        }
        if let Some(info) = s.store().session(&here).filter(|info| info.parent.is_some() && rests(s, &info.id)) {
            let away = is_away(s, info);
            let words = if away { "Restore this thread" } else { "Archive this thread" };
            add(words, "", Act::Put(here.clone(), !away));
        }
    }
    if let Some(home) = home_open(s) {
        let muted = s.settings().muted.contains(&home);
        let main = general::afresh(s, &home);
        let in_main = matches!(s.place(), Place::Session(here) if s.leads(&here) == Some(true)) && main.is_some();
        add("New channel", if in_main { "" } else { "/clear" }, Act::Go(Place::New(home.clone())));
        if let Some(words) = main {
            add(&words, if in_main { "/clear" } else { "" }, Act::Go(Place::Afresh(home.clone())));
        }
        add(if muted { "Unmute this project" } else { "Mute this project" }, "", Act::Mute(home, !muted));
    }
    if task::can_add(s) {
        add("New task", "Something for an agent to do", Act::AddTask);
    }
    add("Home", "What needs you", Act::Go(Place::Home));
    for list in shelf::OFFERED.into_iter().filter(|_| !s.store().projects.order().is_empty()) {
        add(list.title(), "On Home", Act::List(list, None));
    }
    add("Usage", "/usage", Act::Go(Place::Usage));
    add("AI providers", "Connect services with models", Act::Go(Place::Accounts(None)));
    add("Settings", &keys::SETTINGS.shown(), Act::Go(Place::Settings));
    add("Set up", "What the app needs from this computer", Act::Go(Place::SetUp));
    if let Place::Session(here) = s.place() {
        // What stands above under a name of its own isn't there twice.
        let known: Vec<String> = all.iter().map(|found| found.note.clone()).collect();
        let offered = s.commands(&here).into_iter().map(|one| {
            let act = Act::Run(here.clone(), one.id);
            let off = one.why_not.is_some();
            Found {
                group: "Commands",
                title: format!("/{}", one.name),
                note: one.why_not.unwrap_or(one.says),
                act,
                off,
            }
        });
        all.extend(offered.filter(|one| !known.contains(&one.title)));
    }
    all
}

fn places<H: ProjectsHost>(s: &H) -> Vec<Found> {
    let store = s.store();
    let mut all = Vec::new();
    let threads = channels::threads(s);
    for home in store.projects.order() {
        let name = store.projects.name(home).to_owned();
        let conversations = store.conversations(home);
        let place = |id: &str, doing: &str| {
            let (title, act) = (format!("#{}", s.name(id)), Act::Go(Place::Session(id.to_owned())));
            let note = if doing.is_empty() { name.clone() } else { format!("{name}, {doing}") };
            Found { group: "Channels", title, note, act, off: false }
        };
        let threads =
            conversations.iter().filter_map(|root| threads.get(root.id.as_str())).flatten().map(|info| &*info.id);
        let roots = conversations.iter().map(|info| &*info.id).chain(s.written_in(home));
        all.extend(roots.map(|id| place(id, whole_words(s, id))));
        all.extend(threads.map(|id| place(id, words(s, id).1)));
        all.push(Found {
            group: "Projects",
            title: name,
            note: String::new(),
            act: Act::Go(Place::Project(home.clone())),
            off: false,
        });
    }
    all.sort_by_key(|found| found.group);
    all
}

/// What each message says after its newest correction, by its session and its ID, and `None` for one that was deleted.
/// All at once, because asking for each one reads every record each time.
pub fn edits<H: ProjectsHost>(s: &H) -> HashMap<(&str, &str), Option<&str>> {
    work::did("records");
    let mut edits: HashMap<(&str, &str), (u64, Option<&str>)> = HashMap::new();
    for record in s.store().records.iter() {
        if let Content::Edit(edit) = &record.content {
            let newest = edits.entry((&edit.on.session, &edit.on.message)).or_insert((0, None));
            if record.revision >= newest.0 {
                *newest = (record.revision, edit.text.as_deref());
            }
        }
    }
    edits.into_iter().map(|(on, (_, text))| (on, text)).collect()
}

/// Messages. The harness has no search in them for windows, so only those that the window has.
fn messages<H: ProjectsHost>(s: &H) -> Vec<Entry> {
    let store = s.store();
    let now = s.now();
    let edits = edits(s);
    let mut all = Vec::new();
    for info in store.sessions() {
        let messages = store.talk(&info.id).map(|talk| talk.messages.as_slice()).unwrap_or_default();
        let name = s.name(&info.id);
        for message in messages {
            work::did("message");
            let (written, at) = match message {
                Message::User(message) => (message.text.clone(), message.created.unwrap_or_default()),
                Message::Reply(reply) => (reply.text(), reply.created),
                Message::Notice(_) | Message::Compaction(_) => continue,
            };
            let on = MessageRef { session: info.id.clone(), message: message.id().to_owned() };
            let entry = |text: String, note: String| {
                let act = Act::Go(Place::Message(on.clone()));
                Entry {
                    lower: plainly(&text),
                    found: Found { group: MESSAGES, title: text, note, act, off: false },
                    at,
                }
            };
            let note = format!("#{name} {}", bits::when(now, at));
            let text = match edits.get(&(info.id.as_str(), message.id())) {
                Some(None) => continue,
                Some(Some(newer)) => (*newer).to_owned(),
                None => written,
            };
            let text = types::naming::shown(&text);
            all.push(entry(text, note.clone()));
            // What stands in its work comes after what it says.
            let Message::Reply(reply) = message else { continue };
            let work = reply.parts.iter().filter_map(|part| match part {
                Part::Step(step) => Some(step.searched()),
                Part::Reasoning { text, .. } => Some(text.trim().to_owned()),
                Part::Text { .. } => None,
            });
            let work = work.filter(|words| !words.is_empty());
            all.extend(work.map(|words| entry(words, format!("In the work, {note}"))));
        }
    }
    all.sort_by_key(|entry| std::cmp::Reverse(entry.at));
    all
}

/// Like [`around`], of a message as one reads it: without the marks of Markdown. `lower` is all of it with them.
fn excerpt(text: &str, lower: &str, query: &str) -> String {
    /// Of a longer one, such as a pasted log, only what is shown is read as Markdown.
    const LONG: usize = 20_000;
    if text.len() > LONG {
        return in_one_line(as_read(&around(text, lower, query)).chars()).collect();
    }
    let text = as_read(text);
    around(&text, &plainly(&text), query)
}

/// The words of `markdown`, with a line for each block.
fn as_read(markdown: &str) -> String {
    fn read(block: &Block, into: &mut Vec<String>) {
        match block {
            Block::Para(words) | Block::Heading(_, words) => into.push(words.text.clone()),
            Block::Code(code) | Block::Diff(code) | Block::Mermaid(code) => into.push(code.clone()),
            Block::List { items, .. } => items.iter().flatten().for_each(|block| read(block, into)),
            Block::Quote(blocks) => blocks.iter().for_each(|block| read(block, into)),
            Block::Table(table) => {
                let rows = std::iter::once(&table.head).chain(&table.rows);
                into.extend(rows.map(|row| row.iter().map(|cell| &*cell.text).collect::<Vec<_>>().join(" ")));
            }
            Block::Image { alt, .. } => into.push(alt.clone()),
            Block::Rule => {}
        }
    }
    let mut lines = Vec::new();
    parse_cached(markdown).iter().for_each(|block| read(block, &mut lines));
    // Rune puts two narrow spaces on both sides of code, and marks that keep its direction apart, which nobody sees.
    let unseen = ['\u{200b}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}'];
    lines.join("\n").replace(unseen, "").replace("\u{202f}\u{202f}", "")
}

/// The part of `text` where the first of the words stands, in one line. `lower` begins with the text as
/// [`plainly`] has it. Each row
/// that is found asks for it with every letter that is typed, and a text can be a log of 100,000 lines. So it is walked
/// through once, only as far as the word, and only what is shown is copied.
fn around(text: &str, lower: &str, query: &str) -> String {
    let word = query.split_whitespace().next().unwrap_or_default();
    let hit = lower.find(word).unwrap_or(0);
    // Counted in letters, because the plain ones can be longer in bytes, or shorter.
    let mut passed = 0;
    let mut letters = text.char_indices().filter(|(_, letter)| {
        work::did("letter");
        passed += plain(*letter).len_utf8();
        passed > hit
    });
    // The word can also stand in what isn't part of the text.
    let at = letters.next().map_or(0, |(at, _)| at);
    let (before, after) = text.split_at(at);
    // One more than there is room for says that there is more.
    let mut before: Vec<char> = in_one_line(before.trim_start().chars().rev()).take(WORDS + 1).collect();
    let after: Vec<char> = in_one_line(after.trim().chars()).take(WORDS + 1).collect();
    before.reverse();
    // A third of the room is for what comes before, and more when little comes after.
    let room = (WORDS / 3).max(WORDS.saturating_sub(after.len())).min(before.len());
    let ends = after.len() > WORDS - room;
    let from = before.len() - room;
    let cut: String = before[from..].iter().chain(after.iter().take(WORDS - room)).collect();
    // Not in the middle of a word.
    let cut = if from > 0 { cut.split_once(' ').map_or(cut.as_str(), |(_, rest)| rest) } else { &cut };
    format!("{}{}{}", if from > 0 { "…" } else { "" }, cut.trim(), if ends { "…" } else { "" })
}

/// The letters with one space for each gap between words.
fn in_one_line(mut letters: impl Iterator<Item = char>) -> impl Iterator<Item = char> {
    let mut next = None;
    std::iter::from_fn(move || {
        if let Some(letter) = next.take() {
            return Some(letter);
        }
        let letter = letters.next()?;
        if !letter.is_whitespace() {
            return Some(letter);
        }
        next = letters.find(|letter| !letter.is_whitespace());
        next.map(|_| ' ')
    })
}

/// What the tracker knows: events, tasks, reports and bookmarks.
fn happened<H: ProjectsHost>(s: &H) -> Vec<Entry> {
    let now = s.now();
    let mut all = Vec::new();
    work::did("records");
    for record in s.store().records.iter() {
        let go = |place: Option<Place>| place.map(Act::Go);
        let (at, title, act) = match &record.content {
            Content::Event(event) => (event.at, event.text.clone(), go(timeline::place_of(s, event))),
            Content::Task(task) => (record.changed.at, task.goal.clone(), go(task.session.clone().map(Place::Session))),
            Content::Report(report) => {
                let act = Act::List(List::Reports, Some(record.id.clone()));
                (record.made.at, format!("{} {}", report.now, report.next), Some(act))
            }
            Content::Bookmark(mark) => (record.made.at, mark.note.clone(), go(Some(Place::Message(mark.on.clone())))),
            _ => continue,
        };
        if let Some(act) = act {
            let note = format!("{}, {}", record.content.kind(), bits::when(now, at));
            let found = Found { group: HAPPENED, title, note, act, off: false };
            all.push(Entry { lower: plainly(&found.title), found, at });
        }
    }
    all.sort_by_key(|entry| std::cmp::Reverse(entry.at));
    all
}

pub fn run<H: ProjectsHost>(s: &mut H, act: Act, tx: &mut Tx) {
    let finder = s.projects_mut().finder.take();
    if let (Act::Go(Place::Message(_)), Some(finder)) = (&act, finder) {
        s.marks(&finder.query.text);
    }
    match act {
        // It can still be refused, and says so in the field.
        Act::Folder(folder) => unreachable!("{folder} is opened from the field"),
        Act::Go(place) => s.go(place, tx),
        Act::Setting(key) => {
            s.go(Place::Settings, tx);
            settings::show(s, key);
        }
        Act::Run(session, id) => s.run_command(&session, &id, tx),
        Act::Put(session, true) if !rests(s, &session) => {
            s.say("This thread is working or needs you, so it can't be archived.".into());
        }
        Act::Put(session, true) => channels::archive(s, &session, tx),
        Act::Put(session, false) => channels::put(s, &session, false, tx),
        Act::Mute(home, muted) => menu::mute(s, &home, muted),
        Act::AddTask => task::add(s, tx),
        Act::List(list, report) => {
            s.go(Place::Home, tx);
            shelf::open(s, list, tx);
            if let Some(report) = report {
                shelf::unfold(s, report);
            }
        }
        Act::Press(keys::SWAP) => columns::swap(s, tx),
        Act::Press(keys::CHANNELS) => crate::toggle_channels(s),
        Act::Press(key) => s.press(key, tx),
    }
}

impl Finder {
    fn fails(&mut self, why: String) {
        self.problem = Some(Problem { typed: self.query.text.to_string(), why });
    }
}

/// Why `folder` shouldn't be a project, when it holds everything the user has.
fn too_wide(folder: &str) -> Option<String> {
    let folder = std::path::Path::new(folder);
    let is = if host::is_home(folder) { "This is your home folder" } else { "Your home folder is in there" };
    host::holds_home(folder).then(|| {
        format!(
            "{is}. Agents could read and change everything in it, such as your keys and documents. Enter opens it \
             anyway. A folder for each project is safer."
        )
    })
}

/// Starts a conversation in `folder`. One that holds everything the user has is named first, and opens the second time.
fn open_folder<H: ProjectsHost>(s: &mut H, folder: String, tx: &mut Tx) {
    // A row can name it by a link.
    let folder = match if s.same_folders() { whole(Path::new(&folder)) } else { Ok(folder) } {
        Ok(folder) => folder,
        Err(why) => return s.projects_mut().finder.iter_mut().for_each(|finder| finder.fails(why.clone())),
    };
    if let Some(what) = s.projects().finder.as_ref().and_then(|finder| finder.moves.clone()) {
        // Its conversations belong to the project that the folder is in, and the user is asked about that one.
        let folder = list::home_of(s, &folder);
        return ask_to_move(s, &what, folder, tx);
    }
    if s.same_folders()
        && let Some(why) = too_wide(&folder)
        && let Some(finder) = &mut s.projects_mut().finder
        && !finder.problem.as_ref().is_some_and(|problem| problem.why == why && problem.typed == folder)
    {
        finder.query = TextEdit::new(&folder);
        finder.fails(why);
        return tx.focus("finder-field", false);
    }
    s.projects_mut().finder = None;
    list::add(s, &folder);
    s.go(Place::New(folder.clone()), tx);
    if s.same_folders() && !Path::new(&folder).ancestors().any(|above| above.join(".git").exists()) {
        list::say_without_git(s, &folder);
    }
}

/// Moves a project to `folder` when it is chosen a second time. In a wrong folder its agents would change files that
/// have nothing to do with it.
fn ask_to_move<H: ProjectsHost>(s: &mut H, what: &Move, folder: String, tx: &mut Tx) {
    let wide = host::holds_home(Path::new(&folder));
    let plan = moves::plan(s, what, &folder);
    // Back to where it was needs no question.
    if plan.steps.is_empty() || what.wrong.is_some() && folder == what.from {
        s.projects_mut().finder = None;
        return moves::start(s, what, &folder, tx);
    }
    let why = match wide {
        true => {
            "Your home folder is in there, and agents could change everything in it. Choose the folder of the project."
                .to_owned()
        }
        false => moves::question(s, &plan),
    };
    let clock = s.clock();
    let finder = s.projects_mut().finder.as_mut().expect("it asks for the folder");
    let asked = finder.asked.as_ref().filter(|(about, _)| *about == folder && !wide).map(|(_, at)| *at);
    match asked {
        Some(at) if clock - at >= READS_IT => {
            s.projects_mut().finder = None;
            moves::start(s, what, &folder, tx);
        }
        // The second press of the same haste.
        Some(_) => {}
        None => {
            finder.query = TextEdit::new(&folder);
            finder.fails(why);
            finder.asked = (!wide).then_some((folder, clock));
            tx.focus("finder-field", false);
        }
    }
}

/// Asks whether the project goes to `folder`. Another one can still be chosen.
pub fn ask<H: ProjectsHost>(s: &mut H, what: &Move, folder: String, tx: &mut Tx) {
    open(s, Mode::Folder, tx);
    s.projects_mut().finder.as_mut().expect("it was just opened").moves = Some(what.clone());
    ask_to_move(s, what, folder, tx);
}

/// So many seconds pass before an answer to a question counts.
const READS_IT: f64 = 0.5;

/// The one name of a folder on this computer. Through a link, or by another way there, it would become a second project.
fn whole(folder: &std::path::Path) -> Result<String, String> {
    let fails = |why: &str| format!("{} can't be opened: {why}.", folder.display());
    let found = folder.canonicalize().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("There is no folder {}.", folder.display()),
        _ => fails(&e.to_string()),
    })?;
    if !found.is_dir() {
        return Err(fails("it isn't a folder"));
    }
    found.into_os_string().into_string().map_err(|_| fails("its name isn't valid text (UTF-8)"))
}

/// Has the user pick the folder of a project in a window of the system.
fn pick<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    if std::mem::replace(&mut s.projects_mut().picks, true) {
        return;
    }
    let options = FileDialogOptions { title: "Open a folder as a project".into(), ..Default::default() };
    tx.open_folder(options, |s: &mut H, picked, tx| {
        s.projects_mut().picks = false;
        let folder = match picked {
            Ok(None) => return,
            Ok(Some(folder)) => whole(&folder),
            // Whoever sees the field needs no reason.
            Err(e) => match &mut s.projects_mut().finder {
                Some(finder) if finder.mode == Mode::Folder => return finder.no_dialog = true,
                _ => Err(format!("No folder can be picked here: {e}. Its path can still be typed.")),
            },
        };
        match folder {
            Ok(folder) => open_folder(s, folder, tx),
            // Where the path can still be typed.
            Err(problem) => match &mut s.projects_mut().finder {
                Some(finder) if finder.mode == Mode::Folder => {
                    finder.fails(problem);
                    tx.focus("finder-field", false);
                }
                _ => s.say(problem),
            },
        }
    });
}

fn enter<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    let Some(finder) = &s.projects().finder else { return };
    let (mode, query) = (finder.mode, finder.query.text.trim().to_owned());
    if mode == Mode::Folder {
        // As in a terminal. Only here is it known what that stands for.
        let row = finder.found.get(finder.at).map(|found| found.act.clone());
        let row = row.filter(|_| finder.went || !query.is_empty());
        let written = paths::whole(&query, std::env::home_dir().as_deref()).filter(|_| s.same_folders());
        let there = written.as_deref().is_some_and(Path::is_dir);
        let folder = if let Some(Act::Folder(folder)) = row.filter(|_| finder.went || !there) {
            Ok(folder)
        } else if query.is_empty() {
            return;
        } else if let Some(written) = written {
            whole(&written)
        } else if !(query.starts_with('/') || query.as_bytes().get(1) == Some(&b':')) {
            Err(match s.same_folders() {
                true => {
                    format!("There is no folder \u{201c}{query}\u{201d} in your home folder or beside your projects.")
                }
                false => "Write the whole path, such as /home/me/project.".into(),
            })
        } else if s.same_folders() {
            whole(std::path::Path::new(&query))
        } else {
            // It is on the harness's computer, so only its form can be checked here.
            Ok(if query.len() > 1 { query.trim_end_matches('/') } else { &query }.to_owned())
        };
        match folder {
            Ok(folder) => open_folder(s, folder, tx),
            Err(why) => s.projects_mut().finder.iter_mut().for_each(|finder| finder.fails(why.clone())),
        }
        return;
    }
    // The last key may not have been looked for yet.
    search(s);
    let at = s.projects().finder.as_ref().and_then(|finder| finder.found.get(finder.at));
    let act = at.filter(|found| !found.off).map(|found| found.act.clone());
    if let Some(act) = act {
        run(s, act, tx);
    }
}

fn keys<H: ProjectsHost>(s: &mut H, key: &Key, tx: &mut Tx) -> bool {
    search(s);
    let Some(finder) = &s.projects().finder else { return false };
    let (at, last) = (finder.at, finder.found.len().saturating_sub(1));
    if let (Key::Tab, Some(Act::Folder(folder))) = (key, finder.found.get(at).map(|found| &found.act)) {
        let further = format!("{}/", paths::short(folder, std::env::home_dir().as_deref()).trim_end_matches('/'));
        write(s, &further);
        return true;
    }
    let at = match key {
        Key::Up => at.checked_sub(1).unwrap_or(last),
        Key::Down if at >= last => 0,
        Key::Down => at + 1,
        _ => return false,
    };
    if let Some(finder) = &mut s.projects_mut().finder {
        (finder.at, finder.went) = (at, true);
    }
    tx.scroll_into_view(format!("found-{at}"));
    true
}

pub fn view<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let finder = s.projects().finder.as_ref()?;
    let query = &finder.query.text;
    let placeholder = match finder.mode {
        Mode::Commands => "Type a command, a channel or a project",
        Mode::Search => "Search messages, channels and what happened",
        Mode::Folder if finder.moves.is_some() => "Where is the project now? Its folder, such as ~/project",
        Mode::Folder if s.same_folders() => "The name of a folder, or its path, such as ~/project",
        Mode::Folder => "The folder of the project, such as /home/me/project",
    };
    let field = rune::text_input(&finder.query, text::BODY)
        .key("finder-field")
        .label(placeholder)
        .placeholder(placeholder, look.muted)
        .color(look.text)
        .caret(look.text, look.accent)
        .autofocus()
        .h(look.row)
        .align_y(Align::Center)
        .grow(1.0)
        .min_w(0.0)
        .on_edit_opt(|s: &mut H| {
            // A letter can be on its way while it closes.
            let finder = s.projects_mut().finder.as_mut()?;
            Some(&mut finder.query)
        })
        .on_input_key(|s: &mut H, ev, tx: &mut Tx| keys(s, &ev.key, tx))
        .on_submit(|s: &mut H, tx: &mut Tx| enter(s, tx));
    let bar = row()
        .w_full()
        .h(52.0)
        .shrink_by(0.0)
        .items_center()
        .gap(space::M)
        .px(space::L)
        .child(bits::glyph(look, if finder.mode == Mode::Folder { &bits::FOLDER } else { &bits::SEARCH }, size::SIGN))
        .child(field)
        .children(
            (finder.mode == Mode::Folder && s.same_folders())
                .then(|| look::button(look, "pick-folder", "Browse …").on_press(|s: &mut H, tx: &mut Tx| pick(s, tx))),
        );
    let found = &finder.found;
    let words = sought(query);
    let mut rows: Vec<El> = Vec::new();
    let mut group = "";
    for (at, found) in found.iter().enumerate() {
        if group != found.group {
            group = found.group;
            rows.push(bits::group(look, group));
        }
        let here = at == finder.at;
        let title = marked(look, &found.title, text::BODY, &words);
        let title = title.color(if found.off { look.muted } else { look.text }).truncate();
        let row = bits::pressable(look, format!("found-{at}"), format!("{}, {}", found.title, found.note))
            .role("option")
            .a11y_selected(here)
            .w_full()
            .h(look.row)
            .shrink_by(0.0)
            .px(space::S)
            .gap(space::M)
            .child(title.grow(1.0).min_w(0.0))
            .child(bits::note(look, found.note.clone()).truncate().max_w_frac(0.7));
        let row = if here { row.fill(look.selected) } else { row };
        if found.off {
            rows.push(row.disabled(true));
            continue;
        }
        let act = found.act.clone();
        rows.push(row.on_press(move |s: &mut H, tx: &mut Tx| match &act {
            Act::Folder(folder) => open_folder(s, folder.clone(), tx),
            act => run(s, act.clone(), tx),
        }));
    }
    let problem = finder.problem.as_ref().filter(|problem| problem.typed == *query).map(|problem| &*problem.why);
    let sure =
        finder.asked.as_ref().map(|(folder, _)| folder.clone()).filter(|folder| problem.is_some() && folder == query);
    let undoes = finder.moves.as_ref().and_then(|what| {
        let (from, to) = (&what.from, what.wrong.as_ref()?);
        Some(format!("Nothing can go back to {from}, because that folder is gone. Until you say where the project is, it stays in {to}."))
    });
    let undoes = undoes.unwrap_or_default();
    let hint = match (finder.mode, problem) {
        (_, Some(problem)) => Some(problem),
        (Mode::Folder, None) if !undoes.is_empty() => Some(&*undoes),
        (Mode::Folder, None) if finder.no_dialog => {
            Some("This desktop has no window for picking a folder. Write its name or its path.")
        }
        (Mode::Folder, None) => Some("Enter takes the folder, and Tab goes into it."),
        (Mode::Search, None) if query.trim().is_empty() => Some(OPENED),
        (_, None) if found.is_empty() => Some(NOTHING),
        _ => None,
    };
    let hint = hint.map(|words| {
        let words = bits::note(look, words).wrap().shrink().min_w(0.0);
        let words = match problem {
            Some(_) if sure.is_some() => words.color(look.text).role("alert"),
            Some(_) => words.color(look.failed).role("alert"),
            None => words,
        };
        col().w_full().px(space::S).py(space::S).gap(space::S).items_start().child(words).children(sure.map(|folder| {
            look::button(look, "move-it", "Move it there")
                .fill(look.selected)
                .on_press(move |s: &mut H, tx: &mut Tx| open_folder(s, folder.clone(), tx))
        }))
    });
    let list = col()
        .key("finder-list")
        .role("listbox")
        .label("What was found")
        .w_full()
        .max_h(480.0)
        .padding(space::S)
        .scroll(ScrollSpec::default())
        .children(hint)
        .children(rows);
    let panel = col()
        .key("finder")
        .role("dialog")
        .label(placeholder)
        .w(680.0)
        .max_w_frac(0.92)
        .radius(corner::MENU)
        .fill(look.raised)
        .border(size::LINE, look.line)
        .transition(motion::arrive())
        .modal(true, |s: &mut H| s.projects_mut().finder = None)
        .child(bar)
        .child(look::line_across(look))
        .child(list);
    let behind = col().key("finder-behind").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    Some(behind.fill(Color::BLACK.alpha(0.5)).items_center().pt(90.0).child(panel))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same without a care for time.
    fn slowly(text: &str, query: &str) -> String {
        let letters: Vec<char> = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
        if letters.len() <= WORDS {
            return letters.iter().collect();
        }
        let lower: String = letters.iter().copied().map(plain).collect();
        let lower: Vec<char> = lower.chars().collect();
        let hit =
            (0..letters.len()).find(|at| lower[*at..].starts_with(&query.chars().collect::<Vec<_>>())).unwrap_or(0);
        let from = hit.saturating_sub(WORDS / 3).min(letters.len() - WORDS);
        let cut: String = letters[from..from + WORDS].iter().collect();
        let cut = if from > 0 { cut.split_once(' ').map_or(cut.as_str(), |(_, rest)| rest) } else { &cut };
        let (before, after) = (if from > 0 { "…" } else { "" }, if from + WORDS < letters.len() { "…" } else { "" });
        format!("{before}{}{after}", cut.trim())
    }

    #[test]
    fn a_long_message_is_cut_around_the_word() {
        let long = format!("{} İstanbul LAMP {}", "ż".repeat(200), "and more ".repeat(30));
        let cut = around(&long, &plainly(&long), "lamp");
        assert!(cut.contains("LAMP") && cut.starts_with('…') && cut.ends_with('…'), "{cut}");
        assert!(cut.chars().count() <= WORDS + 2);
        assert_eq!(around("a\nshort  one", "a\nshort  one", "one"), "a short one");
        // What was found is beside the text, such as the name of its thread.
        assert_eq!(around("a short one", "a short one #rooms", "rooms"), "a short one");
    }

    #[test]
    fn wherever_the_word_stands_the_same_is_shown_as_by_the_plain_way() {
        let mut dice = host::random::Dice::new(7);
        let pieces = ["ż", "İ", "ab", "Lamp", "lam", " ", "  ", "\n", "\t", "word", "longerword", "😀", "É"];
        for _ in 0..3_000 {
            let text: String = (0..dice.upto(90)).map(|_| dice.of(&pieces)).collect();
            for query in ["lamp", "z", "e", "nowhere"] {
                assert_eq!(around(&text, &plainly(&text), query), slowly(&text, query), "{query} in {text:?}");
            }
        }
    }

    /// A pasted log stopped the window for ten seconds, with each letter that was typed.
    #[test]
    fn a_word_at_the_end_of_a_long_text_is_found_in_one_walk() {
        let text = format!("{}^", "2026-12-30 01:02:03 status 200\n".repeat(2_000));
        work::count("letter");
        assert!(around(&text, &plainly(&text), "^").ends_with("200 ^"));
        assert!(work::count("letter") <= text.len());
    }
}
