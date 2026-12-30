//! What the user changed in a table, to take it back and do it again. Each step is only the piece of the text that was
//! replaced, with what stands around it. So it goes back to its place also after an agent has changed other rows.

/// The most steps, and the most text in all of them.
const MOST: usize = 200;
const MOST_TEXT: usize = 32 << 20;
/// How much of the text on each side says where a piece belongs.
const AROUND: usize = 120;

struct Step {
    at: usize,
    before: String,
    old: String,
    new: String,
    after: String,
}

#[derive(Default)]
pub struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
}

impl Step {
    fn between(old: &str, new: &str) -> Step {
        let same = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
        // The same place in both, and never in the middle of a letter.
        let start = old.floor_char_boundary(same);
        let ends = old.as_bytes()[start..].iter().rev().zip(new.as_bytes()[start..].iter().rev());
        let mut end = ends.take_while(|(a, b)| a == b).count();
        while !old.is_char_boundary(old.len() - end) {
            end -= 1;
        }
        let (old_end, new_end) = (old.len() - end, new.len() - end);
        Step {
            at: start,
            before: old[old.floor_char_boundary(start.saturating_sub(AROUND))..start].to_owned(),
            old: old[start..old_end].to_owned(),
            new: new[start..new_end].to_owned(),
            after: old[old_end..old.floor_char_boundary((old_end + AROUND).min(old.len()))].to_owned(),
        }
    }

    /// `text` with `to` in the place of `from`. `None`: that place isn't there any more, or not only once.
    fn put(&mut self, text: &str, back: bool) -> Option<String> {
        let (from, to) = if back { (&self.new, &self.old) } else { (&self.old, &self.new) };
        let wanted = format!("{}{from}{}", self.before, self.after);
        let start = self.at.checked_sub(self.before.len());
        let there = start.filter(|start| text.get(*start..).is_some_and(|rest| rest.starts_with(&wanted)));
        let start = there.or_else(|| {
            let mut found = text.match_indices(&wanted).map(|(at, _)| at);
            found.next().filter(|_| found.next().is_none())
        })?;
        self.at = start + self.before.len();
        Some(format!("{}{to}{}", &text[..self.at], &text[self.at + from.len()..]))
    }

    fn size(&self) -> usize {
        self.old.len() + self.new.len()
    }
}

impl History {
    /// The user made `new` out of `old`.
    pub fn changed(&mut self, old: &str, new: &str) {
        if old == new {
            return;
        }
        self.undone.clear();
        self.done.push(Step::between(old, new));
        let mut text = 0;
        let kept = self.done.iter().rev().take(MOST);
        let kept = kept.take_while(|step| {
            text += step.size();
            text <= MOST_TEXT
        });
        let kept = kept.count();
        self.done.drain(..self.done.len() - kept);
    }

    /// The text after the last step was taken back, or done again. [`Self::went`] says that the file has it.
    pub fn travel(&mut self, text: &str, back: bool) -> Result<String, String> {
        let step = if back { self.done.last_mut() } else { self.undone.last_mut() };
        let step = step.ok_or(if back { "There is nothing to undo." } else { "There is nothing to redo." })?;
        let gone = "This place was changed by somebody else meanwhile, so it stays as it is now.";
        step.put(text, back).ok_or_else(|| gone.to_owned())
    }

    pub fn went(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.done, &mut self.undone) } else { (&mut self.undone, &mut self.done) };
        to.extend(from.pop());
    }

    /// How many steps can be taken back, and how many done again.
    pub fn steps(&self) -> (usize, usize) {
        (self.done.len(), self.undone.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_back_and_forth_in_any_text() {
        // Letters of several bytes, and changes at both ends and in between.
        let texts = ["", "a,ż\n", "b,ż\n", "b,ź\n", "b,ź\n😀,2\n", "😀,2\n", "😁,2\n", "😁,2\n\n", "x"];
        let mut history = History::default();
        for pair in texts.windows(2) {
            history.changed(pair[0], pair[1]);
        }
        for _ in 0..2 {
            for pair in texts.windows(2).rev() {
                assert_eq!(history.travel(pair[1], true).as_deref(), Ok(pair[0]));
                history.went(true);
            }
            assert!(history.travel("", true).is_err());
            for pair in texts.windows(2) {
                assert_eq!(history.travel(pair[0], false).as_deref(), Ok(pair[1]));
                history.went(false);
            }
        }
        assert_eq!(history.steps(), (texts.len() - 1, 0));
        history.travel("x", true).unwrap();
        history.went(true);
        history.changed("😁,2\n\n", "new");
        assert_eq!(history.steps(), (texts.len() - 1, 0), "a new change forgets what was undone");
    }

    #[test]
    fn what_others_wrote_stays() {
        let mut history = History::default();
        history.changed("a,1\nb,2\nc,3\n", "a,1\nc,3\n");
        // Rows were added above, which moves the place.
        let around = history.travel("a,1\nc,3\n", true).unwrap();
        assert_eq!(around, "a,1\nb,2\nc,3\n");
        assert_eq!(history.travel("new,0\na,1\nc,3\n", true).as_deref(), Ok("new,0\na,1\nb,2\nc,3\n"));
        // The place itself changed, or could be one of two.
        for text in ["a,1\nc,4\n", "a,1\nc,3\na,1\nc,3\n", ""] {
            assert!(history.travel(text, true).unwrap_err().contains("somebody else"), "{text}");
        }
        assert_eq!(history.steps(), (1, 0));
    }

    #[test]
    fn it_forgets_the_oldest() {
        let mut history = History::default();
        for number in 0..MOST + 5 {
            history.changed(&number.to_string(), &(number + 1).to_string());
        }
        assert_eq!(history.steps().0, MOST);
        let large = "x".repeat(MOST_TEXT / 2 + 1);
        history.changed("", &large);
        history.changed(&large, "");
        assert_eq!(history.steps().0, 1);
    }
}
