//! Comments on lines of a file or of a change. Each goes into the text box, which sends all of them as one message.

use host::Insert;
use look::{Look, size, space, text};
use rune::{El, TextEdit, Tx, row};
use rune_kit::TextArea;
use serde::{Deserialize, Serialize};

use crate::DisplayHost;

/// A comment that the user writes.
pub struct Writing {
    pub session: String,
    /// The folder of the session.
    pub directory: Option<String>,
    pub path: String,
    pub lines: (u32, u32),
    pub words: TextEdit,
}

impl Writing {
    /// As it goes into the text box. `None` for one without words.
    fn insert(self) -> Option<Insert> {
        let Writing { path, lines, words, .. } = self;
        let text = words.text.trim().to_owned();
        (!text.is_empty()).then_some(Insert::Comment { path, lines, text })
    }
}

/// The same, to keep it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Words {
    session: String,
    /// An older version kept none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    directory: Option<String>,
    path: String,
    lines: (u32, u32),
    text: String,
}

impl Words {
    pub fn path(&self) -> &str {
        &self.path
    }
}

/// The comments that aren't in a message yet. Each session shows its first one. There are more when several windows left
/// some.
#[derive(Default)]
pub struct Comments(Vec<Writing>);

impl Comments {
    pub fn of(&self, session: &str) -> Option<&Writing> {
        self.0.iter().find(|comment| comment.session == session)
    }

    fn of_mut(&mut self, session: &str) -> Option<&mut Writing> {
        self.0.iter_mut().find(|comment| comment.session == session)
    }

    /// Takes the one out that `session` shows.
    pub fn take(&mut self, session: &str) -> Option<Writing> {
        let at = self.0.iter().position(|comment| comment.session == session)?;
        Some(self.0.remove(at))
    }

    /// `session` was deleted. Returns what the user wrote there, for the text box.
    pub fn forget(&mut self, session: &str) -> Vec<Insert> {
        let gone = self.0.extract_if(.., |comment| comment.session == session);
        gone.filter_map(Writing::insert).collect()
    }

    /// The sessions with something written in them, each with its folder.
    pub fn sessions(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        let with_words = self.0.iter().filter(|comment| !comment.words.text.trim().is_empty());
        with_words.map(|comment| (&*comment.session, comment.directory.as_deref()))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Those that have words, for the next window.
    pub fn to_keep(&self) -> Vec<Words> {
        let with_words = self.0.iter().filter(|comment| !comment.words.text.trim().is_empty());
        let words = with_words.map(|comment| Words {
            session: comment.session.clone(),
            directory: comment.directory.clone(),
            path: comment.path.clone(),
            lines: comment.lines,
            text: comment.words.text.to_string(),
        });
        words.collect()
    }

    /// Takes in what an earlier window kept. Returns the files of those that weren't here yet.
    pub fn restore(&mut self, left: Vec<Words>) -> Vec<String> {
        let known = self.to_keep();
        let new: Vec<Words> = left.into_iter().filter(|words| !known.contains(words)).collect();
        let paths = new.iter().map(|words| words.path.clone()).collect();
        self.0.extend(new.into_iter().map(|Words { session, directory, path, lines, text }| Writing {
            session,
            directory,
            path,
            lines,
            words: TextEdit::new(&text),
        }));
        paths
    }
}

/// Begins a comment on `lines`. One that is there already moves with its words.
pub fn begin<H: DisplayHost>(s: &mut H, session: &str, path: &str, lines: (u32, u32), tx: &mut Tx) {
    let lines = (lines.0.min(lines.1), lines.0.max(lines.1));
    let directory = s.directory(session);
    let comments = &mut s.display_mut().comments;
    let words = comments.take(session).map_or_else(TextEdit::default, |before| before.words);
    comments.0.insert(0, Writing { session: session.to_owned(), directory, path: path.to_owned(), lines, words });
    tx.focus_next_in("comment-words", false);
}

/// Puts the comment into the text box of its session.
fn add<H: DisplayHost>(s: &mut H, session: &str, tx: &mut Tx) {
    if let Some(comment) = s.display_mut().comments.take(session).and_then(Writing::insert) {
        s.insert(session, comment, tx);
    }
}

/// Where the user writes the comment on something in `path`, when there is one.
pub fn bar<H: DisplayHost>(s: &H, session: &str, path: Option<&str>) -> Option<El> {
    let look: &Look = s.look();
    let comment = s.display().comments.of(session).filter(|comment| path.is_none_or(|path| path == comment.path))?;
    let (edits, submits, escapes, leaves, adds) =
        (session.to_owned(), session.to_owned(), session.to_owned(), session.to_owned(), session.to_owned());
    let (first, last) = comment.lines;
    let name = comment.path.rsplit('/').next().unwrap_or(&comment.path);
    let about =
        if first == last { format!("{name}, line {first}") } else { format!("{name}, lines {first} to {last}") };
    let words = TextArea::new(&comment.words)
        .label("Comment")
        .rows(2)
        .placeholder("Comment for the agent")
        .on_edit_opt(move |s: &mut H| s.display_mut().comments.of_mut(&edits).map(|comment| &mut comment.words))
        .on_submit(move |s: &mut H, tx: &mut Tx| add(s, &submits, tx))
        .build(&look.kit())
        .key("comment-words")
        .w_full();
    let button = look::button(look, "comment-add", "Add to message").fill(look.accent);
    let buttons = row()
        .w_full()
        .items_center()
        .gap(space::S)
        .child(rune::text(about).font(text::SMALL).color(look.muted).truncate().grow(1.0).min_w(0.0))
        .child(
            look::button(look, "comment-leave", "Cancel")
                .on_press(move |s: &mut H, _: &mut Tx| _ = s.display_mut().comments.take(&leaves)),
        )
        .child(button.on_press(move |s: &mut H, tx: &mut Tx| add(s, &adds, tx)));
    let bar = rune::col().w_full().shrink_by(0.0).padding(space::S).gap(space::S).fill(look.side);
    let bar = bar.border(size::LINE, look.line).child(buttons).child(words);
    Some(bar.key("comment").on_escape(move |s: &mut H, _: &mut Tx| _ = s.display_mut().comments.take(&escapes)))
}
