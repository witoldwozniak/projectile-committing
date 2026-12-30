use serde::{Deserialize, Serialize};

use crate::agents::PermissionMode;
use crate::{ModelChoice, Time, UsedUp};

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
    #[serde(skip_serializing_if = "Checkout::is_own")]
    pub checkout: Checkout,
    /// The agent (or role) that answers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelChoice>,
    /// `None`: it follows the harness's own settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PermissionMode>,
    /// In US dollars. A subscription shows as 0.
    pub cost: f64,
    pub created: Time,
    /// When the last run began, which may still go on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub began: Option<Time>,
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
    /// It stands still in the middle of its work.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub halted: Option<Halted>,
    /// Its run waits because the service with its model can't be reached. It goes on by itself when that is back.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_network: bool,
    /// The message it went back to. That one and all after it are hidden until the next message is sent or the step back
    /// is undone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rewound_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<String>,
}

/// The checkout that the folder of a session is in. Clones of one repository are one project for the harness, and the user
/// works in each on its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Checkout {
    /// The one in the project's own folder.
    #[default]
    Own,
    /// Another one, by its main folder.
    In(String),
    /// The harness hasn't said it yet, or couldn't. An agent may work somewhere else than the user thinks.
    Unknown,
}

impl Checkout {
    fn is_own(&self) -> bool {
        *self == Checkout::Own
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Succeeded,
    Failed,
    /// A person stopped it.
    Stopped,
}

/// Why a session stands still in the middle of its work, until [`crate::Command::GoOn`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Halted {
    pub why: Halt,
    /// The user chose to wait: it goes on by itself then. Otherwise it waits for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Time>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Halt {
    /// The harness or the computer stopped.
    Restart,
    UsedUp(UsedUp),
}

/// The role that runs a project.
pub const COORDINATOR: &str = "coordinator";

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
