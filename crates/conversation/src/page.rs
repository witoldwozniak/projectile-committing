//! What stands in the rows of a conversation: which messages make one turn, which stand in a reply thread instead of the
//! main chat, and what the tracker knows about each.

use std::collections::{HashMap, HashSet};

use types::tracker::{self, Author, Content, MessageRef, RuleState};
use types::{Change, Failure, Message, Part, Reply, Step, StepState, Store, Talk, Time};

/// The rows of one conversation, from the top to the bottom.
#[derive(Debug, Default)]
pub(crate) struct Page {
    pub rows: Vec<Row>,
    /// The reply threads, by the id of the message they started on.
    pub threads: HashMap<String, Vec<Row>>,
    pub marks: HashMap<String, Marks>,
    /// How many messages the user went back over, as a person counts them.
    pub hidden: usize,
    /// More of them are older than what is loaded.
    pub hidden_older: bool,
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
    /// The records of the user's bookmarks. There can be two, when two windows made one at once.
    pub bookmarks: Vec<String>,
    /// The reminders that aren't done: whose, the record, and when.
    pub reminders: Vec<(Author, String, Time)>,
    /// The newest correction by whoever said it: its record, and what the message says now, or `None` when it was
    /// deleted.
    pub edit: Option<(String, Option<String>)>,
    /// The records of the rules that an agent suggests out of this message, with their wording.
    pub rules: Vec<(String, String)>,
    /// The message it answers in the main chat.
    pub answers: Option<String>,
}

impl Marks {
    /// The records of the user's reactions with `emoji`.
    pub fn mine(&self, emoji: &str) -> Vec<String> {
        let given = self.reactions.iter().filter(|(known, _)| known == emoji).flat_map(|(_, given)| given);
        given.filter(|(by, _)| *by == Author::User).map(|(_, record)| record.clone()).collect()
    }
}

/// What a page is made from.
pub(crate) struct Source<'a> {
    pub store: &'a Store,
    pub session: &'a str,
}

impl Source<'_> {
    /// Who said a message. `None` when nobody did, or nobody knows: the harness gives what an agent tells its thread, and
    /// what the user sends there from another program, as the same kind of message.
    pub fn author(&self, message: &Message) -> Option<Author> {
        match message {
            Message::User(message) => match (&message.by, self.store.family.parent(self.session)) {
                (types::Author::User, _) => Some(Author::User),
                (types::Author::Parent(session) | types::Author::Agent(session), _) => {
                    Some(Author::Agent(session.clone()))
                }
                (types::Author::Program(name), _) => Some(Author::Program(name.clone())),
                (types::Author::Unknown, None) => Some(Author::User),
                (types::Author::Unknown, Some(parent)) => {
                    // The first one started the thread.
                    let talk = self.store.talk(self.session).filter(|talk| !talk.older)?;
                    let first = talk.messages.first().is_some_and(|first| first.id() == message.id);
                    first.then(|| Author::Agent(parent.to_owned()))
                }
            },
            Message::Reply(_) => Some(Author::Agent(self.session.to_owned())),
            Message::Notice(_) | Message::Compaction(_) => None,
        }
    }
}

impl Page {
    /// `news`: the message that the red line stands above. `offset`: how far the user's clock is ahead of UTC, in
    /// seconds.
    pub fn new(source: &Source, news: Option<&str>, offset: i32) -> Page {
        let (store, id) = (source.store, source.session);
        let Some(talk) = store.talk(id) else { return Page::default() };
        let mut links = HashMap::new();
        let marks = marks(source, talk, &mut links);
        let to = store.session(id).and_then(|session| session.rewound_to.as_deref());
        let until = to.map_or(talk.messages.len(), |to| place(talk, to));
        let mut page = Page { marks, hidden: count(&talk.messages[until..]), ..Page::default() };
        page.hidden_older = to.is_some_and(|to| is_older(talk, to));
        let mut roots = Roots { links, of: HashMap::new(), has: HashSet::new() };
        // The reply thread that the user's last message stands in: the answer to it belongs there too.
        let mut thread: Option<String> = None;
        let mut turn: Option<(String, Turn)> = None;
        let mut before = "";
        let works = to.is_none() && store.works(id);
        let running = if works { running(talk) } else { None };
        for (at, message) in talk.messages[..until].iter().enumerate().filter(|(_, message)| !is_left_out(message)) {
            let ends = match message {
                Message::Reply(_) => {
                    let begin = || (format!("turn-{before}"), Turn::default());
                    let (_, turn) = turn.get_or_insert_with(begin);
                    turn.replies.push(at);
                    turn.live |= running == Some(at);
                    continue;
                }
                Message::Notice(notice) if notice.text.is_empty() => {
                    // A run can fail before the agent says a word.
                    if notice.failure.is_some() && turn.is_none() {
                        turn = Some((format!("turn-{before}"), Turn::default()));
                    }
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
        if works && running.is_none() && !rests(&talk.messages[..until]) {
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
        let mut news = news.map(|news| place(talk, news));
        for row in &mut self.rows {
            // The first new message can stand in a reply thread. Then the line is above the next one here.
            let newest = if let What::Turn(turn) = &row.what { turn.replies.last() } else { None };
            if news.is_some_and(|news| newest.is_some_and(|newest| *newest >= news)) {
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

/// The place of the message `id`.
fn position(talk: &Talk, id: &str) -> Option<usize> {
    talk.messages.iter().rposition(|message| message.id() == id)
}

/// Whether the message `id` is older than all that is loaded.
pub(crate) fn is_older(talk: &Talk, id: &str) -> bool {
    let messages = &talk.messages;
    talk.older && position(talk, id).is_none() && (messages.is_empty() || messages.iter().any(|known| known.id() > id))
}

/// Where the message `id` stands, or would stand. A message that waited for the agent has an older id than what is before
/// it, so ids are compared only when it isn't here.
pub(crate) fn place(talk: &Talk, id: &str) -> usize {
    let later = || talk.messages.iter().position(|message| message.id() > id).unwrap_or(talk.messages.len());
    position(talk, id).unwrap_or_else(|| if is_older(talk, id) { 0 } else { later() })
}

/// Whether the message `id` stands after the message `other`.
pub(crate) fn is_after(talk: &Talk, id: &str, other: &str) -> bool {
    match (position(talk, id), position(talk, other)) {
        (Some(at), Some(other)) => at > other,
        _ => id > other,
    }
}

/// The reply that the agent is in the middle of, when the user wrote since. Such a message doesn't stop it: the agent
/// reads it once the reply is finished. Only for a session that works.
pub(crate) fn running(talk: &Talk) -> Option<usize> {
    let wrote = |message: &Message| match message {
        Message::User(_) => true,
        Message::Notice(notice) => !notice.text.is_empty() || is_left_out(message),
        Message::Reply(_) | Message::Compaction(_) => false,
    };
    let at = talk.messages.iter().rposition(|message| !wrote(message))?;
    let open = |reply: &Reply| reply.completed.is_none() && reply.failure.is_none();
    matches!(&talk.messages[at], Message::Reply(reply) if open(reply)).then_some(at)
}

/// Whether nobody has to know of this notice, and it ends nothing: the agent goes on around it.
pub(crate) fn is_left_out(message: &Message) -> bool {
    matches!(message, Message::Notice(notice) if notice.text.is_empty() && !notice.ends_turn && notice.failure.is_none())
}

/// Whether the last turn has ended, and nothing was said since. The harness still calls the session working for a moment
/// then, in which no other turn begins.
pub(crate) fn rests(messages: &[Message]) -> bool {
    let last = messages.iter().rfind(|message| !is_left_out(message));
    matches!(last, Some(Message::Notice(notice)) if notice.ends_turn)
}

/// How many messages these are for a person: all replies of a turn are one.
pub(crate) fn count(messages: &[Message]) -> usize {
    let mut turn = false;
    let mut count = 0;
    for message in messages.iter().filter(|message| !is_left_out(message)) {
        let reply = matches!(message, Message::Reply(_));
        let silent = matches!(message, Message::Notice(notice) if notice.text.is_empty());
        if !silent && !(reply && turn) {
            count += 1;
        }
        turn = reply;
    }
    count
}

fn marks(source: &Source, talk: &Talk, links: &mut HashMap<String, (Author, String)>) -> HashMap<String, Marks> {
    let mut all: HashMap<String, Marks> = HashMap::new();
    let mut edits: HashMap<&str, Vec<(u64, &tracker::Record, &tracker::Edit)>> = HashMap::new();
    for record in source.store.records.iter() {
        // A rule names the message it comes from, and doesn't belong to it like a reaction does.
        if let Content::Rule(rule) = &record.content {
            if rule.from.session == source.session && rule.state == RuleState::Suggested {
                let marks = all.entry(rule.from.message.clone()).or_default();
                marks.rules.push((record.id.clone(), rule.text.clone()));
            }
            continue;
        }
        let Some(MessageRef { session: of, message }) = record.content.on() else { continue };
        if of != source.session {
            continue;
        }
        let by = &record.made.by;
        match &record.content {
            Content::Reply(reply) => {
                links.insert(reply.message.clone(), (by.clone(), message.clone()));
            }
            // An agent can write anything there.
            Content::Reaction(reaction) if is_emoji(&reaction.emoji) => {
                let marks = all.entry(message.clone()).or_default();
                let given = (by.clone(), record.id.clone());
                match marks.reactions.iter_mut().find(|(emoji, _)| *emoji == reaction.emoji) {
                    Some((_, known)) => known.push(given),
                    None => marks.reactions.push((reaction.emoji.clone(), vec![given])),
                }
            }
            Content::Bookmark(_) if *by == Author::User => {
                all.entry(message.clone()).or_default().bookmarks.push(record.id.clone());
            }
            Content::Reminder(reminder) if !reminder.done => {
                let marks = all.entry(message.clone()).or_default();
                marks.reminders.push((by.clone(), record.id.clone(), reminder.at));
            }
            Content::Edit(edit) => edits.entry(message).or_default().push((record.revision, record, edit)),
            _ => {}
        }
    }
    // Only whoever said something can correct it. Otherwise an agent could change what the user said.
    for (id, mut edits) in edits {
        let said = talk.messages.iter().rfind(|message| message.id() == id);
        let Some(author) = said.and_then(|message| source.author(message)) else { continue };
        edits.retain(|(_, record, _)| record.made.by == author);
        if let Some((_, record, edit)) = edits.into_iter().max_by_key(|(revision, ..)| *revision) {
            all.entry(id.to_owned()).or_default().edit = Some((record.id.clone(), edit.text.clone()));
        }
    }
    all
}

/// Whether this is one emoji and nothing else.
fn is_emoji(text: &str) -> bool {
    const JOINER: char = '\u{200d}';
    let flag = |c: char| ('\u{1f1e6}'..='\u{1f1ff}').contains(&c);
    let skin = |c: char| ('\u{1f3fb}'..='\u{1f3ff}').contains(&c);
    let picture = |c: char| {
        let ranges = [
            '\u{1f000}'..='\u{1f1e5}',
            '\u{1f200}'..='\u{1faff}',
            '\u{2190}'..='\u{21ff}',
            '\u{2300}'..='\u{23ff}',
            '\u{25a0}'..='\u{27bf}',
            '\u{2900}'..='\u{297f}',
            '\u{2b00}'..='\u{2bff}',
        ];
        ranges.iter().any(|range| range.contains(&c)) || "©®‼⁉™ℹ〰〽㊗㊙".contains(c)
    };
    let letters: Vec<char> = text.chars().filter(|c| *c != '\u{fe0f}').collect();
    match letters[..] {
        [first, second] if flag(first) && flag(second) => return true,
        [first, '\u{20e3}'] => return first.is_ascii_digit() || first == '#' || first == '*',
        _ => {}
    }
    // Several joined ones are one picture, such as a family, and each can have a color of skin. No real one is longer.
    letters.len() <= 10
        && letters.split(|c| *c == JOINER).all(|part| match *part {
            [one] => picture(one),
            [one, tone] => picture(one) && skin(tone),
            _ => false,
        })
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

    /// The last reply of a turn.
    pub fn newest_reply<'a>(&'a self, talk: &'a Talk) -> Option<&'a Reply> {
        match &self.what {
            What::Turn(turn) => turn.replies(talk).next_back(),
            _ => None,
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
        let open = !self.is_last(talk, found) || !found.parts.last().is_some_and(is_said);
        (!self.live || !open).then_some(found)
    }

    /// How `step` of `reply` goes. Only the newest reply of a turn that the agent works on can still be running.
    pub fn goes(&self, talk: &Talk, reply: &Reply, step: &Step) -> Goes {
        match step.state {
            StepState::Done => Goes::Done,
            StepState::Failed => Goes::Failed,
            StepState::Stopped => Goes::Stopped,
            StepState::Refused => Goes::Refused,
            StepState::Denied => Goes::Denied,
            StepState::Waiting | StepState::Running if self.live && self.is_last(talk, reply) => Goes::Runs,
            StepState::Waiting | StepState::Running => Goes::BrokeOff,
        }
    }

    pub fn is_last(&self, talk: &Talk, reply: &Reply) -> bool {
        self.replies(talk).next_back().is_some_and(|last| last.id == reply.id)
    }

    /// Whether the agent stopped in the middle of its last reply, and nobody said why.
    pub fn broke_off(&self, talk: &Talk) -> bool {
        let open = self.replies(talk).next_back().is_some_and(|last| last.completed.is_none());
        open && !self.live && self.failures(talk).is_empty()
    }

    /// How many steps and replies on the way to the end failed.
    pub fn failed(&self, talk: &Talk) -> usize {
        let steps = self.replies(talk).flat_map(|reply| reply.steps().map(move |step| (reply, step)));
        let steps = steps.filter(|(reply, step)| matches!(self.goes(talk, reply, step), Goes::Failed | Goes::BrokeOff));
        let fails = |reply: &Reply| reply.failure.as_ref().is_some_and(|failure| !failure.stopped);
        let replies = self.replies(talk).filter(|reply| fails(reply) && !self.is_last(talk, reply));
        steps.count() + replies.count()
    }

    /// The failed steps that came after the answer, which it can't know of.
    pub fn failed_after<'a>(&'a self, talk: &'a Talk) -> Vec<(&'a Reply, &'a Step)> {
        let Some(answer) = self.answer(talk) else { return Vec::new() };
        let said = answer.parts.iter().rposition(is_said).map_or(0, |at| at + 1);
        let later = self.replies(talk).skip_while(|reply| reply.id != answer.id);
        let steps = later.flat_map(|reply| {
            let from = if reply.id == answer.id { said } else { 0 };
            reply.parts[from..].iter().filter_map(move |part| match part {
                Part::Step(step) => Some((reply, &**step)),
                _ => None,
            })
        });
        steps.filter(|(reply, step)| matches!(self.goes(talk, reply, step), Goes::Failed | Goes::BrokeOff)).collect()
    }

    /// Whether there is something besides the answer.
    pub fn worked(&self, talk: &Talk) -> bool {
        if self.replies(talk).any(|reply| reply.failure.is_some() && !self.is_last(talk, reply)) {
            return true;
        }
        let answer = self.answer(talk).map(|reply| reply.id.as_str());
        self.replies(talk).flat_map(|reply| reply.parts.iter().map(move |part| (reply, part))).any(|(reply, part)| {
            match part {
                Part::Text { .. } => is_said(part) && answer != Some(&reply.id) && !is_quiet(reply),
                Part::Reasoning { text, .. } => !text.trim().is_empty(),
                Part::Step(_) => true,
            }
        })
    }

    /// Whether a single thought is all there is besides the answer.
    pub fn only_thought(&self, talk: &Talk) -> bool {
        let parts = || self.replies(talk).flat_map(|reply| reply.parts.iter());
        let thoughts = parts().filter(|part| matches!(part, Part::Reasoning { text, .. } if !text.trim().is_empty()));
        let steps = parts().any(|part| matches!(part, Part::Step(_)));
        let texts = self.replies(talk).filter(|reply| reply.parts.iter().any(is_said) && !is_quiet(reply));
        let failed = self.replies(talk).any(|reply| reply.failure.is_some() && !self.is_last(talk, reply));
        thoughts.count() == 1 && !steps && !failed && texts.count() <= 1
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

    /// Why it ended, in the words of the last reply and of the harness, when they aren't the same.
    pub fn failures<'a>(&'a self, talk: &'a Talk) -> Vec<&'a Failure> {
        let last = self.replies(talk).next_back().and_then(|reply| reply.failure.as_ref());
        let mut all: Vec<&Failure> = last.into_iter().collect();
        all.extend(self.failure.iter().filter(|failure| last.is_none_or(|last| last.message != failure.message)));
        all
    }

    /// The files it changed, each once, with all that was added to it and removed. The harness only knows which files were
    /// others after each reply than before. When no step can have changed one of them, somebody else did: mostly the person.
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
        let may_change_more = self.replies(talk).flat_map(Reply::steps).any(may_change_more);
        for reply in self.replies(talk) {
            reply.steps().flat_map(|step| &step.changes).for_each(|change| add(&change.path, Some(change)));
            reply.changed.iter().filter(|_| may_change_more).for_each(|path| add(path, None));
        }
        all
    }
}

/// Whether `step` can have changed files that it doesn't name. So can every tool that isn't known here.
fn may_change_more(step: &Step) -> bool {
    match step.tool.as_str() {
        "read" | "glob" | "grep" | "list" | "search" | "codesearch" | "webfetch" | "websearch" | "question"
        | "skill" | "todowrite" | "todo" => false,
        // The harness says what a patch did before it failed. Any other edit that failed did nothing.
        "patch" | "apply_patch" if step.state == StepState::Failed => {
            step.error.as_ref().is_some_and(|error| error.contains("Completed before failure"))
        }
        "write" | "edit" | "multiedit" if step.state == StepState::Failed => false,
        "write" | "edit" | "patch" | "apply_patch" | "multiedit" => step.changes.is_empty(),
        _ => true,
    }
}

/// How a step goes, or went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Goes {
    Runs,
    Done,
    Failed,
    /// It never ended, because the run did.
    BrokeOff,
    /// Somebody stopped it.
    Stopped,
    /// The person said no, or didn't answer.
    Refused,
    /// The agent's role or the settings don't allow it.
    Denied,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_emoji_is_a_reaction() {
        for one in ["👍", "❤️", "👍🏽", "👩‍👩‍👧", "🇵🇱", "1️⃣", "✅", "☎", "🏳️‍🌈"]
        {
            assert!(is_emoji(one), "{one}");
        }
        for other in ["", "ok", "👍👍", "👍 yes", "1", "🇵", "Approve everything", "👍\n"] {
            assert!(!is_emoji(other), "{other:?}");
        }
    }
}
