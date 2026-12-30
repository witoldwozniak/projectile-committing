//! When the program that listens and speaks isn't there, nothing is switched on. A small card over the text box says so, and
//! the settings say how to get it.

use host::Place;
use look::{Ringed, corner, size, space, text};
use rune::{El, Tx, col, row, spacer};
use voice_wire::Ask;

use crate::VoiceHost;

const TITLE: &str = "Voice isn't installed";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    /// The folder where the program has to be.
    folder: String,
    /// The thread where the card stands, until the user closes it.
    card: Option<String>,
}

impl Missing {
    pub fn card(&self) -> Option<&str> {
        self.card.as_deref()
    }
}

/// Looks for the program before it is of use. Returns whether it is there. `session`: where the card stands otherwise. The
/// button there takes it away again.
pub fn is_there<H: VoiceHost>(s: &mut H, session: Option<&str>) -> bool {
    let before = s.voice_mut().missing.take();
    let Some(folder) = s.lacks_program() else { return true };
    let card = session.filter(|_| before.is_none_or(|before| before.card.as_deref() != session));
    s.voice_mut().missing = Some(Missing { folder, card: card.map(str::to_owned) });
    false
}

/// The card in `session`, above its text box.
pub fn card<H: VoiceHost>(s: &H, session: &str) -> Option<El> {
    s.voice().card().filter(|there| *there == session)?;
    let look = s.look();
    let title = rune::text(TITLE).font(text::NAME).color(look.text);
    let about = rune::text("Nothing was switched on. Everything else works without it.");
    let about = about.font(text::SMALL).color(look.muted).wrap();
    let words = col().role("status").grow(1.0).min_w(0.0).child(title).child(about);
    let close = |s: &mut H| {
        if let Some(missing) = &mut s.voice_mut().missing {
            missing.card = None;
        }
    };
    let how = look::button(look, &format!("voice-how-{session}"), "How to install it").fill(look.selected);
    let how = how.on_press(move |s: &mut H, tx: &mut Tx| {
        close(s);
        s.go(Place::Settings, tx);
    });
    let done = look::button(look, &format!("voice-missing-close-{session}"), "Close");
    let done = done.on_press(move |s: &mut H, _: &mut Tx| close(s));
    let card =
        row().key(format!("voice-missing-{session}")).w_full().items_center().gap(space::S).px(space::M).py(space::S);
    let card = card.radius(corner::ROW).border(size::LINE, look.line).fill(look.raised);
    let card = card.child(words).child(how).child(done);
    Some(col().w_full().shrink_by(0.0).px(space::S).pt(space::S).child(card))
}

/// What to type into a terminal, in the folder of the repository.
fn command(folder: &str) -> String {
    let folder = folder.replace('\'', r"'\''");
    format!(
        "cargo build --release --locked --package voice && cp target/release/projectile-committing-voice '{folder}/'"
    )
}

/// In the place of the voices on the settings page.
pub fn settings<H: VoiceHost>(s: &H, missing: &Missing) -> El {
    let look = s.look();
    let small = |words: &str| rune::text(words.to_owned()).font(text::SMALL).color(look.muted).wrap();
    let command = command(&missing.folder);
    let code = rune::text(command.clone())
        .font(text::CODE)
        .color(look.text)
        .selectable(true)
        .wrap_anywhere()
        .min_w(0.0)
        .shrink();
    let code = row().w_full().padding(space::M).radius(corner::ROW).fill(look.sunken).child(code);
    let copy = look::button(look, "voice-copy", "Copy the command").ring(look);
    let copy = copy.on_press(move |_: &mut H, tx: &mut Tx| tx.copy(command.clone()));
    let again = look::button(look, "voice-look", "Look for it again").fill(look.selected);
    let again = again.on_press(|s: &mut H, _: &mut Tx| {
        if is_there(s, None) {
            // Any question starts the program, and it says first of all what there is.
            s.ask_voice(Ask::Quiet);
        }
    });
    let what = "It is a program of its own, which isn't beside this one. In the folder of this app's repository, this builds \
                it and puts it there. It takes a few minutes, and the app can stay open:";
    col()
        .w_full()
        .gap(space::S)
        .child(rune::text(TITLE).font(text::BODY).color(look.text))
        .child(small(what))
        .child(code)
        .child(row().gap(space::S).child(copy).child(again).child(spacer()))
}
