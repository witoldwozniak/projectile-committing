use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{ModelChoice, Time, UsedUp};

/// One entry of a conversation. Entries stand in the order that the agent read or wrote them. Their ids mostly grow with
/// it, but a message that waited keeps the id from when it was written, so the place of an entry decides, not its id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    User(UserMessage),
    /// One step of the model. A run with tools has several in a row, and together they are one turn.
    Reply(Box<Reply>),
    /// Something happened that nobody said.
    Notice(Notice),
    Compaction(Compaction),
}

/// What was said to the agent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserMessage {
    pub id: String,
    /// `None` while it is on its way.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<Time>,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attachment>,
    #[serde(skip_serializing_if = "Author::is_unknown")]
    pub by: Author,
}

/// Who wrote a message that an agent got like one of the user's. It is good for showing that, never for deciding what is
/// allowed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    /// Nobody says so. It can still be the user, in another app of the harness.
    #[default]
    Unknown,
    /// A window of this app said so. An agent that may run commands can say it too (`opencode api`).
    User,
    /// The agent that started this thread, in this session.
    Parent(String),
    /// Another agent, in this session.
    Agent(String),
    /// A program with this name.
    Program(String),
}

impl Author {
    pub fn is_unknown(&self) -> bool {
        *self == Author::Unknown
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reply {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelChoice>,
    pub created: Time,
    /// `None` while it is being written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed: Option<Time>,
    pub parts: Vec<Part>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    /// The harness waits to try it again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry: Option<Retry>,
    /// The files it changed, as paths in the session's folder.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<Tokens>,
    pub cost: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Part {
    /// Markdown.
    Text {
        text: String,
    },
    /// What the model thought before it answered.
    Reasoning {
        text: String,
        started: Time,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        completed: Option<Time>,
    },
    Step(Box<Step>),
}

/// The use of a tool.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub id: String,
    /// The tool's name, such as `shell`, `read`, `edit` or `canvas_show`.
    pub tool: String,
    /// What it does, in a few words.
    pub title: String,
    pub state: StepState,
    /// What the agent gave the tool.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub input: Value,
    /// What came back. It can grow while the tool runs.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub output: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What the person answered to a question, or said when they refused it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// The session of the thread that it started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Change>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attachment>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// The agent is still writing what it gives the tool, or a person has to allow it.
    #[default]
    Waiting,
    Running,
    Done,
    Failed,
    /// Somebody stopped the agent while it ran.
    Stopped,
    /// The person refused it, which is no fault.
    Refused,
    /// The rules of the agent's role or of the settings deny it.
    Denied,
}

/// A file that a step changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub change: ChangeKind,
    pub added: u32,
    pub removed: u32,
    /// The change as a unified diff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    /// The path is a repository of its own inside of the project, which Git doesn't look into. `changed` is how many of its
    /// files changed since its last commit, or `None` when nobody knows. [`crate::Command::Within`] tells what changed.
    Repository {
        changed: Option<u32>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    /// The content as base64. `None` when only its name is here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

/// What can show an attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    Picture,
    Pdf,
    Text,
}

impl Attachment {
    pub fn is_picture(&self) -> bool {
        self.mime.starts_with("image/")
    }

    /// What is in it. `None`: its content isn't here, or isn't base64.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        let data = self.data.as_ref()?;
        let mut bytes = Vec::with_capacity(data.len() / 4 * 3);
        let (mut held, mut bits) = (0_u32, 0);
        for byte in data.bytes().take_while(|byte| *byte != b'=') {
            let six = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            (held, bits) = (held << 6 | u32::from(six), bits + 6);
            if bits >= 8 {
                bits -= 8;
                bytes.push((held >> bits) as u8);
                held &= (1 << bits) - 1;
            }
        }
        Some(bytes)
    }

    /// What shows it as [`crate::Item::Attached`], or why nothing can.
    pub fn shows(&self) -> Result<Shows, &'static str> {
        let mime = self.mime.split(';').next().unwrap_or_default().trim();
        let text = ["json", "xml", "yaml", "toml", "javascript", "sql"];
        // Such as `application/json`, `application/x-yaml` and `application/geo+json`.
        let is_text = |kind: &str| kind.rsplit(['+', '-']).next().is_some_and(|end| text.contains(&end));
        if self.data.is_none() {
            return Err("Only its name is known, not what is in it.");
        }
        match mime.split_once('/') {
            Some(("image", _)) => Ok(Shows::Picture),
            Some(("application", "pdf")) => Ok(Shows::Pdf),
            Some(("text", _)) => Ok(Shows::Text),
            Some(("application", kind)) if is_text(kind) => Ok(Shows::Text),
            _ => Err("Nothing here can show this kind of file."),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    /// The harness's own name for it, such as `provider.free-limit`.
    pub kind: String,
    pub message: String,
    /// It failed because a limit is used up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_up: Option<UsedUp>,
    /// Nothing went wrong: somebody stopped it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Retry {
    pub attempt: u32,
    pub at: Time,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub reasoning: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notice {
    pub id: String,
    /// In a sentence, such as "The model is Haiku now."
    pub text: String,
    /// The session that it is about, such as a Worker whose task failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// How the run before it ended. The entry closes a turn and has no text of its own then.
    pub ends_turn: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    /// It tells that something went wrong which ran beside the conversation, such as a thread or a command.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// This app says it to the user, so it isn't part of the agent's work.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub for_user: bool,
}

/// The harness replaced what was said so far with a summary, to make room.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Compaction {
    pub id: String,
    pub created: Time,
    pub state: StepState,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

/// How an agent says that it has nothing to say, such as after a reaction. The harness asks again when an answer is empty.
const QUIET: &str = "(quiet)";

impl Step {
    /// What the search looks through: what the step is about, what the agent gave the tool, and what came back. Of a long
    /// output only the end, as the view shows it too.
    pub fn searched(&self) -> String {
        /// In bytes. A conversation can have thousands of steps.
        const MOST: usize = 2000;
        fn words(value: &Value, into: &mut Vec<String>) {
            match value {
                Value::String(text) => into.push(end(text).to_owned()),
                Value::Array(all) => all.iter().for_each(|one| words(one, into)),
                Value::Object(all) => all.values().for_each(|one| words(one, into)),
                Value::Null | Value::Bool(_) | Value::Number(_) => {}
            }
        }
        fn end(text: &str) -> &str {
            let from = text.len().saturating_sub(MOST);
            let from = (from..=text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(text.len());
            text[from..].trim()
        }
        let mut all = vec![self.title.trim().to_owned()];
        words(&self.input, &mut all);
        all.push(end(&self.output).to_owned());
        all.extend(self.error.as_deref().map(|error| end(error).to_owned()));
        all.retain(|one| !one.is_empty());
        all.dedup();
        all.join("\n")
    }
}

impl Message {
    pub fn id(&self) -> &str {
        match self {
            Message::User(message) => &message.id,
            Message::Reply(reply) => &reply.id,
            Message::Notice(notice) => &notice.id,
            Message::Compaction(compaction) => &compaction.id,
        }
    }
}

impl Reply {
    /// Everything it says, without its thoughts and steps.
    pub fn text(&self) -> String {
        let texts = self.parts.iter().filter_map(|part| match part {
            Part::Text { text } => Some(text.as_str()),
            Part::Reasoning { .. } | Part::Step(_) => None,
        });
        texts.collect::<Vec<_>>().join("\n\n")
    }

    /// The texts that aren't empty, without the space around them.
    fn texts(&self) -> impl Iterator<Item = &str> {
        let texts = self.parts.iter().filter_map(|part| match part {
            Part::Text { text } => Some(text.trim()),
            Part::Reasoning { .. } | Part::Step(_) => None,
        });
        texts.filter(|text| !text.is_empty())
    }

    /// Whether the reply says only that the agent has nothing to say, or may turn out to while it is being written.
    pub fn is_quiet(&self) -> bool {
        let mut texts = self.texts();
        let (Some(only), None) = (texts.next(), texts.next()) else { return false };
        only == QUIET || self.completed.is_none() && QUIET.starts_with(only)
    }

    /// Whether it has words for whoever reads along.
    pub fn speaks(&self) -> bool {
        self.texts().next().is_some() && !self.is_quiet()
    }

    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        self.parts.iter().filter_map(|part| match part {
            Part::Step(step) => Some(&**step),
            Part::Text { .. } | Part::Reasoning { .. } => None,
        })
    }
}
