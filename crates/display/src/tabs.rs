//! The tabs of a side: what each does, their menu, and the list of all when the row has no room for them.

use host::keys;
use look::{Look, motion, size, space, text};
use rune::{DragPayload, El, PayloadHoverPhase, PopupItem, PopupMenu, Tx, col, el, row};
use rune_theme_opencode::icons;
use types::Item;

use crate::canvas::{Ask, Tab};
use crate::{DisplayHost, frame, shortcuts, term, terminals, web};

/// A tab on its way to another place.
#[derive(Clone, Debug, PartialEq)]
struct Carried {
    session: String,
    tab: String,
}

/// What the user drags, and what is under it.
#[derive(Default)]
pub struct Dragged {
    is: bool,
    over: Option<Place>,
}

/// Where a tab can be dropped.
#[derive(Clone, Debug, PartialEq)]
enum Place {
    /// On this tab: it goes to its place, and that one makes room.
    Tab(String),
    /// At the end of this side.
    End(usize),
    /// On a side of its own.
    Beside,
}

/// Has `on` take a tab of `session` that is dropped there.
fn takes<H: DisplayHost>(on: El, session: &str, place: Place) -> El {
    let (of, here, over) = (session.to_owned(), session.to_owned(), place.clone());
    on.accepts_payload(move |_: &H, payload| {
        payload.downcast_ref::<Carried>().is_some_and(|carried| carried.session == of)
    })
    .on_payload_hover(move |s: &mut H, hover, _: &mut Tx| {
        let now = &mut s.display_mut().dragged.over;
        if hover.phase() != PayloadHoverPhase::Leave {
            *now = Some(over.clone());
        } else if now.as_ref() == Some(&over) {
            *now = None;
        }
    })
    .on_payload_drop_as(move |s: &mut H, carried: &Carried, _, _: &mut Tx| drops(s, &here, &carried.tab, &place))
}

/// The user drops the tab `tab` at `place`.
fn drops<H: DisplayHost>(s: &mut H, session: &str, tab: &str, place: &Place) {
    let Some(canvas) = s.display().canvases.get(session) else { return };
    let at = |id: &str| {
        let sides = canvas.sides.iter().enumerate();
        sides
            .flat_map(|(side, tabs)| tabs.tabs.iter().enumerate().map(move |(at, tab)| (side, at, tab)))
            .find(|(.., tab)| tab.id == id)
            .map(|(side, at, _)| (side, at))
    };
    let Some(from) = at(tab) else { return };
    let (side, before) = match place {
        Place::Tab(on) if on == tab => return,
        Place::Tab(on) => {
            let Some((side, to)) = at(on) else { return };
            // From the left it goes behind that one, or it would never get to the end.
            let passes = from.0 == side && from.1 < to;
            let next = canvas.sides[side].tabs.get(to + 1).map(|tab| tab.id.clone());
            (side, if passes { next } else { Some(on.clone()) })
        }
        // A row for both sides ends with the last one.
        Place::End(_) if !frame::has_room(s.display(), session) => (canvas.sides.len() - 1, None),
        Place::End(side) => (*side, None),
        Place::Beside => (canvas.sides.len(), None),
    };
    crate::ask(s, session, Ask::Move { tab: tab.to_owned(), side, before });
}

/// The free room behind the tabs of the side `at`, where one can be dropped too.
pub fn end<H: DisplayHost>(s: &H, session: &str, at: usize) -> El {
    let is_over = s.display().dragged.over == Some(Place::End(at));
    let room = el().key(format!("end-of-tabs-{at}")).h_full().grow(1.0).min_w(0.0);
    let room = if is_over { room.fill(s.look().selected) } else { room };
    takes::<H>(room, session, Place::End(at))
}

/// While a tab is dragged, the right half of the only side takes it, and becomes a side of its own.
pub fn half<H: DisplayHost>(s: &H, session: &str) -> Option<El> {
    let state = s.display();
    let has_more =
        state.canvases.get(session).is_some_and(|canvas| canvas.sides.len() == 1 && canvas.tabs().count() > 1);
    let is_offered = state.dragged.is && has_more && frame::has_room(state, session);
    is_offered.then(|| {
        let look: &Look = s.look();
        let is_over = state.dragged.over == Some(Place::Beside);
        let half = el().key("half").grow(1.0).min_w(0.0).h_full();
        let half = if is_over { half.fill(look.accent.alpha(0.18)) } else { half };
        let half = takes::<H>(half, session, Place::Beside);
        row().w_full().h_full().child(rune::spacer()).child(half).pin(
            Some(0.0),
            Some(size::HEADING),
            Some(0.0),
            Some(0.0),
        )
    })
}

/// The menu of the other mouse button on the tab `id`.
fn menu<H: DisplayHost>(s: &mut H, session: &str, id: &str, at: (f32, f32), tx: &mut Tx) {
    let Some(canvas) = s.display().canvases.get(session) else { return };
    let Some(side) = canvas.sides.iter().find(|side| side.tabs.iter().any(|tab| tab.id == id)) else { return };
    let item = side.tabs.iter().find(|tab| tab.id == id).expect("it is on this side").item.clone();
    let others: Vec<(String, Item)> =
        side.tabs.iter().filter(|tab| tab.id != id).map(|tab| (tab.id.clone(), tab.item.clone())).collect();
    let split = canvas.sides.len() > 1;
    let mut menu = PopupMenu::new()
        .item(PopupItem::new("close", "Close").badge(keys::CLOSE.shown()))
        .item(PopupItem::new("others", "Close the others").enabled(!others.is_empty()));
    if split || !others.is_empty() {
        menu = menu.item(PopupItem::new("beside", if split { MOVE } else { BESIDE }));
    }
    // A running terminal gets Copy, Paste and End it here too, like its pane's menu (term.rs), so there is a way with the
    // mouse even when a program in the pane has taken the right button. "copy" is already an id above, so these differ.
    let terminal = match &item {
        Item::Terminal { name, id } => {
            terminals::find(s, session, name, id.as_deref()).ok().filter(|one| one.runs).map(|one| one.id.clone())
        }
        _ => None,
    };
    if let Some(terminal) = &terminal {
        menu = menu.separator();
        if term::has_selection(s, terminal) {
            menu = menu.item(PopupItem::new("copy-selection", "Copy"));
        }
        menu = menu.item(PopupItem::new("paste", "Paste")).item(PopupItem::new("end", "End it"));
    }
    let copies = copies(s, session, id, &item);
    if let Some((words, _)) = &copies {
        menu = menu.separator().item(PopupItem::new("copy", *words));
    }
    let can = s.display().closed.iter().any(|(of, _)| of == session);
    menu = menu.separator().item(PopupItem::new("reopen", REOPEN).badge(keys::REOPEN.shown()).enabled(can));
    let (session, id) = (session.to_owned(), id.to_owned());
    tx.popup_menu(menu, at, move |s: &mut H, picked, tx: &mut Tx| match picked {
        Some("close") => shortcuts::close(s, &session, &id, &item),
        Some("others") => others.iter().for_each(|(id, item)| shortcuts::close(s, &session, id, item)),
        Some("beside") => crate::show(s, &session, item, host::Beside::Side, tx),
        Some("copy") => copies.into_iter().for_each(|(_, words)| tx.copy(words)),
        Some("copy-selection") => {
            if let Some(terminal) = &terminal {
                term::copy_selection(s, terminal, tx);
            }
        }
        // Pasting into a terminal that nobody sees could run a command unseen, so bring the tab to the front first.
        Some("paste") => {
            if let Some(terminal) = &terminal {
                shortcuts::open(s, &session, &id, &item);
                term::paste_clipboard::<H>(terminal, tx);
            }
        }
        Some("end") => {
            if let Some(terminal) = &terminal {
                term::end_terminal(s, terminal);
            }
        }
        Some("reopen") => shortcuts::reopen(s, &session, tx),
        _ => {}
    });
}

pub const MOVE: &str = "Move to the other side";
pub const BESIDE: &str = "Show beside the others";
const REOPEN: &str = "Reopen the closed tab";

/// What of a tab can be copied: what it is called, and the words.
fn copies<H: DisplayHost>(s: &H, session: &str, id: &str, item: &Item) -> Option<(&'static str, String)> {
    match item {
        Item::File { path, .. } => Some(("Copy the path", path.clone())),
        Item::Folder { path } if !path.is_empty() => Some(("Copy the path", path.clone())),
        Item::Web { address, .. } => {
            let address =
                web::address_of(s, session, id).or_else(|| s.display().mine.address(address).map(str::to_owned));
            Some(("Copy the address", address?))
        }
        _ => None,
    }
}

/// The keys under which the width of the row's room and that of all its tabs are kept.
pub fn room_key(session: &str, at: usize) -> String {
    format!("room-of-tabs-{session}-{at}")
}

pub fn all_key(session: &str, at: usize) -> String {
    format!("all-tabs-{session}-{at}")
}

/// The button with the list of all tabs, when the row has no room for them.
pub fn list<H: DisplayHost>(s: &H, session: &str, at: usize, tabs: &[&Tab], open: Option<&str>) -> Option<El> {
    let wide = |key: &str| s.display().rooms.get(key).map(|[wide, _]| *wide);
    let (room, all) = (wide(&room_key(session, at))?, wide(&all_key(session, at))?);
    let is_cut = all > room + 1.0;
    let key = format!("all-tabs-{at}");
    let names = tabs.iter().map(|tab| (tab.id.clone(), frame::title(s, session, &tab.item), tab.item.clone()));
    let names: Vec<_> = names.collect();
    let (session, open, from) = (session.to_owned(), open.map(str::to_owned), key.clone());
    let button = look::icon_button(s.look(), &key, "All tabs", &icons::CHEVRON_DOWN);
    let button = button.on_press(move |_: &mut H, tx: &mut Tx| {
        let items = names.iter().map(|(id, name, _)| PopupItem::new(id, name).checked(open.as_ref() == Some(id)));
        let (session, names) = (session.clone(), names.clone());
        tx.popup_menu(PopupMenu::new().items(items), from.clone(), move |s: &mut H, picked, _: &mut Tx| {
            let picked = picked.and_then(|picked| names.iter().find(|(id, ..)| id == picked));
            picked.into_iter().for_each(|(id, _, item)| shortcuts::open(s, &session, id, item));
        });
    });
    is_cut.then(|| row().key("list").shrink_by(0.0).pl(space::XS).child(button))
}

/// That nobody has seen it yet.
fn dot(look: &Look) -> El {
    el().size(space::S, space::S).radius(space::S / 2.0).fill(look.text).shrink_by(0.0)
}

/// `tab` in its row. `open`: it is in front there.
pub fn tab<H: DisplayHost>(s: &H, session: &str, tab: &Tab, open: bool) -> El {
    let look: &Look = s.look();
    let (color, line, ground) =
        if open { (look.text, look.accent, look.chat) } else { (look.muted, look.side, look.side) };
    let name = frame::title(s, session, &tab.item);
    // An agent showed it behind what the user looked at.
    let is_new = !open && s.display().canvases.is_unseen(session, &tab.id);
    let mark = is_new.then(|| {
        let tab = (session.to_owned(), tab.id.clone());
        dot(look).key("new").on_visible(move |s: &mut H, is, _: &mut Tx| {
            let marks = &mut s.display_mut().marks;
            _ = if is { marks.insert(tab.clone()) } else { marks.remove(&tab) };
        })
    });
    let close = {
        let (session, id, item) = (session.to_owned(), tab.id.clone(), tab.item.clone());
        let close =
            look::icon_button(look, &format!("close-{}", tab.id), &format!("Close {name}"), &icons::CLOSE_SMALL);
        close
            .size(look.icon, look.icon)
            .on_press(move |s: &mut H, _: &mut Tx| shortcuts::close(s, &session, &id, &item))
    };
    let label = row()
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .items_center()
        .gap(space::XS)
        .pl(space::M)
        .pr(space::XS)
        .children(mark)
        .child(
            rune::text(name.clone())
                .font(text::BODY)
                .color(if is_new { look.text } else { color })
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(close);
    let (session, id, item) = (session.to_owned(), tab.id.clone(), tab.item.clone());
    let place = Place::Tab(id.clone());
    let ground = if s.display().dragged.over.as_ref() == Some(&place) { look.hover } else { ground };
    let carried = Carried { session: session.clone(), tab: id.clone() };
    let of = session.clone();
    let (closes, asks) = ((session.clone(), id.clone(), item.clone()), (session.clone(), id.clone()));
    let tab = row()
        .key(format!("tab-{}", tab.id))
        .role("tab")
        .label(if is_new { format!("{name}, new") } else { name })
        .a11y_selected(open)
        .focusable(true)
        .no_focus_ring()
        .h_full()
        .shrink_by(0.0)
        .max_w(230.0)
        .min_w(64.0)
        .fill(ground)
        .hover(if open { look.chat } else { look.selected })
        .matched(frame::name_of(&tab.item))
        .matched_motion(motion::TURN)
        .transition(motion::arrive())
        .child(col().h_full().grow(1.0).min_w(0.0).child(row().w_full().h(2.0).shrink_by(0.0).fill(line)).child(label))
        .child(look::line_down(look))
        .child(look::ring_over(look, &format!("tab-{}", tab.id)))
        .on_press(move |s: &mut H, _: &mut Tx| shortcuts::open(s, &session, &id, &item))
        .on_middle_press(move |s: &mut H, _: &mut Tx| shortcuts::close(s, &closes.0, &closes.1, &closes.2))
        .on_secondary_press(move |s: &mut H, at, tx: &mut Tx| menu(s, &asks.0, &asks.1, (at.x, at.y), tx))
        .on_drag_payload(move |_: &H| Some(DragPayload::new(carried.clone())))
        .on_payload_drag_start(|s: &mut H, _, _: &mut Tx| s.display_mut().dragged.is = true)
        .on_payload_drag_end(|s: &mut H, _, _: &mut Tx| s.display_mut().dragged = Dragged::default());
    takes::<H>(tab, &of, place)
}
