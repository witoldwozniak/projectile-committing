//! What a `/` offers: the app's own commands, and those that the harness found in the project and in the user's
//! settings. The command palette offers the same: [`all`] lists them, and [`run`] carries one out.

use host::{Beside, Insert, Place};
use rune::Tx;
use types::agents::{Place as Folder, Since};
use types::tracker::{Change, Content, MessageRef, Reminder, Task, TaskState, new_id};
use types::{Catalog, Command as Ask, Item, Message, Profile, ShortcutFrom, ShortcutKind, Time};

use crate::menu::{self, Kind};
use crate::written::{Chip, Written};
use crate::{Asked, TextBoxHost, focus};

/// The app's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {
    Task,
    Remind,
    Model,
    Effort,
    Usage,
    Compact,
    Clear,
    Rewind,
    Fork,
    Stop,
    Open,
}

const OWN: [Own; 11] = [
    Own::Task,
    Own::Remind,
    Own::Model,
    Own::Effort,
    Own::Usage,
    Own::Compact,
    Own::Clear,
    Own::Rewind,
    Own::Fork,
    Own::Stop,
    Own::Open,
];

impl Own {
    /// Without the slash.
    pub fn name(self) -> &'static str {
        match self {
            Own::Task => "task",
            Own::Remind => "remind",
            Own::Model => "model",
            Own::Effort => "effort",
            Own::Usage => "usage",
            Own::Compact => "compact",
            Own::Clear => "clear",
            Own::Rewind => "rewind",
            Own::Fork => "fork",
            Own::Stop => "stop",
            Own::Open => "open",
        }
    }

    fn says(self) -> &'static str {
        match self {
            Own::Task => "Adds a task to the project",
            Own::Remind => "Brings the latest message back later",
            Own::Model => "Picks the provider and the model",
            Own::Effort => "Picks how hard the model thinks",
            Own::Usage => "Shows limits, tokens and cost",
            Own::Compact => "Makes room by summing up the conversation",
            Own::Clear => "Starts a new conversation. This one stays in the list",
            Own::Rewind => "Goes back to an earlier message",
            Own::Fork => "Goes on in a copy of the conversation",
            Own::Stop => "Stops the agent",
            Own::Open => "Shows a terminal, changes, files, a page or a thread on the display",
        }
    }

    /// Whether more is written behind it.
    pub(crate) fn takes_words(self) -> bool {
        matches!(self, Own::Task | Own::Remind | Own::Model | Own::Effort | Own::Open)
    }

    pub(crate) fn named(name: &str) -> Option<Own> {
        OWN.into_iter().find(|own| own.name() == name)
    }

    /// Whether it can do something in `session` now.
    fn fits<H: TextBoxHost>(self, s: &H, session: &str) -> bool {
        match self {
            Own::Stop => s.store().works(session),
            Own::Compact | Own::Fork => s.store().session(session).is_some(),
            Own::Rewind => !messages(s, session).is_empty(),
            Own::Remind => latest(s, session).is_some(),
            _ => true,
        }
    }
}

/// One entry of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub what: What,
    /// Without the slash. Two can have the same.
    pub name: String,
    pub says: String,
    /// Where it comes from, in a word or two.
    pub from: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Own(Own),
    /// One that the harness runs, by [`types::Shortcut::id`].
    Shortcut(String),
}

/// All that can be done in `session` now, the app's own first.
pub fn all<H: TextBoxHost>(s: &H, session: &str) -> Vec<Command> {
    let own = OWN.into_iter().filter(|own| own.fits(s, session)).map(|own| Command {
        what: What::Own(own),
        name: own.name().to_owned(),
        says: own.says().to_owned(),
        from: "This app",
    });
    let shortcuts = catalog(s, session).map_or(&[][..], |catalog| &catalog.shortcuts);
    let theirs = shortcuts.iter().map(|shortcut| Command {
        what: What::Shortcut(shortcut.id.clone()),
        name: shortcut.name.clone(),
        says: shortcut.description.clone(),
        from: match (shortcut.from, shortcut.kind) {
            (ShortcutFrom::Harness, ShortcutKind::Command) => "Built in",
            (ShortcutFrom::Harness, ShortcutKind::Skill) => "Built-in skill",
            (ShortcutFrom::User, ShortcutKind::Command) => "Yours",
            (ShortcutFrom::User, ShortcutKind::Skill) => "Your skill",
            (ShortcutFrom::Project, ShortcutKind::Command) => "Project",
            (ShortcutFrom::Project, ShortcutKind::Skill) => "Project skill",
        },
    });
    own.chain(theirs).collect()
}

/// Those that fit `words`, the best first: the name itself, names that begin with it, names that have it in them, and
/// then what they do.
pub(crate) fn search<H: TextBoxHost>(s: &H, session: &str, words: &str) -> Vec<Command> {
    let words = words.to_lowercase();
    let rank = |command: &Command| {
        let name = command.name.to_lowercase();
        let ranks = [name == words, name.starts_with(&words), name.contains(&words)];
        let says = !words.is_empty() && command.says.to_lowercase().contains(&words);
        ranks.into_iter().chain([says]).position(|fits| fits)
    };
    let mut found: Vec<(usize, Command)> =
        all(s, session).into_iter().filter_map(|command| Some((rank(&command)?, command))).collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, command)| command).collect()
}

/// Carries out `what`, or puts it into the text box when more has to be written behind it. What was written there stays.
pub fn run<H: TextBoxHost>(s: &mut H, session: &str, what: &What, tx: &mut Tx) {
    match what {
        What::Own(Own::Model) => menu::open(s, session, Kind::Model, tx),
        What::Own(Own::Effort) => menu::open(s, session, Kind::Effort, tx),
        What::Own(own) if own.takes_words() => {
            let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
            // What is there is what the command is about.
            let before = draft.edit.text.clone();
            draft.edit.set_caret(0);
            draft.edit.insert(&format!("/{} ", own.name()));
            draft.edit.set_caret(draft.edit.text.len());
            draft.recalled = None;
            debug_assert!(draft.edit.text.ends_with(&before));
            focus(session, tx);
        }
        What::Own(own) => run_own(s, session, *own, tx),
        What::Shortcut(id) => {
            let shortcuts = catalog(s, session).map_or(&[][..], |catalog| &catalog.shortcuts);
            let Some(name) = shortcuts.iter().find(|shortcut| shortcut.id == *id).map(|found| found.name.clone())
            else {
                return s.say("This command isn't there any more.".into());
            };
            let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
            // One at a time: the harness runs the one at the start.
            let old = draft.edit.pills().find(|(at, id)| at.start == 0 && id.starts_with("shortcut:"));
            let end = old.map_or(0, |(at, _)| at.end);
            draft.edit.replace_with_pill(0..end, Chip::Shortcut(id.clone()).id(), &format!("/{name}"));
            if end == 0 {
                draft.edit.insert(" ");
            }
            draft.edit.set_caret(draft.edit.text.len());
            draft.recalled = None;
            focus(session, tx);
        }
    }
}

/// One that needs no words.
fn run_own<H: TextBoxHost>(s: &mut H, session: &str, own: Own, tx: &mut Tx) {
    let here = session.to_owned();
    match own {
        Own::Usage => s.go(Place::Usage, tx),
        Own::Compact => _ = s.send(Ask::Compact { session: here }),
        Own::Clear => {
            let directory = directory(s, session);
            let home = match s.store().session(session) {
                Some(session) => s.store().projects.home(session).to_owned(),
                None => s.store().projects.around(&directory).to_owned(),
            };
            s.go(Place::New(home), tx);
        }
        Own::Rewind => menu::open(s, session, Kind::Rewind, tx),
        Own::Fork => {
            let ticket = s.send(Ask::Fork { session: here.clone(), before: None });
            s.text_box_mut().asked.insert(ticket, Asked::Fork);
        }
        Own::Stop => _ = s.send(Ask::Stop { session: here }),
        Own::Task | Own::Remind | Own::Model | Own::Effort | Own::Open => unreachable!("{own:?} takes words"),
    }
}

/// Adds a task that says `goal`, for whoever hands out the work.
pub(crate) fn task<H: TextBoxHost>(s: &mut H, session: &str, goal: &str) {
    let directory = directory(s, session);
    let home = match s.store().session(session) {
        Some(session) => s.store().projects.home(session).to_owned(),
        None => s.store().projects.around(&directory).to_owned(),
    };
    let records = &s.store().records;
    let Some(project) = records.project_at(&home).map(|project| project.id.clone()) else {
        put_back(s, session, &format!("/task {goal}"));
        return s.say("The tracker doesn't know this project, so the task wasn't added.".into());
    };
    let places = records.of_project(&project).filter_map(|record| match &record.content {
        Content::Task(task) => Some(task.position),
        _ => None,
    });
    let task = Task {
        position: places.fold(0.0, f64::max) + 1.0,
        project,
        issue: None,
        goal: goal.to_owned(),
        agent: None,
        model: None,
        permissions: None,
        place: Folder::Folder(home),
        check: String::new(),
        state: TaskState::Next,
        session: None,
        commits: Vec::new(),
        pull_requests: Vec::new(),
    };
    let done = format!("Added the task “{goal}”.");
    save(s, session, Content::Task(Box::new(task)), format!("/task {goal}"), done);
}

/// Brings the latest message back `after` that many milliseconds.
pub(crate) fn remind<H: TextBoxHost>(s: &mut H, session: &str, after: Time, note: &str) {
    let message = latest(s, session).expect("without a message the command isn't offered").to_owned();
    let on = MessageRef { session: session.to_owned(), message };
    let reminder = Reminder { on, at: s.now() + after, note: note.to_owned(), done: false };
    let written = format!("/remind {} {note}", span(after));
    let done = format!("The latest message comes back in {}.", long(after));
    save(s, session, Content::Reminder(reminder), written.trim_end().to_owned(), done);
}

fn save<H: TextBoxHost>(s: &mut H, session: &str, content: Content, written: String, done: String) {
    let ticket = s.save(Change::Save { id: new_id(&content), content, revision: 0 });
    s.text_box_mut().saving.insert(ticket, (session.to_owned(), written, done));
}

/// A command that didn't work goes back into the text box, before what was typed since.
pub(crate) fn put_back<H: TextBoxHost>(s: &mut H, session: &str, written: &str) {
    if let Some(draft) = s.text_box_mut().draft_mut(session) {
        let since = draft.written();
        draft.set(crate::written::join([Written::plain(written), since]));
    }
}

/// `20m`, `2h` or `3d` in milliseconds.
pub(crate) fn time(words: &str) -> Option<Time> {
    let unit = words.chars().last()?;
    let count: Time = words[..words.len() - unit.len_utf8()].parse().ok()?;
    let each = match unit {
        'm' => 60_000,
        'h' => 3_600_000,
        'd' => 86_400_000,
        _ => return None,
    };
    // A year is far enough.
    count.checked_mul(each).filter(|time| (1..=366 * 86_400_000).contains(time))
}

fn span(time: Time) -> String {
    match time / 60_000 {
        minutes if minutes % 1440 == 0 => format!("{}d", minutes / 1440),
        minutes if minutes % 60 == 0 => format!("{}h", minutes / 60),
        minutes => format!("{minutes}m"),
    }
}

/// The same in words.
pub(crate) fn long(time: Time) -> String {
    let (count, unit) = match time / 60_000 {
        minutes if minutes % 1440 == 0 => (minutes / 1440, "day"),
        minutes if minutes % 60 == 0 => (minutes / 60, "hour"),
        minutes => (minutes, "minute"),
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// What `/open` with `words` can show, with the name of each.
pub(crate) fn openable<H: TextBoxHost>(s: &H, session: &str, words: &str) -> Vec<(String, &'static str, Item)> {
    let always = [
        ("terminal", "A terminal in this folder", Item::Terminal { name: "terminal".into() }),
        ("changes", "What changed since the last commit", Item::Changes { since: Since::LastCommit }),
        ("files", "The files of this folder", Item::Folder { path: String::new() }),
    ];
    let search = words.trim().to_lowercase();
    let fits = |name: &str| name.to_lowercase().contains(search.trim_start_matches('#'));
    let mut found: Vec<(String, &'static str, Item)> = always
        .into_iter()
        .filter(|(name, _, _)| fits(name))
        .map(|(name, says, item)| (name.to_owned(), says, item))
        .collect();
    let root = s.store().root(session);
    let threads = s.store().threads(root).into_iter().map(|thread| thread.id.clone()).filter(|id| id != session);
    let threads = threads.map(|id| (s.name(&id), id)).filter(|(name, _)| fits(name));
    found.extend(threads.map(|(name, id)| (format!("#{name}"), "Thread", Item::Chat { session: id })));
    if ["https://", "http://"].iter().any(|start| search.len() > start.len() && search.starts_with(start)) {
        // The user asked for it, so it opens with the user's sign-ins.
        let item = Item::Web { address: words.trim().to_owned(), profile: Profile::User };
        found.push((words.trim().to_owned(), "Web page", item));
    } else if !search.is_empty() {
        let files = s.text_box().found.paths(&directory(s, session), words.trim());
        let file = |path: &String| (path.clone(), "File", Item::File { path: path.clone(), lines: None });
        found.extend(files.iter().map(file));
    }
    found
}

pub(crate) fn show<H: TextBoxHost>(s: &mut H, item: Item, tx: &mut Tx) {
    s.show(item, Beside::Tab, tx);
}

/// The folder that `session` works in.
pub(crate) fn directory<H: TextBoxHost>(s: &H, session: &str) -> String {
    s.text_box().draft(session).expect("an open session has a text box").directory.clone()
}

pub(crate) fn catalog<'a, H: TextBoxHost>(s: &'a H, session: &str) -> Option<&'a Catalog> {
    let directory = &s.text_box().draft(session)?.directory;
    s.store().catalog(directory)?.as_ref().ok()
}

/// What the user said in `session`, by id, the latest first.
pub(crate) fn messages<'a, H: TextBoxHost>(s: &'a H, session: &str) -> Vec<(&'a str, &'a str)> {
    let hidden = s.store().session(session).and_then(|session| session.rewound_to.as_deref());
    let all = s.store().talk(session).map_or(&[][..], |talk| &talk.messages);
    let shown = all.iter().take_while(|message| Some(message.id()) != hidden);
    let mut said: Vec<(&str, &str)> = shown
        .filter_map(|message| match message {
            Message::User(said) => Some((&*said.id, &*said.text)),
            _ => None,
        })
        .collect();
    said.reverse();
    said
}

/// The latest message that somebody said.
fn latest<'a, H: TextBoxHost>(s: &'a H, session: &str) -> Option<&'a str> {
    let messages = &s.store().talk(session)?.messages;
    let said = messages.iter().rev().find(|message| matches!(message, Message::User(_) | Message::Reply(_)))?;
    Some(said.id())
}

/// Puts what another part hands over behind what is in the text box of `session`.
pub(crate) fn insert<H: TextBoxHost>(s: &mut H, session: &str, insert: Insert) {
    // A thread that nobody opened yet has none.
    let Some(draft) = s.text_box_mut().draft_mut(session) else {
        return s.say("Open the conversation before you add something to its message.".into());
    };
    if let Insert::Attachment(file) = insert {
        return draft.files.push(file);
    }
    draft.recalled = None;
    draft.edit.set_caret(draft.edit.text.len());
    if !draft.edit.text.is_empty() && !draft.edit.text.ends_with('\n') {
        draft.edit.insert("\n");
    }
    match insert {
        Insert::Text(text) => draft.edit.insert(&text),
        Insert::File(path) => {
            let name = file_label(&path);
            draft.edit.insert_pill(Chip::File(path).id(), &name);
            draft.edit.insert(" ");
        }
        Insert::Comment { path, lines: (first, last), text } => {
            draft.edit.insert(&format!("{path}:{first}-{last}: {text}"));
        }
        Insert::Attachment(_) => unreachable!("it was taken above"),
    }
}

pub(crate) fn file_label(path: &str) -> String {
    format!("@{}", path.trim_end_matches('/').rsplit('/').next().expect("a split has a last part"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_as_they_are_written() {
        let all = [("20m", "20 minutes"), ("1h", "1 hour"), ("24h", "1 day"), ("3d", "3 days"), ("90m", "90 minutes")];
        for (words, wanted) in all {
            let read = time(words).unwrap();
            assert_eq!(long(read), wanted);
            assert_eq!(time(&span(read)), Some(read), "it can be written down again");
        }
        for words in ["", "m", "0m", "-5m", "5", "5 m", "5ż", "tomorrow", "999d", "99999999999999999999d"] {
            assert_eq!(time(words), None, "{words}");
        }
    }
}
