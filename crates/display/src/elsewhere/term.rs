//! Terminals where they can't run, such as in the phone's browser: a note in their place.

use rune::{El, Tx};

use crate::{DisplayHost, Seen, frame};

pub fn poll<H: DisplayHost>(_: &mut H, _: &[Seen], _: &mut Tx) -> bool {
    false
}

pub fn view<H: DisplayHost>(s: &H, _: &str, name: &str) -> El {
    frame::note(s.look(), name, "Terminals show on the computer only.")
}

/// There is none here that could have the keyboard.
pub fn leads_here(_: &str) -> bool {
    false
}

/// Nobody is attached to one here.
pub fn title<H: DisplayHost>(_: &H, _: &str) -> Option<String> {
    None
}
