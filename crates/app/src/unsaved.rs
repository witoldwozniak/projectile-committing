//! Changes for the tracker that have no answer yet. The window waits a moment for them when it closes, and what still
//! didn't get through is kept for the next window. That one sends it once it has heard the tracker, and keeps it until it
//! is answered. The tracker knows a change that it has made already.

use serde_json::{Value, json};
use types::tracker::{Change, Content, Save, Update};
use types::{Refusal, Ticket};

#[derive(Default)]
pub struct Unsaved {
    waiting: Vec<Waiting>,
    /// From the last window, and not sent yet.
    left: Vec<Change>,
    /// What was refused while the window closed.
    refused: Vec<Change>,
}

struct Waiting {
    ticket: Ticket,
    change: Change,
    /// It is from the last window, so it stands in the file until it is answered.
    kept: bool,
}

/// What became of a change.
pub enum Answered {
    /// What to tell the person, if it wasn't made.
    New(Option<String>),
    /// The same for one from the last window. The file has to be written again.
    Kept(Option<String>),
}

impl Unsaved {
    pub fn sent(&mut self, ticket: Ticket, change: Change) {
        self.waiting.push(Waiting { ticket, change, kept: false });
    }

    /// Takes what the last window kept.
    pub fn take_over(&mut self, left: Vec<Change>) {
        self.left = left;
    }

    /// Sends what the last window kept, now that the tracker is there.
    pub fn send_left(&mut self, mut send: impl FnMut(Change) -> Ticket) {
        for change in std::mem::take(&mut self.left) {
            self.waiting.push(Waiting { ticket: send(change.clone()), change, kept: true });
        }
    }

    /// Takes in an answer. `offline` says that the tracker can't be heard, so a refusal isn't its last word.
    pub fn heard(&mut self, update: &Update, offline: bool) -> Option<Answered> {
        let (ticket, why) = match update {
            Update::Done(ticket) => (ticket, None),
            Update::Refused { ticket, why } => (ticket, Some(why)),
            _ => return None,
        };
        let at = self.waiting.iter().position(|waiting| waiting.ticket == *ticket)?;
        let Waiting { change, kept, .. } = self.waiting.remove(at);
        let told = why.map(|why| match why {
            Refusal::Unsure(_) => format!("It isn't known whether {} was saved. {}", described(&change), why.words()),
            _ => format!("Not saved: {}. {}", described(&change), why.words()),
        });
        if kept && why.is_some_and(|why| offline || matches!(why, Refusal::Unsure(_))) {
            // It is sent again when the tracker is back.
            self.left.push(change);
        }
        Some(if kept { Answered::Kept(told) } else { Answered::New(told) })
    }

    /// The same while the window closes. Nobody would read why one was refused, so the next window sends it again and says
    /// it.
    pub fn heard_at_the_end(&mut self, update: &Update) {
        if let Update::Refused { ticket, .. } = update {
            let refused = self.waiting.iter().filter(|waiting| waiting.ticket == *ticket);
            self.refused.extend(refused.map(|waiting| waiting.change.clone()));
            self.waiting.retain(|waiting| waiting.ticket != *ticket);
        }
        self.heard(update, false);
    }

    pub fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// What has to stand in the file while the window is open: what the last window kept and nobody has answered yet.
    pub fn still_kept(&self) -> Value {
        written(self.left.iter().chain(self.waiting.iter().filter(|w| w.kept).map(|w| &w.change)))
    }

    /// What the next window has to send again. `None`: nothing is left, and nothing stands in the file.
    pub fn to_keep(&self) -> Option<Value> {
        let left = self.left.iter().chain(&self.refused).chain(self.waiting.iter().map(|waiting| &waiting.change));
        Some(written(left)).filter(|left| !left.is_null())
    }
}

/// Changes as they stand in the file, and `null` for none.
fn written<'a>(changes: impl Iterator<Item = &'a Change>) -> Value {
    let changes: Vec<Value> = changes
        .map(|change| match change {
            Change::Save { id, content, revision } => {
                json!({ "id": id, "save": Save { revision: *revision, content: content.clone() } })
            }
            Change::Remove { id, revision } => json!({ "id": id, "remove": revision }),
        })
        .collect();
    if changes.is_empty() { Value::Null } else { changes.into() }
}

/// The changes that [`written`] wrote down.
pub fn kept(value: &Value) -> Result<Vec<Change>, String> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let read = |change: &Value| {
        let id = change["id"].as_str()?.to_owned();
        if let Some(revision) = change["remove"].as_u64() {
            return Some(Change::Remove { id, revision });
        }
        let Save { revision, content } = serde_json::from_value(change["save"].clone()).ok()?;
        Some(Change::Save { id, content, revision })
    };
    let changes = value.as_array().and_then(|changes| changes.iter().map(read).collect());
    changes.ok_or_else(|| "What the last window couldn't save in the work tracker can't be read.".into())
}

/// The change in words, as the person knows it.
fn described(change: &Change) -> String {
    let content = match change {
        Change::Remove { id, .. } => {
            let kind = id.split('_').next().unwrap_or(id);
            let article = if kind.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
            return format!("the removal of {article} {kind}");
        }
        Change::Save { content, .. } => content,
    };
    let words = match content {
        Content::Project(it) => &it.name,
        Content::Issue(it) => &it.title,
        Content::Task(it) => &it.goal,
        Content::Event(it) => &it.text,
        Content::Duel(it) => &it.kind_of_work,
        Content::Report(it) => &it.now,
        Content::Reaction(it) => &it.emoji,
        Content::Reply(it) => &it.message,
        Content::Bookmark(it) => &it.note,
        Content::Reminder(it) => &it.note,
        Content::Edit(it) => it.text.as_ref().map_or("", |text| text),
        Content::Forward(it) => &it.text,
        Content::Post(it) => &it.text,
        Content::Rule(it) => &it.text,
    };
    let line = words.lines().next().unwrap_or_default();
    let mut short: String = line.chars().take(60).collect();
    if short.len() < words.len() {
        short.push('…');
    }
    if short.is_empty() { format!("the {}", content.kind()) } else { format!("the {} “{short}”", content.kind()) }
}
