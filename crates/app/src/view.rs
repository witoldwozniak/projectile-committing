//! What the window draws, put together from its parts.

use host::Host as _;
use opencode_ui::focus::FocusExt as _;
use opencode_ui::palette::{Pal, kit, pal};
use opencode_ui::style::UI;
use opencode_ui::{popup, widgets};
use rune::{Cx, El, Icon, Tx, el, icon, row, text};
use rune_kit::ButtonVariant;
use rune_theme_opencode::icons;

use crate::app::{App, Page};
use crate::closing;
use crate::parts::{approvals, conversation, display, pointing, projects, text_box, tools};

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    if s.settings().less_motion {
        cx.reduced_motion(true);
    }
    let scale = cx.env().scale;
    opencode_ui::scroller::set_device_scale(scale);
    projects::less_motion(s, cx.is_reduced_motion());
    let p: &Pal = &pal(cx.system_dark());
    // Until it is drawn: a narrow window shows only the chat.
    s.display.hidden.set(true);
    // Nothing else is to be seen then, so nobody can point at the display either.
    if let Some(page) = display::presented(s) {
        return row().key("window").w_full().h_full().child(page).children(closing::layer(s));
    }
    let page = match s.page {
        // Nobody fills a place on the start screen yet.
        Page::Start => projects::home(s, p, ::projects::Places::default()),
        Page::Setup => {
            let said = troubles(s, p, s.trouble());
            rune::col().key("setup").child(tools::view(s).grow(1.0).min_h(0.0)).children(said)
        }
        Page::Talk => {
            let room = cx.window_size().0 - projects::BAR;
            projects::columns(s, p, room, |alone| chat(s, p, alone), || display::view(s))
        }
    };
    let (overlays, popup, closing) = (session_view::overlays(s, p, cx), popup::view(s, p), closing::layer(s));
    let (width, height) = cx.window_size();
    let covered = !overlays.is_empty() || !popup.is_empty() || closing.is_some() || ::projects::covers(s);
    s.display.window.set(Some([width, height]));
    s.display.hidden.set(s.display.hidden.get() || covered);
    row()
        .key("window")
        .w_full()
        .h_full()
        .fill(p.bg_deep)
        .child(projects::taskbar(s, p))
        .child(page.grow(1.0).min_w(0.0).h_full().fill(p.bg_base))
        .children(overlays)
        .children(display::layer(s))
        .children(popup)
        .children(closing)
}

/// The open conversation or thread, with the text box under it, or the request that waits in its place. `alone`: there is
/// no room for the canvas beside it.
fn chat(s: &App, p: &Pal, alone: bool) -> El {
    let foot = approvals::request(s, p)
        .unwrap_or_else(|| if s.writes() { text_box::view(s) } else { projects::thread_foot(s, p) });
    rune::col()
        .key("chat")
        .child(conversation::view(s, p, s.here(), projects::heading(s, p, alone)))
        .children(troubles(s, p, s.chat_trouble()))
        .children(pointing::view(s))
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
            .child(text(words).selectable(true).font(UI).color(p.muted).wrap_anywhere().shrink().min_w(0.0))
    };
    let mut lines: Vec<El> = said.into_iter().map(line).collect();
    if let Some(problem) = &s.problem {
        let close = icon_button(p, "close-problem", "Close this message", &icons::CLOSE_SMALL)
            .on_press(|s: &mut App, _: &mut Tx| s.problem = None);
        lines.push(line(problem.clone()).child(close));
    }
    lines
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
