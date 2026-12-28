//! What the window draws: the taskbar on the left, and the start screen or a conversation beside it.

use opencode_ui::focus::FocusExt as _;
use opencode_ui::palette::kit;
use opencode_ui::scroller::{Bar, scroller};
use opencode_ui::style::{DOT, DOT_BADGE, Dot, HEADER_H, UI, busy_glyph, status_dot};
use opencode_ui::{popup, widgets};
use project_icon::{Finish, Look, Palette, Style};
use rune::{Cx, El, Icon, Side, Tx, col, el, icon, row, text};
use rune_kit::{ButtonVariant, SplitPane};
use rune_theme_opencode::icons;
use session_view::composer;
use session_view::palette::{Pal, pal};

use crate::app::{App, CANVAS_SHARE, Page, State};
use crate::{panes, start, threads};

const BAR: f32 = 48.0;
const TILE: f32 = 36.0;
/// OpenCode's icons have no house.
static HOME: Icon = Icon {
    name: "home",
    view: 16.0,
    body: r#"<path d="M2.5 7L8 2.5L13.5 7V13.5H9.5V9.5H6.5V13.5H2.5V7Z" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let scale = cx.env().scale;
    session_view::scroller::set_device_scale(scale);
    s.icons.set_scale(scale);
    s.icons.set_look(Look::style(Style::Desktop));
    s.icons.set_finish(Finish::Dome);
    let p: &Pal = &pal(cx.system_dark());
    let page = match s.page {
        Page::Start => start::view(s, p),
        Page::Talk => talk(s, p, cx.window_size().0 - BAR),
    };
    row()
        .key("window")
        .w_full()
        .h_full()
        .fill(p.bg_deep)
        .child(taskbar(s, p))
        .child(page.grow(1.0).min_w(0.0).h_full().fill(p.bg_base))
        .children(session_view::overlays(s, p, cx))
        .children(opencode_pickers::view::layer(s, p))
        .children(popup::view(s, p))
}

/// A window with less room than this shows the canvas or the chat, not both.
const BOTH: f32 = 760.0;
/// The smallest the canvas and the chat get beside each other.
const SMALLEST: (f32, f32) = (360.0, 360.0);

/// The canvas in the middle and the chat on the right.
fn talk(s: &App, p: &Pal, room: f32) -> El {
    if room < BOTH {
        return if s.canvas_first { canvas_alone(s, p) } else { chat(s, p, true) };
    }
    SplitPane::horizontal(s.canvas_share, panes::view(s, p), chat(s, p, false))
        .key("talk")
        .min_sizes(SMALLEST.0, SMALLEST.1)
        .tab_stop(true)
        .label("Resize the canvas and the chat")
        .divider_color(p.border_muted)
        .on_change(|s: &mut App, share| s.canvas_share = share)
        .on_double_press(|s: &mut App| s.canvas_share = CANVAS_SHARE)
        .build(&kit(p))
}

fn canvas_alone(s: &App, p: &Pal) -> El {
    let back = button(p, "show-chat", "Show the chat", |s: &mut App, _: &mut Tx| s.canvas_first = false);
    let heading = row().w_full().h(HEADER_H).shrink().items_center().px(12.0).child(back);
    let canvas = panes::view(s, p).grow(1.0).min_h(0.0);
    col().key("talk").child(heading).child(canvas).children(troubles(s, p, s.chat_trouble()))
}

/// The open conversation or thread, with the text box under it, or the request that waits in its place.
fn chat(s: &App, p: &Pal, alone: bool) -> El {
    let chat = s.chat();
    let transcript = chat.loaded.then_some(&chat.talk);
    let header = threads::header(s, p, alone);
    let foot = if s.writes() { composer::dock(s, p) } else { threads::foot(s, p) };
    col()
        .key("chat")
        .child(session_view::timeline_area(s, p, &chat.id, transcript, Vec::new(), Some(header)))
        .children(troubles(s, p, s.chat_trouble()))
        .child(foot)
}

/// What went wrong, one line each. Only what doesn't mend by itself can be closed.
pub fn troubles(s: &App, p: &Pal, said: Vec<String>) -> Vec<El> {
    let line = |words: String| {
        row()
            .px(24.0)
            .py(4.0)
            .gap(8.0)
            .w_full()
            .center()
            .role("alert")
            .child(text(words).font(UI).color(p.muted).wrap_anywhere().shrink().min_w(0.0))
    };
    let mut lines: Vec<El> = said.into_iter().map(line).collect();
    if let Some(problem) = &s.problem {
        let close = icon_button(p, "close-problem", "Close this message", &icons::CLOSE_SMALL)
            .on_press(|s: &mut App, _: &mut Tx| s.problem = None);
        lines.push(line(problem.clone()).child(close));
    }
    lines
}

fn taskbar(s: &App, p: &Pal) -> El {
    let start = s.page == Page::Start;
    let first = tile(p, "start", "Start screen", start, icon(&HOME, 20.0).color(p.icon))
        .on_press(|s: &mut App, tx: &mut Tx| s.open_start(tx));
    let open = (!start).then(|| s.home());
    let projects = s.projects.order().iter().map(|home| {
        let waits = s.requests.iter().any(|request| s.home_of_request(request) == Some(home));
        let name = s.projects.name(home);
        let label = if waits { format!("{name}, waits for you") } else { name.to_owned() };
        let dot = waits.then(|| status_dot(p, Dot::Attention, DOT_BADGE).pin(None, Some(3.0), Some(3.0), None));
        let home = home.clone();
        tile(p, &format!("project-{home}"), &label, open == Some(&*home), s.project_icon(p, &home, 24.0))
            .children(dot)
            .on_press(move |s: &mut App, tx: &mut Tx| s.open_project(&home, tx))
    });
    let viewport = col().grow(1.0).min_h(0.0).w_full();
    let content = col().w_full().gap(4.0).items_center().children(projects);
    col()
        .key("taskbar")
        .role("navigation")
        .label("Projects")
        .w(BAR)
        .h_full()
        .shrink()
        .py(6.0)
        .gap(6.0)
        .items_center()
        .child(first)
        .child(el().w(24.0).h(1.0).fill(p.border_muted))
        .child(scroller("projects").bar(Bar::Hidden).hidden(viewport, content))
}

fn tile(p: &Pal, key: &str, label: &str, open: bool, picture: El) -> El {
    let tile = el()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .help_side(Side::Right)
        .focusable(true)
        .size(TILE, TILE)
        .radius(8.0)
        .center()
        .focus_inset(p)
        .a11y_selected(open)
        .child(picture);
    if open { tile.fill(p.pressed) } else { tile.hover(p.hover).press(p.pressed) }
}

pub fn icon_button(p: &Pal, key: &str, label: &str, glyph: &'static Icon) -> El {
    el().key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .focusable(true)
        .size(28.0, 28.0)
        .radius(6.0)
        .center()
        .hover(p.hover)
        .press(p.pressed)
        .focus_inset(p)
        .child(icon(glyph, 16.0).color(p.icon_muted))
}

pub fn button(p: &Pal, key: &str, label: &str, press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    widgets::button(label, ButtonVariant::Neutral).build(&kit(p)).key(key.to_owned()).on_press(press)
}

/// What stands before a conversation's or thread's name.
pub fn state_mark(p: &Pal, state: State) -> El {
    let slot = el().size(16.0, 16.0).center();
    match state {
        State::Waits => slot.child(status_dot(p, Dot::Attention, DOT)),
        State::Works => slot.child(busy_glyph(&kit(p), 14.0)),
        State::Unsent | State::Failed => slot.child(status_dot(p, Dot::Failed, DOT)),
        State::NewReply => slot.child(status_dot(p, Dot::Unread, DOT)),
        State::Draft | State::Idle => slot,
    }
}

pub fn state_words(state: State) -> &'static str {
    match state {
        State::Waits => "Waits for you",
        State::Unsent => "Not sent",
        State::Works => "Working",
        State::Failed => "Stopped with an error",
        State::NewReply => "New reply",
        State::Draft => "Draft",
        State::Idle => "Idle",
    }
}

/// The colors project icons are drawn in.
pub fn palette(p: &Pal) -> Palette {
    Palette {
        dark: p.dark,
        forced: p.forced,
        avatars: p.avatars,
        fg: p.avatar_fg,
        ink: p.text,
        bg: p.bg_base,
        tile: p.layer3,
        ring: if p.forced { p.q.border_strong } else { p.ring },
    }
}
