//! The command palette (Ctrl+K) and the search (Ctrl+F): one field over the window, and what fits the words below it. The
//! same field asks for the folder of a new project.

use std::collections::HashMap;

use host::{Beside, Insert, Place};
use look::{corner, motion, size, space, text};
use rune::{Align, Color, El, Key, ScrollSpec, TextEdit, Tx, col, row};
use types::agents::Since;
use types::tracker::{Content, MessageRef};
use types::{Command, Item, Message, ShortcutFrom, Time};

use crate::bits;
use crate::doing::{is_away, rests, whole_words, words};
use crate::{ProjectsHost, channels, columns, home_open, menu, timeline, work};

/// The most that is listed of one kind.
const MOST: usize = 40;
const OPENED: &str = "Messages are searched in the conversations that you opened since the window started.";
const NOTHING: &str =
    "Nothing fits. Messages are searched only in the conversations that you opened since the window started.";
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

pub struct Finder {
    mode: Mode,
    query: TextEdit,
    /// The row that Enter takes.
    at: usize,
    /// Why the folder can't be opened.
    problem: Option<&'static str>,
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
/// How long the index holds while messages come in, in seconds.
const HOLDS: f64 = 2.0;

/// What a row does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Go(Place),
    Send(Command),
    Swap,
    Put(String, bool),
    Mute(String, bool),
    Show(Item),
    /// Starts a terminal in the session, and shows it.
    Terminal(String),
    /// Puts the command into the text box of the session, where it is finished.
    Write(String, String),
}

#[derive(Clone)]
pub struct Found {
    group: &'static str,
    pub title: String,
    note: String,
    pub act: Act,
}

pub fn open<H: ProjectsHost>(s: &mut H, mode: Mode, _: &mut Tx) {
    let index = Index::of(s, mode);
    let finder =
        Finder { mode, query: TextEdit::new(""), at: 0, problem: None, index, found: Vec::new(), searched: None };
    s.projects_mut().menu = None;
    s.projects_mut().finder = Some(finder);
    search(s);
}

/// Writes into the field, as a person does.
pub fn write<H: ProjectsHost>(s: &mut H, words: &str) {
    if let Some(finder) = &mut s.projects_mut().finder {
        finder.query = TextEdit::new(words);
    }
    search(s);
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
    let Some(finder) = &mut s.projects_mut().finder else { return false };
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
    search(s)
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
    (finder.at, finder.searched) = (0, Some(query));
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
            return Index::default();
        }
        let entry =
            |found: Found| Entry { lower: format!("{} {}", found.title, found.note).to_lowercase(), found, at: 0 };
        let commands = commands(s).into_iter().map(entry).collect();
        let places = places(s).into_iter().map(entry).collect();
        Index { commands, places, messages: messages(s), happened: happened(s), ..Index::default() }
    }

    fn find(&self, mode: Mode, query: &str) -> Vec<Found> {
        let query = query.trim().to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let fits = |entry: &&Entry| words.iter().all(|word| entry.lower.contains(word));
        let named = |all: &[Entry]| {
            let mut found: Vec<Found> = all.iter().filter(fits).map(|entry| entry.found.clone()).collect();
            // What begins with the words comes first.
            found.sort_by_key(|found| !found.title.trim_start_matches('/').to_lowercase().starts_with(&query));
            found.truncate(MOST);
            found
        };
        // These are only looked for: without words there would be far too many.
        let said = |all: &[Entry]| -> Vec<Found> {
            let all = all.iter().filter(|_| !words.is_empty()).filter(fits).take(MOST);
            all.map(|entry| Found { title: around(&entry.found.title, &query), ..entry.found.clone() }).collect()
        };
        let (commands, places) = (named(&self.commands), named(&self.places));
        let (messages, happened) = (said(&self.messages), said(&self.happened));
        match mode {
            Mode::Folder => Vec::new(),
            Mode::Commands => [commands, places, messages, happened].into_iter().flatten().collect(),
            Mode::Search => [messages, happened, places, commands].into_iter().flatten().collect(),
        }
    }
}

/// Everything that fits, for whoever has no field open.
#[cfg(test)]
pub fn found<H: ProjectsHost>(s: &H, mode: Mode, query: &str) -> Vec<Found> {
    Index::of(s, mode).find(mode, query)
}

fn commands<H: ProjectsHost>(s: &H) -> Vec<Found> {
    let mut all = Vec::new();
    let mut add = |title: &str, note: &str, act: Act| {
        all.push(Found { group: "Commands", title: title.to_owned(), note: note.to_owned(), act });
    };
    if let Place::Session(here) = s.place() {
        add("Swap the chat and the display", "Ctrl+\\", Act::Swap);
        if s.store().works(&here) {
            add("Stop the agent", "/stop", Act::Send(Command::Stop { session: here.clone() }));
        }
        if let Some(info) = s.store().session(&here) {
            add("Make room in this conversation", "/compact", Act::Send(Command::Compact { session: here.clone() }));
            add("Copy this conversation", "/fork", Act::Send(Command::Fork { session: here.clone(), before: None }));
            if info.parent.is_some() && rests(s, &here) {
                let away = is_away(s, info);
                let words = if away { "Bring this thread back" } else { "Put this thread away" };
                add(words, "", Act::Put(here.clone(), !away));
            }
        }
        add("Open the changes", "/open changes", Act::Show(Item::Changes { since: Since::LastCommit }));
        add("Open the files", "/open files", Act::Show(Item::Folder { path: String::new() }));
        add("Open a terminal", "/open terminal", Act::Terminal(here.clone()));
        // A thread gets its work from its Coordinator and has no text box.
        if s.store().family.parent(&here).is_none() {
            for (name, words) in [
                ("/task", "Give a task to a Worker"),
                ("/remind", "Set a reminder"),
                ("/model", "Pick the model"),
                ("/effort", "Pick how hard it thinks"),
                ("/rewind", "Go back to an earlier message"),
            ] {
                add(name, words, Act::Write(here.clone(), format!("{name} ")));
            }
            let directory = s.store().session(&here).map(|info| info.directory.clone());
            let directory = directory.or_else(|| s.draft(&here).map(|draft| draft.directory)).unwrap_or_default();
            if let Some(Ok(catalog)) = s.store().catalog(&directory) {
                for shortcut in &catalog.shortcuts {
                    let from = match shortcut.from {
                        ShortcutFrom::Project => "from the project",
                        ShortcutFrom::User => "yours",
                        ShortcutFrom::Harness => "from the harness",
                    };
                    let note = format!("{} ({from})", shortcut.description);
                    let words = format!("/{} ", shortcut.name);
                    add(words.trim_end(), &note, Act::Write(here.clone(), words.clone()));
                }
            }
        }
    }
    if let Some(home) = home_open(s) {
        let muted = s.settings().muted.contains(&home);
        add("New conversation", "/clear", Act::Go(Place::New(home.clone())));
        add(if muted { "Unmute this project" } else { "Mute this project" }, "", Act::Mute(home, !muted));
    }
    add("Home", "What waits for you", Act::Go(Place::Home));
    add("Usage", "/usage", Act::Go(Place::Usage));
    add("Settings", "Ctrl+,", Act::Go(Place::Settings));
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
            Found { group: "Channels", title, note, act }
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

/// Messages. The harness has no search, so only those that the window has.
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
            let text = match edits.get(&(info.id.as_str(), message.id())) {
                Some(None) => continue,
                Some(Some(newer)) => (*newer).to_owned(),
                None => written,
            };
            let on = MessageRef { session: info.id.clone(), message: message.id().to_owned() };
            let note = format!("#{name} {}", bits::when(now, at));
            let found = Found { group: "Messages", title: text, note, act: Act::Go(Place::Message(on)) };
            all.push(Entry { lower: found.title.to_lowercase(), found, at });
        }
    }
    all.sort_by_key(|entry| std::cmp::Reverse(entry.at));
    all
}

/// The part of `text` where the first of the words stands, in one line.
fn around(text: &str, query: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let word = query.split_whitespace().next().unwrap_or_default().to_lowercase();
    let letters: Vec<char> = line.chars().collect();
    if letters.len() <= WORDS {
        return line;
    }
    // Counted in letters, because lowercase can be longer in bytes.
    let lower: Vec<String> = letters.iter().map(|c| c.to_lowercase().collect()).collect();
    let starts = |at: &usize| lower[*at..].concat().starts_with(&word);
    let hit = (0..letters.len()).find(starts).unwrap_or(0);
    let from = hit.saturating_sub(WORDS / 3).min(letters.len() - WORDS);
    let cut: String = letters[from..from + WORDS].iter().collect();
    // Not in the middle of a word.
    let cut = if from > 0 { cut.split_once(' ').map_or(cut.as_str(), |(_, rest)| rest) } else { &cut };
    let (before, after) = (if from > 0 { "…" } else { "" }, if from + WORDS < letters.len() { "…" } else { "" });
    format!("{before}{}{after}", cut.trim())
}

/// What the tracker knows: events, tasks, reports and bookmarks.
fn happened<H: ProjectsHost>(s: &H) -> Vec<Entry> {
    let now = s.now();
    let mut all = Vec::new();
    work::did("records");
    for record in s.store().records.iter() {
        let (at, title, place) = match &record.content {
            Content::Event(event) => (event.at, event.text.clone(), timeline::place_of(s, event)),
            Content::Task(task) => (record.changed.at, task.goal.clone(), task.session.clone().map(Place::Session)),
            Content::Report(report) => (record.made.at, format!("{} {}", report.now, report.next), Some(Place::Home)),
            Content::Bookmark(mark) => (record.made.at, mark.note.clone(), Some(Place::Message(mark.on.clone()))),
            _ => continue,
        };
        if let Some(place) = place {
            let note = format!("{}, {}", record.content.kind(), bits::when(now, at));
            let found = Found { group: HAPPENED, title, note, act: Act::Go(place) };
            all.push(Entry { lower: found.title.to_lowercase(), found, at });
        }
    }
    all.sort_by_key(|entry| std::cmp::Reverse(entry.at));
    all
}

pub fn run<H: ProjectsHost>(s: &mut H, act: Act, tx: &mut Tx) {
    s.projects_mut().finder = None;
    match act {
        Act::Go(place) => s.go(place, tx),
        Act::Send(command) => {
            s.send(command);
        }
        Act::Swap => columns::swap(s, tx),
        Act::Put(session, true) if !rests(s, &session) => {
            s.say("This thread works or waits for you, so it can't be put away.".into());
        }
        Act::Put(session, away) => channels::put(s, &session, away, tx),
        Act::Mute(home, muted) => menu::mute(s, &home, muted),
        Act::Show(item) => s.show(item, Beside::Tab, tx),
        Act::Terminal(session) => {
            let taken = s.store().talk(&session).map(|talk| talk.terminals.len()).unwrap_or_default();
            let name = format!("Terminal {}", taken + 1);
            s.send(Command::StartTerminal { session, name: name.clone(), command: None });
            s.show(Item::Terminal { name }, Beside::Tab, tx);
        }
        Act::Write(session, words) => {
            s.insert(&session, Insert::Text(words), tx);
            s.write_here(tx);
        }
    }
}

fn enter<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    let Some(finder) = &s.projects().finder else { return };
    let (mode, query) = (finder.mode, finder.query.text.trim().to_owned());
    if mode == Mode::Folder {
        // The folder is on the harness's computer, so only its form can be checked here.
        let whole = query.starts_with('/') || query.as_bytes().get(1) == Some(&b':');
        if whole {
            let folder = if query.len() > 1 { query.trim_end_matches('/') } else { &query };
            run(s, Act::Go(Place::New(folder.to_owned())), tx);
        } else if let Some(finder) = &mut s.projects_mut().finder {
            finder.problem = Some("Write the whole path, such as /home/me/project.");
        }
        return;
    }
    // The last key may not have been looked for yet.
    search(s);
    let act =
        s.projects().finder.as_ref().and_then(|finder| finder.found.get(finder.at)).map(|found| found.act.clone());
    if let Some(act) = act {
        run(s, act, tx);
    }
}

fn keys<H: ProjectsHost>(s: &mut H, key: &Key, tx: &mut Tx) -> bool {
    search(s);
    let Some(finder) = &s.projects().finder else { return false };
    let (at, last) = (finder.at, finder.found.len().saturating_sub(1));
    let at = match key {
        Key::Up => at.checked_sub(1).unwrap_or(last),
        Key::Down if at >= last => 0,
        Key::Down => at + 1,
        _ => return false,
    };
    if let Some(finder) = &mut s.projects_mut().finder {
        finder.at = at;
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
        .on_edit(|s: &mut H| {
            let finder = s.projects_mut().finder.as_mut().expect("the field is in the finder");
            finder.problem = None;
            &mut finder.query
        })
        .on_input_key(|s: &mut H, ev, tx: &mut Tx| keys(s, &ev.key, tx))
        .on_submit(|s: &mut H, tx: &mut Tx| enter(s, tx));
    let bar = row()
        .w_full()
        .h(46.0)
        .shrink_by(0.0)
        .items_center()
        .gap(space::M)
        .px(space::L)
        .child(bits::glyph(look, if finder.mode == Mode::Folder { &bits::FOLDER } else { &bits::SEARCH }, 16.0))
        .child(field);
    let found = &finder.found;
    let mut rows: Vec<El> = Vec::new();
    let mut group = "";
    for (at, found) in found.iter().enumerate() {
        if group != found.group {
            group = found.group;
            rows.push(bits::group(look, group));
        }
        let here = at == finder.at;
        let title = rune::text(found.title.clone()).font(text::BODY).color(look.text).truncate();
        let row = bits::pressable(look, format!("found-{at}"), format!("{}, {}", found.title, found.note))
            .role("option")
            .a11y_selected(here)
            .w_full()
            .h(look.row)
            .shrink_by(0.0)
            .px(space::S)
            .gap(space::M)
            .child(title.grow(1.0).min_w(0.0))
            .child(bits::note(look, found.note.clone()).nowrap());
        let row = if here { row.fill(look.selected) } else { row };
        let act = found.act.clone();
        rows.push(row.on_press(move |s: &mut H, tx: &mut Tx| run(s, act.clone(), tx)));
    }
    let hint = match (finder.mode, finder.problem) {
        (_, Some(problem)) => Some(problem),
        (Mode::Folder, None) => Some("Enter starts a conversation there."),
        (Mode::Search, None) if query.trim().is_empty() => Some(OPENED),
        (_, None) if found.is_empty() => Some(NOTHING),
        _ => None,
    };
    let hint = hint.map(|words| {
        let words = bits::note(look, words).wrap();
        let words = if finder.problem.is_some() { words.color(look.failed).role("alert") } else { words };
        row().w_full().px(space::S).py(space::S).child(words)
    });
    let list = col()
        .key("finder-list")
        .role("listbox")
        .label("What was found")
        .w_full()
        .max_h(420.0)
        .padding(space::S)
        .scroll(ScrollSpec::default())
        .children(hint)
        .children(rows);
    let panel = col()
        .key("finder")
        .role("dialog")
        .label(placeholder)
        .w(620.0)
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

    #[test]
    fn a_long_message_is_cut_around_the_word() {
        let long = format!("{} İstanbul LAMP {}", "ż".repeat(200), "and more ".repeat(30));
        let cut = around(&long, "lamp");
        assert!(cut.contains("LAMP") && cut.starts_with('…') && cut.ends_with('…'), "{cut}");
        assert!(cut.chars().count() <= WORDS + 2);
        assert_eq!(around("a\nshort  one", "one"), "a short one");
    }
}
