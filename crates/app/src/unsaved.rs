//! Changes for the tracker that have no answer yet. The window waits a moment for them when it closes, and what still
//! didn't get through is sent again by the next window. The tracker knows a change that it has made already.

use serde_json::{Value, json};
use types::Ticket;
use types::tracker::{Change, Save, Update};

#[derive(Default)]
pub struct Unsaved {
    waiting: Vec<(Ticket, Change)>,
    /// What was refused while the window closed.
    refused: Vec<Change>,
}

impl Unsaved {
    pub fn sent(&mut self, ticket: Ticket, change: Change) {
        self.waiting.push((ticket, change));
    }

    /// Forgets a change that was answered.
    pub fn heard(&mut self, update: &Update) {
        if let Update::Done(about) | Update::Refused { ticket: about, .. } = update {
            self.waiting.retain(|(ticket, _)| ticket != about);
        }
    }

    /// The same while the window closes. Nobody would read why one was refused, so the next window sends it again and says
    /// it.
    pub fn heard_at_the_end(&mut self, update: &Update) {
        if let Update::Refused { ticket: about, .. } = update {
            self.refused
                .extend(self.waiting.iter().filter(|(ticket, _)| ticket == about).map(|(_, change)| change.clone()));
        }
        self.heard(update);
    }

    pub fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// What the next window has to send again, in the order it was sent. `None`: all is saved.
    pub fn to_keep(&self) -> Option<Value> {
        let left: Vec<&Change> = self.refused.iter().chain(self.waiting.iter().map(|(_, change)| change)).collect();
        let changes = left.iter().map(|change| match change {
            Change::Save { id, content, revision } => {
                json!({ "id": id, "save": Save { revision: *revision, content: content.clone() } })
            }
            Change::Remove { id } => json!({ "id": id }),
        });
        (!left.is_empty()).then(|| changes.collect())
    }
}

/// The changes that [`Unsaved::to_keep`] wrote down.
pub fn kept(value: &Value) -> Result<Vec<Change>, String> {
    let read = |change: &Value| {
        let id = change["id"].as_str()?.to_owned();
        match change.get("save") {
            None => Some(Change::Remove { id }),
            Some(save) => {
                let Save { revision, content } = serde_json::from_value(save.clone()).ok()?;
                Some(Change::Save { id, content, revision })
            }
        }
    };
    let changes = value.as_array().and_then(|changes| changes.iter().map(read).collect());
    changes.ok_or_else(|| "What the last window couldn't save in the work tracker can't be read.".into())
}
