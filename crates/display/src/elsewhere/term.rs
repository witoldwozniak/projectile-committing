//! Terminals where they can't run, such as in the phone's browser: a note in their place.

use rune::{El, KeyEvent, Tx};

use crate::{DisplayHost, Focus, Seen, frame};

pub fn poll<H: DisplayHost>(_: &mut H, _: &[Seen], _: &mut Tx) -> bool {
    false
}

pub fn view<H: DisplayHost>(s: &H, _: &str, name: &str, _: Option<&str>) -> El {
    frame::note(s.look(), name, "Terminals show on the computer only.")
}

/// There is none here that could have the keyboard.
pub fn leads_here(_: &str) -> bool {
    false
}

pub fn id_at(_: &str) -> Option<String> {
    None
}

/// Nobody is attached to one here.
pub fn title<H: DisplayHost>(_: &H, _: &str) -> Option<String> {
    None
}

pub fn focus<H: DisplayHost>(_: &H, _: &str, _: &str, _: Option<&str>, _: &mut Tx) -> Focus {
    Focus::None
}

pub fn has_keyboard<H: DisplayHost>(_: &H, _: &str, _: &str, _: Option<&str>, _: &Tx) -> bool {
    false
}

pub fn press<H: DisplayHost>(_: &mut H, _: &str, _: &str, _: Option<&str>, _: &KeyEvent, _: &mut Tx) {}

/// No terminal runs here, so a tab's menu never finds one to copy from, paste into or end: these answer for the builder.
pub(crate) fn has_selection<H: DisplayHost>(_: &H, _: &str) -> bool {
    false
}

pub(crate) fn copy_selection<H: DisplayHost>(_: &mut H, _: &str, _: &mut Tx) {}

pub(crate) fn paste_clipboard<H: DisplayHost>(_: &str, _: &mut Tx) {}

pub(crate) fn end_terminal<H: DisplayHost>(_: &mut H, _: &str) {}
