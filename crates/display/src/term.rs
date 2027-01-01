//! Terminals: what runs in one on the server, drawn and typed into. OpenCode's `terminal` crate keeps the screen
//! (Ghostty's), and this is the only file that knows it.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use look::unseen::spelled;
use look::{Look, Ringed, space, text};
use rune::{
    Color, Drag, El, GridRow, Key, KeyEvent, Phase, PointerEvent, PopupItem, PopupMenu, Span, TextStyle, Tx,
    WheelEvent, col, el, row,
};
use terminal::{
    CellFlags, GhosttyKey, GridPoint, KeyAction, KeyInput, MouseBtn, MouseInput, MouseKind, Rgb, ScrollOp, SelectionOp,
    SessionStatus, TerminalConfig, TerminalRow, TerminalSession, TerminalSnapshot, TerminalTheme, UnderlineKind,
};
use types::agents::Terminal;
use types::{Command, Item};

use crate::{DisplayHost, Focus, Seen, frame, share, terminals};

/// How many lines above the screen can be scrolled back to.
const BACK: usize = 10_000;

/// The most one message to a terminal may carry. OpenCode's `terminal` crate sends a paste as one message and drops it
/// whole — not a byte reaches the program — when the message is over 1 MiB (`1 << 20` bytes). The pieces of a larger
/// paste are put back together before this limit (one worker step drains them into a single message), so it can't be
/// split from here without risking a silent loss. Rather than lose it without a word, a larger paste is refused with a
/// message and nothing is sent; splitting it for real would have to happen in the package, which this app only drives.
const PASTE_CAP: usize = 1 << 20;

/// The bytes the package wraps a paste in before it counts against `PASTE_CAP`, when the program can tell a paste from
/// keys ("bracketed paste"): `ESC[200~` before and `ESC[201~` after, six bytes each. So the text that still fits is
/// twelve bytes less than the limit, and a paste that ignores this overhead is dropped whole on the wire without a word.
const PASTE_FRAME: usize = 12;

#[derive(Default)]
pub struct Terminals {
    /// Those that were looked at, by the harness's id.
    open: HashMap<String, Open>,
    /// Sessions whose terminals were asked for.
    asked: std::collections::HashSet<String>,
    /// What the user pastes into which terminal, when they have to say yes first.
    pasting: Option<(String, String)>,
}

impl Terminals {
    /// The connection to the server was lost. Those that broke with it are attached to again, if they still run.
    pub fn gap(&mut self) {
        self.asked.clear();
        self.open.retain(|_, open| matches!(open.status(), SessionStatus::Connected));
    }
}

struct Open {
    /// The conversation or thread it belongs to.
    of: String,
    session: TerminalSession,
    /// Columns and rows that the program was told.
    size: Cell<(u16, u16)>,
    /// Where a drag-select began, in the whole scrollback, so the selection's anchor holds while the screen scrolls.
    anchor: Cell<Option<GridPoint>>,
    /// Whether the drag now under way is the program's, decided once when it began so a program that starts or stops
    /// using the mouse mid-drag can't get a press without its release.
    to_program: Cell<bool>,
    /// Wheel scrolled toward the program but not yet a whole line, kept so a touchpad's many small steps don't race.
    wheel: Cell<f32>,
    /// The screen that was drawn last.
    drawn: u64,
    #[cfg(test)]
    broken: bool,
    /// What was typed into it.
    #[cfg(test)]
    typed: std::cell::RefCell<String>,
    #[cfg(test)]
    used: Cell<u32>,
}

impl Open {
    fn status(&self) -> SessionStatus {
        // A stand-in for a server that is gone, which a test can't take away.
        #[cfg(test)]
        if self.broken {
            return SessionStatus::Failed("Terminal disconnected".into());
        }
        self.session.status()
    }
}

fn style() -> TextStyle {
    // A pair of letters that is drawn as one would leave its cells.
    let mut style = text::CODE;
    style.features = "'calt' 0, 'liga' 0";
    style
}

/// How wide and high a cell is.
fn cell() -> (f32, f32) {
    let style = style();
    ((rune::text::advance("MMMMMMMMMM", style) / 10.0).max(1.0), style.line_px())
}

/// Columns and rows that fit.
fn fits([width, height]: [f32; 2]) -> (u16, u16) {
    let (w, h) = cell();
    let count = |room: f32, each: f32, least: f32| ((room - 2.0 * space::S) / each).floor().clamp(least, 1000.0) as u16;
    (count(width, w, 20.0), count(height, h, 4.0))
}

/// The colors of the app, and Ghostty's for the rest.
fn config(look: &Look) -> TerminalConfig {
    let rgb = Rgb::from_rune;
    let mut theme =
        TerminalTheme { fg: rgb(look.text), bg: rgb(look.chat), cursor: rgb(look.text), ..TerminalTheme::default() };
    for (at, color) in [(1, look.failed), (2, look.done), (3, look.waits), (4, look.link)] {
        theme.ansi_base[at] = rgb(color);
    }
    let (w, h) = cell();
    TerminalConfig {
        cell_w_px: w.round() as u32,
        cell_h_px: h.round() as u32,
        scrollback_lines: BACK,
        theme,
        ..TerminalConfig::default()
    }
}

/// The harness's id of the terminal that an item means, and whether its program still runs.
fn find<H: DisplayHost>(s: &H, session: &str, name: &str, id: Option<&str>) -> Result<(String, bool), usize> {
    terminals::find(s, session, name, id).map(|found| (found.id.clone(), found.runs))
}

/// What the shell of the terminal `id` calls itself, when the window is attached to it.
pub fn title<H: DisplayHost>(s: &H, id: &str) -> Option<String> {
    s.display().terminals.open.get(id).map(|open| open.session.snapshot().title.clone())
}

/// Breaks the connection to the terminal `id`.
#[cfg(test)]
pub fn break_off<H: DisplayHost>(s: &mut H, id: &str) {
    s.display_mut().terminals.open.get_mut(id).expect("it is open").broken = true;
}

/// Uses the terminal `id` at its size, as a click into it does. The server hands the agent only the one that was used last.
pub fn uses<H: DisplayHost>(s: &H, id: &str) {
    let Some(open) = s.display().terminals.open.get(id) else { return };
    open.session.interact();
    #[cfg(test)]
    open.used.set(open.used.get() + 1);
}

/// How often [`uses`] used it.
#[cfg(test)]
pub fn used<H: DisplayHost>(s: &H, id: &str) -> u32 {
    s.display().terminals.open[id].used.get()
}

/// Whether the window is attached to the terminal `id`.
#[cfg(test)]
pub fn is_open<H: DisplayHost>(s: &H, id: &str) -> bool {
    s.display().terminals.open.contains_key(id)
}

/// What was typed into the terminal `id`.
#[cfg(test)]
pub fn typed<H: DisplayHost>(s: &H, id: &str) -> String {
    s.display().terminals.open.get(id).map(|open| open.typed.borrow().clone()).unwrap_or_default()
}

/// How many columns the terminal `id` has.
#[cfg(test)]
pub fn columns<H: DisplayHost>(s: &H, id: &str) -> u16 {
    s.display().terminals.open[id].session.snapshot().cols
}

/// Attaches to the terminals on screen and tells their programs how large they are. Returns whether a screen changed.
pub fn poll<H: DisplayHost>(s: &mut H, seen: &[Seen], _: &mut Tx) -> bool {
    let mut changed = false;
    for seen in seen {
        let Item::Terminal { name, id } = &seen.item else { continue };
        if s.display_mut().terminals.asked.insert(seen.session.clone()) {
            s.send(Command::Terminals { session: seen.session.clone() });
        }
        let Ok((id, _)) = find(s, &seen.session, name, id.as_deref()) else { continue };
        let Some(room) = s.display().rooms.get(&key(&id)).copied() else { continue };
        let fits = fits(room);
        if !s.display().terminals.open.contains_key(&id) {
            match s.terminal(&id, config(s.look())) {
                Ok(session) => {
                    // It hears its size below. Until then it holds back what is typed.
                    let open = Open {
                        of: seen.session.clone(),
                        session,
                        size: Cell::new((0, 0)),
                        anchor: Cell::new(None),
                        to_program: Cell::new(false),
                        wheel: Cell::new(0.0),
                        drawn: 0,
                        #[cfg(test)]
                        broken: false,
                        #[cfg(test)]
                        typed: std::cell::RefCell::default(),
                        #[cfg(test)]
                        used: Cell::new(0),
                    };
                    s.display_mut().terminals.open.insert(id.clone(), open);
                }
                Err(why) => {
                    s.say(format!("The terminal didn't open: {why}"));
                    continue;
                }
            }
            changed = true;
        }
        let open = s.display_mut().terminals.open.get_mut(&id).expect("just opened");
        if open.size.replace(fits) != fits {
            let (w, h) = cell();
            open.session.resize(fits.0, fits.1, w.round() as u32, h.round() as u32);
        }
        let now = open.session.generation();
        changed |= std::mem::replace(&mut open.drawn, now) != now;
    }
    // One whose program was ended and forgotten.
    let gone = |(id, open): &(&String, &Open)| {
        s.store().talk(&open.of).is_none_or(|talk| talk.terminals.iter().all(|one| one.id != **id))
    };
    let gone: Vec<String> = s.display().terminals.open.iter().filter(gone).map(|(id, _)| id.clone()).collect();
    gone.iter().for_each(|id| drop(s.display_mut().terminals.open.remove(id)));
    changed
}

const SCREEN: &str = "terminal-";

fn key(id: &str) -> String {
    format!("{SCREEN}{id}")
}

/// Whether Rune's path of an element leads to the screen of a terminal.
pub fn leads_here(path: &str) -> bool {
    path.rsplit('/').next().is_some_and(|part| part.trim_start_matches("#!").starts_with(SCREEN))
}

/// The id of the terminal whose screen Rune's path of an element leads to.
pub fn id_at(path: &str) -> Option<String> {
    let last = path.rsplit('/').next()?.trim_start_matches("#!");
    last.strip_prefix(SCREEN).map(str::to_owned)
}

pub fn view<H: DisplayHost>(s: &H, session: &str, name: &str, id: Option<&str>) -> El {
    let look: &Look = s.look();
    let (id, runs) = match find(s, session, name, id) {
        Ok(found) => found,
        Err(0) => {
            let (session, words) = (session.to_owned(), format!("Nothing runs as {}", spelled(name)));
            let all = s.store().talk(&session).map(|talk| talk.terminals.as_slice()).unwrap_or_default();
            // Another one may have the name by now.
            let is_free = all.iter().all(|one| one.name != name);
            let name = if is_free { name.to_owned() } else { Terminal::free_name(all) };
            let button = look::button(look, "terminal-start", "Start it").on_press(move |s: &mut H, tx: &mut Tx| {
                s.send(Command::StartTerminal { session: session.clone(), name: name.clone(), command: None });
                crate::show(s, &session, Item::Terminal { name: name.clone(), id: None }, host::Beside::Tab, tx);
            });
            return frame::note(look, &words, "A terminal ends with its shell, and all of them when the app closes.")
                .child(button);
        }
        Err(many) => {
            return frame::note(
                look,
                &format!("{many} terminals are called {}", spelled(name)),
                "Open the one that you mean under \u{201c}+\u{201d}.",
            );
        }
    };
    let open = s.display().terminals.open.get(&id);
    let status = open.map(Open::status);
    let said = match &status {
        Some(SessionStatus::Exited { code: Some(code) }) => Some(format!("It ended with code {code}")),
        Some(SessionStatus::Exited { code: None }) => Some("It ended".to_owned()),
        Some(SessionStatus::Failed(why)) => Some(format!("The connection to it broke: {why}")),
        Some(SessionStatus::Connecting) => Some("Connecting…".to_owned()),
        _ if !runs => Some("It ended".to_owned()),
        _ => None,
    };
    let end = {
        let id = id.clone();
        look::button(look, "terminal-end", "End it").h(look.icon).on_press(move |s: &mut H, _: &mut Tx| {
            s.send(Command::EndTerminal { terminal: id.clone() });
        })
    };
    let broken = matches!(status, Some(SessionStatus::Failed(_))).then(|| {
        let id = id.clone();
        look::button(look, "terminal-again", "Connect again").h(look.icon).on_press(move |s: &mut H, _: &mut Tx| {
            let terminals = &mut s.display_mut().terminals;
            terminals.open.remove(&id);
            terminals.asked.clear();
        })
    });
    let bar = frame::bar(look)
        .children(share::mark(s, session, &id))
        .child(rune::text(said.unwrap_or_default()).font(text::SMALL).color(look.waits).truncate().grow(1.0).min_w(0.0))
        .children(broken)
        .children((runs || share::is_shared(s, session, &id)).then(|| share::button(s, session, &id)))
        .child(end);
    let asks = share::question(s, session, &id).filter(|_| runs);
    let screen = open.map(|open| screen(look, open));
    let at = |id: &str| id.to_owned();
    let (typed, dragged, wheeled, menued) = (at(&id), at(&id), at(&id), at(&id));
    let area = el()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(space::S)
        .clip_soft(0.0)
        .focusable(true)
        .label(name.to_owned())
        .ring_inside(look)
        .cursor(rune::Cursor::Text)
        .on_key(move |s: &mut H, ev: &KeyEvent, tx: &mut Tx| take(s, &typed, ev, tx))
        .on_drag(move |s: &mut H, drag: &mut Drag, _: &mut Tx| {
            with(s, &dragged, |open| select(open, drag));
        })
        .on_wheel(move |s: &mut H, wheel: WheelEvent, _: &mut Tx| {
            with(s, &wheeled, |open| {
                // A program that asked for the mouse gets the wheel, unless Shift is held to scroll the scrollback.
                if to_program(open.session.snapshot().mouse_tracking, wheel.mods.shift) {
                    // One step per whole line, as the scrollback does, so a touchpad's many small steps don't race.
                    let (steps, left) = wheel_steps(open.wheel.get(), wheel.dy, cell().1);
                    open.wheel.set(left);
                    let button = if steps > 0 { MouseBtn::WheelUp } else { MouseBtn::WheelDown };
                    for _ in 0..steps.unsigned_abs() {
                        open.session.send_mouse(mouse_at(wheel.x, wheel.y, MouseKind::Press, button, wheel.mods));
                    }
                } else {
                    let lines = -(wheel.dy / cell().1).round() as isize;
                    open.session.scroll(ScrollOp::Delta(lines));
                }
            });
            true
        })
        // Local points place the mouse in the grid, as the drag does; window points place the menu.
        .on_secondary_press_local(move |s: &mut H, p: PointerEvent, tx: &mut Tx| {
            let w = p.window();
            menu(s, &menued, (p.x, p.y), (w.x, w.y), tx);
        })
        .children(screen);
    col()
        .w_full()
        .h_full()
        .child(bar)
        .children(asks)
        .children(question(s, &id))
        .child(crate::measured::<H>(area, key(&id)))
}

/// Gives the keyboard to the terminal `name`, once the window is attached to it and it is drawn.
pub fn focus<H: DisplayHost>(s: &H, session: &str, name: &str, id: Option<&str>, tx: &mut Tx) -> Focus {
    match find(s, session, name, id) {
        Ok((_, false)) => Focus::None,
        Ok((id, true)) if s.display().terminals.open.contains_key(&id) => {
            tx.focus(key(&id), false);
            Focus::Has
        }
        _ => Focus::Later,
    }
}

pub fn has_keyboard<H: DisplayHost>(s: &H, session: &str, name: &str, id: Option<&str>, tx: &Tx) -> bool {
    find(s, session, name, id).is_ok_and(|(id, _)| tx.focus_within(&key(&id)))
}

/// A key for the terminal `name`, wherever the keyboard is.
pub fn press<H: DisplayHost>(s: &mut H, session: &str, name: &str, id: Option<&str>, pressed: &KeyEvent, tx: &mut Tx) {
    if let Ok((id, _)) = find(s, session, name, id) {
        take(s, &id, pressed, tx);
    }
}

/// Returns whether the terminal `id` did something with the key.
fn take<H: DisplayHost>(s: &mut H, id: &str, pressed: &KeyEvent, tx: &mut Tx) -> bool {
    if pastes(pressed) {
        // Rune hands a paste only to fields for text and to the root of the window.
        let id = id.to_owned();
        tx.read_clipboard(move |s: &mut H, held, _: &mut Tx| paste(s, &id, held.text()));
        return true;
    }
    with(s, id, |open| type_in(open, pressed, tx)).unwrap_or(false)
}

fn with<H: DisplayHost, T>(s: &mut H, id: &str, act: impl FnOnce(&Open) -> T) -> Option<T> {
    s.display().terminals.open.get(id).map(act)
}

/// The row in the whole scrollback (not only the viewport) at a viewport row, so a selected cell keeps its content when
/// the screen scrolls under it. `offset` is where the top of the viewport sits from the top of the scrollback.
fn screen_row(offset: u64, viewport_row: u16) -> u32 {
    offset.saturating_add(u64::from(viewport_row)).min(u64::from(u32::MAX)) as u32
}

/// The cell under a place in the terminal's element, counted in the whole scrollback (`GridPoint::Screen`), not the
/// viewport, so a selection holds its text while the screen scrolls rather than drifting onto whatever scrolls into view.
fn point(x: f32, y: f32, screen: &TerminalSnapshot) -> GridPoint {
    let (w, h) = cell();
    let at =
        |place: f32, each: f32, count: u16| (((place - space::S) / each).max(0.0) as u16).min(count.saturating_sub(1));
    GridPoint::Screen { col: at(x, w, screen.cols), row: screen_row(screen.scrollbar.offset, at(y, h, screen.rows)) }
}

/// Whether a mouse event is the program's rather than ours: it asked for the mouse and Shift isn't held. Shift always
/// keeps the mouse for marking and scrolling, so the user can still select text in a program that uses the mouse.
fn to_program(mouse_tracking: bool, shift: bool) -> bool {
    mouse_tracking && !shift
}

/// A mouse event for the program at a place in the terminal's element. The grid starts past the padding, as in `point`.
fn mouse_at(x: f32, y: f32, kind: MouseKind, button: MouseBtn, mods: rune::Mods) -> MouseInput {
    MouseInput {
        x_px: (x - space::S).max(0.0),
        y_px: (y - space::S).max(0.0),
        kind,
        button,
        shift: mods.shift,
        ctrl: mods.ctrl,
        alt: mods.alt,
        cmd: mods.logo,
    }
}

/// How many whole-line wheel steps a scroll carries to a program, adding `dy` pixels to what was left over before and
/// taking out one step for each `line` of height. A touchpad sends many deltas smaller than a line; adding them up until
/// a line is reached keeps a program from scrolling far too fast. A positive step is up (older), as the scrollback is.
/// Returns the steps (signed) and the pixels still left over, which the next scroll adds to.
fn wheel_steps(left_over: f32, dy: f32, line: f32) -> (i32, f32) {
    if line <= 0.0 {
        return (0, 0.0);
    }
    let total = left_over + dy;
    let steps = (total / line) as i32;
    (steps, total - steps as f32 * line)
}

fn select(open: &Open, drag: &Drag) {
    let screen = open.session.snapshot();
    if drag.phase == Phase::Down {
        open.session.interact();
        // Decide where the whole drag goes when it begins. If the program started or stopped using the mouse between
        // the press and the release, routing each event afresh would send it a press without a release, or the reverse.
        open.to_program.set(to_program(screen.mouse_tracking, drag.press_mods.shift));
    }
    // A program that asked for the mouse gets the press, drag and release, unless Shift was held to mark text instead.
    if open.to_program.get() {
        let kind = match drag.phase {
            Phase::Down => MouseKind::Press,
            Phase::Up => MouseKind::Release,
            Phase::Move => MouseKind::Move,
        };
        open.session.send_mouse(mouse_at(drag.x, drag.y, kind, MouseBtn::Left, drag.press_mods));
        return;
    }
    let here = |x, y| point(x, y, &screen);
    let what = match (drag.phase, drag.clicks) {
        (Phase::Down, 2) => {
            let p = here(drag.start_x, drag.start_y);
            open.anchor.set(Some(p));
            SelectionOp::Word(p)
        }
        (Phase::Down, 3..) => {
            let p = here(drag.start_x, drag.start_y);
            open.anchor.set(Some(p));
            SelectionOp::Line(p)
        }
        (Phase::Down, _) => {
            open.anchor.set(Some(here(drag.start_x, drag.start_y)));
            SelectionOp::Clear
        }
        // The anchor was fixed where the drag began, in the whole scrollback, so it holds while the screen scrolls; the
        // other end follows the place under the pointer now.
        _ => {
            let start = open.anchor.get().unwrap_or_else(|| here(drag.start_x, drag.start_y));
            let end = here(drag.x, drag.y);
            // A drag that stays in the same cell selects nothing.
            if start == end {
                return;
            }
            SelectionOp::Range { start, end, rectangular: false }
        }
    };
    open.session.select(what);
}

/// Whether the terminal `id` has text marked to copy, so a menu can offer "Copy" only when there is something to copy.
pub(crate) fn has_selection<H: DisplayHost>(s: &H, id: &str) -> bool {
    s.display().terminals.open.get(id).and_then(|open| open.session.selected_text()).is_some()
}

/// Copies what is marked in the terminal `id`, if anything.
pub(crate) fn copy_selection<H: DisplayHost>(s: &mut H, id: &str, tx: &mut Tx) {
    if let Some(words) = with(s, id, |open| open.session.selected_text()).flatten() {
        tx.copy(words);
    }
}

/// Pastes the clipboard into the terminal `id`, asking first when a paste may run.
pub(crate) fn paste_clipboard<H: DisplayHost>(id: &str, tx: &mut Tx) {
    let id = id.to_owned();
    tx.read_clipboard(move |s: &mut H, held, _: &mut Tx| paste(s, &id, held.text()));
}

/// Ends the terminal `id`.
pub(crate) fn end_terminal<H: DisplayHost>(s: &mut H, id: &str) {
    s.send(Command::EndTerminal { terminal: id.to_owned() });
}

/// The menu of the other mouse button on a terminal: copy what is marked, paste, or end it. A program that is using the
/// mouse gets the right button itself instead — there is no way to read Shift on a press to ask for the menu over it, so
/// in the pane the menu is for when the program isn't using the mouse; the tab's menu always has these (tabs.rs).
/// `local` is the place in the element's own points, as the grid wants it; `window` is in window points, for the menu.
fn menu<H: DisplayHost>(s: &mut H, id: &str, local: (f32, f32), window: (f32, f32), tx: &mut Tx) {
    if with(s, id, |open| open.session.snapshot().mouse_tracking) == Some(true) {
        with(s, id, |open| {
            open.session.send_mouse(mouse_at(local.0, local.1, MouseKind::Press, MouseBtn::Right, rune::Mods::NONE));
            open.session.send_mouse(mouse_at(local.0, local.1, MouseKind::Release, MouseBtn::Right, rune::Mods::NONE));
        });
        return;
    }
    let mut menu = PopupMenu::new();
    if has_selection(s, id) {
        menu = menu.item(PopupItem::new("copy", "Copy"));
    }
    menu = menu.item(PopupItem::new("paste", "Paste")).separator().item(PopupItem::new("end", "End it"));
    let id = id.to_owned();
    tx.popup_menu(menu, window, move |s: &mut H, picked, tx: &mut Tx| match picked {
        Some("copy") => copy_selection(s, &id, tx),
        Some("paste") => paste_clipboard::<H>(&id, tx),
        Some("end") => end_terminal(s, &id),
        _ => {}
    });
}

/// Whether the key means to paste, as in other terminals: Ctrl+Shift+V or Shift+Insert.
fn pastes(ev: &KeyEvent) -> bool {
    let mods = ev.mods;
    (mods.ctrl && mods.shift && ev.is_command('v')) || (mods.shift && ev.key == Key::Insert)
}

/// Pastes `words`, or asks first.
pub fn paste<H: DisplayHost>(s: &mut H, id: &str, words: &str) {
    let Some(framed) = with(s, id, |open| open.session.snapshot().bracketed_paste) else { return };
    match judge(words, framed) {
        Some(text) if too_large(text, framed) => too_large_note(s, text.len()),
        Some(text) => drop(with(s, id, |open| open.session.paste(text))),
        None => s.display_mut().terminals.pasting = Some((id.to_owned(), words.to_owned())),
    }
}

/// What of a paste goes to the program right away, or `None` when the user has to say yes. `framed`: the program can tell a
/// paste from keys ("bracketed paste"). Otherwise every end of a line runs what stands before it.
fn judge(words: &str, framed: bool) -> Option<&str> {
    // The end of a frame inside of it: what follows would count as keys.
    if words.contains("\u{1b}[201~") {
        return None;
    }
    if framed {
        return Some(words);
    }
    let line = one_line(words);
    let runs = line.chars().any(|letter| letter.is_control() && letter != '\t');
    (!runs).then_some(line)
}

/// `words` without the end of the last line.
fn one_line(words: &str) -> &str {
    words.strip_suffix("\r\n").or_else(|| words.strip_suffix(['\n', '\r'])).unwrap_or(words)
}

/// Whether a paste's text is too large to reach the program in one message (`PASTE_CAP`), so it would be dropped whole.
/// `framed`: the program can tell a paste from keys, so the package wraps the text in the bracketed-paste frame, and it
/// is the framed length that must fit, which leaves `PASTE_FRAME` fewer bytes for the text itself.
fn too_large(text: &str, framed: bool) -> bool {
    text.len() + if framed { PASTE_FRAME } else { 0 } > PASTE_CAP
}

/// Tells the person, above the text box, that a paste won't fit in a terminal and nothing was sent, with its size, so a
/// large paste is never lost without a word.
fn too_large_note<H: DisplayHost>(s: &mut H, bytes: usize) {
    let mb = bytes as f64 / 1_000_000.0;
    s.say(format!("This paste is too large for a terminal ({mb:.1} MB). Nothing was pasted."));
}

/// What a paste shows in the question: every character that nobody sees spelled out as its name (`⟨U+202E⟩`), so that a
/// direction override, a letter without width, or one that steers a terminal can't make the text read as something other
/// than what would be pasted. Tabs and line breaks stay, so the lines keep their shape.
fn shown_paste(words: &str) -> String {
    look::unseen::spelled(&words.replace("\r\n", "\n"))
}

/// Asks before a paste that may run something.
fn question<H: DisplayHost>(s: &H, id: &str) -> Option<El> {
    let look: &Look = s.look();
    let (_, words) = s.display().terminals.pasting.as_ref().filter(|(to, _)| to == id)?;
    let count = one_line(words).lines().count();
    let lines = if count == 1 { "1 line".to_owned() } else { format!("{count} lines") };
    let says = rune::text(format!("Paste {lines}? The program may run them at once."));
    let words = rune::text(shown_paste(words)).font(text::CODE).color(look.text).wrap();
    let words = col().w_full().px(space::M).pb(space::S).child(words);
    let words =
        col().key("paste-words").w_full().max_h(160.0).scroll(rune::ScrollSpec { stick_bottom: false }).child(words);
    let no = look::button(look, "paste-no", "Cancel").h(look.icon);
    let yes = look::button(look, "paste-yes", "Paste").h(look.icon).fill(look.selected);
    let bar = row().w_full().items_center().gap(space::S).px(space::M).py(space::S).key("terminal-paste").role("alert");
    let bar = bar
        .child(says.font(text::BODY).color(look.text).wrap().grow(1.0).min_w(0.0))
        .child(no.on_press(|s: &mut H, _: &mut Tx| s.display_mut().terminals.pasting = None))
        .child(yes.on_press(|s: &mut H, _: &mut Tx| {
            let Some((id, words)) = s.display_mut().terminals.pasting.take() else { return };
            let text = one_line(&words).replace("\u{1b}[201~", "");
            let framed = with(s, &id, |open| open.session.snapshot().bracketed_paste).unwrap_or(false);
            if too_large(&text, framed) {
                too_large_note(s, text.len());
            } else {
                with(s, &id, |open| open.session.paste(&text));
            }
        }));
    Some(col().w_full().shrink_by(0.0).fill(look.raised).child(bar).child(words))
}

/// Sends a key to the program. Ctrl+Shift+C and Ctrl+Shift+V copy and paste, and F6 leaves the terminal, so that the
/// keyboard is never caught in it.
fn type_in(open: &Open, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let mods = ev.mods;
    if mods.ctrl && mods.shift && ev.is_command('c') {
        open.session.selected_text().into_iter().for_each(|words| tx.copy(words));
        return true;
    }
    if ev.key == Key::Function(6) {
        return false;
    }
    let page = open.size.get().1.max(2) as isize - 1;
    let scroll = match ev.key {
        Key::PageUp if mods.shift => Some(ScrollOp::Delta(-page)),
        Key::PageDown if mods.shift => Some(ScrollOp::Delta(page)),
        _ => None,
    };
    if let Some(scroll) = scroll {
        open.session.scroll(scroll);
        return true;
    }
    let Some(input) = input(ev, tx.key_repeat()) else { return false };
    #[cfg(test)]
    if let Key::Text(words) = &ev.key {
        open.typed.borrow_mut().push_str(words);
    }
    open.session.scroll(ScrollOp::Bottom);
    open.session.send_key(input);
    true
}

/// A key as Ghostty wants it.
fn input(ev: &KeyEvent, repeats: bool) -> Option<KeyInput> {
    use GhosttyKey as G;
    let mods = ev.mods;
    // Ctrl+[ is a terminal's Escape, but the package drops Ctrl+BracketLeft (Ctrl+] reaches the program as 0x1d while
    // Ctrl+[ reaches it as nothing), so it is sent as the Escape key itself, which carries 0x1b.
    let left_bracket = matches!(&ev.key, Key::Command('[')) || matches!(&ev.key, Key::Text(t) if t == "[");
    if mods.ctrl && left_bracket {
        return Some(KeyInput {
            text: None,
            unshifted_codepoint: Some(u32::from('\u{1b}')),
            action: if repeats { KeyAction::Repeat } else { KeyAction::Press },
            shift: false,
            ctrl: false,
            alt: false,
            cmd: false,
            ..KeyInput::press(G::Escape)
        });
    }
    let (key, words, plain) = match &ev.key {
        Key::Enter => (G::Enter, None, Some('\r')),
        Key::Backspace => (G::Backspace, None, Some('\u{7f}')),
        Key::Tab => (G::Tab, None, Some('\t')),
        Key::Escape => (G::Escape, None, Some('\u{1b}')),
        Key::Delete => (G::Delete, None, None),
        Key::Insert => (G::Insert, None, None),
        Key::Up => (G::ArrowUp, None, None),
        Key::Down => (G::ArrowDown, None, None),
        Key::Left => (G::ArrowLeft, None, None),
        Key::Right => (G::ArrowRight, None, None),
        Key::Home => (G::Home, None, None),
        Key::End => (G::End, None, None),
        Key::PageUp => (G::PageUp, None, None),
        Key::PageDown => (G::PageDown, None, None),
        Key::Function(at @ 1..=12) => {
            const ALL: [G; 12] =
                [G::F1, G::F2, G::F3, G::F4, G::F5, G::F6, G::F7, G::F8, G::F9, G::F10, G::F11, G::F12];
            (ALL[usize::from(*at) - 1], None, None)
        }
        // Ctrl and a letter.
        Key::Command(letter) => (letter_key(*letter), None, Some(letter.to_ascii_lowercase())),
        Key::Text(words) => {
            let first = words.chars().next()?;
            // A letter that AltGr made is text, such as the ż of a Polish keyboard.
            let made = !first.is_ascii() || !(mods.ctrl || mods.alt);
            (letter_key(first), made.then(|| words.clone()), Some(first.to_ascii_lowercase()))
        }
        _ => return None,
    };
    let made = words.is_some();
    Some(KeyInput {
        text: words,
        unshifted_codepoint: plain.map(u32::from),
        action: if repeats { KeyAction::Repeat } else { KeyAction::Press },
        shift: mods.shift,
        ctrl: mods.ctrl && !made,
        alt: mods.alt && !made,
        cmd: mods.logo,
        ..KeyInput::press(key)
    })
}

fn letter_key(letter: char) -> GhosttyKey {
    use GhosttyKey as G;
    const LETTERS: [G; 26] = [
        G::A,
        G::B,
        G::C,
        G::D,
        G::E,
        G::F,
        G::G,
        G::H,
        G::I,
        G::J,
        G::K,
        G::L,
        G::M,
        G::N,
        G::O,
        G::P,
        G::Q,
        G::R,
        G::S,
        G::T,
        G::U,
        G::V,
        G::W,
        G::X,
        G::Y,
        G::Z,
    ];
    const DIGITS: [G; 10] =
        [G::Digit0, G::Digit1, G::Digit2, G::Digit3, G::Digit4, G::Digit5, G::Digit6, G::Digit7, G::Digit8, G::Digit9];
    match letter.to_ascii_lowercase() {
        letter @ 'a'..='z' => LETTERS[letter as usize - 'a' as usize],
        digit @ '0'..='9' => DIGITS[digit as usize - '0' as usize],
        ' ' => G::Space,
        '-' => G::Minus,
        '=' => G::Equal,
        '[' => G::BracketLeft,
        ']' => G::BracketRight,
        '\\' => G::Backslash,
        ';' => G::Semicolon,
        '\'' => G::Quote,
        ',' => G::Comma,
        '.' => G::Period,
        '/' => G::Slash,
        '`' => G::Backquote,
        _ => G::Unidentified,
    }
}

fn screen(look: &Look, open: &Open) -> El {
    let screen = open.session.snapshot();
    let (w, h) = cell();
    let rows = screen.screen_rows.iter().map(|row| Rc::new(line(row, look.accent.alpha(0.45)))).collect();
    let grid = rune::grid(screen.cols, w, h, rows);
    let cursor = screen.cursor;
    let shown = cursor.visible && cursor.in_viewport;
    let grid = if shown { grid.grid_caret(cursor.col, cursor.row) } else { grid };
    let caret = shown.then(|| {
        let caret = el().key("terminal-cursor").absolute(f32::from(cursor.col) * w, f32::from(cursor.row) * h).inert();
        caret.size(w, h).fill(screen.cursor_color.to_rune().alpha(0.5))
    });
    el().w_full().h_full().child(grid).children(caret)
}

/// A line of the screen. What isn't as wide as a letter of the font has a place of its own, so nothing after it moves.
fn line(row: &TerminalRow, selected: Color) -> GridRow {
    let style = style();
    let (mut words, mut spans, mut placed) = (String::new(), Vec::<Span>::new(), Vec::new());
    for (at, cell) in row.cells.iter().enumerate() {
        let has = |flag| cell.flags.contains(flag);
        let single = cell.grapheme.single_char();
        let plain = cell.width == 1
            && single.is_some_and(|letter| letter.is_ascii_graphic() || ('\u{a1}'..'\u{250}').contains(&letter));
        let color = cell.fg.to_rune().alpha(if has(CellFlags::FAINT) { 0.6 } else { 1.0 });
        let start = words.len();
        if has(CellFlags::INVISIBLE) || has(CellFlags::WIDE_SPACER_TAIL) || !plain {
            words.push(' ');
            let empty = cell.grapheme.is_empty() || single == Some(' ');
            if !empty && !has(CellFlags::INVISIBLE) && !has(CellFlags::WIDE_SPACER_TAIL) {
                placed.push((at as u16, u16::from(cell.width.max(1)), row.cell_string(cell), color));
            }
        } else {
            words.extend(single);
        }
        let mut span = Span::new(start, words.len()).color(color);
        span.weight = has(CellFlags::BOLD).then_some(700.0);
        span.italic = has(CellFlags::ITALIC);
        span.underline = (cell.underline != UnderlineKind::None).then_some(color);
        match spans.last_mut() {
            Some(last)
                if (last.color, last.weight, last.italic, last.underline)
                    == (span.color, span.weight, span.italic, span.underline) =>
            {
                last.end = span.end;
            }
            _ => spans.push(span),
        }
    }
    let mut line = GridRow::new(words, spans, style).wraps(row.wrapped);
    for fill in &row.bg_spans {
        if let Some(color) = fill.color {
            line = line.fill(fill.start_col, fill.end_col, color.to_rune());
        }
        if fill.selected {
            line = line.fill(fill.start_col, fill.end_col, selected);
        }
    }
    placed.into_iter().fold(line, |line, (at, width, words, color)| line.cell(at, width, words, style, color))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn press(key: Key, mods: Mods) -> KeyInput {
        input(&KeyEvent { key, mods }, false).expect("a key for the program")
    }

    #[test]
    fn a_wheel_to_a_program_steps_once_a_line_and_keeps_the_rest() {
        let line = 20.0;
        // A touchpad's many small deltas add up: half a line each time, so a step lands on every second one.
        let mut left = 0.0;
        let mut steps = Vec::new();
        for _ in 0..5 {
            let (made, rest) = wheel_steps(left, 10.0, line);
            steps.push(made);
            left = rest;
        }
        assert_eq!(steps, [0, 1, 0, 1, 0], "a line every two deltas, nothing lost");
        assert_eq!(left, 10.0, "half a line is still waiting");
        // A mouse wheel's larger notch makes several steps at once, and the leftover carries the sign it had.
        assert_eq!(wheel_steps(0.0, 50.0, line), (2, 10.0));
        assert_eq!(wheel_steps(0.0, -50.0, line), (-2, -10.0));
        // A reversal cancels against what was left over, rather than stepping the wrong way.
        assert_eq!(wheel_steps(15.0, -10.0, line), (0, 5.0));
        // A line of zero height, before the terminal knows its size, steps nothing.
        assert_eq!(wheel_steps(5.0, 100.0, 0.0), (0, 0.0));
    }

    #[test]
    fn letters_arrive_as_they_were_typed() {
        let polish = press(Key::Text("ż".into()), Mods { alt: true, ..Mods::NONE });
        assert_eq!((polish.text.as_deref(), polish.alt), (Some("ż"), false));
        let big = press(Key::Text("A".into()), Mods { shift: true, ..Mods::NONE });
        assert_eq!((big.key, big.text.as_deref(), big.shift), (GhosttyKey::A, Some("A"), true));
        let stop = press(Key::Command('c'), Mods { ctrl: true, ..Mods::NONE });
        assert_eq!((stop.key, stop.text, stop.ctrl, stop.unshifted_codepoint), (GhosttyKey::C, None, true, Some(99)));
    }

    #[test]
    fn ctrl_left_bracket_is_the_escape_the_package_drops() {
        // The package drops Ctrl+[ (while Ctrl+] reaches the program), so it is sent as the Escape key itself (0x1b),
        // however the bracket arrives — as the primary-key form or as text.
        for key in [Key::Command('['), Key::Text("[".into())] {
            let esc = press(key, Mods { ctrl: true, ..Mods::NONE });
            assert_eq!(
                (esc.key, esc.ctrl, esc.unshifted_codepoint),
                (GhosttyKey::Escape, false, Some(0x1b)),
                "Ctrl+[ carries Escape, not a ctrl'd bracket"
            );
        }
        // Ctrl+] is untouched: it still reaches the program as the bracket with Ctrl, which the package encodes as 0x1d.
        let right = press(Key::Command(']'), Mods { ctrl: true, ..Mods::NONE });
        assert_eq!((right.key, right.ctrl), (GhosttyKey::BracketRight, true));
    }

    #[test]
    fn a_selected_cell_is_counted_in_the_whole_scrollback_so_it_holds_while_scrolling() {
        // The row is the viewport row plus where the viewport sits in the scrollback, so the same content keeps the same
        // Screen row as the screen scrolls: when the viewport moves up by N (offset grows by N), a cell that scrolls from
        // viewport row r to r+N keeps the row offset+r.
        assert_eq!(screen_row(0, 5), 5);
        assert_eq!(screen_row(100, 5), 105);
        // The Screen row is never wider than it can hold.
        assert_eq!(screen_row(u64::MAX, 3), u32::MAX);
    }

    #[test]
    fn a_program_that_uses_the_mouse_gets_it_unless_shift_marks_text() {
        // The program's mouse only when it asked for it and Shift isn't held; Shift always keeps the mouse for us to
        // mark text and scroll, and a program that didn't ask never takes it.
        assert!(to_program(true, false));
        assert!(!to_program(true, true));
        assert!(!to_program(false, false));
        assert!(!to_program(false, true));
    }

    #[test]
    fn a_paste_that_may_run_something_asks_first() {
        // A program that can tell a paste from keys gets all but what would end the paste early.
        assert_eq!(judge("ls\ncat a\n", true), Some("ls\ncat a\n"));
        assert_eq!(judge("ls\u{1b}[201~\nrm -r .", true), None);
        // For any other, the end of a line is Enter.
        assert_eq!(judge("ls -l\t.", false), Some("ls -l\t."));
        for end in ["\n", "\r\n", "\r"] {
            assert_eq!(judge(&format!("ls{end}"), false), Some("ls"), "it waits for the user's Enter");
        }
        for runs in ["ls\ncat a", "ls\rcat a", "ls\n\n", "ls\u{3}", "ls\u{1b}[201~"] {
            assert_eq!(judge(runs, false), None, "{runs:?}");
        }
    }

    #[test]
    fn a_paste_too_big_for_a_terminal_is_told_apart_so_it_is_refused_not_lost() {
        // When the program can tell a paste from keys, the message carries the text plus the bracketed-paste frame, so
        // the largest text that still fits is `PASTE_FRAME` bytes under the limit; a single byte more is dropped whole on
        // the wire, so it counts as too large and is refused with a word instead.
        assert!(!too_large(&"a".repeat(PASTE_CAP - PASTE_FRAME), true));
        assert!(too_large(&"a".repeat(PASTE_CAP - PASTE_FRAME + 1), true));
        // Without the frame there is no overhead, so the text itself may reach the limit before it is too large.
        assert!(!too_large(&"a".repeat(PASTE_CAP), false));
        assert!(too_large(&"a".repeat(PASTE_CAP + 1), false));
        // Measured in bytes, not characters: with the frame, text of the whole limit in multibyte letters is too large.
        assert!(too_large(&"🦀".repeat(PASTE_CAP / 4), true));
    }

    #[test]
    fn the_paste_question_spells_out_letters_nobody_sees() {
        // A direction override, a zero-width letter, a C1 control, and a terminal escape all become visible, so the text
        // can't read as something other than what would run.
        let got = shown_paste("rm -rf \u{202e}dohtem\u{200b} \u{0085}\u{1b}[31m x");
        for hidden in ['\u{202e}', '\u{200b}', '\u{0085}', '\u{1b}'] {
            assert!(!got.contains(hidden), "{got:?} still holds {hidden:?}");
        }
        assert!(
            got.contains("⟨U+202E⟩")
                && got.contains("⟨U+200B⟩")
                && got.contains("⟨U+0085⟩")
                && got.contains("⟨U+001B⟩"),
            "{got}"
        );
        assert!(got.contains("rm -rf ") && got.contains("dohtem"), "ordinary letters stay: {got}");
        // Tabs and line breaks keep the lines' shape, and CRLF becomes LF.
        assert_eq!(shown_paste("ls -l\t.\r\ncat a\n"), "ls -l\t.\ncat a\n");
    }

    #[test]
    fn one_that_broke_is_let_go_of_and_attached_to_again() {
        let attach = || {
            let made = TerminalSession::spawn_stream(TerminalConfig::default(), None, std::sync::Arc::new(|| {}));
            let (session, program) = made.unwrap();
            (
                Open {
                    of: String::new(),
                    session,
                    size: Cell::new((0, 0)),
                    anchor: Cell::new(None),
                    to_program: Cell::new(false),
                    wheel: Cell::new(0.0),
                    drawn: 0,
                    broken: false,
                    typed: Default::default(),
                    used: Cell::new(0),
                },
                program,
            )
        };
        let ((works, _keeps), (broke, program)) = (attach(), attach());
        program.exit(None);
        let start = std::time::Instant::now();
        while broke.session.status() == SessionStatus::Connected {
            assert!(start.elapsed().as_secs() < 10);
            std::thread::yield_now();
        }
        let open = HashMap::from([("pty_1".to_owned(), works), ("pty_2".to_owned(), broke)]);
        let mut terminals = Terminals { open, asked: ["ses_root".to_owned()].into(), pasting: None };
        terminals.gap();
        assert_eq!(terminals.open.keys().collect::<Vec<_>>(), ["pty_1"]);
        assert!(terminals.asked.is_empty());
    }
}
