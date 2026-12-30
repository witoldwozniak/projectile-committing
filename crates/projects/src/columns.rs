//! The chat and the display beside each other. Either can be in the center, and both glide to their new places.

use host::{Place, keys};
use look::motion::From;
use look::{Ringed, motion, size, space, text};
use rune::{Cursor, El, Key, Phase, Tx, col, el, row, spacer};

use crate::finder::{self, Mode};
use crate::rename::{self, At};
use crate::{ProjectsHost, bits, keep, travel};

/// A window with less room than this shows the chat or the display, not both.
pub const BOTH: f32 = 760.0;
/// The least that each of them gets.
const LEAST: f32 = 340.0;
/// What the column in the center gets until the user moves the line.
const CENTER: f32 = 0.55;
/// How long the cover stays before it fades, in seconds: a frame or two.
const COVERED: f64 = 0.03;
/// In a narrow heading this much more gives way before the name does.
const FIRST: f32 = 1e3;
/// How far an arrow key moves the line.
const STEP: f32 = 0.02;

const CHAT: (&str, &str, &str) = ("chat-column", "main", "Chat");
const DISPLAY: (&str, &str, &str) = ("display-column", "complementary", "Display");
/// The keys of both.
pub const COLUMNS: [&str; 2] = [CHAT.0, DISPLAY.0];

fn column<H: ProjectsHost>(s: &H, (key, role, says): (&str, &'static str, &str), content: El) -> El {
    let column = col().key(key.to_owned()).role(role).label(says.to_owned()).h_full().min_w(0.0).fill(s.look().chat);
    column.child(content.w_full().grow(1.0).min_h(0.0))
}

/// Only one of the columns, in a window without room for both. It has the same place in the tree as beside the other one:
/// elsewhere Rune would take it for a new one, and what stands in it would lose the keyboard.
pub fn one<H: ProjectsHost>(s: &H, content: El, is_display: bool) -> El {
    let column = column(s, if is_display { DISPLAY } else { CHAT }, content);
    // It takes the room that the other one leaves, and gives it back.
    let column = column.grow(1.0).flex_basis(0.0).motion(motion::GLIDE);
    row().key("columns").w_full().h_full().min_w(0.0).child(column)
}

/// Both columns, in the user's order. `room` is the width that they share, at least [`BOTH`].
pub fn view<H: ProjectsHost>(s: &H, room: f32, chat: El, display: El) -> El {
    let look = s.look();
    let kept = s.projects().kept();
    let center = (share(s, room) * room).round();
    let place = |column: El, in_center: bool| {
        let column = if in_center { column.w(center).shrink_by(0.0) } else { column.grow(1.0).flex_basis(0.0) };
        column.motion(motion::GLIDE)
    };
    let chat = place(column(s, CHAT, chat), !kept.swapped);
    // It opens from its side of the window. With the whole page it comes as a part of that. Its ground is there at once, or
    // the end of the chat would shine through until that has made room.
    let display = match travel::now(s) {
        Some(_) => display,
        None => motion::comes(display, Some(if kept.swapped { From::Left } else { From::Right })),
    };
    let ground = column(s, DISPLAY, display).clip_x().transition(rune::Transition::none());
    let display = place(ground, kept.swapped);
    let (first, second) = if kept.swapped { (display, chat) } else { (chat, display) };
    let grip = el()
        .key("divider")
        .role("separator")
        .label("Resize the chat and the display")
        .focusable(true)
        .ring(look)
        .pin(Some(-3.0), Some(0.0), None, Some(0.0))
        .w(7.0)
        .cursor(Cursor::ResizeColumn)
        .hover(look.accent)
        .press(look.accent)
        .on_drag(move |s: &mut H, drag, tx: &mut Tx| {
            match drag.phase {
                Phase::Down if drag.clicks == 2 => {
                    keep(s, |kept| kept.share = None);
                    s.projects_mut().share = None;
                    return;
                }
                Phase::Down => drag.data = share(s, room),
                Phase::Move => s.projects_mut().share = Some(fits(drag.data + drag.dx / room, room)),
                Phase::Up => {
                    if let Some(share) = s.projects_mut().share.take() {
                        keep(s, |kept| kept.share = Some(share));
                    }
                }
            }
            tx.instant();
        })
        .on_key(move |s: &mut H, ev, tx: &mut Tx| {
            let by = match ev.key {
                Key::Left => -STEP,
                Key::Right => STEP,
                _ => return false,
            };
            let share = fits(share(s, room) + by, room);
            keep(s, |kept| kept.share = Some(share));
            tx.instant();
            true
        });
    let line = look::line_down(look).child(grip);
    let cover = s
        .projects()
        .covered
        .map(|_| el().key("cover").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(look.chat).a11y_hidden());
    row().key("columns").w_full().h_full().min_w(0.0).child(first).child(line).child(second).children(cover)
}

/// Whether Rune's path `path` leads into the column with the display.
pub fn is_in_display(path: &str) -> bool {
    path.split('/').any(|part| part == DISPLAY.0)
}

/// Which column has the keyboard: whether it is the display. `None`: neither.
pub fn typing_in_display(tx: &Tx) -> Option<bool> {
    let within = |key: &str| tx.focus_within(key);
    within(DISPLAY.0).then_some(true).or_else(|| within(CHAT.0).then_some(false))
}

fn fits(share: f32, room: f32) -> f32 {
    let least = (LEAST / room).min(0.5);
    share.clamp(least, 1.0 - least)
}

/// How much of `room` the column in the center gets.
fn share<H: ProjectsHost>(s: &H, room: f32) -> f32 {
    fits(s.projects().share.or(s.projects().kept().share).unwrap_or(CENTER), room)
}

pub fn swap<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    keep(s, |kept| kept.swapped = !kept.swapped);
    if s.projects().still.get() {
        // Rune puts both in their new places at once then. A cover hides that and fades away.
        let until = s.clock() + COVERED;
        s.projects_mut().covered = Some(until);
        tx.instant();
    }
}

/// Takes the cover away once it was drawn. Rune fades it out.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let Some(until) = s.projects().covered else { return false };
    let left = until - s.clock();
    if left > 0.0 {
        tx.wake_after(std::time::Duration::from_secs_f64(left));
        return false;
    }
    s.projects_mut().covered = None;
    true
}

/// Lays the channels over the session, in a window without room for them beside it.
fn to_channels<H: ProjectsHost>(s: &H) -> Option<El> {
    s.projects().narrow.get().then(|| {
        let help = format!("Show the channels ({})", keys::CHANNELS.shown());
        look::icon_button(s.look(), "show-channels", &help, &bits::CHANNELS)
            .on_press(|s: &mut H, _: &mut Tx| crate::toggle_channels(s))
    })
}

/// What stands over the display while it has the place of the chat of `session`: the way back to that.
pub fn alone<H: ProjectsHost>(s: &H, session: &str, to_chat: fn(&mut H, &mut Tx)) -> El {
    let look = s.look();
    let back = look::main(look, look::button(look, "show-chat", "Back to the chat"))
        .on_press(move |s: &mut H, tx: &mut Tx| to_chat(s, tx));
    let bar = row().key("heading").w_full().h(size::HEADING).items_center().gap(space::S).px(space::M);
    let name = rune::text(s.name(session)).font(text::HEADING).color(look.text).truncate();
    let bar = bar.children(to_channels(s)).child(back).child(name);
    col().w_full().shrink_by(0.0).child(bar).child(look::line_across(look))
}

/// The heading of the chat of `session`. `to_display` is there while the display isn't, and shows it. `roomy`: the window has
/// room for both.
pub fn heading<H: ProjectsHost>(s: &H, session: &str, to_display: Option<fn(&mut H, &mut Tx)>, roomy: bool) -> El {
    let alone = to_display.is_some();
    let look = s.look();
    let root = s.store().root(session).to_owned();
    // A thread says whose it is, and that leads there.
    let from = (root != session).then(|| {
        let name = s.name(&root);
        let words = bits::note(look, format!("started by #{name}")).truncate().min_w(0.0).shrink();
        bits::pressable(look, "to-conversation", format!("Open {name}"))
            .h(bits::low(look, size::LOW))
            .px(space::XS)
            .min_w(0.0)
            .shrink_by(FIRST)
            .child(words)
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Session(root.clone()), tx))
    });
    let to_display = to_display.map(|show| {
        look::icon_button(look, "show-display", "Show the display", &bits::DISPLAY)
            .on_press(move |s: &mut H, tx: &mut Tx| show(s, tx))
    });
    let swap = (!alone).then(|| {
        look::icon_button(look, "swap", &format!("Swap the chat and the display ({})", keys::SWAP.shown()), &bits::SWAP)
            .on_press(|s: &mut H, tx: &mut Tx| swap(s, tx))
    });
    let search = bits::pressable(look, "search", format!("Search ({})", keys::SEARCH.shown()))
        .h(bits::low(look, size::LOW))
        .w(if roomy { 150.0 } else { size::LOW })
        .shrink_by(0.0)
        .px(6.0)
        .gap(space::S)
        .fill(look.side)
        .border(size::LINE, look.line)
        .child(bits::glyph(look, &bits::SEARCH, size::SMALL_SIGN))
        .children(roomy.then(|| bits::note(look, "Search")))
        .on_press(|s: &mut H, tx: &mut Tx| finder::open(s, Mode::Search, tx));
    // An agent changes the files of this folder, whatever the project beside it is called.
    let works_in = s.store().session(session).map(|info| &*info.directory).or_else(|| s.folder(session));
    let elsewhere = works_in.filter(|folder| s.store().home(session).is_some_and(|home| home != *folder));
    let elsewhere = elsewhere.map(|folder| {
        let short = folder.trim_end_matches('/').rsplit('/').next().unwrap_or(folder);
        let words = bits::note(look, format!("in {short}")).truncate().min_w(0.0).shrink_by(FIRST);
        words.help(folder.to_owned()).key("works-in")
    });
    let renamed = session.to_owned();
    let name = rename::field(s, session, At::Heading).unwrap_or_else(|| {
        let name = rune::text(rename::name(s, session)).font(text::HEADING).color(look.text).truncate();
        row().key("name").min_w(0.0).shrink().child(name).on_double_press(move |s: &mut H, tx: &mut Tx| {
            rename::begin(s, &renamed, At::Heading, None, tx);
        })
    });
    let bar = row()
        .key("heading")
        .w_full()
        .h(size::HEADING)
        .shrink_by(0.0)
        .items_center()
        .gap(space::S)
        .px(space::L)
        .children(to_channels(s))
        .child(rune::text("#").font(text::HEADING).color(look.muted))
        .child(name)
        .children(from)
        .children(elsewhere)
        .child(spacer())
        .children(to_display)
        .children(swap)
        .child(search);
    col().w_full().shrink_by(0.0).child(bar).child(look::line_across(look))
}
