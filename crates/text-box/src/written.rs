//! What is in a text box: Markdown with chips in it, and files.

use rune::{Mark, MarkRange, TextEdit};
use serde::{Deserialize, Serialize};
use types::{Attachment, ModelChoice};

/// It can be put aside, sent, and brought back as it was.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Written {
    /// With the labels of the chips in it.
    pub text: String,
    /// Where the chips are in the text, in bytes, and what each of them is.
    pub chips: Vec<(usize, usize, Chip)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attachment>,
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
            Chip::Thread(session) => format!("thread:{session}"),
            Chip::Model(model) => format!("model:{}/{}", model.provider, model.id),
            Chip::Shortcut(id) => format!("shortcut:{id}"),
        }
    }

    /// `None` for a chip that came in with pasted text and isn't one of ours.
    pub fn read(id: &str) -> Option<Chip> {
        let (kind, what) = id.split_once(':')?;
        match kind {
            "file" => Some(Chip::File(what.to_owned())),
            "thread" => Some(Chip::Thread(what.to_owned())),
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
            Chip::Thread(session) => format!("{label} (session {session})"),
            Chip::Model(model) => format!("{} ({}/{})", label.trim_start_matches('@'), model.provider, model.id),
            Chip::Shortcut(_) => label.to_owned(),
        }
    }
}

impl Written {
    pub fn plain(text: &str) -> Written {
        Written { text: text.to_owned(), ..Written::default() }
    }

    pub fn of(edit: &TextEdit, files: &[Attachment]) -> Written {
        let chips = edit.pills().filter_map(|(at, id)| Some((at.start, at.end, Chip::read(id)?))).collect();
        Written { text: edit.text.clone(), chips, files: files.to_vec() }
    }

    /// A text area with it, and the caret at the end.
    pub fn edit(&self) -> TextEdit {
        let mut edit = TextEdit::new(self.text.clone());
        let mark = |(start, end, chip): &(usize, usize, Chip)| MarkRange {
            start: *start,
            end: *end,
            mark: Mark::Pill(chip.id()),
        };
        edit.set_marks(self.chips.iter().map(mark).collect());
        edit.set_caret(self.text.len());
        edit
    }

    /// Without the empty space around it.
    pub fn trimmed(self) -> Written {
        let start = self.text.len() - self.text.trim_start().len();
        let mut written = self.split_at(start).1;
        written.text.truncate(written.text.trim_end().len());
        written
    }

    /// What stands before the byte `at`, with the files, and what stands behind it.
    pub(crate) fn split_at(self, at: usize) -> (Written, Written) {
        let (before, behind) = self.text.split_at(at);
        let (first, second): (Vec<_>, Vec<_>) = self.chips.into_iter().partition(|(_, end, _)| *end <= at);
        let second = second.into_iter().map(|(start, end, chip)| (start.saturating_sub(at), end - at, chip)).collect();
        let files = if at == 0 { (Vec::new(), self.files) } else { (self.files, Vec::new()) };
        (
            Written { text: before.to_owned(), chips: first, files: files.0 },
            Written { text: behind.to_owned(), chips: second, files: files.1 },
        )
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
}

/// One after another, with an empty line between them.
pub(crate) fn join(all: impl IntoIterator<Item = Written>) -> Written {
    all.into_iter().fold(Written::default(), |mut whole, next| {
        whole.files.extend(next.files);
        if next.text.trim().is_empty() {
            return whole;
        }
        let next_text = if whole.text.is_empty() {
            next.text.as_str()
        } else {
            whole.text.push_str("\n\n");
            next.text.trim_start_matches('\n')
        };
        let (at, cut) = (whole.text.len(), next.text.len() - next_text.len());
        whole.text.push_str(next_text);
        whole.chips.extend(next.chips.into_iter().map(|(start, end, chip)| (start + at - cut, end + at - cut, chip)));
        whole
    })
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
    fn the_agent_reads_what_each_chip_stands_for() {
        let (shortcut, words) = full().words();
        assert_eq!(shortcut.as_deref(), Some("command:review"));
        let wanted = "and @docs/żółty przewodnik.md and #first-room (session ses_first_room) and \
                      Large (garden/tools/large) and";
        assert_eq!(words, wanted);
    }

    #[test]
    fn chips_stay_in_place_when_texts_are_joined_and_cut() {
        let both = join([Written::plain("ą first"), full(), Written::plain(" "), full()]);
        let label = |(start, end, _): &(usize, usize, Chip)| both.text[*start..*end].to_owned();
        let labels: Vec<String> = both.chips.iter().map(label).collect();
        assert_eq!(labels[..4], ["/review", "@żółty przewodnik.md", "#first-room", "@Large"]);
        assert_eq!(labels[..4], labels[4..]);
        let at = both.text.find("/review").unwrap();
        assert_eq!(both.split_at(at).1.words().0.as_deref(), Some("command:review"));
    }
}
