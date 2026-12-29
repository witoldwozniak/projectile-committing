//! Terminals where they can't run, such as in the phone's browser: a note in their place.

use rune::{El, Tx};
use types::Command;

use crate::{DisplayHost, Seen, frame};

pub fn poll<H: DisplayHost>(_: &mut H, _: &[Seen], _: &mut Tx) -> bool {
    false
}

pub fn view<H: DisplayHost>(s: &H, _: &str, name: &str) -> El {
    frame::note(s.look(), name, "Terminals show on the computer only.")
}

/// The phone refuses it with a reason.
pub fn start<H: DisplayHost>(s: &mut H, session: &str, name: &str) {
    s.send(Command::StartTerminal { session: session.to_owned(), name: name.to_owned(), command: None });
}
