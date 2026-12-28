//! Lets a reply grow whose beginning wasn't heard, because it was opened, or the connection came back, while the agent
//! wrote it. OpenCode's pieces of text don't say where they belong. A page of messages has the whole text up to some
//! piece, so the page has to end with what was heard until then, and whatever was heard after that follows.
//!
//! Text that repeats itself in the same pieces can fit in two places. Then a piece may show twice until that part of the
//! reply ends and its whole text arrives.

use std::borrow::Cow;
use std::collections::HashMap;

/// How many pieces a page may be behind or ahead before another is asked for.
const PATIENCE: usize = 5;

/// One part of a reply: how many texts stand before it.
type Part = usize;

#[derive(Default)]
struct Hole {
    part: Part,
    /// What was heard of the part since then.
    pieces: Vec<String>,
    /// The last question for a page: its number, and how many pieces had been heard before it. The page has those.
    asked: Option<(u64, usize)>,
    /// The page's text, and how many pieces are in it at least.
    page: Option<(String, usize)>,
}

impl Hole {
    /// The pieces that follow the page's text, when it is clear where they begin.
    fn follow(&self) -> Option<&[String]> {
        let (text, at_least) = self.page.as_ref()?;
        let mut heard: String = self.pieces[..*at_least].concat();
        for known in *at_least..=self.pieces.len() {
            if text.ends_with(&heard) {
                return Some(&self.pieces[known..]);
            }
            heard.extend(self.pieces.get(known).map(String::as_str));
        }
        None
    }
}

/// The holes in the replies of a session, by reply.
#[derive(Default)]
pub struct Holes {
    holes: HashMap<String, Hole>,
    /// The part of each reply that can grow again.
    whole: HashMap<String, Part>,
}

/// What to do with a piece of a reply that has a hole.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// It belongs at the end.
    Add,
    /// These belong at the end, this one among them.
    Join(Vec<String>),
    /// It can't be placed. `ask`: a page would help.
    Hold { ask: bool },
}

impl Holes {
    /// `reply` begins with `part`, so everything of it is heard.
    pub fn begins(&mut self, reply: &str, part: Part) {
        self.holes.remove(reply);
        self.whole.insert(reply.to_owned(), part);
    }

    /// Everything that is being written may have a hole from now on.
    pub fn clear(&mut self) {
        *self = Holes::default();
    }

    /// `reply` ended.
    pub fn forget(&mut self, reply: &str) {
        self.holes.remove(reply);
        self.whole.remove(reply);
    }

    pub fn is_whole(&self, reply: &str, part: Part) -> bool {
        self.whole.get(reply) == Some(&part)
    }

    pub fn piece(&mut self, reply: &str, part: Part, piece: &str) -> Next {
        if self.is_whole(reply, part) {
            return Next::Add;
        }
        let hole = self.holes.entry(reply.to_owned()).or_default();
        if hole.part != part {
            *hole = Hole { part, ..Hole::default() };
        }
        hole.pieces.push(piece.to_owned());
        if let Some(pieces) = self.join(reply) {
            return Next::Join(pieces);
        }
        let hole = self.holes.get_mut(reply).expect("just made");
        if hole.page.as_ref().is_some_and(|(_, at_least)| hole.pieces.len() > at_least + PATIENCE) {
            (hole.page, hole.asked) = (None, None);
        }
        Next::Hold { ask: hole.page.is_none() && hole.asked.is_none() }
    }

    /// A page is asked for with the number `asked`.
    pub fn asks(&mut self, asked: u64) {
        for hole in self.holes.values_mut().filter(|hole| !hole.pieces.is_empty() && hole.page.is_none()) {
            hole.asked = Some((asked, hole.pieces.len()));
        }
    }

    /// The page asked for with the number `asked` has the texts `texts` of `reply`. Returns the pieces that follow, and
    /// in which part, once that is clear.
    pub fn page(&mut self, reply: &str, asked: u64, texts: &[Cow<str>]) -> Option<(Part, Vec<String>)> {
        let hole = self.holes.get_mut(reply)?;
        let (_, at_least) = hole.asked.take_if(|(number, _)| *number == asked)?;
        let part = hole.part;
        hole.page = Some((texts.get(part)?.to_string(), at_least));
        Some((part, self.join(reply)?))
    }

    /// The page that was asked for didn't arrive.
    pub fn missed(&mut self) {
        self.holes.values_mut().for_each(|hole| hole.asked = None);
    }

    fn join(&mut self, reply: &str) -> Option<Vec<String>> {
        let hole = self.holes.get(reply)?;
        let pieces = hole.follow()?.to_vec();
        let part = hole.part;
        self.begins(reply, part);
        Some(pieces)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIECES: [&str; 8] = ["Once ", "upon ", "a ", "time ", "there ", "was ", "one ", "house."];

    /// Whenever the listening begins, the question goes and the page is made, and whenever it arrives, the text is right.
    #[test]
    fn a_reply_grows_from_any_moment() {
        for begin in 0..PIECES.len() {
            for ask in begin + 1..=PIECES.len() {
                for made in ask..=PIECES.len() {
                    for arrives in ask..=PIECES.len() {
                        let case = format!("heard from {begin}, asked at {ask}, made at {made}, arrived at {arrives}");
                        let mut holes = Holes::default();
                        let mut text = String::new();
                        let mut joined = false;
                        for heard in begin..=PIECES.len() {
                            if heard == ask {
                                holes.asks(7);
                            }
                            if heard == arrives {
                                let page = PIECES[..made].concat();
                                let follow = holes.page("a", 7, &[page.as_str().into()]);
                                text = page + &follow.map_or(String::new(), |(_, pieces)| pieces.concat());
                                joined = holes.is_whole("a", 0);
                            }
                            let Some(piece) = PIECES.get(heard) else { break };
                            match holes.piece("a", 0, piece) {
                                Next::Add => text += piece,
                                Next::Join(pieces) => {
                                    text += &pieces.concat();
                                    joined = true;
                                }
                                Next::Hold { .. } => assert!(!joined, "{case}"),
                            }
                        }
                        assert_eq!(text, PIECES.concat(), "{case}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_page_is_asked_for_once_and_again_when_it_does_not_help() {
        let mut holes = Holes::default();
        assert_eq!(holes.piece("a", 0, "x"), Next::Hold { ask: true });
        holes.asks(1);
        assert_eq!(holes.piece("a", 0, "y"), Next::Hold { ask: false });
        assert_eq!(holes.page("a", 1, &["something else".into()]), None);
        let asks: Vec<bool> = (0..PATIENCE).map(|_| holes.piece("a", 0, "z") == Next::Hold { ask: true }).collect();
        assert_eq!(asks.iter().filter(|ask| **ask).count(), 1, "{asks:?}");
    }

    #[test]
    fn a_part_that_begins_is_whole() {
        let mut holes = Holes::default();
        holes.piece("a", 0, "x");
        holes.begins("a", 1);
        assert_eq!(holes.piece("a", 1, "y"), Next::Add);
        holes.clear();
        assert_eq!(holes.piece("a", 1, "z"), Next::Hold { ask: true }, "the connection dropped");
    }
}
