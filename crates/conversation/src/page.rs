//! What stands in the rows of a conversation: which messages make one turn, which stand in a reply thread instead of the
//! main chat, and what the tracker knows about each.

use std::collections::{HashMap, HashSet};

use types::tracker::{Author, Content, MessageRef, Records, RuleState};
use types::{Change, Failure, Message, Part, Reply, Session, Step, Store, Talk, Time};

/// The rows of one conversation, from the top to the bottom.
#[derive(Debug, Default)]
pub(crate) struct Page {
    pub rows: Vec<Row>,
    /// The reply threads, by the id of the message they started on.
    pub threads: HashMap<String, Vec<Row>>,
    pub marks: HashMap<String, Marks>,
    /// Messages after the one that the user went back to.
    pub hidden: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    /// Stays the same while the row grows.
    pub key: String,
    pub what: What,
    /// The red line stands above it.
    pub news: bool,
    /// The first of its day.
    pub day: Option<Time>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum What {
    /// The message at this place in [`Talk::messages`].
    User(usize),
    Turn(Turn),
    Notice(usize),
    Compaction(usize),
}

/// What an agent did and said from one message of the user to the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Turn {
    /// The places of its replies in [`Talk::messages`].
    pub replies: Vec<usize>,
    /// The agent works on it.
    pub live: bool,
    /// How it ended, when that is told apart from the replies.
    pub failure: Option<Failure>,
}

/// What belongs to one message.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Marks {
    /// Each emoji with who gave it and the record that says so, the first one first.
    pub reactions: Vec<(String, Vec<(Author, String)>)>,
    /// The record of the user's bookmark.
    pub bookmark: Option<String>,
    /// When the user is reminded, for reminders that aren't done.
    pub reminders: Vec<Time>,
    /// The newest correction: its revision, its record, and what the message says now, or `None` when it was deleted.
    pub edit: Option<(u64, String, Option<String>)>,
    /// The records of the rules that an agent suggests out of this message, with their wording.
    pub rules: Vec<(String, String)>,
    /// The message it answers in the main chat.
    pub answers: Option<String>,
}

impl Marks {
    /// The record of the user's reaction with `emoji`.
    pub fn mine(&self, emoji: &str) -> Option<&str> {
        let (_, given) = self.reactions.iter().find(|(known, _)| known == emoji)?;
        given.iter().find(|(by, _)| *by == Author::User).map(|(_, record)| record.as_str())
    }
}

impl Page {
    /// `news`: the message that the red line stands above. `offset`: how far the user's clock is ahead of UTC, in
    /// seconds.
    pub fn new(store: &Store, id: &str, news: Option<&str>, offset: i32) -> Page {
        let Some(talk) = store.talk(id) else { return Page::default() };
        let mut links = HashMap::new();
        let marks = marks(&store.records, id, &mut links);
        let until = store.session(id).and_then(|session| shown(talk, session)).unwrap_or(talk.messages.len());
        let mut page = Page { marks, hidden: talk.messages.len() - until, ..Page::default() };
        let mut roots = Roots { links, of: HashMap::new(), has: HashSet::new() };
        // The reply thread that the user's last message stands in: the answer to it belongs there too.
        let mut thread: Option<String> = None;
        let mut turn: Option<(String, Turn)> = None;
        let mut before = "";
        for (at, message) in talk.messages[..until].iter().enumerate() {
            let ends = match message {
                Message::Reply(_) => {
                    let begin = || (format!("turn-{before}"), Turn::default());
                    turn.get_or_insert_with(begin).1.replies.push(at);
                    continue;
                }
                Message::Notice(notice) if notice.text.is_empty() => {
                    if let Some((_, turn)) = &mut turn {
                        turn.failure = notice.failure.clone();
                    }
                    page.end(talk, &mut roots, &thread, turn.take());
                    before = &notice.id;
                    continue;
                }
                Message::Notice(_) => What::Notice(at),
                Message::Compaction(_) => What::Compaction(at),
                Message::User(_) => What::User(at),
            };
            page.end(talk, &mut roots, &thread, turn.take());
            let id = message.id();
            if matches!(ends, What::User(_)) {
                thread = roots.of_user(talk, id);
                if let Some(root) = &thread {
                    roots.of.insert(id.to_owned(), root.clone());
                } else {
                    page.answers(&roots, id);
                }
            }
            page.put(&thread, Row { key: id.to_owned(), what: ends, news: false, day: None });
            before = id;
        }
        if page.hidden == 0 && store.works(id) {
            let (_, turn) = turn.get_or_insert_with(|| (format!("turn-{before}"), Turn::default()));
            turn.live = true;
        }
        page.end(talk, &mut roots, &thread, turn);
        page.lines(talk, news, offset);
        page
    }

    fn end(&mut self, talk: &Talk, roots: &mut Roots, thread: &Option<String>, turn: Option<(String, Turn)>) {
        let Some((key, turn)) = turn.filter(|(_, turn)| turn.is_shown(talk)) else { return };
        // An agent can name the message that it means.
        let ids: Vec<&str> = turn.replies.iter().map(|at| talk.messages[*at].id()).collect();
        let named = ids.iter().rev().find_map(|id| roots.links.get(*id).map(|(_, on)| (*id, on.clone())));
        let mut thread = thread.clone();
        if let Some((id, on)) = named {
            thread = roots.thread_of(&on);
            if thread.is_none() {
                self.answers(roots, id);
            }
        }
        if let Some(root) = &thread {
            roots.of.extend(ids.iter().map(|id| ((*id).to_owned(), root.clone())));
        }
        self.put(&thread, Row { key, what: What::Turn(turn), news: false, day: None });
    }

    fn answers(&mut self, roots: &Roots, id: &str) {
        if let Some((_, on)) = roots.links.get(id) {
            self.marks.entry(id.to_owned()).or_default().answers = Some(on.clone());
        }
    }

    fn put(&mut self, thread: &Option<String>, row: Row) {
        match thread {
            Some(root) => self.threads.entry(root.clone()).or_default().push(row),
            None => self.rows.push(row),
        }
    }

    /// Finds where the red line and the lines between days stand.
    fn lines(&mut self, talk: &Talk, news: Option<&str>, offset: i32) {
        let mut last = None;
        let mut news = news;
        for row in &mut self.rows {
            if news.is_some_and(|news| row.holds(talk, news)) {
                row.news = true;
                news = None;
            }
            let Some(at) = row.first(talk).and_then(when) else { continue };
            let day = (at + i64::from(offset) * 1000).div_euclid(86_400_000);
            if last.replace(day) != Some(day) {
                row.day = Some(at);
            }
        }
    }

    /// The row that shows `message`, and the reply thread around it when it stands in one.
    pub fn find<'a>(&'a self, talk: &Talk, message: &str) -> Option<(&'a Row, Option<&'a str>)> {
        if let Some(row) = self.rows.iter().rfind(|row| row.holds(talk, message)) {
            return Some((row, None));
        }
        let mut threads = self.threads.iter();
        threads.find_map(|(root, rows)| {
            rows.iter().find(|row| row.holds(talk, message)).map(|row| (row, Some(root.as_str())))
        })
    }
}

/// Which message answers which.
struct Roots {
    /// Who said that a message answers another one, and which.
    links: HashMap<String, (Author, String)>,
    /// The reply thread that each message stands in, by the message it started on.
    of: HashMap<String, String>,
    /// Messages that the user started a reply thread on.
    has: HashSet<String>,
}

impl Roots {
    /// A reply of the user starts a thread on the message, or goes on with the one that the message stands in.
    fn of_user(&mut self, talk: &Talk, id: &str) -> Option<String> {
        let (by, on) = self.links.get(id)?;
        if *by != Author::User {
            return self.thread_of(&on.clone());
        }
        let root = self.of.get(on).unwrap_or(on).clone();
        // A thread on a message that isn't here couldn't be seen, so its messages stand in the main chat until it is.
        talk.messages.iter().any(|message| message.id() == root).then(|| {
            self.has.insert(root.clone());
            root
        })
    }

    /// The thread that an answer to `on` belongs to. Without one it stands in the main chat.
    fn thread_of(&self, on: &str) -> Option<String> {
        self.of.get(on).cloned().or_else(|| self.has.contains(on).then(|| on.to_owned()))
    }
}

/// How many messages are shown: all up to the one that the user went back to.
fn shown(talk: &Talk, session: &Session) -> Option<usize> {
    let to = session.rewound_to.as_deref()?;
    talk.messages.iter().position(|message| message.id() == to)
}

fn marks(records: &Records, session: &str, links: &mut HashMap<String, (Author, String)>) -> HashMap<String, Marks> {
    let mut all: HashMap<String, Marks> = HashMap::new();
    for record in records.iter() {
        // A rule names the message it comes from, and doesn't belong to it like a reaction does.
        if let Content::Rule(rule) = &record.content {
            if rule.from.session == session && rule.state == RuleState::Suggested {
                let marks = all.entry(rule.from.message.clone()).or_default();
                marks.rules.push((record.id.clone(), rule.text.clone()));
            }
            continue;
        }
        let Some(MessageRef { session: of, message }) = record.content.on() else { continue };
        if of != session {
            continue;
        }
        if let Content::Reply(reply) = &record.content {
            links.insert(reply.message.clone(), (record.made.by.clone(), message.clone()));
            continue;
        }
        let marks = all.entry(message.clone()).or_default();
        match &record.content {
            Content::Reaction(reaction) => {
                let given = (record.made.by.clone(), record.id.clone());
                match marks.reactions.iter_mut().find(|(emoji, _)| *emoji == reaction.emoji) {
                    Some((_, by)) => by.push(given),
                    None => marks.reactions.push((reaction.emoji.clone(), vec![given])),
                }
            }
            Content::Bookmark(_) if record.made.by == Author::User => marks.bookmark = Some(record.id.clone()),
            Content::Reminder(reminder) if !reminder.done => marks.reminders.push(reminder.at),
            Content::Edit(edit) if marks.edit.as_ref().is_none_or(|(revision, ..)| *revision <= record.revision) => {
                marks.edit = Some((record.revision, record.id.clone(), edit.text.clone()));
            }
            _ => {}
        }
    }
    all
}

pub(crate) fn when(message: &Message) -> Option<Time> {
    match message {
        Message::User(message) => message.created,
        Message::Reply(reply) => Some(reply.created),
        Message::Notice(_) => None,
        Message::Compaction(compaction) => Some(compaction.created),
    }
}

impl Row {
    fn first<'a>(&self, talk: &'a Talk) -> Option<&'a Message> {
        match &self.what {
            What::User(at) | What::Notice(at) | What::Compaction(at) => talk.messages.get(*at),
            What::Turn(turn) => talk.messages.get(*turn.replies.first()?),
        }
    }

    pub fn holds(&self, talk: &Talk, message: &str) -> bool {
        let is = |at: &usize| talk.messages.get(*at).is_some_and(|known| known.id() == message);
        match &self.what {
            What::User(at) | What::Notice(at) | What::Compaction(at) => is(at),
            What::Turn(turn) => turn.replies.iter().any(is),
        }
    }
}

impl Turn {
    pub fn replies<'a>(&'a self, talk: &'a Talk) -> impl DoubleEndedIterator<Item = &'a Reply> {
        self.replies.iter().filter_map(|at| match talk.messages.get(*at) {
            Some(Message::Reply(reply)) => Some(&**reply),
            _ => None,
        })
    }

    pub fn steps<'a>(&'a self, talk: &'a Talk) -> impl Iterator<Item = &'a Step> {
        self.replies(talk).flat_map(Reply::steps)
    }

    /// The reply with the answer, which stays when the work is folded: the last one that says something. While the agent
    /// works, nothing that a step came after is the answer.
    pub fn answer<'a>(&'a self, talk: &'a Talk) -> Option<&'a Reply> {
        let says = |reply: &&Reply| reply.parts.iter().any(is_said) && !is_quiet(reply);
        let found = self.replies(talk).rev().find(says)?;
        let last = |reply: &Reply| self.replies(talk).next_back().is_some_and(|last| last.id == reply.id);
        let open = !last(found) || !found.parts.last().is_some_and(is_said);
        (!self.live || !open).then_some(found)
    }

    /// Whether there is something besides the answer.
    pub fn worked(&self, talk: &Talk) -> bool {
        let answer = self.answer(talk).map(|reply| reply.id.as_str());
        self.replies(talk).flat_map(|reply| reply.parts.iter().map(move |part| (reply, part))).any(|(reply, part)| {
            match part {
                Part::Text { .. } => is_said(part) && answer != Some(&reply.id) && !is_quiet(reply),
                Part::Reasoning { text, .. } => !text.trim().is_empty(),
                Part::Step(_) => true,
            }
        })
    }

    /// A turn in which the agent only decided to stay quiet isn't shown, whatever it thought before.
    fn is_shown(&self, talk: &Talk) -> bool {
        let quiet = |reply: &Reply| is_quiet(reply) && reply.steps().next().is_none() && reply.failure.is_none();
        self.live || self.failure.is_some() || !self.replies(talk).all(quiet)
    }

    /// From the start of its first reply to the end of its last, in milliseconds.
    pub fn took(&self, talk: &Talk) -> Option<i64> {
        let first = self.replies(talk).next()?;
        let last = self.replies(talk).filter_map(|reply| reply.completed).max()?;
        Some((last - first.created).max(0))
    }

    pub fn failure<'a>(&'a self, talk: &'a Talk) -> Option<&'a Failure> {
        let last = self.replies(talk).next_back().and_then(|reply| reply.failure.as_ref());
        self.failure.as_ref().or(last)
    }

    /// The files it changed, each once, with all that was added to it and removed.
    pub fn changes(&self, talk: &Talk) -> Vec<Changed> {
        let mut all: Vec<Changed> = Vec::new();
        let mut add = |path: &str, change: Option<&Change>| {
            let at = all.iter().position(|known| known.path == path).unwrap_or_else(|| {
                all.push(Changed { path: path.to_owned(), lines: None });
                all.len() - 1
            });
            if let Some(change) = change {
                let (added, removed) = all[at].lines.unwrap_or_default();
                all[at].lines = Some((added + change.added, removed + change.removed));
            }
        };
        for reply in self.replies(talk) {
            reply.steps().flat_map(|step| &step.changes).for_each(|change| add(&change.path, Some(change)));
            reply.changed.iter().for_each(|path| add(path, None));
        }
        all
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Changed {
    pub path: String,
    /// How many lines were added and removed, when that is known.
    pub lines: Option<(u32, u32)>,
}

/// How an agent says that it has nothing to say, such as after a reaction. The harness asks again when an answer is empty.
const QUIET: &str = "(quiet)";

/// Whether the reply says only that, or may turn out to while it is being written.
pub(crate) fn is_quiet(reply: &Reply) -> bool {
    let text = reply.text();
    let text = text.trim();
    text == QUIET || reply.completed.is_none() && !text.is_empty() && QUIET.starts_with(text)
}

fn is_said(part: &Part) -> bool {
    matches!(part, Part::Text { text } if !text.trim().is_empty())
}

/// Everything a message says, before any correction.
pub(crate) fn said(message: &Message) -> String {
    match message {
        Message::User(message) => message.text.clone(),
        Message::Reply(reply) if is_quiet(reply) => String::new(),
        Message::Reply(reply) => reply.text(),
        Message::Notice(notice) => notice.text.clone(),
        Message::Compaction(compaction) => compaction.summary.clone(),
    }
}
