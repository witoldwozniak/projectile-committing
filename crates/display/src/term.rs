//! Terminals: what runs in one on the server, drawn and typed into. OpenCode's `terminal` crate keeps the screen
//! (Ghostty's), and this is the only file that knows it.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use look::{Look, space, text};
use rune::{Color, Drag, El, GridRow, Key, KeyEvent, Phase, Span, TextStyle, Tx, WheelEvent, col, el};
use terminal::{
    CellFlags, GhosttyKey, GridPoint, KeyAction, KeyInput, Rgb, ScrollOp, SelectionOp, SessionStatus, TerminalConfig,
    TerminalRow, TerminalSession, TerminalSnapshot, TerminalTheme, UnderlineKind,
};
use types::{Command, Item};

use crate::{DisplayHost, Seen, frame};

/// How many lines above the screen can be scrolled back to.
const BACK: usize = 10_000;

#[derive(Default)]
pub struct Terminals {
    /// Those that were looked at, by the harness's id.
    open: HashMap<String, Open>,
    /// Sessions whose terminals were asked for.
    asked: std::collections::HashSet<String>,
}

struct Open {
    session: TerminalSession,
    /// Columns and rows that the program was told.
    size: Cell<(u16, u16)>,
    /// The screen that was drawn last.
    drawn: u64,
}

fn style() -> TextStyle {
    // A pair of letters that is drawn as one would leave its cells.
    let mut style = text::CODE.lh(18.0);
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

/// The harness's id of the terminal `name`, and whether its program still runs.
fn find<H: DisplayHost>(s: &H, session: &str, name: &str) -> Option<(String, bool)> {
    let found = s.store().talk(session)?.terminals.iter().find(|one| one.name == name)?;
    Some((found.id.clone(), found.runs))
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
        let Item::Terminal { name } = &seen.item else { continue };
        if s.display_mut().terminals.asked.insert(seen.session.clone()) {
            s.send(Command::Terminals { session: seen.session.clone() });
        }
        let Some((id, _)) = find(s, &seen.session, name) else { continue };
        let Some(room) = s.display().rooms.get(&key(&id)).copied() else { continue };
        let fits = fits(room);
        if !s.display().terminals.open.contains_key(&id) {
            match s.terminal(&id, config(s.look())) {
                Ok(session) => {
                    // It hears its size below. Until then it holds back what is typed.
                    let open = Open { session, size: Cell::new((0, 0)), drawn: 0 };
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
    let gone = |id: &String| {
        s.store().sessions().all(|session| {
            s.store().talk(&session.id).is_none_or(|talk| talk.terminals.iter().all(|one| one.id != *id))
        })
    };
    let gone: Vec<String> = s.display().terminals.open.keys().filter(|id| gone(id)).cloned().collect();
    gone.iter().for_each(|id| drop(s.display_mut().terminals.open.remove(id)));
    changed
}

fn key(id: &str) -> String {
    format!("terminal-{id}")
}

pub fn view<H: DisplayHost>(s: &H, session: &str, name: &str) -> El {
    let look: &Look = s.look();
    let Some((id, runs)) = find(s, session, name) else {
        let (start, words) = ((session.to_owned(), name.to_owned()), format!("Nothing runs as {name}"));
        let button = look::button(look, "terminal-start", "Start it").on_press(move |s: &mut H, _: &mut Tx| {
            s.send(Command::StartTerminal { session: start.0.clone(), name: start.1.clone(), command: None });
        });
        return frame::note(look, &words, "").child(button);
    };
    let open = s.display().terminals.open.get(&id);
    let status = open.map(|open| open.session.status());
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
    let bar = frame::bar(look)
        .child(rune::text(said.unwrap_or_default()).font(text::SMALL).color(look.waits).truncate().grow(1.0).min_w(0.0))
        .child(end);
    let screen = open.map(|open| screen(look, open));
    let at = |id: &str| id.to_owned();
    let (typed, dragged, wheeled, pasted) = (at(&id), at(&id), at(&id), at(&id));
    let area = el()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(space::S)
        .clip_soft(0.0)
        .focusable(true)
        .label(name.to_owned())
        .focus_ring(1.0, -1.0, look.accent)
        .cursor(rune::Cursor::Text)
        .on_key(move |s: &mut H, ev: &KeyEvent, tx: &mut Tx| {
            with(s, &typed, |open| type_in(open, ev, tx)).unwrap_or(false)
        })
        .on_paste(move |s: &mut H, words: &str, _: &mut Tx| {
            with(s, &pasted, |open| open.session.paste(words));
        })
        .on_drag(move |s: &mut H, drag: &mut Drag, _: &mut Tx| {
            with(s, &dragged, |open| select(open, drag));
        })
        .on_wheel(move |s: &mut H, wheel: WheelEvent, _: &mut Tx| {
            let lines = -(wheel.dy / cell().1).round() as isize;
            with(s, &wheeled, |open| open.session.scroll(ScrollOp::Delta(lines)));
            true
        })
        .children(screen);
    col().w_full().h_full().child(bar).child(crate::measured::<H>(area, key(&id)))
}

fn with<H: DisplayHost, T>(s: &mut H, id: &str, act: impl FnOnce(&Open) -> T) -> Option<T> {
    s.display().terminals.open.get(id).map(act)
}

/// The cell under a place in the terminal's element.
fn point(x: f32, y: f32, screen: &TerminalSnapshot) -> GridPoint {
    let (w, h) = cell();
    let at =
        |place: f32, each: f32, count: u16| (((place - space::S) / each).max(0.0) as u16).min(count.saturating_sub(1));
    GridPoint::Viewport { col: at(x, w, screen.cols), row: at(y, h, screen.rows) }
}

fn select(open: &Open, drag: &Drag) {
    let screen = open.session.snapshot();
    let (start, end) = (point(drag.start_x, drag.start_y, &screen), point(drag.x, drag.y, &screen));
    let what = match (drag.phase, drag.clicks) {
        (Phase::Down, 2) => SelectionOp::Word(start),
        (Phase::Down, 3..) => SelectionOp::Line(start),
        (Phase::Down, _) => SelectionOp::Clear,
        // A click that stays where it is selects nothing.
        _ if start == end => return,
        _ => SelectionOp::Range { start, end, rectangular: false },
    };
    if drag.phase == Phase::Down {
        open.session.interact();
    }
    open.session.select(what);
}

/// Sends a key to the program. Ctrl+Shift+C and Ctrl+Shift+V copy and paste, and F6 leaves the terminal, so that the
/// keyboard is never caught in it.
fn type_in(open: &Open, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let mods = ev.mods;
    if mods.ctrl && mods.shift && ev.is_command('c') {
        open.session.selected_text().into_iter().for_each(|words| tx.copy(words));
        return true;
    }
    // Rune reads the clipboard for it, and it comes back as a paste.
    if (mods.ctrl && mods.shift && ev.is_command('v')) || ev.key == Key::Function(6) {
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
    open.session.scroll(ScrollOp::Bottom);
    open.session.send_key(input);
    true
}

/// A key as Ghostty wants it.
fn input(ev: &KeyEvent, repeats: bool) -> Option<KeyInput> {
    use GhosttyKey as G;
    let mods = ev.mods;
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
    fn letters_arrive_as_they_were_typed() {
        let polish = press(Key::Text("ż".into()), Mods { alt: true, ..Mods::NONE });
        assert_eq!((polish.text.as_deref(), polish.alt), (Some("ż"), false));
        let big = press(Key::Text("A".into()), Mods { shift: true, ..Mods::NONE });
        assert_eq!((big.key, big.text.as_deref(), big.shift), (GhosttyKey::A, Some("A"), true));
        let stop = press(Key::Command('c'), Mods { ctrl: true, ..Mods::NONE });
        assert_eq!((stop.key, stop.text, stop.ctrl, stop.unshifted_codepoint), (GhosttyKey::C, None, true, Some(99)));
    }
}
