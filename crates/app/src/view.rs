//! What the window draws, put together from its parts.

use host::Host as _;
use look::{Look, corner};
use opencode_ui::focus::FocusExt as _;
use opencode_ui::palette::{Pal, pal};
use opencode_ui::popup;
use opencode_ui::style::UI;
use rune::{Cx, El, HelpLook, Icon, Tx, el, icon, row, text};
use rune_theme_opencode::icons;

use crate::app::{App, Page};
use crate::closing;
use crate::missing;
use crate::parts::{approvals, conversation, display, overview, pointing, projects, text_box, tools, voice};
use crate::right_click;

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    if s.settings().less_motion {
        cx.reduced_motion(true);
    }
    // Enter presses the button that has the keyboard, as Space does.
    cx.press_on_return();
    let scale = cx.env().scale;
    opencode_ui::scroller::set_device_scale(scale);
    projects::less_motion(s, cx.is_reduced_motion());
    let look = s.look();
    let p = &colors(look);
    // The words beside a button that the pointer rests on.
    let help = HelpLook::system(true).fill(look.raised).ink(look.text);
    cx.help_look(help.radius(corner::ROW).font(::look::text::SMALL));
    // Until it is drawn: a narrow window shows only the chat.
    s.display.hidden.set(true);
    // Nothing else is to be seen then, so nobody can point at the display either.
    if let Some(page) = display::presented(s) {
        return row()
            .key("window")
            .w_full()
            .h_full()
            .child(page)
            .children(closing::layer(s))
            .children(voice::sign(s, false, true));
    }
    let room = ::projects::beside(s, cx.window_size().0);
    let page = match s.page {
        Page::Start => {
            let places = ::projects::Places { overview: overview::view(s), ..::projects::Places::default() };
            projects::home(s, p, places)
        }
        Page::Setup => {
            let said = troubles(s, p, s.trouble());
            rune::col().key("setup").child(tools::view(s).grow(1.0).min_h(0.0)).children(said)
        }
        Page::Talk => projects::columns(s, p, room, |alone| chat(s, p, alone), || display::view(s)),
    };
    let page = page.w_full().grow(1.0).min_h(0.0);
    let bar = s.page == Page::Talk && voice::is_on(s) && projects::shows_chat(s, room);
    let line = voice::line(s, bar);
    let (overlays, popup, closing) = (session_view::overlays(s, p, cx), popup::view(s, p), closing::layer(s));
    let (width, height) = cx.window_size();
    let covered = !overlays.is_empty()
        || !popup.is_empty()
        || closing.is_some()
        || s.right_click.is_some()
        || ::projects::covers(s);
    s.display.window.set(Some([width, height]));
    s.display.hidden.set(s.display.hidden.get() || covered);
    let dialog = display::layer(s);
    let sign = voice::sign(s, bar, covered || dialog.is_some() || ::conversation::covers(s));
    row()
        .key("window")
        .w_full()
        .h_full()
        .fill(p.bg_deep)
        .child(projects::taskbar(s, p))
        .child(rune::col().grow(1.0).min_w(0.0).h_full().fill(p.bg_base).children(line).child(page))
        .children(overlays)
        .children(dialog)
        .children(popup)
        .children(closing)
        .child(
            el().key(::projects::LAYER)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .overlay_target(::projects::LAYER),
        )
        // Last, because a text field on that layer has such a menu too.
        .children(right_click::layer(s))
        .children(sign)
}

/// What is still drawn with OpenCode's pieces, in the colors of the app. The desktop may prefer light ones, and the app
/// has none, so nothing here asks for that.
pub fn colors(look: &Look) -> Pal {
    Pal {
        bg_base: look.chat,
        bg_deep: look.side,
        text: look.text,
        muted: look.muted,
        icon_muted: look.muted,
        hover: look.hover,
        ..*pal(true)
    }
}

/// The open conversation or thread, with the text box under it, or the request that waits in its place. `alone`: there is
/// no room for the canvas beside it.
fn chat(s: &App, p: &Pal, alone: bool) -> El {
    // What waits stands above the bar of a thread that is switched to voice, because the microphone stays open.
    let request = approvals::request(s, p);
    let write = || if s.writes() { text_box::view(s) } else { projects::thread_foot(s) };
    let voice = voice::view(s);
    // Above the text box it is drawn there.
    let writes = voice.is_none() && request.is_none() && s.writes();
    let go_on = if writes { None } else { ::projects::go_on(s, s.here()) };
    let go_on = go_on.map(|card| rune::col().w_full().px(::look::space::S).pt(::look::space::S).child(card));
    let foot = voice.or_else(|| request.is_none().then(write));
    rune::col()
        .key("chat")
        .child(conversation::view(s, p, s.here(), projects::heading(s, p, alone)))
        .children(troubles(s, p, s.chat_trouble()))
        .children(pointing::view(s))
        .children(go_on)
        .children(request)
        .children(foot)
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
    // When the team ended, everything else that is wrong comes from that.
    let missing = missing::view(s).filter(|_| !s.team_ended());
    let mut lines: Vec<El> = missing.into_iter().chain(said.into_iter().map(line)).collect();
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

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use rune::{AppSpec, Color, Env, Runtime};
    use types::{Colors, Settings};

    use super::*;
    use crate::kept::Kept;
    use crate::launch::{Conversation, Launch};

    /// The window on `page`, on a desktop that prefers dark windows or light ones.
    fn drawn(page: Page, colors: Colors, dark: bool) -> Runtime<App> {
        drawn_in((1200.0, 700.0), page, colors, dark)
    }

    fn drawn_in(size: (f32, f32), page: Page, colors: Colors, dark: bool) -> Runtime<App> {
        let (agents, _) = opencode::testing::opencode();
        let mut app = App::new(Launch {
            agents,
            tracker: Box::new(tracker::Nowhere::default()),
            directory: "/work".into(),
            conversation: Conversation::New("ses_new".into()),
            start: false,
            by_chance: false,
            kept: Kept::read(crate::kept::tests::nowhere()).unwrap(),
        });
        app.attach(std::sync::Arc::new(|| {}));
        app.change_settings(Settings { colors, ..app.settings().clone() });
        app.page = page;
        app.problem = Some("Something is wrong".into());
        // The dialog of a window that waits to close.
        app.closing = Instant::now().checked_sub(Duration::from_secs(5));
        let spec = AppSpec {
            fonts: look::FONTS,
            families: look::FAMILIES,
            ..AppSpec::new("test", size, || unreachable!("the state is made above"), view)
        };
        let mut drawn = spec.with_state(app).headless_runtime(size, Env::new(dark, 1.0));
        settle(&mut drawn);
        drawn
    }

    fn settle(drawn: &mut Runtime<App>) {
        (0..90).for_each(|_| {
            drawn.frame(1.0 / 60.0);
        });
    }

    /// Every color on screen, with where it is.
    fn colors_of(drawn: &Runtime<App>) -> Vec<(String, [Option<Color>; 4])> {
        let elements = drawn.elements().into_iter();
        elements.map(|e| (e.path, [Some(e.fill), e.effective_fill, e.border_color, e.text_color])).collect()
    }

    #[test]
    fn a_window_with_room_for_one_leads_from_the_display_back_to_the_chat() {
        let mut drawn = drawn_in((700.0, 700.0), Page::Talk, Colors::Dark, true);
        drawn.update(|s, _| {
            s.closing = None;
            s.projects.canvas_first = true;
        });
        settle(&mut drawn);
        assert!(drawn.find("chat").is_none() && drawn.find("show-channels").is_some());
        host::click(&mut drawn, "show-chat");
        settle(&mut drawn);
        assert!(drawn.find("chat").is_some() && drawn.find("show-chat").is_none());
        assert!(drawn.find("show-display").is_some());
        // So does the list, also with the conversation that is open.
        host::click(&mut drawn, "show-display");
        settle(&mut drawn);
        host::click(&mut drawn, "show-channels");
        settle(&mut drawn);
        host::click(&mut drawn, "channel-ses_new");
        settle(&mut drawn);
        assert!(drawn.find("chat").is_some() && drawn.find("show-chat").is_none());
    }

    #[test]
    fn the_desktop_does_not_change_the_colors() {
        for page in [Page::Start, Page::Talk, Page::Setup] {
            for (colors, look) in [(Colors::Dark, Look::dark()), (Colors::Lighter, Look::lighter())] {
                let mut dark = drawn(page, colors, true);
                let mut light = drawn(page, colors, false);
                let expected = colors_of(&dark);
                assert!(expected.len() > 40 && expected.iter().any(|(path, _)| path.contains("closing")));
                assert_eq!(colors_of(&light), expected);
                // The preference changes while the window is open.
                for (drawn, prefers_dark) in [(&mut dark, false), (&mut light, true)] {
                    drawn.set_system_dark(prefers_dark);
                    settle(drawn);
                    assert_eq!(colors_of(drawn), expected);
                }
                let ground =
                    expected.iter().find(|(path, _)| path.ends_with("window")).expect("the window has a ground");
                assert_eq!(ground.1[0], Some(look.side));
            }
        }
    }
}
