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
    Web { address: String },
    /// A terminal in the session's folder. Each name is one of its own.
    Terminal { name: String },
    /// The chat of another session.
    Chat { session: String },
}
