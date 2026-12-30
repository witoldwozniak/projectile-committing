//! The keys of the window, each in one place. Menus, tooltips and the palette write them as they stand here, and
//! `docs/window.md` lists them. They are those of VS Code where it has one for the same.
//!
//! A letter made with AltGr or a compose key is never one of them: it arrives as text, on some systems with Ctrl and Alt held.

use rune::{Key, KeyEvent, PhysicalKeyCode, Tx};

/// A key that is pressed with Ctrl, and maybe with Shift.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shortcut {
    on: On,
    shift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum On {
    /// By what is printed on it.
    Letter(char),
    /// The key left of 1, by its place: what is printed there differs, and can be a mark that waits for the next letter.
    Corner,
    /// Without Ctrl.
    Function(u8),
}

const fn ctrl(letter: char) -> Shortcut {
    Shortcut { on: On::Letter(letter), shift: false }
}

const fn ctrl_shift(letter: char) -> Shortcut {
    Shortcut { on: On::Letter(letter), shift: true }
}

pub const CHANGES: Shortcut = ctrl_shift('g');
pub const FILES: Shortcut = ctrl_shift('e');
pub const ADDRESS: Shortcut = ctrl_shift('b');
pub const TERMINAL: Shortcut = Shortcut { on: On::Corner, shift: false };
pub const NEW_TERMINAL: Shortcut = Shortcut { on: On::Corner, shift: true };
pub const COMMANDS: Shortcut = ctrl_shift('p');

pub const PALETTE: Shortcut = ctrl('k');
pub const HELP: Shortcut = Shortcut { on: On::Function(1), shift: false };
pub const SEARCH: Shortcut = ctrl('f');
pub const GO_TO: Shortcut = ctrl('p');
pub const CHANNELS: Shortcut = ctrl('b');
pub const CLOSE: Shortcut = ctrl('w');
pub const SETTINGS: Shortcut = ctrl(',');
pub const SWAP: Shortcut = ctrl('\\');

pub const DICTATE: Shortcut = ctrl_shift('d');
pub const MODEL: Shortcut = ctrl_shift('m');
pub const EFFORT: Shortcut = ctrl_shift('l');
pub const PERMISSIONS: Shortcut = ctrl_shift('a');
pub const ASIDE: Shortcut = ctrl('s');

/// Where a key works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Works {
    /// Also in a terminal, on a web page and in a text: nothing there gets it.
    Everywhere,
    /// Where nothing takes it. A program in a terminal does, and so does an editor or a field in which it means something.
    Otherwise,
    /// In the text box.
    InTextBox,
}

/// Each with what it does, in the words of the palette.
pub const ALL: [(Shortcut, &str, Works); 19] = [
    (CHANGES, "Open the changes", Works::Everywhere),
    (FILES, "Open the files", Works::Everywhere),
    (ADDRESS, "Open a web page", Works::Everywhere),
    (TERMINAL, "Show the terminal, or go back from it", Works::Everywhere),
    (NEW_TERMINAL, "New terminal", Works::Everywhere),
    (COMMANDS, "Commands", Works::Everywhere),
    (PALETTE, "Commands", Works::Otherwise),
    (HELP, "Commands", Works::Otherwise),
    (SEARCH, "Search", Works::Otherwise),
    (GO_TO, "Search", Works::Otherwise),
    (CHANNELS, "Hide or show the channels", Works::Otherwise),
    (CLOSE, "Close the tab in front", Works::Otherwise),
    (SETTINGS, "Settings", Works::Otherwise),
    (SWAP, "Swap the chat and the display", Works::Otherwise),
    (DICTATE, "Dictate", Works::InTextBox),
    (MODEL, "Provider and model", Works::InTextBox),
    (EFFORT, "Effort", Works::InTextBox),
    (PERMISSIONS, "What the agent may do without asking", Works::InTextBox),
    (ASIDE, "Put the message aside", Works::InTextBox),
];

impl Shortcut {
    /// Whether `ev` is this key. `tx` knows where the key is on the keyboard.
    pub fn is(self, ev: &KeyEvent, tx: &Tx) -> bool {
        self.fits(ev, tx.physical_key())
    }

    fn fits(self, ev: &KeyEvent, place: Option<PhysicalKeyCode>) -> bool {
        // Ctrl and Alt together are AltGr on Windows and in a browser.
        let alone = (ev.mods.cmd || ev.mods.ctrl) && !ev.mods.alt && ev.mods.shift == self.shift;
        match self.on {
            On::Letter(letter) => {
                alone && matches!(ev.key, Key::Command(pressed) if pressed.eq_ignore_ascii_case(&letter))
            }
            // A script and a test give no place.
            On::Corner => {
                let printed = || matches!(ev.key, Key::Command('`' | '~'));
                alone && place.map_or_else(printed, |place| place == PhysicalKeyCode::Backquote)
            }
            On::Function(number) => !ev.mods.cmd && !ev.mods.alt && !ev.mods.shift && ev.key == Key::Function(number),
        }
    }

    /// How it is written, such as in a tooltip. Rune tells what is printed on the key left of 1 only once it is pressed, so that
    /// is always written as on an American keyboard, which is the Polish one too.
    pub fn shown(self) -> String {
        let shift = if self.shift { "Shift+" } else { "" };
        match self.on {
            On::Letter(letter) => format!("Ctrl+{shift}{}", letter.to_ascii_uppercase()),
            On::Corner => format!("Ctrl+{shift}`"),
            On::Function(number) => format!("F{number}"),
        }
    }
}

/// The key that `ev` is, among those that work there.
pub fn pressed(works: Works, ev: &KeyEvent, tx: &Tx) -> Option<Shortcut> {
    ALL.into_iter().find(|(key, _, there)| *there == works && key.is(ev, tx)).map(|(key, ..)| key)
}

#[cfg(test)]
mod tests {
    use rune::Mods;

    use super::*;

    const CTRL: Mods = Mods { cmd: true, ctrl: true, ..Mods::NONE };

    #[test]
    fn no_key_means_two_things() {
        for (at, (key, says, _)) in ALL.iter().enumerate() {
            assert!(ALL[..at].iter().all(|(other, ..)| other != key), "{says}: {}", key.shown());
        }
        // Without Shift, a program in a terminal needs its key, and so does a text.
        for (key, ..) in ALL.into_iter().filter(|(.., works)| *works == Works::Everywhere) {
            assert!(key.shift || key == TERMINAL, "{}", key.shown());
        }
        // The user's own, for a tab that was closed.
        assert!(ALL.iter().all(|(key, ..)| *key != ctrl_shift('t')));
    }

    #[test]
    fn letters_made_with_alt_gr_are_no_shortcuts() {
        let held = [
            Mods::NONE,
            Mods { alt: true, ..Mods::NONE },
            Mods { alt: true, ..CTRL },
            Mods { alt: true, shift: true, ..CTRL },
        ];
        for mods in held {
            for letter in ["ą", "ć", "ę", "ł", "ń", "ó", "ś", "ź", "ż", "Ś", "Ę", "đ", "@", "s", "e", "`", "~"]
            {
                let ev = KeyEvent { key: Key::Text(letter.into()), mods };
                for place in [None, Some(PhysicalKeyCode::Backquote)] {
                    assert!(!ALL.iter().any(|(key, ..)| key.fits(&ev, place)), "{ev:?}");
                }
            }
            for (key, ..) in ALL {
                let On::Letter(letter) = key.on else { continue };
                assert!(!key.fits(&KeyEvent { key: Key::Command(letter), mods }, None), "{key:?}, {mods:?}");
            }
        }
    }

    #[test]
    fn the_key_left_of_1_goes_by_its_place() {
        let shift = Mods { shift: true, ..CTRL };
        let place = Some(PhysicalKeyCode::Backquote);
        // German and French keyboards have other signs there.
        for letter in ['`', '^', '²', '~', '°'] {
            assert!(TERMINAL.fits(&KeyEvent { key: Key::Command(letter), mods: CTRL }, place));
            assert!(NEW_TERMINAL.fits(&KeyEvent { key: Key::Command(letter), mods: shift }, place));
        }
        // A key elsewhere that types it isn't meant.
        let elsewhere = Some(PhysicalKeyCode::Equal);
        assert!(!TERMINAL.fits(&KeyEvent { key: Key::Command('`'), mods: CTRL }, elsewhere));
    }

    #[test]
    fn a_key_is_written_as_it_is_pressed() {
        let shown = |keys: &[Shortcut]| keys.iter().map(|key| key.shown()).collect::<Vec<_>>().join(" ");
        let keys = shown(&[MODEL, ASIDE, NEW_TERMINAL, HELP, SETTINGS, SWAP]);
        assert_eq!(keys, "Ctrl+Shift+M Ctrl+S Ctrl+Shift+` F1 Ctrl+, Ctrl+\\");
        assert!(ASIDE.fits(&KeyEvent { key: Key::Command('s'), mods: CTRL }, None));
        assert!(!ASIDE.fits(&KeyEvent { key: Key::Command('s'), mods: Mods { shift: true, ..CTRL } }, None));
        assert!(MODEL.fits(&KeyEvent { key: Key::Command('M'), mods: Mods { shift: true, ..CTRL } }, None));
        assert!(HELP.fits(&KeyEvent { key: Key::Function(1), mods: Mods::NONE }, None));
    }
}
