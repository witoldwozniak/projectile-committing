//! The keys of the text box. They follow T3 Code. A letter made with AltGr or a compose key is never one of them: it
//! arrives as text, on some systems with Ctrl and Alt held.

use rune::{Key, KeyEvent};

/// Ctrl and a letter, with Shift or without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    letter: char,
    shift: bool,
}

pub const DICTATE: Shortcut = Shortcut { letter: 'd', shift: true };
pub const MODEL: Shortcut = Shortcut { letter: 'm', shift: true };
pub const EFFORT: Shortcut = Shortcut { letter: 'e', shift: true };
pub const PERMISSIONS: Shortcut = Shortcut { letter: 'a', shift: true };
pub const ASIDE: Shortcut = Shortcut { letter: 's', shift: false };

impl Shortcut {
    pub fn is(self, ev: &KeyEvent) -> bool {
        // Ctrl and Alt together are AltGr on Windows and in a browser.
        let alone = ev.mods.cmd && !ev.mods.alt && ev.mods.shift == self.shift;
        alone && matches!(ev.key, Key::Command(letter) if letter.eq_ignore_ascii_case(&self.letter))
    }

    /// How it is written in a tooltip.
    pub fn shown(self) -> String {
        format!("Ctrl+{}{}", if self.shift { "Shift+" } else { "" }, self.letter.to_ascii_uppercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    #[test]
    fn letters_made_with_alt_gr_are_no_shortcuts() {
        let all = [DICTATE, MODEL, EFFORT, PERMISSIONS, ASIDE];
        let held = [
            Mods::NONE,
            Mods { alt: true, ..Mods::NONE },
            Mods { cmd: true, ctrl: true, alt: true, ..Mods::NONE },
            Mods { cmd: true, ctrl: true, alt: true, shift: true, ..Mods::NONE },
        ];
        for mods in held {
            for letter in ["ą", "ć", "ę", "ł", "ń", "ó", "ś", "ź", "ż", "Ś", "Ę", "đ", "@", "s", "e"] {
                let ev = KeyEvent { key: Key::Text(letter.into()), mods };
                assert!(!all.iter().any(|shortcut| shortcut.is(&ev)), "{ev:?}");
            }
            for shortcut in all {
                assert!(!shortcut.is(&KeyEvent { key: Key::Command(shortcut.letter), mods }), "{shortcut:?}, {mods:?}");
            }
        }
    }

    #[test]
    fn ctrl_and_a_letter_are_one() {
        let ctrl = Mods { cmd: true, ctrl: true, ..Mods::NONE };
        assert!(ASIDE.is(&KeyEvent { key: Key::Command('s'), mods: ctrl }));
        assert!(!ASIDE.is(&KeyEvent { key: Key::Command('s'), mods: Mods { shift: true, ..ctrl } }));
        assert!(MODEL.is(&KeyEvent { key: Key::Command('m'), mods: Mods { shift: true, ..ctrl } }));
        assert_eq!((MODEL.shown().as_str(), ASIDE.shown().as_str()), ("Ctrl+Shift+M", "Ctrl+S"));
    }
}
