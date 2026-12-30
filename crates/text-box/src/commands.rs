//! What a `/` offers: the app's own commands, and those that the harness found in the project and in the user's
//! settings. The command palette offers the same: [`all`] lists them, and [`run`] carries one out.

use host::{Beside, Insert, Place};
use rune::{TextEdit, Tx};
use types::agents::{Place as Folder, Since};
use types::tracker::{Change, Content, MessageRef, Reminder, Task, TaskState, new_id};
use types::{Catalog, Command as Ask, Item, Message, Profile, ShortcutFrom, ShortcutKind, Time};

use types::COORDINATOR;

use crate::menu::{self, Does, Kind, Row};
use crate::written::{Chip, Written};
use crate::{Asked, ONLY_ANSWERS, TextBoxHost, choice, focus, has_begun, is_there, ready, submit};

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
            Own::Remind => "Reminds you of the latest message later",
            Own::Model => "Picks the model",
            Own::Effort => "Picks how hard the model thinks",
            Own::Usage => "Shows limits and cost",
            Own::Compact => "Makes room by summing up the conversation",
            Own::Clear => "Starts a new channel. This one stays in the list",
            Own::Rewind => "Rewinds to an earlier message",
            Own::Fork => "Continues in a copy of this conversation",
            Own::Stop => "Stops the agent",
            Own::Open => "Shows a terminal, changes, files, a page or a thread on the display",
        }
    }

    /// Whether more is written behind it.
    pub(crate) fn takes_words(self) -> bool {
        matches!(self, Own::Task | Own::Remind | Own::Model | Own::Effort | Own::Open)
    }

    /// Whether it can do something in `session` now, or why not.
    pub(crate) fn fits<H: TextBoxHost>(self, s: &H, session: &str) -> Result<(), &'static str> {
        if matches!(self, Own::Model | Own::Effort | Own::Rewind) && s.only_answers(session) {
            return Err(ONLY_ANSWERS);
        }
        let (fits, why) = match self {
            Own::Stop => (s.store().works(session), "The agent isn't working."),
            Own::Compact | Own::Fork => (has_begun(s, session), "This conversation hasn't begun yet."),
            Own::Rewind => (!messages(s, session).is_empty(), "There is no message to go back to yet."),
            Own::Remind => (latest(s, session).is_some(), "There is no message to be reminded of yet."),
            _ => (true, ""),
        };
        if fits { Ok(()) } else { Err(why) }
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
    let fits = |command: &Command| match command.what {
        What::Own(own) => own.fits(s, session).is_ok(),
        What::Shortcut(_) => true,
    };
    every(s, session).into_iter().filter(fits).collect()
}

/// Those with this name, also when they can't do anything now.
pub(crate) fn named<H: TextBoxHost>(s: &H, session: &str, name: &str) -> Vec<What> {
    every(s, session).into_iter().filter(|command| command.name == name).map(|command| command.what).collect()
}

pub(crate) fn every<H: TextBoxHost>(s: &H, session: &str) -> Vec<Command> {
    let own = OWN.into_iter().map(|own| Command {
        what: What::Own(own),
        name: own.name().to_owned(),
        says: if own == Own::Clear && choice::leads(s, session) == Some(true) {
            format!("Starts #{} afresh. What was said stays in the archive", s.name(session))
        } else {
            own.says().to_owned()
        },
        from: "This app",
    });
    // One of the harness's can bring its own agent and model.
    let catalog = catalog(s, session).filter(|_| !s.only_answers(session));
    let shortcuts = catalog.map_or(&[][..], |catalog| &catalog.shortcuts);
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
    if !is_there(s, session) {
        return;
    }
    if let What::Own(own) = what
        && let Err(why) = own.fits(s, session)
    {
        return s.say(why.into());
    }
    // These begin the message, so it has to be there.
    let begins = match what {
        What::Own(own) => own.takes_words() && !matches!(own, Own::Model | Own::Effort),
        What::Shortcut(_) => true,
    };
    if begins && !ready(s, session) {
        return;
    }
    match what {
        What::Own(Own::Model) => menu::open(s, session, Kind::Model, tx),
        What::Own(Own::Effort) => menu::open(s, session, Kind::Effort, tx),
        What::Own(own) if own.takes_words() => {
            let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
            // What is there is what the command is about.
            draft.edit.undo_group(|edit| {
                edit.set_caret(0);
                edit.insert(&format!("/{} ", own.name()));
                edit.set_caret(edit.text.len());
            });
            draft.typed();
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
            draft.edit.undo_group(|edit| {
                edit.replace_with_pill(0..end, Chip::Shortcut(id.clone()).id(), &format!("/{name}"));
                if end == 0 {
                    edit.insert(" ");
                }
                edit.set_caret(edit.text.len());
            });
            draft.typed();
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
            let Some(home) = home(s, session) else { return s.say(NOT_PLACED.into()) };
            // One that nothing was sent from is as fresh as can be.
            let afresh = has_begun(s, session) && choice::leads(s, session) == Some(true);
            s.go(if afresh { Place::Afresh(home) } else { Place::New(home) }, tx);
        }
        Own::Rewind => menu::open(s, session, Kind::Rewind, tx),
        Own::Fork => {
            // A copy of the Coordinator's conversation would be begun last of those, and so take the main channel's place.
            let leads = s.store().session(session).is_some_and(|runs| runs.agent.as_deref() == Some(COORDINATOR));
            let agent = leads.then(|| choice::beside(s, session));
            let ticket = s.send(Ask::Fork { session: here.clone(), before: None, agent });
            s.text_box_mut().asked.insert(ticket, Asked::Fork { from: here });
        }
        Own::Stop => _ = submit::stop(s, &here),
        Own::Task | Own::Remind | Own::Model | Own::Effort | Own::Open => unreachable!("{own:?} takes words"),
    }
}

/// One of the app's own was typed, with `rest` behind it. What was typed stays until it is carried out.
pub(crate) fn typed<H: TextBoxHost>(s: &mut H, session: &str, own: Own, rest: &Written, tx: &mut Tx) {
    if let Err(why) = own.fits(s, session) {
        return s.say(why.into());
    }
    let words = rest.words().1;
    if !own.takes_words() {
        if !words.is_empty() {
            let name = own.name();
            let more = "To send this as a message, write something before the slash.";
            return s.say(format!("/{name} is used alone. {more}"));
        }
        s.text_box_mut().draft_mut(session).expect("it was typed there").clear_text();
        return run_own(s, session, own, tx);
    }
    // What Enter picks from the list for it.
    match menu::word_rows(s, session, own, &words).into_iter().next() {
        Some(Row { does: Some(does), .. }) => {
            if fits_files(s, session, &does) {
                s.text_box_mut().draft_mut(session).expect("it was typed there").clear_text();
                menu::act(s, session, does, tx);
            }
        }
        Some(row) => s.say(format!("{}: {}", row.title, row.says)),
        None => s.say(format!("/{} knows nothing with this name.", own.name())),
    }
}

/// `does` is the one that was meant of several commands with the name `name`, which was typed out.
pub(crate) fn meant<H: TextBoxHost>(s: &mut H, session: &str, name: &str, does: Does, tx: &mut Tx) {
    let Does::Run(what) = does else { return };
    let draft = s.text_box_mut().draft_mut(session).expect("its list shows");
    let written = draft.written();
    let Some((_, rest)) = submit::command(&written).filter(|(typed, _)| *typed == name) else { return };
    match what {
        What::Own(own) => typed(s, session, own, &rest, tx),
        What::Shortcut(id) => {
            let end = name.len() + 1;
            draft.edit.undo_group(|edit| {
                edit.replace_with_pill(0..end, Chip::Shortcut(id).id(), &format!("/{name}"));
                if rest.text.is_empty() {
                    edit.insert(" ");
                }
                edit.set_caret(edit.text.len());
            });
            draft.typed();
            focus(session, tx);
        }
    }
}

/// A task has no place for files, and they shouldn't stay behind in silence. Returns whether all is well, and says so
/// otherwise.
pub(crate) fn fits_files<H: TextBoxHost>(s: &mut H, session: &str, does: &Does) -> bool {
    let draft = s.text_box().draft(session).expect("it was typed there");
    let fits = draft.files.is_empty() || !matches!(does, Does::Task(_));
    if !fits {
        s.say("A task can't have files. Remove them first, or name them with an @.".into());
    }
    fits
}

const NOT_PLACED: &str =
    "The app is still finding out which project this conversation belongs to. Try again in a moment.";

/// The folder of the project that `session` belongs to. `None` while the harness hasn't said in which clone of a repository
/// it works: what begins in the wrong one would change files that the user doesn't look at.
fn home<H: TextBoxHost>(s: &H, session: &str) -> Option<String> {
    let projects = &s.store().projects;
    match s.store().session(session) {
        Some(info) => projects.is_placed(info).then(|| projects.home(info).to_owned()),
        None => Some(projects.around(&directory(s, session)).to_owned()),
    }
}

/// Adds a task that says `goal`, for whoever hands out the work.
pub(crate) fn task<H: TextBoxHost>(s: &mut H, session: &str, goal: &str) {
    let Some(home) = home(s, session) else {
        return put_back(s, session, Written::plain(&format!("/task {goal}")), NOT_PLACED);
    };
    let records = &s.store().records;
    let Some(project) = records.project_at(&home).map(|project| project.id.clone()) else {
        let why = "The task wasn't added, because this project isn't in the list of projects with tasks.";
        return put_back(s, session, Written::plain(&format!("/task {goal}")), why);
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
    let Some(message) = latest(s, session).map(str::to_owned) else {
        return s.say("There is no message to be reminded of yet.".into());
    };
    let on = MessageRef { session: session.to_owned(), message };
    let reminder = Reminder { on, at: s.now() + after, note: note.to_owned(), done: false };
    let written = format!("/remind {} {note}", span(after));
    let done = format!("You are reminded of the latest message in {}.", long(after));
    save(s, session, Content::Reminder(reminder), written.trim_end().to_owned(), done);
}

fn save<H: TextBoxHost>(s: &mut H, session: &str, content: Content, written: String, done: String) {
    let ticket = s.save(Change::Save { id: new_id(&content), content, revision: 0 });
    s.text_box_mut().saving.insert(ticket, (session.to_owned(), written, done));
}

/// Something that didn't work goes back to where it was written.
pub(crate) fn put_back<H: TextBoxHost>(s: &mut H, session: &str, written: Written, why: &str) {
    match s.text_box_mut().draft_mut(session) {
        Some(draft) => draft.keep(written, why.to_owned()),
        None => return s.say(why.to_owned()),
    }
    // It may stand in the text box again, and the list for what is typed there would hide why.
    let state = s.text_box_mut();
    let text = state.draft(session).expect("just found").edit.text.clone();
    state.closed = Some((session.to_owned(), text));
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
        ("terminal", "A terminal in this folder", Item::Terminal { name: "terminal".into(), id: None }),
        ("changes", "What changed since the last commit", Item::Changes { since: Since::LastCommit }),
        ("files", "The files of this folder", Item::Folder { path: String::new() }),
    ];
    // A chip for a file stands here as an @ and its path.
    let words = words.trim().trim_start_matches('@');
    let search = words.to_lowercase();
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
        let item = Item::Web { address: words.to_owned(), profile: Profile::User };
        found.push((words.to_owned(), "Web page", item));
    } else if !search.is_empty() {
        let files = s.text_box().found.paths(&directory(s, session), words);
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

/// Puts `written` behind what is in the text box of `session`.
pub(crate) fn write<H: TextBoxHost>(s: &mut H, session: &str, written: &Written) {
    if let Some(draft) = s.text_box_mut().draft_mut(session) {
        draft.write_behind(|edit| written.write_into(edit));
    }
}

/// Puts what another part hands over behind what is in the text box of `session`. With `about` it begins with the name of
/// that thread.
pub(crate) fn insert<H: TextBoxHost>(s: &mut H, session: &str, insert: Insert, about: Option<&str>) {
    let about = about.map(|thread| (Chip::Thread(thread.to_owned()), format!("#{}", s.name(thread))));
    let named = |edit: &mut TextEdit| {
        if let Some((chip, label)) = &about {
            edit.insert_pill(chip.id(), label);
            edit.insert(" ");
        }
    };
    // A thread that nobody opened yet has none.
    let Some(draft) = s.text_box_mut().draft_mut(session) else {
        return s.say("Open the conversation before you add something to its message.".into());
    };
    match insert {
        Insert::Text(text) => draft.write_behind(|edit| {
            named(edit);
            edit.insert(&text);
        }),
        // Its folder may be another one, where the chip would lead to another file.
        Insert::File(path) if about.is_some() => draft.write_behind(|edit| {
            named(edit);
            edit.insert(&path);
        }),
        Insert::File(path) => draft.write_behind(|edit| {
            let name = file_label(&path);
            edit.insert_pill(Chip::File(path).id(), &name);
            edit.insert(" ");
        }),
        Insert::Comment { path, lines: (first, last), text } => {
            draft.write_behind(|edit| {
                named(edit);
                edit.insert(&format!("{path}:{first}-{last}: {text}"));
            });
        }
        Insert::Attachment(file) => {
            // With words that came before it, they say it already.
            let said = about.as_ref().is_some_and(|(chip, _)| draft.names(chip) > 0);
            if about.is_some() && !said {
                draft.write_behind(|edit| {
                    named(edit);
                    edit.insert(&file.name);
                });
            }
            draft.attach(file.into());
        }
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
