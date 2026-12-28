//! Web pages where the browser can't run, such as in the phone's own: a note in their place.

use rune::{El, Tx};
use types::Profile;

use crate::{DisplayHost, Seen, files, frame};

#[derive(Default)]
pub struct Web;

impl Web {
    pub fn allow(&mut self, _: &str, _: &str) {}

    /// Never here, so links open in the user's own browser.
    pub fn works(&self) -> bool {
        false
    }
}

/// What the user typed as the address of a page.
pub fn address(words: &str) -> Option<String> {
    let words = words.trim();
    let web = words.starts_with("https://") || words.starts_with("http://");
    (!words.is_empty()).then(|| if web { words.to_owned() } else { format!("https://{words}") })
}

pub fn poll<H: DisplayHost>(_: &mut H, _: &[Seen], _: &mut Tx) -> bool {
    false
}

pub fn view<H: DisplayHost>(s: &H, _: &str, _: &str, address: &str, profile: Profile) -> El {
    let note = frame::note(s.look(), address, "Web pages show on the computer only.");
    if profile == Profile::Agents {
        return note;
    }
    let to = address.to_owned();
    let open = look::button(s.look(), "web-outside", "Open it in this browser");
    note.child(open.on_press(move |s: &mut H, tx: &mut Tx| s.open_outside(&to, tx)))
}

pub fn own_page<H: DisplayHost>(s: &H, _: &str, title: &str) -> El {
    frame::note(s.look(), title, "It shows on the computer only.")
}

pub fn page<H: DisplayHost>(s: &H, _: &files::Id) -> El {
    frame::note(s.look(), "This page shows on the computer only", "Its source can be read here.")
}
