//! What Home shows until somebody wrote to an agent: what is left to do before that, one step after the other.

use host::Place;
use look::{Mark, corner, size, space, text};
use rune::{El, Tx, col, el, row};
use types::Waits;

use crate::finder::{self, Mode};
use crate::{ProjectsHost, Provider, bits};

/// Whether nobody wrote anything yet. Until the harness listed all of it, nobody knows.
pub fn begins<H: ProjectsHost>(s: &H) -> bool {
    let store = s.store();
    let known = s.begins_here() && s.listed();
    known && store.offline.is_none() && store.waits == Waits::Known && store.all_conversations().is_empty()
}

/// Connecting an AI provider comes first, because nobody answers before that. Whether one is connected is known a moment later, so
/// each step has its place and its height from the start: nothing moves while the user is about to click. The buttons act at the
/// press, so a page that changes until the release takes nothing from them.
pub fn steps<H: ProjectsHost>(s: &H, provider: Provider) -> Vec<El> {
    let look = s.look();
    let project = s.store().projects.order().first();
    let connected = provider == Provider::Connected;
    // The one that is next is blue.
    let button = |key: &str, words: &str, next: bool| {
        let button = look::button(look, key, words);
        let button = if next { look::main(look, button) } else { button };
        button.self_start().press_on_down()
    };
    let done = |words: String| row().h(look.row).items_center().child(look::mark(look, Mark::Done, &words));
    let connect = if connected {
        done("Connected".into())
    } else {
        button("first-provider", "Connect", true).on_press(|s: &mut H, tx: &mut Tx| s.go(Place::Accounts(None), tx))
    };
    let folder = match project {
        Some(home) => done(format!("{} is open", s.store().projects.name(home))),
        None => button("first-folder", "Open a folder", connected)
            .on_press(|s: &mut H, tx: &mut Tx| finder::open(s, Mode::Folder, tx)),
    };
    // A conversation opens without a provider too, and says there what is missing.
    let start = project.cloned().map(|home| {
        let start = button("first-conversation", "Start a conversation", connected);
        start.on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::New(home.clone()), tx))
    });
    let steps = [
        (
            "Connect an AI provider",
            "Its models are what your agents think with, such as Claude or ChatGPT.",
            Some(connect),
        ),
        ("Open a folder as a project", "Agents read and change the files in it.", Some(folder)),
        ("Write to an agent", "Say in your own words what you want done.", start),
    ];
    let drawn = steps.into_iter().enumerate().map(|(at, (title, says, does))| {
        let number = rune::text((at + 1).to_string()).font(text::NAME).color(look.text);
        let number =
            el().size(size::PROJECT, size::PROJECT).shrink_by(0.0).center().radius(corner::PROJECT).child(number);
        let words = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(space::XS)
            .child(rune::text(title).font(text::NAME).color(look.text).wrap())
            .child(bits::note(look, says).wrap())
            .children(does.map(|does| el().w_full().pt(space::XS).child(does)));
        row()
            .key(format!("first-{}", at + 1))
            .role("listitem")
            .w_full()
            .gap(space::M)
            .padding(space::M)
            .radius(corner::ROW)
            .fill(look.raised)
            .child(number.fill(look.selected))
            .child(words)
    });
    vec![col().role("list").w_full().gap(space::S).children(drawn)]
}
