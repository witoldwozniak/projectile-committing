use serde::{Deserialize, Serialize};

use crate::{ModelChoice, Time};

/// One agent at work on one thing: a conversation that a person started, or a thread that another session started.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub id: String,
    /// The session that started it. `None` for a conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The [`Project::id`](crate::Project::id) it belongs to, when the harness knows one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub title: String,
    /// The folder it works in, which can be a worktree of the project.
    pub directory: String,
    /// The agent (or role) that answers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelChoice>,
    /// In US dollars. A subscription shows as 0.
    pub cost: f64,
    pub created: Time,
    /// When the last run ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle: Option<Time>,
    /// Up to when a person has read it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewed: Option<Time>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<Time>,
    /// How the last run ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    /// The message it went back to. That one and all after it are hidden until the next message is sent or the step back
    /// is undone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rewound_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Succeeded,
    Failed,
    /// A person stopped it.
    Stopped,
}

impl Session {
    /// When something last happened in it.
    pub fn active(&self) -> Time {
        self.idle.unwrap_or(self.created)
    }

    /// Whether a run ended since a person last looked.
    pub fn unread(&self) -> bool {
        self.idle.is_some_and(|idle| self.viewed.is_none_or(|viewed| idle > viewed))
    }
}
