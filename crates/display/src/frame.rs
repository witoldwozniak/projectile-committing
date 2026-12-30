//! The frame of the display: tabs, two sides beside each other when there is room, the sheet with what can be opened, and
//! the dialog over the window.

use look::{Look, corner, motion, size, space, text};
use rune::memo::layout_size;
use rune::{El, Key, KeyEvent, Mods, Tx, col, el, row};
use rune_core::time::Instant;
use rune_kit::{MinApplies, SplitAxis, SplitPane};
use rune_theme_opencode::icons;
use types::Item;
use types::tracker::{Content, Record};

use crate::canvas::{Ask, Canvas, Missing, Side, Tab};
use crate::{
    DisplayHost, State, attached, browse, changes, files, filing, folder, offers, opened, shown, term, terminals, web,
};

/// The least width in which two things stand beside each other.
const BOTH: f32 = 2.0 * size::BESIDE + size::LINE;

pub fn key(session: &str) -> String {
    format!("display-{session}")
}

/// The tabs that are on screen: the one in front of each side, or without room only where something was opened last.
pub fn fronts<'a>(state: &State, canvas: &'a Canvas, session: &str) -> Vec<&'a Tab> {
    if state.rooms.get(&key(session)).is_some_and(|[width, _]| *width >= BOTH) {
        return canvas.sides.iter().map(Side::front).collect();
    }
    canvas.sides.get(canvas.front).map(Side::front).into_iter().collect()
}

/// What `session` shows.
pub fn view<H: DisplayHost>(s: &H, session: &str) -> El {
    let look: &Look = s.look();
    let canvases = &s.display().canvases;
    let content = match (canvases.get(session), canvases.missing(session)) {
        (_, Some(Missing::NoPlugin)) => note(
            look,
            "Nothing can show here",
            "The chat works, but this OpenCode server runs without the app's plugin, which the app brings along when you \
             open it from its icon.",
        ),
        (None, Some(Missing::Failed(why))) => note(look, "The display didn't load. It tries again by itself.", why),
        (None, None) => col(),
        (Some(canvas), _) => sides(s, session, canvas),
    };
    let display = col().role("region").label("Display").w_full().h_full().fill(look.chat).child(content);
    let display = display.children(filing::view(s));
    crate::measured::<H>(display, key(session))
}

fn sides<H: DisplayHost>(s: &H, session: &str, canvas: &Canvas) -> El {
    let look: &Look = s.look();
    // In the same place as with another beside it, so that nothing fades when that one comes or goes.
    let alone = |side: El| col().w_full().h_full().child(side.key("side-0"));
    let (Some(first), second) = (canvas.sides.first(), canvas.sides.get(1)) else {
        return alone(side(s, session, 0, &[], None, false));
    };
    let Some(second) = second else {
        return alone(side(s, session, 0, &first.tabs.iter().collect::<Vec<_>>(), Some(&first.open), false));
    };
    let Some([width, height]) = layout_size(&key(session)).filter(|[width, _]| *width >= BOTH) else {
        // Folded into one: all tabs, and in front what was opened last.
        let all: Vec<&Tab> = canvas.tabs().collect();
        return alone(side(s, session, 0, &all, Some(&canvas.sides[canvas.front].open), false));
    };
    let least = size::BESIDE / width;
    let ratio = s.display().canvases.ratio(session).clamp(least, 1.0 - least);
    let left = ((width - size::LINE) * ratio).round();
    let part = |at: usize, side: &Side| {
        self::side(s, session, at, &side.tabs.iter().collect::<Vec<_>>(), Some(&side.open), true)
    };
    let moved = |ratio: Option<f32>| {
        let session = session.to_owned();
        move |s: &mut H, to: f32, tx: &mut Tx| {
            let directory = s.directory(&session).unwrap_or_default();
            let ratio = ratio.unwrap_or(to);
            let before = s.display_mut().canvases.move_divider(&session, &directory, ratio, Instant::now());
            if let Some(before) = before {
                crate::put(s, before);
            }
            tx.instant();
        }
    };
    let (dragged, centered) = (moved(None), moved(Some(0.5)));
    // The sides stand beside each other in one parent and the divider lies above them, so neither is made anew when the
    // other comes or goes, and both keep where the user was.
    let divider = SplitPane::new(SplitAxis::Horizontal, ratio, col(), col())
        .key(format!("divider-{session}"))
        .min_sizes(size::BESIDE, size::BESIDE)
        .min_applies(MinApplies::Changes)
        .divider_width(size::LINE)
        .tab_stop(true)
        .divider_color(look.line)
        .on_change_tx(move |s: &mut H, to, tx| dragged(s, to, tx))
        .on_double_press_tx(move |s: &mut H, tx| centered(s, 0.5, tx))
        .build(&look.kit());
    let place = |part: El, x: f32, width: f32| part.pin(Some(x), Some(0.0), None, None).w(width).h(height);
    let right = place(part(1, second).key("side-1"), left + size::LINE, width - left - size::LINE);
    col()
        .w_full()
        .h_full()
        .child(place(part(0, first).key("side-0"), 0.0, left))
        .child(right.transition(motion::arrive()))
        .child(divider.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
}

/// Something about what is shown that it doesn't show by itself.
pub fn told(look: &Look, words: &str) -> El {
    let line = row().role("alert").w_full().shrink_by(0.0).px(space::M).py(space::XS).fill(look.raised);
    line.child(rune::text(words.to_owned()).font(text::SMALL).color(look.waits).wrap().grow(1.0).min_w(0.0))
}

/// Something about what is shown below, which the user should know before they trust it.
pub fn warning(look: &Look, words: &str) -> El {
    let words = rune::text(format!("{words} It may do something else than it seems to.")).font(text::SMALL);
    let line = row().key("warning").role("alert").w_full().shrink_by(0.0).px(space::M).py(space::XS).fill(look.raised);
    line.child(words.color(look.waits).wrap().grow(1.0).min_w(0.0))
}

/// The key of the tabs of a side.
pub fn strip_key(session: &str, at: usize) -> String {
    format!("tabs-{session}-{at}")
}

/// The keys of the parts of the display that is on screen: the tabs of each side, and what is in front there.
pub fn parts<H: DisplayHost>(s: &H) -> Vec<String> {
    let Some(session) = s.here() else { return Vec::new() };
    let state = s.display();
    let Some(canvas) = state.canvases.get(&session) else { return Vec::new() };
    let fronts = fronts(state, canvas, &session).into_iter();
    let parts = fronts
        .enumerate()
        .flat_map(|(at, tab)| {
            let place = Some(shown::place_key(&format!("{session}/{}", tab.id)));
            let place = place.filter(|_| !matches!(tab.item, Item::Folder { .. }));
            [Some(strip_key(&session, at)), browse::part(s, &session, at, &tab.item), place]
        })
        .flatten();
    parts.collect()
}

/// Tabs, and under them what is in front.
fn side<H: DisplayHost>(s: &H, session: &str, at: usize, tabs: &[&Tab], open: Option<&str>, split: bool) -> El {
    let look: &Look = s.look();
    let strip = tabs.iter().map(|tab| self::tab(s, session, tab, Some(&*tab.id) == open));
    let plus = look::icon_button(
        look,
        if at == 0 { "display-plus" } else { "display-plus-right" },
        "Open something",
        &icons::PLUS_SMALL,
    )
    .on_press({
        let (session, open) = (session.to_owned(), open.map(str::to_owned));
        move |s: &mut H, _: &mut Tx| {
            let plus = &mut s.display_mut().plus;
            if plus.remove(&session) == Some(at) {
                return;
            }
            plus.insert(session.clone(), at);
            // What is opened goes to the side in front, so the side of this button has to be that.
            let other = s.display().canvases.get(&session).is_some_and(|canvas| split && canvas.front != at);
            if let Some(tab) = open.clone().filter(|_| other) {
                s.display_mut().canvases.open(&session, &tab);
                crate::ask(s, &session, Ask::Open { tab });
            }
        }
    });
    let front = tabs.iter().find(|tab| Some(&*tab.id) == open);
    let over = front.filter(|_| tabs.len() > 1 || split).map(|tab| {
        let words = if split { "Move to the other side" } else { "Show beside the others" };
        let (session, item) = (session.to_owned(), tab.item.clone());
        look::icon_button(look, "display-beside", words, &icons::LAYOUT_RIGHT).on_press(
            move |s: &mut H, tx: &mut Tx| {
                crate::show(s, &session, item.clone(), host::Beside::Side, tx);
            },
        )
    });
    let files = front.and_then(|tab| browse::button(s, at, &tab.item));
    // The tabs scroll when they need more room than there is, and what is beside them stays.
    let scrolled = row().key(strip_key(session, at)).h_full().shrink_by(1.0).min_w(0.0).scroll_x().scroll_x_wheel(true);
    let scrolled = scrolled.children(strip);
    // What an agent showed and nobody can see.
    let is_beyond = |tab: &&&Tab| {
        let looks = s.display().beyond.get(&(session.to_owned(), tab.id.clone()));
        Some(&*tab.id) != open && looks == Some(&crate::LOOKS)
    };
    let beyond: Vec<&&Tab> = tabs.iter().filter(is_beyond).collect();
    let beyond = beyond.first().map(|first| {
        let to = format!("tab-{}", first.id);
        let says = match beyond.len() {
            1 => "1 new tab is out of sight".to_owned(),
            many => format!("{many} new tabs are out of sight"),
        };
        look::button(look, &format!("beyond-{at}"), &format!("{} new", beyond.len()))
            .label(says.clone())
            .help(says)
            .h(look.icon)
            .px(space::S)
            .ml(space::XS)
            // Whoever is writing goes on there.
            .preserve_focus_on_press(true)
            .on_press(move |_: &mut H, tx: &mut Tx| tx.scroll_into_view(to.clone()))
    });
    let strip = row()
        .key("tabs")
        .role("tablist")
        .w_full()
        .h(size::HEADING)
        .shrink_by(0.0)
        .items_center()
        .fill(look.side)
        .child(scrolled)
        .children(beyond)
        .child(row().key("plus").shrink_by(0.0).px(space::XS).child(plus))
        .child(rune::spacer())
        .children(files.map(|files| row().key("files").shrink_by(0.0).child(files)))
        .children(over.map(|over| row().key("beside").shrink_by(0.0).pr(space::XS).child(over)));
    let empty = tabs.is_empty();
    let is_offering = empty || s.display().plus.get(session) == Some(&at);
    let sheet = is_offering.then(|| {
        let (sheet, session) = (offers::view(s, session, empty), session.to_owned());
        // Without a tab there is nothing under it to go back to.
        if empty {
            sheet
        } else {
            sheet.on_escape(move |s: &mut H, _: &mut Tx| {
                s.display_mut().plus.remove(&session);
            })
        }
    });
    let content = front.map(|tab| {
        let content = browse::with_tree(s, session, at, tab, || content(s, session, Some(&tab.id), &tab.item));
        col().w_full().h(0.0).grow(1.0).min_h(0.0).child(content)
    });
    col()
        .w_full()
        .h_full()
        .child(strip)
        .child(look::line_across(look))
        .children(sheet)
        .children((!empty && is_offering).then(|| look::line_across(look)))
        .children(content)
        .children((at == 0).then(|| s.notice(session)).flatten())
}

/// That nobody has seen it yet.
fn dot(look: &Look) -> El {
    el().size(space::S, space::S).radius(space::S / 2.0).fill(look.text).shrink_by(0.0)
}

fn tab<H: DisplayHost>(s: &H, session: &str, tab: &Tab, open: bool) -> El {
    let look: &Look = s.look();
    let (color, line, ground) =
        if open { (look.text, look.accent, look.chat) } else { (look.muted, look.side, look.side) };
    let name = title(s, session, &tab.item);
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
        close.size(look.icon, look.icon).on_press(move |s: &mut H, _: &mut Tx| {
            files::closes(s, &session, &item);
            crate::ask(s, &session, Ask::Close { tab: id.clone() });
        })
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
    row()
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
        .matched(name_of(&tab.item))
        .matched_motion(motion::TURN)
        .transition(motion::arrive())
        .child(col().h_full().grow(1.0).min_w(0.0).child(row().w_full().h(2.0).shrink_by(0.0).fill(line)).child(label))
        .child(look::line_down(look))
        .child(look::ring_over(look, &format!("tab-{}", tab.id)))
        .on_press(move |s: &mut H, _: &mut Tx| {
            s.display_mut().canvases.open(&session, &id);
            crate::ask(s, &session, Ask::Open { tab: id.clone() });
            opened::by_user(s, &session, &item);
        })
}

/// What a card in the chat and the tab of the same thing share, so that one turns into the other (`El::matched`).
pub fn name_of(item: &Item) -> String {
    match item {
        // At whatever lines.
        Item::File { path, .. } => format!("item-file-{path}"),
        // The window may learn its id while the tab is there.
        Item::Terminal { name, .. } => format!("item-terminal-{name}"),
        item => format!("item-{}", serde_json::to_string(item).expect("an item has text keys only")),
    }
}

/// What a tab, or the dialog without one, shows.
fn content<H: DisplayHost>(s: &H, session: &str, tab: Option<&str>, item: &Item) -> El {
    let directory = s.directory(session).unwrap_or_default();
    let content = match item {
        Item::File { path, .. } => files::view(s, session, tab, &(directory, path.clone())),
        Item::Folder { path } => folder::view(s, session, &(directory, path.clone())),
        Item::Changes { since } => changes::view(s, session, &changes::Id::Since(directory, *since)),
        Item::Web { address, profile } => web::view(s, session, tab.unwrap_or("over"), address, *profile),
        Item::Terminal { name, id } => term::view(s, session, name, id.as_deref()),
        Item::Chat { session } => s.chat(session),
        // The page over it shows the same one. Twice under one name, the keyboard and what each has room for would be mixed up.
        Item::Duel { duel } if tab.is_some() && s.display().shows_whole(duel) => col().w_full().h_full(),
        Item::Duel { duel } => s.duel(duel),
        Item::Attached { .. } => attached::view(s, item),
        Item::Asked { request, path } => changes::view(s, session, &changes::Id::Asked(request.clone(), path.clone())),
    };
    let closed = tab.is_some_and(|tab| s.display().canvases.is_closed(session, tab)).then(|| {
        told(s.look(), "The agent closed this. It stays because you were in it, until you close it.").key("closed")
    });
    // With a key of its own, it stays the same when the line comes, and keeps the keyboard.
    let content = col().key("shown").w_full().grow(1.0).min_h(0.0).child(content);
    let content = col().w_full().h_full().children(closed).child(content);
    shown::placed::<H>(content, shown::key(session, tab))
}

/// What stands on the tab of `item`.
fn title<H: DisplayHost>(s: &H, session: &str, item: &Item) -> String {
    let last = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
    match item {
        Item::File { path, .. } => last(path),
        Item::Folder { path } if path.is_empty() => "Files".to_owned(),
        Item::Folder { path } => last(path),
        Item::Changes { since } => {
            let counts =
                s.display().changes.counts(&changes::Id::Since(s.directory(session).unwrap_or_default(), *since));
            counts.map_or_else(|| "Changes".to_owned(), |(more, less)| format!("Changes +{more} −{less}"))
        }
        Item::Web { address, .. } => {
            let Some(address) = s.display().mine.address(address) else { return "A page of yours".to_owned() };
            let host = address.split("://").last().unwrap_or(address);
            host.trim_end_matches('/').to_owned()
        }
        Item::Terminal { name, id } => {
            let found = terminals::find(s, session, name, id.as_deref()).ok();
            let mut called = terminals::called(s, session).into_iter();
            let called = called.find(|(one, _)| found.is_some_and(|found| found.id == one.id));
            called.map_or_else(|| look::unseen::spelled(name), |(_, called)| called)
        }
        Item::Chat { session } => format!("# {}", s.name(session)),
        Item::Duel { duel } => {
            let records = &s.store().records;
            let given = |record: &Record| match &record.content {
                Content::Duel(duel) => records.get(&duel.task),
                _ => None,
            };
            // Several can be open, and only what they are about tells them apart.
            match records.get(duel).and_then(given).map(|record| &record.content) {
                Some(Content::Task(task)) => {
                    format!("Duel: {}", task.goal.split_whitespace().collect::<Vec<_>>().join(" "))
                }
                _ => "Duel".to_owned(),
            }
        }
        Item::Attached { .. } => attached::title(s.store(), item),
        Item::Asked { path, .. } => last(path),
    }
}

/// The dialog over the window, with a file that a link led to. The window draws it above everything else.
pub fn layer<H: DisplayHost>(s: &H) -> Option<El> {
    let look: &Look = s.look();
    let (session, item) = s.display().over.as_ref()?;
    let has_tabs = s.display().canvases.missing(session) != Some(&Missing::NoPlugin);
    let move_there = {
        let (session, item) = (session.clone(), item.clone());
        look::button(look, "over-move", "Show on the display").on_press(move |s: &mut H, tx: &mut Tx| {
            crate::show(s, &session, item.clone(), host::Beside::Tab, tx);
        })
    };
    let close = look::icon_button(look, "over-close", "Close", &icons::CLOSE_SMALL);
    let heading = row()
        .w_full()
        .h(size::HEADING)
        .shrink_by(0.0)
        .items_center()
        .gap(space::S)
        .pl(space::L)
        .pr(space::S)
        .fill(look.side)
        .child(rune::text(title(s, session, item)).font(text::HEADING).color(look.text).truncate().grow(1.0).min_w(0.0))
        .children(attached::others(s, item))
        .children(has_tabs.then_some(move_there))
        .child(close.on_press(|s: &mut H, _: &mut Tx| crate::close_dialog(s)));
    let dialog = col()
        .key("over")
        .role("dialog")
        .label(title(s, session, item))
        .modal(true, |s: &mut H| {
            crate::close_over(s);
        })
        .on_key(|s: &mut H, ev: &KeyEvent, _: &mut Tx| match ev.key {
            Key::Left if ev.mods == Mods::NONE => attached::turn(s, true),
            Key::Right if ev.mods == Mods::NONE => attached::turn(s, false),
            _ => false,
        })
        .w_full()
        .h_full()
        .fill(look.chat)
        .radius(corner::MENU)
        .clip_rounded(corner::MENU)
        .border(size::LINE, look.line)
        .transition(motion::arrive())
        .child(heading)
        .child(look::line_across(look))
        .child(col().w_full().grow(1.0).min_h(0.0).child(content(s, session, None, item)));
    // The results of a duel stand side by side, and need all the room there is.
    let dialog = if matches!(item, Item::Duel { .. }) { dialog } else { dialog.max_w(920.0).max_h(820.0) };
    let ground = col()
        .key("over-ground")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .padding(space::XL)
        .fill(rune::Color::BLACK.alpha(0.6))
        .transition(rune::Transition::opacity());
    Some(ground.child(dialog))
}

/// The thin line of buttons above something.
pub fn bar(look: &Look) -> El {
    row()
        .w_full()
        .h(look.row + space::XS)
        .shrink_by(0.0)
        .items_center()
        .gap(space::S)
        .px(space::M)
        .border_sides([0.0, 0.0, size::LINE, 0.0], look.line)
}

/// Warns that the lines `hidden` have characters that nobody sees. They can hide words, or turn them around.
pub fn unseen(look: &Look, hidden: &[u32]) -> Option<El> {
    let words = || format!("Characters that you can't see are on {}.", crate::kind::named(hidden));
    (!hidden.is_empty()).then(|| warning(look, &words()))
}

/// What stands where there is nothing to show, and why.
pub fn note(look: &Look, title: &str, words: &str) -> El {
    let words = (!words.is_empty()).then(|| {
        rune::text(words.to_owned()).font(text::BODY).color(look.muted).wrap().max_w(380.0).align(rune::Align::Center)
    });
    col()
        .w_full()
        .h_full()
        .center()
        .gap(space::S)
        .px(space::XL)
        .child(rune::text(title.to_owned()).font(text::NAME).color(look.muted).wrap().align(rune::Align::Center))
        .children(words)
}
