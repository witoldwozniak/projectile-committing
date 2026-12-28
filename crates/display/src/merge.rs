//! Brings together what two made of the same text, line by line.

use std::ops::Range;

/// What two made of one text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merged {
    /// They changed different lines, and this has all of it.
    Both(String),
    /// Both changed the same lines, and somebody has to choose.
    Clash(Clash),
}

/// A text in which both changed the same lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    pieces: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Same(String),
    Either { mine: String, theirs: String },
}

/// What becomes of the lines that both changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Mine,
    Theirs,
    /// Mine, and theirs below.
    Both,
}

impl Clash {
    pub fn keep(&self, keep: Keep) -> String {
        let piece = |piece: &Piece| match piece {
            Piece::Same(text) => text.clone(),
            Piece::Either { mine, theirs } => match keep {
                Keep::Mine => mine.clone(),
                Keep::Theirs => theirs.clone(),
                // The last line of a file may have no end.
                Keep::Both if !mine.is_empty() && !mine.ends_with('\n') && !theirs.is_empty() => {
                    format!("{mine}\n{theirs}")
                }
                Keep::Both => format!("{mine}{theirs}"),
            },
        };
        self.pieces.iter().map(piece).collect()
    }

    /// What the other one wrote in each of those places. Empty where they took the lines away.
    pub fn theirs(&self) -> impl Iterator<Item = &str> {
        self.pieces.iter().filter_map(|piece| match piece {
            Piece::Either { theirs, .. } => Some(&**theirs),
            Piece::Same(_) => None,
        })
    }

    /// How many places both changed.
    pub fn places(&self) -> usize {
        self.pieces.iter().filter(|piece| matches!(piece, Piece::Either { .. })).count()
    }
}

/// `mine` and `theirs` were both made from `base`.
pub fn merge(base: &str, mine: &str, theirs: &str) -> Merged {
    let lines = |text| str::split_inclusive(text, '\n').collect::<Vec<&str>>();
    let (base, mine, theirs) = (lines(base), lines(mine), lines(theirs));
    let (to_mine, to_theirs) = (matches(&base, &mine), matches(&base, &theirs));
    let mut pieces: Vec<Piece> = Vec::new();
    let same = |pieces: &mut Vec<Piece>, text: String| match pieces.last_mut() {
        Some(Piece::Same(before)) => before.push_str(&text),
        _ if text.is_empty() => {}
        _ => pieces.push(Piece::Same(text)),
    };
    // Where each of the three is.
    let (mut b, mut m, mut t) = (0, 0, 0);
    loop {
        // The next line that nobody changed, or the end of all three.
        let kept = (b..base.len()).find_map(|at| Some((at, to_mine[at]?, to_theirs[at]?)));
        let (next_b, next_m, next_t) = kept.unwrap_or((base.len(), mine.len(), theirs.len()));
        let (old, ours, others) = (&base[b..next_b], &mine[m..next_m], &theirs[t..next_t]);
        if ours == others || others == old {
            same(&mut pieces, ours.concat());
        } else if ours == old {
            same(&mut pieces, others.concat());
        } else {
            pieces.push(Piece::Either { mine: ours.concat(), theirs: others.concat() });
        }
        if kept.is_none() {
            break;
        }
        same(&mut pieces, base[next_b].to_owned());
        (b, m, t) = (next_b + 1, next_m + 1, next_t + 1);
    }
    let clash = Clash { pieces };
    if clash.places() == 0 { Merged::Both(clash.keep(Keep::Mine)) } else { Merged::Clash(clash) }
}

/// More comparisons than this take too long for a frame. Lines beyond count as changed, so the user is asked.
const COMPARISONS: usize = 4_000_000;

/// For each line of `old` the line of `new` that it became, if it's still there. They stay in order.
fn matches(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    let mut found = vec![None; old.len()];
    (0..start).for_each(|at| found[at] = Some(at));
    (1..=end).for_each(|back| found[old.len() - back] = Some(new.len() - back));
    middle(old, new, start..old.len() - end, start..new.len() - end, &mut found);
    found
}

/// The longest lines in common between two parts, by the table of all pairs.
fn middle(old: &[&str], new: &[&str], a: Range<usize>, b: Range<usize>, found: &mut [Option<usize>]) {
    let (rows, columns) = (a.len(), b.len());
    if rows == 0 || columns == 0 || rows.saturating_mul(columns) > COMPARISONS {
        return;
    }
    let mut longest = vec![0_u32; (rows + 1) * (columns + 1)];
    let at = |row: usize, column: usize| row * (columns + 1) + column;
    for row in (0..rows).rev() {
        for column in (0..columns).rev() {
            longest[at(row, column)] = if old[a.start + row] == new[b.start + column] {
                longest[at(row + 1, column + 1)] + 1
            } else {
                longest[at(row + 1, column)].max(longest[at(row, column + 1)])
            };
        }
    }
    let (mut row, mut column) = (0, 0);
    while row < rows && column < columns {
        if old[a.start + row] == new[b.start + column] {
            found[a.start + row] = Some(b.start + column);
            (row, column) = (row + 1, column + 1);
        } else if longest[at(row + 1, column)] >= longest[at(row, column + 1)] {
            row += 1;
        } else {
            column += 1;
        }
    }
}

/// Where a place in `old` is in `new`, for a caret. One inside lines that changed goes to their end.
pub fn moved(old: &str, new: &str, at: usize) -> usize {
    let start = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let end = old[..].bytes().rev().zip(new.bytes().rev()).take_while(|(a, b)| a == b).count();
    let end = end.min(old.len() - start).min(new.len() - start);
    let to = if at <= start { at } else { new.len() - end + at.saturating_sub(old.len() - end) };
    (0..=to.min(new.len())).rev().find(|&to| new.is_char_boundary(to)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both(text: &str) -> Merged {
        Merged::Both(text.to_owned())
    }

    fn clash(base: &str, mine: &str, theirs: &str) -> Clash {
        match merge(base, mine, theirs) {
            Merged::Clash(clash) => clash,
            Merged::Both(text) => panic!("no clash: {text:?}"),
        }
    }

    #[test]
    fn changes_to_different_lines_are_both_kept() {
        let base = "one\ntwo\nthree\nfour\n";
        assert_eq!(
            merge(base, "ONE\ntwo\nthree\nfour\n", "one\ntwo\nthree\nfour\nfive\n"),
            both("ONE\ntwo\nthree\nfour\nfive\n")
        );
        assert_eq!(merge(base, "two\nthree\nfour\n", "one\ntwo\nnew\nthree\n"), both("two\nnew\nthree\n"));
    }

    #[test]
    fn changes_to_the_same_line_are_asked_about() {
        let clash = clash("a\nlamp\nz\n", "a\nbig lamp\nz\n", "a\nsmall lamp\nz\n");
        assert_eq!(clash.places(), 1);
        assert_eq!(clash.keep(Keep::Mine), "a\nbig lamp\nz\n");
        assert_eq!(clash.keep(Keep::Theirs), "a\nsmall lamp\nz\n");
        assert_eq!(clash.keep(Keep::Both), "a\nbig lamp\nsmall lamp\nz\n");
        assert_eq!(super::tests::clash("a", "b", "c").keep(Keep::Both), "b\nc");
    }

    /// Texts of few different lines, so that they often have some in common.
    fn texts() -> impl Iterator<Item = [String; 3]> {
        let mut seed = 7_u64;
        let mut next = move |below: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % below
        };
        (0..3000).map(move |_| {
            let base: Vec<u64> = (0..next(8)).map(|_| next(5)).collect();
            let mut other = || {
                let mut lines = base.clone();
                for _ in 0..next(4) {
                    let at = next(lines.len() as u64 + 1) as usize;
                    if next(2) == 0 && at < lines.len() {
                        lines.remove(at);
                    } else {
                        lines.insert(at, next(7));
                    }
                }
                lines
            };
            let (mine, theirs) = (other(), other());
            [base, mine, theirs].map(|lines| lines.iter().map(|line| format!("ł{line}\n")).collect())
        })
    }

    #[test]
    fn who_changed_alone_gets_exactly_that() {
        for [base, mine, theirs] in texts() {
            assert_eq!(merge(&base, &mine, &base), both(&mine));
            assert_eq!(merge(&base, &base, &theirs), both(&theirs));
            assert_eq!(merge(&base, &mine, &mine), both(&mine));
        }
    }

    #[test]
    fn it_does_not_matter_who_is_who_and_no_new_line_is_lost() {
        let count = |text: &str, line: &str| text.lines().filter(|other| *other == line).count();
        for [base, mine, theirs] in texts() {
            let (one, other) = (merge(&base, &mine, &theirs), merge(&base, &theirs, &mine));
            let text = match (one, other) {
                (Merged::Both(text), Merged::Both(other)) => {
                    assert_eq!(text, other);
                    text
                }
                (Merged::Clash(clash), Merged::Clash(other)) => {
                    assert_eq!(clash.keep(Keep::Mine), other.keep(Keep::Theirs));
                    clash.keep(Keep::Both)
                }
                (one, other) => panic!("{one:?} and {other:?}"),
            };
            for line in mine.lines().chain(theirs.lines()) {
                let added = count(&mine, line).max(count(&theirs, line));
                assert!(
                    count(&base, line) > 0 || count(&text, line) >= added,
                    "{line} of {mine:?} and {theirs:?} in {text:?}"
                );
            }
        }
    }

    #[test]
    fn a_caret_stays_at_its_words() {
        assert_eq!(moved("one\ntwo", "one\nand\ntwo", 5), 9);
        assert_eq!(moved("one\ntwo", "one\ntwo\nthree", 2), 2);
        for [_, old, new] in texts() {
            for at in (0..=old.len()).filter(|&at| old.is_char_boundary(at)) {
                assert!(new.is_char_boundary(moved(&old, &new, at)));
            }
        }
    }
}
