//! What the user changed in a table, to take it back and do it again. Each step is only the piece of the text that was
//! replaced. When somebody else changes the text elsewhere, the steps move along with their places. Rows can look the
//! same, so nothing is ever searched for: a step whose place isn't certain any more is refused.

/// The most steps, and the most text in all of them.
const MOST: usize = 200;
const MOST_TEXT: usize = 32 << 20;

struct Step {
    /// Where the piece is, in the text that the step is about to change. `None`: nobody can say for certain.
    at: Option<usize>,
    old: String,
    new: String,
}

#[derive(Default)]
pub struct History {
    /// The last one is the next to be taken back or done again.
    done: Vec<Step>,
    undone: Vec<Step>,
    /// The text that both start from.
    known: String,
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
        let piece = |text: &str| text[start..text.len() - end].to_owned();
        Step { at: Some(start), old: piece(old), new: piece(new) }
    }

    /// What it takes away and what it puts there.
    fn pieces(&self, back: bool) -> (&str, &str) {
        if back { (&self.new, &self.old) } else { (&self.old, &self.new) }
    }

    fn size(&self) -> usize {
        self.old.len() + self.new.len()
    }
}

/// Everything that somebody may have changed in `old` to get `new`, from the first byte to the last. Between rows that look
/// the same it can't be said where one was added or taken away, so all of them count.
fn touched(old: &[u8], new: &[u8]) -> (usize, usize) {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
    let shorter = old.len().min(new.len());
    (start.min(shorter - end), (old.len() - end).max(start + old.len() - shorter))
}

impl History {
    /// The text is `now`. When that isn't from here, somebody else has changed it. Call this often: of several changes at
    /// once only the ends are known.
    pub fn look(&mut self, now: &str) {
        if self.known == now {
            return;
        }
        let touched = touched(self.known.as_bytes(), now.as_bytes());
        for (steps, back) in [(&mut self.done, true), (&mut self.undone, false)] {
            // Each step is about the text that the one after it leaves.
            let mut touched = Some(touched);
            for step in steps.iter_mut().rev() {
                let (from, to) = step.pieces(back);
                let (gone, comes) = (from.len(), to.len());
                step.at = match (step.at, touched) {
                    (Some(at), Some((start, end))) if at + gone <= start => {
                        touched = Some((start - gone + comes, end - gone + comes));
                        Some(at)
                    }
                    (Some(at), Some((_, end))) if at >= end => Some(at + now.len() - self.known.len()),
                    _ => {
                        touched = None;
                        None
                    }
                };
            }
        }
        now.clone_into(&mut self.known);
    }

    /// The user made `new` out of `old`.
    pub fn changed(&mut self, old: &str, new: &str) {
        self.look(old);
        if old == new {
            return;
        }
        new.clone_into(&mut self.known);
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
        self.look(text);
        let step = if back { self.done.last() } else { self.undone.last() };
        let step = step.ok_or(if back { "There is nothing to undo." } else { "There is nothing to redo." })?;
        let gone =
            "Somebody else has changed this place meanwhile, or rows that look the same, so it stays as it is now.";
        let at = step.at.ok_or(gone)?;
        let (from, to) = step.pieces(back);
        let rest = text[at..].strip_prefix(from).expect("the step moved along with its place");
        Ok(format!("{}{to}{rest}", &text[..at]))
    }

    /// The file has `new`, which [`Self::travel`] gave.
    pub fn went(&mut self, back: bool, new: &str) {
        let (from, to) = if back { (&mut self.done, &mut self.undone) } else { (&mut self.undone, &mut self.done) };
        to.extend(from.pop());
        new.clone_into(&mut self.known);
    }

    /// How many steps can be taken back, and how many done again.
    pub fn steps(&self) -> (usize, usize) {
        (self.done.len(), self.undone.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn travels(history: &mut History, from: &str, back: bool, to: &str) {
        assert_eq!(history.travel(from, back).as_deref(), Ok(to));
        history.went(back, to);
    }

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
                travels(&mut history, pair[1], true, pair[0]);
            }
            assert!(history.travel("", true).unwrap_err().contains("nothing to undo"));
            for pair in texts.windows(2) {
                travels(&mut history, pair[0], false, pair[1]);
            }
        }
        assert_eq!(history.steps(), (texts.len() - 1, 0));
        travels(&mut history, "x", true, "😁,2\n\n");
        history.changed("😁,2\n\n", "new");
        assert_eq!(history.steps(), (texts.len() - 1, 0), "a new change forgets what was undone");
    }

    #[test]
    fn what_others_wrote_stays() {
        let history = || {
            let mut history = History::default();
            history.changed("a,1\nb,2\nc,3\n", "a,1\nc,3\n");
            history
        };
        for (theirs, wanted) in [
            ("new,0\na,1\nc,3\n", "new,0\na,1\nb,2\nc,3\n"),
            ("a,1\nc,3\nd,4\n", "a,1\nb,2\nc,3\nd,4\n"),
            ("a,1\nd,4\n", "a,1\nb,2\nd,4\n"),
        ] {
            assert_eq!(history().travel(theirs, true).as_deref(), Ok(wanted));
        }
        // The text on both sides of it changed at once, so the place may have, too.
        for text in ["new,0\na,1\nc,3\nd,4\n", ""] {
            assert!(history().travel(text, true).unwrap_err().contains("omebody else"), "{text}");
        }
        // One after the other is known.
        let mut history = history();
        history.look("new,0\na,1\nc,3\n");
        assert_eq!(history.travel("new,0\na,1\nc,3\nd,4\n", true).as_deref(), Ok("new,0\na,1\nb,2\nc,3\nd,4\n"));
    }

    /// Rows of two values, which often look the same. Each has a number here that the text doesn't show, so it is known what
    /// should come out.
    #[test]
    fn a_step_is_right_or_refused_in_any_order() {
        let (mut right, mut refused) = (0, 0);
        for run in 0..4000_u64 {
            let mut seed = run;
            let mut next = |below: usize| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (seed >> 33) as usize % below
            };
            let text =
                |rows: &[(usize, usize)]| rows.iter().map(|(_, value)| format!("x,{value}\n")).collect::<String>();
            let mut rows: Vec<(usize, usize)> = (0..8).map(|id| (id, next(3))).collect();
            let mut history = History::default();
            // The row of each step, and its two values.
            let (mut done, mut undone) = (Vec::new(), Vec::new());
            for id in 100..130 {
                let at = next(rows.len());
                let before = text(&rows);
                match next(6) {
                    0 | 1 => {
                        let (row, was) = rows[at];
                        rows[at].1 = (was + 1 + next(2)) % 3;
                        history.changed(&before, &text(&rows));
                        done.push((row, was, rows[at].1));
                        undone.clear();
                    }
                    2 => {
                        rows.insert(at, (id, next(3)));
                        history.look(&text(&rows));
                    }
                    3 if rows.len() > 3 => {
                        rows.remove(at);
                        history.look(&text(&rows));
                    }
                    _ => {
                        let back = next(3) > 0;
                        let (from, to) = if back { (&mut done, &mut undone) } else { (&mut undone, &mut done) };
                        let Some((row, was, is)) = from.last().copied() else { continue };
                        match history.travel(&before, back) {
                            Ok(new) => {
                                let value = if back { was } else { is };
                                let row = rows.iter_mut().find(|(id, _)| *id == row).expect("a row that is gone");
                                row.1 = value;
                                assert_eq!(new, text(&rows), "run {run}");
                                history.went(back, &new);
                                to.extend(from.pop());
                                right += 1;
                            }
                            Err(_) => refused += 1,
                        }
                    }
                }
            }
        }
        assert!(right > 5000 && refused > 1000, "{right} {refused}");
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
