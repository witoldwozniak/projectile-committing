//! What is left of a save that broke off.

/// What the user hears when a save is refused because the file was changed, and it wasn't.
pub const REFUSED_UNCHANGED: &str = "it was refused because the file had changed, and the file is as it was";

/// Whether a file that holds `there` is what is left of our own save of `wrote`, which broke off: its beginning, alone or
/// over what stood there `before`. OpenCode's server gives the file its new length first, so the old text can also be cut
/// off there, or go on with zeros. Then nobody else has changed anything, and the end that is missing isn't deleted.
///
/// Only ask this when nobody knows what became of the save. Somebody can delete the end of a file, too.
pub fn is_half_written(there: &[u8], wrote: &[u8], before: &[u8]) -> bool {
    if there == wrote || there == before {
        return false;
    }
    let ours = there.iter().zip(wrote).take_while(|(one, other)| one == other).count();
    let is_old = |at: usize| there[at] == before.get(at).copied().unwrap_or(0);
    ours == there.len() || [before.len(), wrote.len()].contains(&there.len()) && (ours..there.len()).all(is_old)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_beginning_of_a_save_is_ours_at_any_byte() {
        for (before, wrote) in
            [("żółw\n", "nowy żółw\n"), ("a long old text\n", "short\n"), ("", "new\n"), ("aaa", "aaaa")]
        {
            let (before, wrote) = (before.as_bytes(), wrote.as_bytes());
            for end in 0..=wrote.len() {
                let cut = &wrote[..end];
                assert_eq!(is_half_written(cut, wrote, before), cut != wrote && cut != before);
                let over = [cut, before.get(end..).unwrap_or_default()].concat();
                assert_eq!(is_half_written(&over, wrote, before), over != wrote && over != before);
                let mut sized = over;
                sized.resize(wrote.len(), 0);
                assert_eq!(is_half_written(&sized, wrote, before), sized != wrote && sized != before);
            }
        }
        for theirs in ["one\nTWO\nthree\n", "two\nthree\n", "one\ntwo\nthree\nfour\n", "one\nx"] {
            assert!(!is_half_written(theirs.as_bytes(), b"one\ntwo\n3\n", b"one\ntwo\nthree\n"), "{theirs}");
        }
    }
}
