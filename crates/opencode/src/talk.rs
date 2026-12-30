//! One open session: what was said, and the messages on their way to the server.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use opencode_kit::client::{Incoming, ToolEventKind};
use opencode_kit::model::{Assistant, Message, Part, Transcript, UNSEEN};
use serde_json::Value;
use types::agents::{Waiting, When};
use types::{Author, UserMessage};

use crate::authors;
use crate::calls::Requeue;
use crate::holes::{Holes, Next};
use crate::kinds::Kinds;
use crate::runs::Runs;

/// A message for a running agent that the server's list of those that wait may not have yet.
struct Posted {
    waiting: Waiting,
    /// The number of the last list that was asked for when the server took it. A later one knows of it.
    taken: Option<u64>,
}

/// A message that this window sent and that the agent doesn't have yet, as far as is known.
struct Unread {
    message: UserMessage,
    /// The server has a shortcut under another id, so it is only known which of its messages can't be this one.
    is_shortcut: bool,
    /// The number of the last thing that was asked for when the server took it.
    taken: Option<u64>,
    /// The server has it no more: it was taken back, or read while nobody listened. When another window changes it, it
    /// comes back.
    out: bool,
    /// The first of these is known.
    taken_back: bool,
}

/// The person changes what waits. For that the adapter takes messages out of the server's queue and puts them back, so a
/// list without them doesn't say that the agent read them.
struct Changing {
    /// What waits when it is done.
    waiting: Vec<Waiting>,
    /// How many changes are on their way.
    on_way: usize,
    /// Whether one of them took a message out.
    touched: bool,
    /// The number of the list that was asked for after the last of them. It is right again.
    settled: Option<u64>,
}

pub struct Talk {
    pub id: String,
    pub directory: String,
    pub talk: Transcript,
    /// The messages arrived. Until then `talk` may be missing some.
    pub loaded: bool,
    /// Where the messages before the oldest one here begin, when there are any.
    pub older: Option<String>,
    /// It was opened before anybody said whether the server has it.
    pub unsure: bool,
    /// Its details have to be read with its messages the next time.
    pub whole: bool,
    /// Those that the server says wait for the agent.
    waiting: Vec<Waiting>,
    posted: Vec<Posted>,
    changing: Option<Changing>,
    /// Those that a change of this window takes out of the queue. The server's word that they are out may come late.
    taken_out: HashSet<String>,
    /// Messages that were taken back or read, each with the number of the last list that was asked for before that.
    gone: HashMap<String, u64>,
    /// What the person wrote since the last step back, and no page has named yet.
    mine: HashSet<String>,
    /// Those of them that the agent has.
    delivered: HashSet<String>,
    /// Those of them that the server took, each with the number of the last thing that was asked for before that.
    accepted: HashMap<String, u64>,
    /// Those of them that the last page didn't name, and the number that it was asked for with.
    unnamed: (u64, Vec<String>),
    /// Where the server cut the conversation, each with the number of the last page that was asked for before that.
    cuts: Vec<(String, u64)>,
    /// Messages that a resting agent got. It reads them at once, so they never wait.
    direct: HashSet<String>,
    /// How often the server was asked, and the number of the last list of those that wait that arrived.
    asked: u64,
    answered: u64,
    /// The replies that ended, each with the number of the last page that was asked for before that.
    ended: HashMap<String, u64>,
    /// The replies where a tool did something, each with the number of the last page that was asked for before that.
    tools: HashMap<String, u64>,
    /// Who wrote the messages like the user's, by id, where anything says so.
    authors: HashMap<String, Author>,
    /// The sessions that messages of programs are about.
    about: HashMap<String, String>,
    /// What kind of failure the calls of tools had.
    kinds: Kinds,
    /// Why the messages didn't load.
    pub load_problem: Option<String>,
    /// A message was sent at this moment of [`Runs`], so a run is expected to start after it.
    expected: Option<u64>,
    /// Those sent whose arrival at the server no event has told yet. The events come in their order but can be late, so
    /// whatever they tell before that happened before the message.
    unheard: HashSet<String>,
    /// Messages on their way to the server, by id, to give back when one doesn't get there.
    outbox: HashMap<String, UserMessage>,
    /// Those of this window that nobody has read, in the order they were sent. They go back to the person when the
    /// conversation is deleted.
    unread: Vec<Unread>,
    /// Replies whose text may have a hole, because the connection dropped while they were being written.
    gapped: HashSet<String>,
    /// Their texts and their thoughts, which count their parts apart.
    texts: Holes,
    thoughts: Holes,
    /// Replies with a text that only this window has: the server went away before the text was done.
    kept: HashSet<String>,
}

impl Talk {
    /// `exists` says whether the server has the session. If so, its messages are still to be read.
    pub fn new(id: String, directory: String, exists: bool) -> Talk {
        Talk {
            talk: Transcript::new(id.clone(), Vec::new()),
            id,
            directory,
            loaded: !exists,
            older: None,
            unsure: false,
            whole: true,
            waiting: Vec::new(),
            posted: Vec::new(),
            changing: None,
            taken_out: HashSet::new(),
            gone: HashMap::new(),
            mine: HashSet::new(),
            delivered: HashSet::new(),
            accepted: HashMap::new(),
            unnamed: (0, Vec::new()),
            cuts: Vec::new(),
            direct: HashSet::new(),
            asked: 0,
            answered: 0,
            ended: HashMap::new(),
            tools: HashMap::new(),
            authors: HashMap::new(),
            about: HashMap::new(),
            kinds: Kinds::default(),
            load_problem: None,
            expected: None,
            unheard: HashSet::new(),
            outbox: HashMap::new(),
            unread: Vec::new(),
            gapped: HashSet::new(),
            texts: Holes::default(),
            thoughts: Holes::default(),
            kept: HashSet::new(),
        }
    }

    /// Whether the server works on it. The transcript alone can't say: between two steps of a run, and after a run that
    /// failed before its first step, it looks the same either way.
    pub fn busy(&self, runs: &Runs) -> bool {
        runs.on(&self.id) || self.awaits(runs)
    }

    /// Whether a run is expected and nothing was heard of it.
    fn awaits(&self, runs: &Runs) -> bool {
        self.expected.is_some_and(|since| !self.unheard.is_empty() || !runs.changed_since(&self.id, since))
    }

    /// Whether the server took every message and still has to say whether a run starts. A message that was stopped in
    /// time starts none, and the server doesn't say so.
    pub fn wonders(&self, runs: &Runs) -> bool {
        self.awaits(runs) && self.outbox.is_empty()
    }

    /// The server listed what runs, asked for at the moment `asked`.
    /// Returns whether a run was expected that no event told of.
    pub fn runs_listed(&mut self, asked: u64) -> bool {
        let is_over = self.outbox.is_empty() && self.expected.is_some_and(|since| since <= asked);
        if is_over {
            self.expected = None;
        }
        is_over
    }

    /// The connection dropped or is back: what's being written now may miss a piece.
    pub fn gap(&mut self) {
        self.unheard.clear();
        self.gapped.extend(self.talk.open_steps());
        self.texts.clear();
        self.thoughts.clear();
    }

    /// The server's events come in from now on. `exists` says whether it has the session, which is then read again.
    pub fn listen(&mut self, exists: bool) {
        // A reply that's being written now started before anything of it could be heard.
        self.unheard.clear();
        self.gapped = if exists { self.talk.open_steps() } else { HashSet::new() };
        self.texts.clear();
        self.thoughts.clear();
    }

    /// The server has it after all, so its messages are still to be read.
    pub fn found(&mut self) {
        self.unsure = false;
        self.listen(true);
    }

    /// The newest messages arrived, asked for with the number `asked`. `older` is where those before them begin. Returns
    /// whether they have to be read again.
    pub fn messages(&mut self, mut messages: Vec<Message>, older: Option<String>, asked: u64) -> bool {
        // A reply that was still being written when the server was asked may have ended since. The end counts.
        messages.retain(|message| {
            let open = matches!(message, Message::Assistant(reply) if reply.completed.is_none() && !reply.has_error());
            !(open && self.ended.get(message.id()).is_some_and(|before| asked <= *before))
        });
        self.ended.retain(|_, before| asked <= *before);
        // The server had not cut the conversation yet.
        self.cuts.retain(|(_, before)| asked <= *before);
        for (to, _) in &self.cuts {
            messages.truncate(messages.iter().position(|message| message.id() == to).unwrap_or(messages.len()));
        }
        messages.iter().for_each(|message| _ = self.mine.remove(message.id()));
        let is_waiting = |unread: &Unread| !messages.iter().any(|message| message.id() == unread.message.id);
        self.unread.retain(is_waiting);
        self.delivered.retain(|message| self.mine.contains(message));
        self.accepted.retain(|message, _| self.mine.contains(message));
        self.unnamed = (asked, self.mine.iter().cloned().collect());
        // One where a tool went on since shows less than the events said. What was written before anybody listened is only
        // in a page, though, so such a reply is read once more.
        let mut again = false;
        messages.retain(|message| {
            let open = matches!(message, Message::Assistant(reply) if reply.completed.is_none() && !reply.has_error());
            let stale = open && self.tools.get(message.id()).is_some_and(|before| asked <= *before);
            again |= stale && self.gapped.contains(message.id());
            !(stale && self.talk.contains_id(message.id()))
        });
        self.tools.retain(|_, before| asked <= *before);
        let known = |message: &Message| self.talk.contains_id(message.id());
        let sent = |message: &Message| self.outbox.contains_key(message.id());
        let had_some = self.talk.messages.iter().any(|message| !sent(message));
        if older.is_some() && had_some && !messages.iter().any(known) {
            // So many are new that some between them and the known ones are missing. They can be asked for again.
            let kept = self.talk.messages.iter().filter(|message| sent(message)).cloned().collect();
            self.talk = Transcript::new(self.id.clone(), kept);
        }
        let first = messages.first().map(|message| message.id().to_owned());
        let mut follow = Vec::new();
        for message in &mut messages {
            let Message::Assistant(reply) = message else { continue };
            self.keep_text(reply);
            if reply.completed.is_some() || reply.has_error() {
                continue;
            }
            self.hold_back(reply);
            let texts: Vec<Cow<str>> = texts(&reply.parts).map(|(_, text)| text).collect();
            if let Some((part, pieces)) = self.texts.page(&reply.id, asked, &texts) {
                follow.push((reply.id.clone(), part, pieces));
            }
        }
        let page: HashMap<String, usize> =
            messages.iter().enumerate().map(|(at, message)| (message.id().to_owned(), at)).collect();
        self.talk.merge_caught(messages, &mut self.gapped);
        self.sort(&page);
        for (reply, part, pieces) in follow {
            pieces.iter().for_each(|piece| self.add(&reply, part, piece, crate::engine::now()));
        }
        // Pages that were read before stay, and with them the place before the oldest of them.
        if first.is_none() || self.talk.messages.first().map(Message::id) == first.as_deref() {
            self.older = older;
        }
        self.loaded = true;
        self.load_problem = None;
        again
    }

    /// These are the authors of some messages.
    pub fn learn_authors(&mut self, authors: HashMap<String, Author>, about: HashMap<String, String>) {
        self.about.extend(about);
        self.authors.extend(authors);
    }

    /// These are the kinds of some failures.
    pub fn learn_kinds(&mut self, kinds: Kinds) {
        self.kinds.extend(kinds);
    }

    /// `message` in our types. `parent` is the session that this one reports to.
    pub fn told(&self, message: &Message, parent: Option<&str>) -> types::Message {
        crate::work::did("translated");
        let mut message = crate::translate::message(message, &self.kinds);
        if let types::Message::User(message) = &mut message {
            let named = self.authors.get(&message.id).cloned();
            message.by = named.unwrap_or_else(|| authors::by_text(&message.text, parent));
        }
        if let types::Message::Notice(notice) = &mut message {
            notice.about = self.about.get(&notice.id).cloned();
        }
        if let types::Message::Reply(reply) = &mut message
            && self.kept.contains(&reply.id)
            && let Some(failure) = reply.failure.as_mut().filter(|failure| failure.stopped)
        {
            failure.message = "It was cut off here. The agent itself doesn't have this last text any more.".into();
        }
        message
    }

    /// The messages before the oldest one here arrived. Returns those that are new.
    pub fn earlier(&mut self, mut messages: Vec<Message>, older: Option<String>) -> Vec<Message> {
        messages.retain(|message| !self.talk.contains_id(message.id()));
        self.talk.prepend_hot_messages(messages.clone());
        self.older = older;
        messages
    }

    /// The server writes a text down when it is done. When the server goes away before that, `reply`, its copy from after
    /// that, has the place of the text and nothing in it. Then it stays as far as it was heard.
    fn keep_text(&mut self, reply: &mut Assistant) {
        let known = self.talk.messages.iter().rev().find(|message| message.id() == reply.id);
        let Some(Message::Assistant(known)) = known else { return };
        let Some((count, (at, last))) = texts(&reply.parts).enumerate().last() else { return };
        // It has the text after all.
        if !last.is_empty() {
            self.kept.remove(&*reply.id);
            return;
        }
        let Some((_, heard)) = texts(&known.parts).nth(count).filter(|(_, heard)| !heard.is_empty()) else { return };
        let heard = heard.into_owned();
        reply.parts.update(at, |part| {
            if let Part::Text { text } = part {
                *text = heard.into();
            }
        });
        self.kept.insert(reply.id.to_string());
    }

    /// What is being written of `reply`, a copy from a page, may be ahead of the pieces that were heard. They still come,
    /// so the copy must not have them already.
    fn hold_back(&self, reply: &mut Assistant) {
        let known = self.talk.messages.iter().rev().find(|message| message.id() == reply.id);
        let Some(Message::Assistant(known)) = known else { return };
        let count = texts(&reply.parts).count();
        let Some(part) = count.checked_sub(1) else { return };
        if self.gapped.contains(&reply.id) && !self.texts.is_whole(&reply.id, part) {
            return;
        }
        let (Some((at, new)), Some((_, heard))) = (texts(&reply.parts).nth(part), texts(&known.parts).nth(part)) else {
            return;
        };
        if new.len() > heard.len() && new.starts_with(&*heard) {
            let heard = heard.into_owned();
            reply.parts.update(at, |part| {
                if let Part::Text { text } = part {
                    *text = heard.into();
                }
            });
        }
    }

    /// The messages of a `page` stand in its order, given as their places in it. It has all that the server had when it
    /// was asked. A reply that isn't in it began after that, and a message of the person that isn't came after that, so
    /// they stand behind everything in the page. Merging puts what has no time of its own behind such a reply.
    fn sort(&mut self, page: &HashMap<String, usize>) {
        let in_page = |message: &Message| page.contains_key(message.id());
        let place = |message: &Message| page.get(message.id()).copied();
        if !self.talk.messages.iter().filter_map(place).is_sorted() {
            let mut messages = self.talk.messages.clone();
            let mut known: Vec<Message> = messages.iter().filter(|message| in_page(message)).cloned().collect();
            known.sort_by_key(place);
            messages.iter_mut().filter(|message| in_page(message)).zip(known).for_each(|(at, message)| *at = message);
            self.talk = Transcript::new(self.id.clone(), messages);
        }
        let all = &self.talk.messages;
        let Some(first) = all.iter().position(in_page) else { return };
        let is_late = |message: &Message| matches!(message, Message::Assistant(_)) || self.mine.contains(message.id());
        let newer = |message: &Message| is_late(message) && !in_page(message);
        let Some(at) = all[first..].iter().position(newer).map(|at| first + at) else { return };
        if all[at..].iter().any(in_page) {
            let mut messages = self.talk.messages.clone();
            let (known, new): (Vec<_>, Vec<_>) = messages.split_off(at).into_iter().partition(in_page);
            messages.extend(known.into_iter().chain(new));
            self.talk = Transcript::new(self.id.clone(), messages);
        }
    }

    fn add(&mut self, reply: &str, part: usize, piece: &str, now: i64) {
        let session = self.id.clone();
        self.talk.apply_delta_direct(&session, reply, true, Some(part), piece, now);
    }

    #[cfg(test)]
    pub fn asked(&self) -> u64 {
        self.asked
    }

    /// The number to ask the server for its messages with.
    pub fn ask_page(&mut self) -> u64 {
        let asked = self.ask();
        self.texts.asks(asked);
        asked
    }

    /// The messages that were asked for didn't come.
    pub fn failed(&mut self, why: String) {
        self.load_problem = Some(why);
        self.texts.missed();
    }

    /// The number to ask the server with for the list of messages that wait.
    pub fn ask(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// The person makes `change` to the messages that wait. It is shown at once.
    pub fn change(&mut self, change: &Requeue, runs: &Runs) {
        let mut waiting = self.queue(runs);
        let place = |waiting: &[Waiting], id: &str| waiting.iter().position(|known| known.message.id == id);
        let first = match change {
            Requeue::Text { message, text } => place(&waiting, message).inspect(|at| {
                waiting[*at].message.text.clone_from(text);
                let changed = self.unread.iter_mut().find(|unread| unread.message.id == *message);
                changed.into_iter().for_each(|unread| unread.message.text.clone_from(text));
            }),
            Requeue::Order(ids) => {
                let before = waiting.clone();
                waiting.sort_by_key(|known| ids.iter().position(|id| *id == known.message.id));
                before.iter().zip(&waiting).position(|(old, new)| old.message.id != new.message.id)
            }
        };
        // All behind the change are taken out too. In the conversation they would look read, with their old text.
        let out: Vec<String> =
            waiting.iter().skip(first.unwrap_or(waiting.len())).map(|w| w.message.id.clone()).collect();
        for id in out {
            self.mine.remove(&id);
            self.talk.messages.retain(|message| message.id() != id);
            self.taken_out.insert(id);
        }
        let (on_way, touched) = self.changing.as_ref().map_or((0, false), |before| (before.on_way, before.touched));
        self.changing = Some(Changing { waiting, on_way: on_way + 1, touched, settled: None });
    }

    /// A change of the messages that wait is done, or failed. The next list says what waits. `touched`: some of them were
    /// taken out for it. When none was, all is as before, and nobody has to say so.
    pub fn changed(&mut self, touched: bool) {
        let next = self.asked + 1;
        if let Some(changing) = &mut self.changing {
            changing.on_way = changing.on_way.saturating_sub(1);
            changing.settled = (changing.on_way == 0).then_some(next);
            if changing.on_way == 0 && !touched && !changing.touched {
                self.changing = None;
            } else {
                changing.touched |= touched;
            }
        }
    }

    /// The server's list of the messages that wait arrived, asked for with the number `asked`. Returns those of this window
    /// that the server took and may have lost. Only the server can say it, and is to be asked once.
    pub fn waits(&mut self, mut waiting: Vec<Waiting>, asked: u64) -> Vec<UserMessage> {
        if asked < self.answered {
            return Vec::new();
        }
        self.answered = asked;
        if self.changing.as_ref().is_some_and(|changing| changing.settled.is_some_and(|settled| settled <= asked)) {
            self.changing = None;
        }
        self.gone.retain(|_, before| asked <= *before);
        waiting.retain(|waiting| !self.gone.contains_key(&waiting.message.id));
        let listed = |posted: &Posted| waiting.iter().any(|known| known.message.id == posted.waiting.message.id);
        self.posted.retain(|posted| !listed(posted) && posted.taken.is_none_or(|taken| asked <= taken));
        let mut lost = Vec::new();
        if self.unnamed.0 == asked && self.changing.is_none() {
            // The page was asked for right after this list, and what it has isn't unread any more. It may stand further up.
            let is_lost = |unread: &mut Unread| {
                !unread.is_shortcut
                    && !unread.taken_back
                    && unread.taken.is_some_and(|taken| taken < asked)
                    && !self.delivered.contains(&unread.message.id)
                    && !waiting.iter().any(|waiting| waiting.message.id == unread.message.id)
            };
            lost = self.unread.extract_if(.., is_lost).map(|unread| unread.message).collect();
            lost.iter().for_each(|message| self.taken_back(&message.id));
        }
        if self.unnamed.0 == asked {
            // Asked for right after this list. A message that the server took before both and that neither names was taken
            // back while nobody listened.
            let is_gone = |id: &String| {
                self.mine.contains(id)
                    && self.accepted.get(id).is_some_and(|accepted| *accepted < asked)
                    && !waiting.iter().any(|waiting| waiting.message.id == *id)
            };
            let gone: Vec<String> = self.unnamed.1.iter().filter(|id| is_gone(id)).cloned().collect();
            gone.iter().for_each(|id| self.taken_back(id));
        }
        // Of a shortcut that is out, a later message that could be it says nothing.
        self.unread.retain(|unread| !(unread.is_shortcut && unread.out));
        for unread in &mut self.unread {
            let may_be = |known: &&Waiting| match unread.is_shortcut {
                true => known.message.by.is_unknown(),
                false => known.message.id == unread.message.id,
            };
            let listed = waiting.iter().find(may_be);
            let is_known = self.changing.is_none() && unread.taken.is_some_and(|taken| taken < asked);
            unread.out = listed.is_none() && (unread.out || is_known);
            unread.taken_back &= listed.is_none();
            if let Some(listed) = listed.filter(|_| self.changing.is_none() && !unread.is_shortcut) {
                // Somebody may have changed it since.
                unread.message.text.clone_from(&listed.message.text);
            }
        }
        self.waiting = waiting;
        lost
    }

    /// The messages that the agent hasn't read yet, the next one first.
    pub fn queue(&self, runs: &Runs) -> Vec<Waiting> {
        let busy = self.busy(runs);
        let known = self.waiting.iter().filter(|waiting| !busy || !self.direct.contains(&waiting.message.id));
        let known: Vec<&Waiting> = known.collect();
        let new = self.posted.iter().map(|posted| &posted.waiting);
        let new: Vec<&Waiting> =
            new.filter(|new| !known.iter().any(|known| known.message.id == new.message.id)).collect();
        let held = self.changing.as_ref().map_or(&[][..], |changing| &changing.waiting);
        let is_held = |waiting: &&Waiting| held.iter().any(|held| held.message.id == waiting.message.id);
        let all = held.iter().chain(known.into_iter().chain(new).filter(|waiting| !is_held(waiting)));
        let (now, queued) = all.cloned().partition::<Vec<_>, _>(|waiting| waiting.when == When::Now);
        now.into_iter().chain(queued).collect()
    }

    /// Takes in a part of a reply that's being written. Returns whether the messages have to be read again.
    pub fn stream(&mut self, message: Incoming, now: i64) -> bool {
        match message {
            Incoming::Delta(d) if self.has_hole(&d.assistant_message_id) => {
                let (reply, part) = (&d.assistant_message_id, d.ordinal.map_or(0, |o| o as usize));
                if d.event_type() != "session.text.delta" {
                    // The server has no thoughts in its pages before they end.
                    if self.thoughts.is_whole(reply, part) {
                        self.talk.apply_delta_direct(&d.session_id, reply, false, Some(part), &d.delta, now);
                    }
                    return false;
                }
                match self.texts.piece(reply, part, &d.delta) {
                    Next::Add => self.add(reply, part, &d.delta, now),
                    Next::Join(pieces) => pieces.iter().for_each(|piece| self.add(reply, part, piece, now)),
                    Next::Hold { ask } => return ask,
                }
            }
            Incoming::Delta(d) => {
                let text = d.event_type() == "session.text.delta";
                let part = d.ordinal.map(|o| o as usize);
                self.talk.apply_delta_direct(&d.session_id, &d.assistant_message_id, text, part, &d.delta, now);
            }
            Incoming::StepStreamed(s) => {
                self.talk.apply_step_streamed_direct(&s.session_id, &s.assistant_message_id, now);
            }
            Incoming::PartLifecycle(p) => {
                let (text, ended) = (p.event_type().starts_with("session.text."), p.event_type().ends_with(".ended"));
                let part = p.ordinal.map(|o| o as usize);
                let (session, reply) = (&p.session_id, &p.assistant_message_id);
                if !ended {
                    let holes = if text { &mut self.texts } else { &mut self.thoughts };
                    holes.begins(reply, part.unwrap_or(0));
                }
                self.talk.apply_part_lifecycle_direct(
                    session,
                    reply,
                    text,
                    ended,
                    part,
                    p.text.as_deref(),
                    p.text_phase,
                    now,
                );
            }
            Incoming::ToolProgress { session_id, assistant_message_id, id, raw_metadata, mut prepared, .. } => {
                let raw = raw_metadata.as_deref();
                self.talk.apply_tool_progress_prepared(&session_id, &assistant_message_id, &id, raw, &mut prepared);
            }
            Incoming::ToolEvent(e) => {
                self.tools.insert(e.assistant_message_id.clone(), self.asked);
                if e.kind == ToolEventKind::Failed
                    && let Some(data) = e.materialize_full_data()
                {
                    self.kinds.learn(&e.assistant_message_id, &e.id, &data["error"]);
                }
                let applied = e.payload.as_ref().and_then(|payload| {
                    self.talk.apply_tool_event_prepared(&e.session_id, &e.assistant_message_id, &e.id, payload, now)
                });
                return applied.is_none();
            }
            _ => unreachable!("not a part of a reply"),
        }
        false
    }

    /// Takes in an event about this session. Returns whether the messages have to be read again.
    pub fn event(&mut self, ty: &str, data: &Value, now: i64) -> bool {
        if let Some(reply) = data["assistantMessageID"].as_str() {
            if ty.starts_with("session.tool.") {
                self.tools.insert(reply.to_owned(), self.asked);
            }
            if ty == "session.tool.failed"
                && let Some(call) = data["id"].as_str()
            {
                self.kinds.learn(reply, call, &data["error"]);
            }
            match ty {
                "session.step.ended" | "session.step.failed" => {
                    self.ended.insert(reply.to_owned(), self.asked);
                    self.texts.forget(reply);
                    self.thoughts.forget(reply);
                }
                // It is tried again.
                "session.step.started" => {
                    self.ended.remove(reply);
                }
                _ => {}
            }
        }
        let new = if ty == "session.revert.committed" { self.cut(data) } else { Vec::new() };
        let count = self.talk.messages.len();
        let again = self.talk.apply_caught_from(ty, data, now, &mut self.gapped).1;
        if ty == "session.inbox.cancelled" {
            // One that another window changes or gives another place comes back, and the agent reads that one.
            let id = data["inboxID"].as_str().unwrap_or_default();
            if !self.taken_out.remove(id) {
                self.taken_back(id);
            }
        }
        if ty == "session.inbox.delivered" {
            if let (Some(changing), Some(id)) = (&mut self.changing, data["inboxID"].as_str()) {
                changing.waiting.retain(|waiting| waiting.message.id != id);
            }
            if let Some(id) = data["inboxID"].as_str() {
                self.delivered.insert(id.to_owned());
                // It doesn't wait any more. When the agent reads it as soon as it is sent, no list says so: each was asked for
                // before the server had said that it took the message.
                self.posted.retain(|posted| posted.waiting.message.id != id);
                self.waiting.retain(|waiting| waiting.message.id != id);
                self.gone.insert(id.to_owned(), self.asked);
            }
            self.unread.retain(|unread| data["inboxID"] != *unread.message.id);
        }
        let messages = &self.talk.messages;
        let added = messages.len().saturating_sub(count);
        if added > 0 && !messages[count..].iter().any(|message| self.mine.contains(message.id())) {
            // The adapter changes these before it sends a message, which stands there already. The server puts them before
            // every message that the agent doesn't have yet.
            let is_before = matches!(ty, "session.model.selected" | "session.agent.selected" | "session.moved");
            // Anything else comes before a message that was written while the agent worked and that it doesn't have yet. One
            // that a resting agent got is what it works on, as soon as it arrived.
            let is_behind = |message: &Message| {
                let id = message.id();
                self.mine.contains(id)
                    && !self.delivered.contains(id)
                    && (is_before || !self.direct.contains(id) || self.unheard.contains(id))
            };
            if let Some(at) = messages[..count].iter().position(is_behind) {
                let mut messages = messages.clone();
                messages[at..].rotate_right(added);
                self.talk = Transcript::new(self.id.clone(), messages);
            }
        }
        if !new.is_empty() {
            self.talk.merge(new);
        }
        again
    }

    /// The server cuts the conversation at a message, because the person wrote on after a step back. Returns what stands
    /// behind that and was written since: the server names it only later.
    fn cut(&mut self, data: &Value) -> Vec<Message> {
        let to = data["to"].as_str().unwrap_or_default();
        self.cuts.push((to.to_owned(), self.asked));
        let hidden = self.talk.messages.iter().skip_while(|message| message.id() != to);
        hidden.filter(|message| message.id() != to && self.mine.contains(message.id())).cloned().collect()
    }

    /// The person goes back. Whatever they wrote so far is from before that.
    pub fn goes_back(&mut self) {
        self.mine.clear();
    }

    /// Whether a piece of text for `reply` can't simply be added, because pieces before it may be missing.
    fn has_hole(&mut self, reply: &str) -> bool {
        if self.gapped.contains(UNSEEN) && !self.talk.contains_id(reply) {
            self.gapped.insert(reply.to_owned());
        }
        self.gapped.contains(reply)
    }

    /// The person's message `id` goes to the server. Returns whether it waits behind other messages.
    pub fn post(&mut self, message: UserMessage, when: When, runs: &mut Runs) -> bool {
        let waits = !self.outbox.is_empty();
        let is_busy = self.busy(runs);
        let (id, text) = (message.id.clone(), message.text.clone());
        self.goes_out(message.clone(), false);
        self.unheard.insert(id.clone());
        self.authors.insert(id.clone(), message.by.clone());
        if is_busy {
            self.posted.push(Posted { waiting: Waiting { message, when }, taken: None });
        } else {
            self.direct.insert(id.clone());
        }
        if when == When::Now || self.direct.contains(&id) {
            self.mine.insert(id.clone());
            self.talk.merge(vec![Message::User { id, text: text.into() }]);
        }
        self.expect(runs);
        waits
    }

    /// A shortcut goes to the server, which gives it an id of its own. So no event about it can be told from others.
    /// What it says to the agent is only known when the agent reads it.
    pub fn post_shortcut(&mut self, message: UserMessage, runs: &mut Runs) -> bool {
        let waits = !self.outbox.is_empty();
        self.goes_out(message, true);
        self.expect(runs);
        waits
    }

    fn goes_out(&mut self, message: UserMessage, is_shortcut: bool) {
        self.unread.push(Unread { message: message.clone(), is_shortcut, taken: None, out: false, taken_back: false });
        self.outbox.insert(message.id.clone(), message);
    }

    fn expect(&mut self, runs: &mut Runs) {
        self.expected = Some(runs.mark());
    }

    /// An event told that message `id` arrived at the server. Only a run that begins or ends after that can be its own.
    pub fn arrived(&mut self, id: &str, runs: &mut Runs) {
        if self.unheard.remove(id) && self.expected.is_some() {
            self.expect(runs);
        }
    }

    /// A run ended. What waits now waits for the person.
    pub fn rests(&mut self) {
        self.direct.clear();
    }

    /// The server took message `id`.
    pub fn sent(&mut self, id: &str, runs: &mut Runs) -> bool {
        let sent = self.outbox.remove(id).is_some();
        let asked = self.asked;
        if self.mine.contains(id) {
            self.accepted.insert(id.to_owned(), asked);
        }
        self.posted.iter_mut().filter(|p| p.waiting.message.id == id).for_each(|p| p.taken = Some(asked));
        self.unread.iter_mut().filter(|unread| unread.message.id == id).for_each(|unread| unread.taken = Some(asked));
        if sent && self.awaits(runs) {
            // A list of what runs that was asked for before this can't know of it.
            self.expected = Some(runs.mark());
        }
        sent
    }

    /// The messages that the server didn't say it has.
    pub fn on_way(&self) -> Vec<UserMessage> {
        self.outbox.values().cloned().collect()
    }

    /// What this window sent and nobody read, now that the conversation is gone, with the text that it had last, and whether
    /// that is sure. A shortcut comes back when it may be one of those that wait: it does less harm than one that is lost.
    pub fn never_read(&mut self) -> Vec<(UserMessage, bool)> {
        let unread = std::mem::take(&mut self.unread).into_iter().filter(|unread| !unread.out);
        unread.map(|unread| (unread.message, !unread.is_shortcut)).collect()
    }

    /// Message `id` was taken back, whether or not the server had said that it has it.
    pub fn forget(&mut self, id: &str) {
        self.give_back(id);
        self.taken_back(id);
    }

    /// The server doesn't have message `id` any more, and the agent never got it. What became of sending it is told on its
    /// own.
    fn taken_back(&mut self, id: &str) {
        self.remove(id);
        self.waiting.retain(|waiting| waiting.message.id != id);
        self.unread
            .iter_mut()
            .filter(|unread| unread.message.id == id)
            .for_each(|unread| (unread.out, unread.taken_back) = (true, true));
        self.gone.insert(id.to_owned(), self.asked);
    }

    fn remove(&mut self, id: &str) {
        self.posted.retain(|posted| posted.waiting.message.id != id);
        if let Some(changing) = &mut self.changing {
            changing.waiting.retain(|waiting| waiting.message.id != id);
        }
        self.direct.remove(id);
        self.unheard.remove(id);
        self.mine.remove(id);
        self.talk.messages.retain(|message| message.id() != id);
    }

    /// Message `id` didn't get to the server. Returns it.
    pub fn give_back(&mut self, id: &str) -> Option<UserMessage> {
        let message = self.outbox.remove(id)?;
        self.unread.retain(|unread| unread.message.id != id);
        if self.outbox.is_empty() {
            self.expected = None;
        }
        self.remove(id);
        Some(message)
    }
}

/// The texts among `parts`, each with its place.
fn texts(parts: &[Part]) -> impl Iterator<Item = (usize, Cow<'_, str>)> {
    parts.iter().enumerate().filter_map(|(at, part)| match part {
        Part::Text { text } => Some((at, text.as_cow())),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The server died while an agent wrote. What it says of the reply later has nothing of the text in it.
    #[test]
    fn a_text_that_the_server_lost_stays_as_far_as_it_was_heard() {
        let page = |text: &str, ended: bool| {
            let mut reply = json!({"id": "msg_2", "type": "assistant", "agent": "build", "time": {"created": 2},
                "content": [{"type": "text", "text": "First."}, {"type": "text", "text": text}]});
            if ended {
                reply["time"]["completed"] = 3.into();
                reply["error"] = json!({"type": "aborted", "message": "Step interrupted"});
            }
            opencode_kit::model::parse_messages(&json!({"data": [reply]}))
        };
        let told = |talk: &Talk| {
            let types::Message::Reply(reply) = talk.told(&talk.talk.messages[0], None) else { panic!() };
            (reply.text(), reply.failure.map(|failure| failure.message))
        };
        let (mut heard, _) = talk();
        heard.messages(page("Second, up to he", false), None, 1);
        for (asked, ended) in [(2, false), (3, true), (4, true)] {
            heard.messages(page("", ended), None, asked);
            let (text, why) = told(&heard);
            assert!(text.ends_with("Second, up to he") && text.starts_with("First."), "{text}");
            assert_eq!(why.is_some_and(|why| why.contains("The agent itself doesn't have")), ended);
        }
        // What the server has counts, also when more was heard, and the agent has that.
        heard.messages(page("Second", true), None, 5);
        assert_eq!(told(&heard), ("First.\n\nSecond".to_owned(), Some("It was stopped here.".to_owned())));
        // A window that is opened later never had it.
        let (mut late, _) = talk();
        late.messages(page("", true), None, 1);
        let (text, why) = told(&late);
        assert_eq!(
            (text.trim_end(), &*why.unwrap()),
            ("First.", "It was cut off here, and what it was writing is lost.")
        );
        // The person's stop writes the text down first.
        late.messages(page("Second", true), None, 2);
        assert_eq!(told(&late).1.unwrap(), "It was stopped here.");
        // With some providers a text ends only with the whole answer, so a step can stand behind one that is lost.
        let mut went_on = json!({"id": "msg_2", "type": "assistant", "agent": "build", "time": {"created": 2, "completed": 3},
            "error": {"type": "aborted", "message": "Step interrupted"}, "content": [{"type": "text", "text": ""}]});
        let is_lost = |reply: &Value| {
            let (mut talk, _) = talk();
            talk.messages(opencode_kit::model::parse_messages(&json!({"data": [reply]})), None, 1);
            told(&talk).1.unwrap().contains("lost")
        };
        assert!(is_lost(&went_on));
        let step = json!({"type": "tool", "id": "c1", "name": "read", "state": {"status": "completed", "input": {}}});
        went_on["content"].as_array_mut().unwrap().push(step);
        assert!(is_lost(&went_on));
    }

    fn talk() -> (Talk, Runs) {
        (Talk::new("ses_root".into(), "/work".into(), false), Runs::default())
    }

    fn say((talk, runs): &mut (Talk, Runs), id: &str) -> String {
        talk.post(UserMessage { id: id.into(), text: id.into(), ..UserMessage::default() }, When::Now, runs);
        id.into()
    }

    #[test]
    fn a_run_is_expected_until_every_message_came_back() {
        let mut both = talk();
        let (one, two) = (say(&mut both, "one"), say(&mut both, "two"));
        let (mut talk, runs) = both;
        assert_eq!(talk.give_back(&one).unwrap().text, "one");
        assert!(talk.busy(&runs), "the second message may still start a run");
        talk.give_back(&two);
        assert!(!talk.busy(&runs));
        assert!(talk.talk.messages.is_empty());
        assert_eq!(talk.give_back(&two), None);
    }

    #[test]
    fn a_list_asked_for_before_the_message_arrived_says_nothing_about_its_run() {
        let mut both = talk();
        let id = say(&mut both, "hello");
        let (mut talk, mut runs) = both;
        let asked = runs.now();
        talk.runs_listed(asked);
        assert!(talk.busy(&runs), "the message is still on its way");
        talk.sent(&id, &mut runs);
        talk.runs_listed(asked);
        assert!(talk.busy(&runs));
        talk.runs_listed(runs.now());
        assert!(!talk.busy(&runs));
    }

    #[test]
    fn a_run_that_was_already_over_is_not_expected_again() {
        let mut both = talk();
        let id = say(&mut both, "hello");
        let (mut talk, mut runs) = both;
        talk.arrived(&id, &mut runs);
        runs.changed("ses_root", true);
        runs.changed("ses_root", false);
        talk.sent(&id, &mut runs);
        assert!(!talk.busy(&runs));
    }

    fn waiting(id: &str, when: When) -> Waiting {
        Waiting { message: UserMessage { id: id.into(), ..UserMessage::default() }, when }
    }

    fn queue(talk: &Talk, runs: &Runs) -> Vec<String> {
        talk.queue(runs).into_iter().map(|waiting| waiting.message.id).collect()
    }

    #[test]
    fn a_message_waits_until_a_list_that_can_know_of_it_does_not_name_it() {
        let mut both = talk();
        say(&mut both, "first");
        let (mut talk, mut runs) = both;
        assert_eq!(queue(&talk, &runs), [""; 0], "a resting agent reads it at once");
        let early = talk.ask();
        let message = |id: &str| UserMessage { id: id.into(), ..UserMessage::default() };
        talk.post(message("queued"), When::Queued, &mut runs);
        talk.post(message("steered"), When::Now, &mut runs);
        assert_eq!(queue(&talk, &runs), ["steered", "queued"], "one for the running turn is read first");
        talk.sent("queued", &mut runs);
        talk.waits(Vec::new(), early);
        assert_eq!(queue(&talk, &runs), ["steered", "queued"], "that list was asked for before they were sent");
        let later = talk.ask();
        talk.waits(vec![waiting("steered", When::Now)], later);
        assert_eq!(queue(&talk, &runs), ["steered"], "the agent has read the other one");
        talk.waits(vec![waiting("queued", When::Queued)], early);
        assert_eq!(queue(&talk, &runs), ["steered"], "an old list changes nothing");
    }

    /// The lists and what happens come on different ways, so a list without a message can arrive first, and the word that it
    /// is out last.
    #[test]
    fn a_message_that_the_person_changes_does_not_look_read() {
        let mut both = talk();
        say(&mut both, "first");
        let (mut talk, mut runs) = both;
        let message = |id: &str| UserMessage { id: id.into(), text: "old".into(), ..UserMessage::default() };
        let row = |id: &str, text: &str| Waiting {
            message: UserMessage { text: text.into(), ..message(id) },
            when: When::Now,
        };
        for id in ["a", "b", "c"] {
            talk.post(message(id), When::Now, &mut runs);
            talk.sent(id, &mut runs);
        }
        let asked = talk.ask();
        talk.waits(["a", "b", "c"].map(|id| row(id, "old")).into(), asked);
        let shown = |talk: &Talk, runs: &Runs| -> Vec<(String, String)> {
            talk.queue(runs).into_iter().map(|waiting| (waiting.message.id, waiting.message.text)).collect()
        };
        let is =
            |rows: &[(&str, &str)]| rows.iter().map(|(id, text)| ((*id).into(), (*text).into())).collect::<Vec<_>>();
        let said = |talk: &Talk| talk.talk.messages.iter().map(|message| message.id().to_owned()).collect::<Vec<_>>();
        let out = |talk: &mut Talk, id: &str| talk.event("session.inbox.cancelled", &json!({"inboxID": id}), 0);

        talk.change(&Requeue::Text { message: "b".into(), text: "new".into() }, &runs);
        let new = is(&[("a", "old"), ("b", "new"), ("c", "old")]);
        assert_eq!((shown(&talk, &runs), said(&talk)), (new.clone(), vec!["a".into(), "first".into()]));
        let empty = talk.ask();
        talk.waits(Vec::new(), empty);
        out(&mut talk, "b");
        assert_eq!(shown(&talk, &runs), new, "it is only out to be changed");
        // A second change before the first is done.
        talk.change(&Requeue::Order(["a", "c", "b"].map(str::to_owned).into()), &runs);
        let new = is(&[("a", "old"), ("c", "old"), ("b", "new")]);
        talk.changed(true);
        let empty = talk.ask();
        talk.waits(Vec::new(), empty);
        assert_eq!(shown(&talk, &runs), new, "the second one is on its way");
        // The agent read this one before it was taken out.
        talk.event("session.inbox.delivered", &json!({"inboxID": "a"}), 0);
        assert_eq!(shown(&talk, &runs), new[1..]);
        talk.changed(true);
        talk.waits(Vec::new(), empty);
        assert_eq!(shown(&talk, &runs), new[1..], "that list was asked for before it was done");
        let last = talk.ask();
        talk.waits(vec![row("c", "old"), row("b", "new")], last);
        out(&mut talk, "c");
        assert_eq!(shown(&talk, &runs), new[1..], "the word that it was out came late");
        out(&mut talk, "c");
        assert_eq!(shown(&talk, &runs), new[2..], "now somebody took it back");
        let last = talk.ask();
        talk.waits(Vec::new(), last);
        assert_eq!(shown(&talk, &runs), is(&[]), "the agent read it");
    }

    #[test]
    fn a_message_that_is_taken_back_goes_also_while_the_queue_is_changed() {
        let (mut talk, runs) = talk();
        let asked = talk.ask();
        talk.waits(["a", "b"].map(|id| waiting(id, When::Queued)).into(), asked);
        talk.change(&Requeue::Order(["b", "a"].map(str::to_owned).into()), &runs);
        assert_eq!(queue(&talk, &runs), ["b", "a"]);
        talk.forget("a");
        assert_eq!(queue(&talk, &runs), ["b"]);
    }

    /// The server is down, so no list comes that could say it.
    #[test]
    fn a_change_that_was_not_made_shows_the_old_text_again() {
        let (mut talk, runs) = talk();
        let asked = talk.ask();
        let row = |id: &str| Waiting {
            message: UserMessage { text: "old".into(), ..waiting(id, When::Queued).message },
            when: When::Queued,
        };
        talk.waits(["a", "b"].map(row).into(), asked);
        let texts = |talk: &Talk| talk.queue(&runs).into_iter().map(|w| w.message.text).collect::<Vec<_>>();
        let change = |text: &str| Requeue::Text { message: "a".into(), text: text.into() };
        talk.change(&change("new"), &runs);
        talk.changed(false);
        assert_eq!(texts(&talk), ["old", "old"]);
        // The second of two may still be made.
        talk.change(&change("new"), &runs);
        talk.change(&change("newer"), &runs);
        talk.changed(false);
        assert_eq!(texts(&talk), ["newer", "old"]);
        talk.changed(true);
        assert_eq!(texts(&talk), ["newer", "old"], "until the list says so");
        // The first was made and the second wasn't: what is true now only the list knows.
        let asked = talk.ask();
        talk.waits(["a", "b"].map(row).into(), asked);
        talk.change(&change("made"), &runs);
        talk.change(&change("refused"), &runs);
        talk.changed(true);
        talk.changed(false);
        assert_eq!(texts(&talk), ["refused", "old"]);
    }

    fn page(ids: std::ops::Range<u32>) -> Vec<Message> {
        ids.map(|n| Message::User { id: format!("msg_{n:03}"), text: "x".to_owned().into() }).collect()
    }

    #[test]
    fn pages_that_were_read_stay_and_a_gap_drops_them() {
        let mut talk = talk().0;
        let ids = |talk: &Talk| (talk.talk.messages.first().unwrap().id().to_owned(), talk.talk.messages.len());
        talk.messages(page(80..160), Some("before 80".into()), 1);
        assert_eq!(talk.earlier(page(40..81), Some("before 40".into())).len(), 40, "one was here already");
        assert_eq!((ids(&talk), talk.older.as_deref()), (("msg_040".into(), 120), Some("before 40")));
        talk.messages(page(100..180), Some("before 100".into()), 1);
        assert_eq!((ids(&talk), talk.older.as_deref()), (("msg_040".into(), 140), Some("before 40")));
        talk.messages(page(300..380), Some("before 300".into()), 1);
        assert_eq!((ids(&talk), talk.older.as_deref()), (("msg_300".into(), 80), Some("before 300")));
    }
}
