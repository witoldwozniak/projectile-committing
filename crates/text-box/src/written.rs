//! What is in a text box: Markdown with chips in it, and files.

use rune::TextEdit;
use serde::{Deserialize, Serialize};
use types::{Attachment, ModelChoice};

/// It can be put aside, sent, and brought back as it was.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, from = "Read")]
pub struct Written {
    /// With the labels of the chips in it.
    pub text: String,
    /// Where the chips are in the text, in bytes, and what each of them is.
    pub chips: Vec<(usize, usize, Chip)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attached>,
}

/// The same as it stands in a file, where anything can be.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Read {
    text: String,
    chips: Vec<(usize, usize, Chip)>,
    files: Vec<Attached>,
}

impl From<Read> for Written {
    /// Chips that don't fit the text are let go of. Their words stay.
    fn from(Read { text, mut chips, files }: Read) -> Written {
        let mut from = 0;
        chips.sort_by_key(|(start, ..)| *start);
        chips.retain(|(start, end, _)| {
            let fits = from <= *start && start < end && text.get(*start..*end).is_some();
            from = if fits { *end } else { from };
            fits
        });
        Written { text, chips, files }
    }
}

/// A file that goes out with a message.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Attached {
    #[serde(flatten)]
    pub file: Attachment,
    /// Where it is on this computer, when it was read from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Stored::is_nowhere")]
    pub(crate) stored: Stored,
}

/// The file of its own that the window keeps the content in, by its name (`keep.rs`). Two files are the same wherever their
/// content is.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Stored(pub Option<String>);

impl Stored {
    fn is_nowhere(&self) -> bool {
        self.0.is_none()
    }
}

impl PartialEq for Stored {
    fn eq(&self, _: &Stored) -> bool {
        true
    }
}

impl Attached {
    /// Whether its content is in a file that couldn't be read so far.
    pub(crate) fn is_unread(&self) -> bool {
        self.file.data.is_none() && self.stored.0.is_some()
    }
}

impl From<Attachment> for Attached {
    fn from(file: Attachment) -> Attached {
        Attached { file, path: None, stored: Stored::default() }
    }
}

impl std::ops::Deref for Attached {
    type Target = Attachment;
    fn deref(&self) -> &Attachment {
        &self.file
    }
}

/// Something named in a message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Chip {
    /// A file, by its path in the session's folder.
    File(String),
    /// A conversation or a thread, by its id.
    Thread(String),
    Model(ModelChoice),
    /// A command or a skill of the harness, by [`types::Shortcut::id`].
    Shortcut(String),
}

impl Chip {
    /// The text area knows a chip by one string.
    pub fn id(&self) -> String {
        match self {
            Chip::File(path) => format!("file:{path}"),
            Chip::Thread(session) => types::naming::chip(session),
            Chip::Model(model) => format!("model:{}/{}", model.provider, model.id),
            Chip::Shortcut(id) => format!("shortcut:{id}"),
        }
    }

    /// `None` for a chip that came in with pasted text and isn't one of ours.
    pub fn read(id: &str) -> Option<Chip> {
        if let Some(session) = types::naming::of_chip(id) {
            return Some(Chip::Thread(session.to_owned()));
        }
        let (kind, what) = id.split_once(':')?;
        match kind {
            "file" => Some(Chip::File(what.to_owned())),
            "model" => {
                // A model's own id can have a slash in it.
                let (provider, id) = what.split_once('/')?;
                Some(Chip::Model(ModelChoice { provider: provider.to_owned(), id: id.to_owned(), effort: None }))
            }
            "shortcut" => Some(Chip::Shortcut(what.to_owned())),
            _ => None,
        }
    }

    /// What the agent reads in its place: the label alone wouldn't tell it which file, thread or model is meant.
    fn words(&self, label: &str) -> String {
        match self {
            Chip::File(path) => format!("@{path}"),
            Chip::Thread(session) => types::naming::name(label, session),
            Chip::Model(model) => format!("{} ({}/{})", label.trim_start_matches('@'), model.provider, model.id),
            Chip::Shortcut(_) => label.to_owned(),
        }
    }
}

impl Written {
    pub fn plain(text: &str) -> Written {
        Written { text: text.to_owned(), ..Written::default() }
    }

    /// The words of a message that went out: the threads that it names are chips again.
    pub fn sent(text: &str) -> Written {
        let mut written = Written::default();
        let mut at = 0;
        for thread in types::naming::named(text) {
            written.text.push_str(&text[at..thread.start]);
            let start = written.text.len();
            written.text.push_str(&text[thread.start..thread.name_ends]);
            written.chips.push((start, written.text.len(), Chip::Thread(thread.session.to_owned())));
            at = thread.end;
        }
        written.text.push_str(&text[at..]);
        written
    }

    pub fn of(edit: &TextEdit, files: &[Attached]) -> Written {
        let chips = edit.pills().filter_map(|(at, id)| Some((at.start, at.end, Chip::read(id)?))).collect();
        Written { text: edit.text.clone(), chips, files: files.to_vec() }
    }

    /// Whether nobody wrote anything.
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.files.is_empty()
    }

    /// A text area with it, and the caret at the end.
    pub fn edit(&self) -> TextEdit {
        let mut edit = TextEdit::new("");
        self.write_into(&mut edit);
        // It starts like this, so there is nothing to undo.
        let marks = edit.marks().to_vec();
        let mut edit = TextEdit::new(edit.text.clone());
        edit.set_marks(marks);
        edit.set_caret(edit.text.len());
        edit
    }

    /// Writes it at the caret of `edit`, which stands behind it then.
    pub(crate) fn write_into(&self, edit: &mut TextEdit) {
        let mut at = 0;
        for (start, end, chip) in &self.chips {
            edit.insert(&self.text[at..*start]);
            edit.insert_pill(chip.id(), &self.text[*start..*end]);
            at = *end;
        }
        edit.insert(&self.text[at..]);
    }

    /// Without the empty space around it.
    pub fn trimmed(self) -> Written {
        let start = self.text.len() - self.text.trim_start().len();
        let mut written = self.split_at(start).1;
        written.text.truncate(written.text.trim_end().len());
        written
    }

    /// What stands before the byte `at`, and what stands behind it, with the files.
    pub(crate) fn split_at(self, at: usize) -> (Written, Written) {
        let (before, behind) = self.text.split_at(at);
        let (first, second): (Vec<_>, Vec<_>) = self.chips.into_iter().partition(|(_, end, _)| *end <= at);
        let second = second.into_iter().map(|(start, end, chip)| (start.saturating_sub(at), end - at, chip)).collect();
        let before = Written { text: before.to_owned(), chips: first, files: Vec::new() };
        (before, Written { text: behind.to_owned(), chips: second, files: self.files })
    }

    /// The command or skill to run, when it starts with one, and the words for the agent.
    pub fn words(&self) -> (Option<String>, String) {
        let (mut words, mut at, mut shortcut) = (String::new(), 0, None);
        for (start, end, chip) in &self.chips {
            match chip {
                Chip::Shortcut(id) if *start == 0 => shortcut = Some(id.clone()),
                _ => {
                    words.push_str(&self.text[at..*start]);
                    words.push_str(&chip.words(&self.text[*start..*end]));
                }
            }
            at = *end;
        }
        words.push_str(&self.text[at..]);
        (shortcut, words.trim().to_owned())
    }

    /// The same message after its words for the agent became `words`. When they changed, only the command in front of them
    /// and the files are still where they were.
    pub(crate) fn reworded(self, words: &str) -> Written {
        if self.words().1 == words.trim() {
            return self;
        }
        let command = self.chips.into_iter().find(|(start, _, chip)| *start == 0 && matches!(chip, Chip::Shortcut(_)));
        let text = match &command {
            Some((_, end, _)) => format!("{} {words}", &self.text[..*end]),
            None => words.to_owned(),
        };
        Written { text, chips: command.into_iter().collect(), files: self.files }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chips() -> Vec<Chip> {
        let model = ModelChoice { provider: "garden".into(), id: "tools/large".into(), effort: None };
        vec![
            Chip::Shortcut("command:review".into()),
            Chip::File("docs/żółty przewodnik.md".into()),
            Chip::Thread("ses_first_room".into()),
            Chip::Model(model),
        ]
    }

    fn full() -> Written {
        let mut edit = TextEdit::new("");
        for (chip, label) in chips().iter().zip(["/review", "@żółty przewodnik.md", "#first-room", "@Large"]) {
            edit.insert_pill(chip.id(), label);
            edit.insert(" and ");
        }
        Written::of(&edit, &[])
    }

    #[test]
    fn it_is_the_same_after_it_was_kept_and_brought_back() {
        let written = full();
        assert_eq!(written.chips.len(), 4);
        assert_eq!(Written::of(&written.edit(), &[]), written);
        let kept = serde_json::to_value(&written).unwrap();
        assert_eq!(serde_json::from_value::<Written>(kept).unwrap(), written);
    }

    #[test]
    fn chips_that_do_not_fit_are_let_go_of_and_the_words_stay() {
        let chip = |start, end| (start, end, Chip::File("docs/guide.md".into()));
        for (chips, left) in [
            (vec![chip(0, 99)], vec![]),
            (vec![chip(1, 2)], vec![]),
            (vec![chip(5, 3)], vec![]),
            (vec![chip(2, 2)], vec![]),
            (vec![chip(6, 99), chip(0, 2), chip(0, 4), chip(2, 4)], vec![chip(0, 2), chip(2, 4)]),
        ] {
            let kept = serde_json::to_string(&Written { text: "żółw".into(), chips, files: Vec::new() }).unwrap();
            let read: Written = serde_json::from_str(&kept).unwrap();
            assert_eq!((read.text.as_str(), &read.chips), ("żółw", &left));
            assert_eq!(read.edit().text, "żółw");
        }
    }

    #[test]
    fn the_agent_reads_what_each_chip_stands_for() {
        let (shortcut, words) = full().words();
        assert_eq!(shortcut.as_deref(), Some("command:review"));
        let wanted = "and @docs/żółty przewodnik.md and #first-room (session ses_first_room) and \
                      Large (garden/tools/large) and";
        assert_eq!(words, wanted);
    }

    #[test]
    fn new_words_keep_the_command_and_the_files() {
        let files = vec![Attached::from(Attachment { name: "lamp.png".into(), ..Attachment::default() })];
        let written = Written { files: files.clone(), ..full() };
        assert_eq!(written.clone().reworded(&written.words().1), written);
        let new = written.reworded("the lamp");
        assert_eq!((new.text.as_str(), &new.files), ("/review the lamp", &files));
        assert_eq!(new.words(), (Some("command:review".into()), "the lamp".into()));
        assert_eq!(Written::plain("a").reworded("b"), Written::plain("b"));
    }

    #[test]
    fn chips_stay_in_place_when_a_text_is_cut() {
        let written = full();
        let at = written.text.find("@żółty").unwrap();
        let (before, behind) = written.clone().split_at(at);
        assert_eq!((before.chips.len(), before.words().1.as_str()), (1, "and"));
        assert!(behind.words().1.starts_with("@docs/żółty przewodnik.md and"));
        let spaced = Written { text: format!(" \n{}", written.text), ..Written::default() };
        let chips = written.chips.iter().map(|(start, end, chip)| (start + 2, end + 2, chip.clone())).collect();
        let files = vec![Attached::from(Attachment { name: "lamp.png".into(), ..Attachment::default() })];
        let trimmed = Written { chips, files: files.clone(), ..spaced }.trimmed();
        assert_eq!((trimmed.words(), trimmed.files), (written.words(), files));
    }
}
