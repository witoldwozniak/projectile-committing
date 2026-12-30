//! What Home shows until somebody wrote to an agent: what is left to do before that, one step after the other.

use host::Place;
use look::{corner, size, space, text};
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

/// `provider` is known only after a few seconds. Its step is there from the start and has the same height whatever comes, so
/// nothing moves while the user is about to click. The buttons act at the press, so a page that changes until the release
/// takes nothing from them.
pub fn steps<H: ProjectsHost>(s: &H, provider: Provider) -> Vec<El> {
    let look = s.look();
    let project = s.store().projects.order().first();
    let mut steps: Vec<(&str, &str, Option<El>)> = Vec::new();
    if project.is_none() {
        let open = look::button(look, "first-folder", "Open a folder")
            .fill(look.selected)
            .press_on_down()
            .on_press(|s: &mut H, tx: &mut Tx| finder::open(s, Mode::Folder, tx));
        steps.push(("Open a folder as a project", "Agents read and change the files in it.", Some(open.self_start())));
    }
    // A conversation opens without a provider too, and says there what is missing.
    let start = project.cloned().map(|home| {
        let start = look::button(look, "first-conversation", "Start a conversation").fill(look.accent);
        start.self_start().press_on_down().on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::New(home.clone()), tx))
    });
    steps.push(("Write to an agent", "Say in your own words what you want done.", start));
    let state = |words: &str| row().h(look.row).items_center().child(bits::note(look, words));
    let connect = match provider {
        Provider::Unknown => state("Looking for models\u{2026}"),
        Provider::Connected => state("Done. A provider is connected."),
        Provider::Missing => look::button(look, "first-provider", "Connect a provider")
            .fill(look.selected)
            .self_start()
            .press_on_down()
            .on_press(|s: &mut H, tx: &mut Tx| s.go(Place::Accounts(None), tx)),
    };
    steps.push(("Connect an AI provider", "Its models answer you.", Some(connect)));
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
