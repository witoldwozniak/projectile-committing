use serde::{Deserialize, Serialize};

use crate::agents::Since;

/// Something that the display can show. The user opens it, and so does an agent with a tool of the display's plugin
/// (format/README.md).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    /// A file of the session's folder. What shows it follows from its name: code, a document, a table, a picture, a PDF
    /// or one of the editors.
    File {
        path: String,
        /// The first and the last line to look at.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lines: Option<(u32, u32)>,
    },
    /// The files of a folder. An empty path is the session's own.
    Folder { path: String },
    /// What changed in the session's folder.
    Changes { since: Since },
    /// A web page.
    Web {
        address: String,
        #[serde(default, skip_serializing_if = "Profile::is_agents")]
        profile: Profile,
    },
    /// A terminal in the session's folder, by its [`crate::agents::Terminal::name`].
    Terminal {
        name: String,
        /// The harness's own name for it, which no other one can take. An agent doesn't know it, and neither does somebody who
        /// just started it: the window finds it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// The chat of another session.
    Chat { session: String },
    /// The results of a duel side by side, by the id of its record. Only the user opens it.
    Duel { duel: String },
    /// The change that this request would make to a file.
    Asked { request: String, path: String },
    /// A file that came with a message, or out of a step of it, such as a picture. Only the user opens it.
    // The first windows that had it called it a picture, and a canvas can still hold one of theirs.
    #[serde(alias = "picture")]
    Attached {
        session: String,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<String>,
        /// Which of its files, from 0.
        at: usize,
    },
}

/// Whose sign-ins a web page gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    /// Every page that an agent opens is in this one, whatever the agent asks for.
    #[default]
    Agents,
    /// For what the user opens, a link that an agent wrote included.
    User,
}

impl Profile {
    fn is_agents(&self) -> bool {
        *self == Profile::Agents
    }
}
