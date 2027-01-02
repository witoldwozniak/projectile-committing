//! Requests that were denied because nobody answered them in time. The user can still say yes or no to each: on Home under
//! "Needs you", and above the text box of the conversation. Those of one agent stand together.

use look::{Look, corner, size, space, text};
use rune::{El, ScrollSpec, Tx, col, row};
use types::{Command, Denied};

use crate::whence::{self, Whence};
use crate::{ProjectsHost, asks, bits, icons, settled};

/// Nobody allows what they can't see. So what is longer than this is opened first, and then there is a button for it.
const LINES: usize = 4;
const LETTERS: usize = 300;
/// How high they get above a text box before they scroll.
const HIGH: f32 = 240.0;
/// The least room for the words, before the buttons go below them.
const ROOM: f32 = 220.0;

/// All that wait, those of one agent together, in the order of the oldest of each.
pub fn groups<H: ProjectsHost>(s: &H) -> Vec<(&str, Vec<&Denied>)> {
    let mut groups: Vec<(&str, Vec<&Denied>)> = Vec::new();
    for one in s.store().denied() {
        match groups.iter_mut().find(|(root, _)| *root == one.root) {
            Some((_, all)) => all.push(one),
            None => groups.push((&one.root, vec![one])),
        }
    }
    groups
}

/// What the agent of the conversation `root` wanted, in one place on Home.
pub fn row_of<H: ProjectsHost>(s: &H, root: &str, all: &[&Denied]) -> El {
    let look = s.look();
    let (icon, names) = match whence::session(s, root) {
        Whence::Loading => (whence::no_icon(look), None),
        Whence::From(home, name) => {
            let icon = home.map_or_else(|| whence::no_icon(look), |home| icons::icon(s, home, size::PROJECT));
            let project = home.map(|home| s.store().projects.name(home).to_owned());
            let names: Vec<String> = project.into_iter().chain(name).collect();
            (icon, Some(if names.is_empty() { "Its project isn't known".to_owned() } else { names.join("  ") }))
        }
    };
    let goes = root.to_owned();
    let from = names.map_or_else(
        || whence::no_names(look),
        |names| {
            bits::pressable(look, format!("denied-from-{root}"), format!("Open {names}"))
                .preserve_focus_on_press(true)
                .child(bits::note(look, names).truncate())
                .on_press(move |s: &mut H, tx: &mut Tx| s.go(host::Place::Session(goes.clone()), tx))
        },
    );
    row()
        .key(format!("waits-denied-{root}"))
        .role("group")
        .label("Denied because you didn't answer")
        .w_full()
        .gap(space::M)
        .padding(space::M)
        .radius(corner::ROW)
        .fill(look.raised)
        .child(icon)
        .child(col().grow(1.0).min_w(0.0).gap(space::S).children(all.iter().map(|one| line(s, one))).child(from))
}

/// The same in the conversation `session`, for it and for what it started.
pub fn here<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    let look = s.look();
    let store = s.store();
    let ours = |root: &str| root == session || store.family.descends(root, session);
    let groups: Vec<_> = groups(s).into_iter().filter(|(root, _)| ours(root)).collect();
    if groups.is_empty() {
        return None;
    }
    let of = |(root, all): &(&str, Vec<&Denied>)| {
        let name = (*root != session).then(|| bits::note(look, format!("# {}", s.name(root))).truncate());
        col().w_full().shrink_by(0.0).gap(space::S).children(name).children(all.iter().map(|one| line(s, one)))
    };
    let all = col().w_full().shrink_by(0.0).gap(space::M).children(groups.iter().map(of));
    let all = col()
        .key(format!("denied-in-{session}"))
        .role("group")
        .label("Denied because you didn't answer")
        .w_full()
        .max_h(HIGH)
        .padding(space::M)
        .radius(corner::ROW)
        .fill(look.raised)
        .scroll(ScrollSpec::default())
        .child(all);
    Some(col().w_full().min_h(0.0).shrink().px(space::S).pt(space::S).child(all))
}

/// One of them: what, when, and both answers.
fn line<H: ProjectsHost>(s: &H, one: &Denied) -> El {
    let look = s.look();
    let words = one.words();
    let key = format!("denied-{}", one.id);
    let is_long = words.lines().count() > LINES || words.chars().count() > LETTERS;
    let open = !is_long || s.projects().asks.unfolded.contains(&key);
    let when = bits::when(s.now(), one.at);
    let missed = settled::missed(s, &one.id);
    let says = match missed {
        Some(missed) => missed.to_owned(),
        None if one.same => format!("Denied at {when}, because you didn't answer"),
        None => format!("Denied at {when}, because you didn't answer. If you allow it, the agent asks once more"),
    };
    let says = bits::note(look, says).wrap_anywhere();
    let folder = types::unseen::name(&one.folder);
    let place = match s.store().session(&one.root) {
        Some(root) if *root.directory != *one.folder => {
            bits::note(look, format!("In another folder: {folder}")).color(look.waits)
        }
        _ => bits::note(look, format!("In {folder}")),
    };
    let says = if missed.is_some() { says.color(look.waits) } else { says };
    let shown = rune::text(words.clone()).font(text::BODY).color(look.text).wrap_anywhere();
    let shown = if open { shown.selectable(true) } else { shown.max_lines(LINES) };
    let live = !s.store().answering(&one.id);
    let allow = if open {
        answer::<H>(look, one, true, live)
    } else {
        let unfolds = key.clone();
        asks::small(look, &format!("show-{key}"), "Show all").on_press(move |s: &mut H, _: &mut Tx| {
            s.projects_mut().asks.unfolded.insert(unfolds.clone());
        })
    };
    let buttons = row().shrink_by(0.0).gap(space::S).child(answer::<H>(look, one, false, live)).child(allow);
    row()
        .key(key)
        .role("group")
        .label(words)
        .w_full()
        .shrink_by(0.0)
        .flex_wrap()
        .items_center()
        .gap(space::S)
        .child(col().grow(1.0).flex_basis(ROOM).min_w(0.0).child(shown).child(place.wrap_anywhere()).child(says))
        .child(buttons)
}

/// A click that came too soon after the button came to its place isn't meant for it.
fn answer<H: ProjectsHost>(look: &Look, one: &Denied, allow: bool, live: bool) -> El {
    let key = format!("{}-{}", if allow { "allow" } else { "no" }, one.id);
    let button = asks::small(look, &key, if allow { "Allow" } else { "No" });
    if !live {
        return button.opacity(0.5).disabled(true).focusable(false);
    }
    let (request, pressed) = (one.id.clone(), key.clone());
    let button = button.on_press(move |s: &mut H, _: &mut Tx| {
        if !settled::settled(s, &pressed) {
            return settled::miss(s, &request, &pressed);
        }
        s.send(Command::AnswerLate { request: request.clone(), allow });
    });
    settled::follow::<H>(button, key)
}
