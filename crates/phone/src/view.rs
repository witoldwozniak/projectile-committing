//! How the phone is laid out: one column at a time, with tabs at the bottom. The columns are those of the window.

use host::{Host as _, Place};
use look::{size, space, text};
use projects::Places;
use rune::{Cx, El, Icon, ScrollSpec, Tx, col, el, icon, row};
use rune_theme_opencode::icons;
use types::{Command, State};

use crate::app::{App, Tab};

/// The tabs, without the room that the phone keeps at its lower edge.
const TABS: f32 = 52.0;
/// The least height of what a finger touches.
const TOUCH: f32 = 44.0;

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    if s.settings().less_motion {
        cx.reduced_motion(true);
    }
    cx.zoom(s.scale);
    let [top, right, bottom, left] = cx.safe_area();
    let look = &s.look;
    let page = match s.tab {
        Tab::Home => home(s),
        Tab::Projects => projects_and_channels(s),
        Tab::Chat => chat(s),
    };
    col()
        .key("phone")
        .w_full()
        .h_full()
        .fill(look.side)
        .pt(top)
        .pr(right)
        .pl(left)
        .children(notes(s))
        .child(page.grow(1.0).min_h(0.0).w_full())
        .child(look::line_across(look))
        .child(tabs(s).pb(bottom))
}

/// What is wrong, one line each. Only what doesn't mend by itself can be closed.
fn notes(s: &App) -> Vec<El> {
    let look = &s.look;
    let line = |key: &str, words: String| {
        let words = rune::text(words).font(text::SMALL).color(look.text).wrap_anywhere().grow(1.0).min_w(0.0);
        row()
            .key(key.to_owned())
            .role("alert")
            .w_full()
            .min_h(32.0)
            .shrink_by(0.0)
            .items_center()
            .pl(space::L)
            .fill(look.raised)
            .child(words)
    };
    let away = s.unreachable().map(|words| line("unreachable", words));
    let trouble = s.trouble().iter().enumerate().map(|(at, words)| line(&format!("trouble-{at}"), words.clone()));
    let problem = s.problem.clone().map(|words| {
        let close = pressed("close-problem", "Close this message")
            .size(TOUCH, TOUCH)
            .child(icon(&icons::CLOSE_SMALL, 16.0).color(look.muted))
            .on_press(|s: &mut App, _: &mut Tx| s.problem = None);
        line("problem", words).child(close)
    });
    away.into_iter().chain(trouble).chain(problem).collect()
}

fn pressed(key: &str, says: &str) -> El {
    el().key(key.to_owned()).role("button").label(says.to_owned()).focusable(true).shrink_by(0.0).center()
}

fn tabs(s: &App) -> El {
    let look = &s.look;
    let waiting = s.store().requests().len();
    // A reply in the open conversation is on screen, or one touch away.
    let news = s.store().all_conversations().iter().any(|session| {
        matches!(s.state(&session.id), State::NewReply | State::Failed) && s.session() != Some(&session.id)
    });
    let tab = |tab: Tab, key: &str, name: &str, glyph: &'static Icon, mark: Option<El>, says: String| {
        let here = s.tab == tab;
        let color = if here { look.text } else { look.muted };
        let picture = row().items_center().gap(space::XS).child(icon(glyph, 20.0).color(color)).children(mark);
        col()
            .key(key.to_owned())
            .role("tab")
            .label(says)
            .a11y_selected(here)
            .focusable(true)
            .grow(1.0)
            .flex_basis(0.0)
            .h(TABS)
            .center()
            .gap(2.0)
            .child(picture)
            .child(rune::text(name.to_owned()).font(text::SMALL).color(color))
            .on_press(move |s: &mut App, tx: &mut Tx| s.turn_to(tab, tx))
    };
    let count = (waiting > 0).then(|| {
        let number = rune::text(waiting.to_string()).font(text::BADGE).color(look.on_fill);
        el().min_w(16.0).h(16.0).px(space::XS).radius(8.0).center().fill(look.news).child(number)
    });
    let dot = news.then(|| el().size(8.0, 8.0).radius(4.0).fill(look.text));
    let waits = if waiting > 0 { format!("Home, {waiting} wait for you") } else { "Home".to_owned() };
    let projects = if news { "Projects, something is new" } else { "Projects" };
    row()
        .key("tabs")
        .role("tablist")
        .w_full()
        .shrink_by(0.0)
        .fill(look.side)
        .child(tab(Tab::Home, "tab-home", "Home", &icons::NOTIFICATIONS, count, waits))
        .child(tab(Tab::Projects, "tab-projects", "Projects", &icons::FOLDER, dot, projects.to_owned()))
        .child(tab(Tab::Chat, "tab-chat", "Chat", &icons::SPEECH_BUBBLE, None, "Chat".to_owned()))
}

/// What waits for the user, and below it what the parts put there.
fn home(s: &App) -> El {
    col()
        .key("scroll-home")
        .fill(s.look.chat)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(projects::home(s, Places::default()))
}

/// The strip of projects, and beside it the channels of one.
fn projects_and_channels(s: &App) -> El {
    let look = &s.look;
    let channels = match projects::open(s) {
        Some(home) => {
            let new = look::button(look, "new-conversation", "New conversation")
                .min_h(TOUCH)
                .on_press(move |s: &mut App, tx: &mut Tx| s.go(Place::New(home.clone()), tx));
            col()
                .key("scroll-channels")
                .w_full()
                .h_full()
                .scroll(ScrollSpec { stick_bottom: false })
                .child(projects::channels(s).w_full())
                .child(col().w_full().padding(space::S).child(new))
        }
        None => empty(s, "Pick a project on the left."),
    };
    row()
        .fill(look.side)
        .child(projects::strip(s))
        .child(look::line_down(look))
        .child(col().grow(1.0).min_w(0.0).h_full().child(channels))
}

fn empty(s: &App, words: &str) -> El {
    let words = rune::text(words.to_owned()).font(text::BODY).color(s.look.muted);
    col().w_full().h_full().center().padding(space::XL).child(words)
}

/// The open conversation or thread. What the display shows stands over it.
fn chat(s: &App) -> El {
    let look = &s.look;
    let Some(session) = s.session() else {
        return empty(s, "Open a conversation under Projects.").fill(look.chat);
    };
    if let Some((_, item)) = &s.shown {
        let close = pressed("close-shown", "Back to the chat")
            .size(TOUCH, TOUCH)
            .child(icon(&icons::ARROW_LEFT, 20.0).color(look.text))
            .on_press(|s: &mut App, _: &mut Tx| s.shown = None);
        let shown = display::view(s, std::slice::from_ref(item), 0);
        return col()
            .key("shown")
            .fill(look.chat)
            .child(row().w_full().shrink_by(0.0).fill(look.side).child(close))
            .child(shown.grow(1.0).min_h(0.0));
    }
    let directory = s.directory(session);
    let foot = match approvals::view(s, session, &directory) {
        Some(request) => request,
        None if s.writes(session) => text_box::view(s, session),
        None => {
            let words = "A thread takes its work from the conversation that started it.";
            let words = rune::text(words).font(text::SMALL).color(look.muted);
            row().w_full().shrink_by(0.0).padding(space::L).child(words)
        }
    };
    col()
        .key("chat")
        .role("main")
        .fill(look.chat)
        .child(heading(s, session))
        .child(look::line_across(look))
        .child(
            col()
                .key(format!("chat-{session}"))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: true })
                .child(conversation::view(s, session)),
        )
        .child(foot.shrink_by(0.0))
}

/// Which conversation it is, and the button that stops it.
fn heading(s: &App, session: &str) -> El {
    let look = &s.look;
    let project = s.store().home(session).map(|home| s.store().projects.name(home).to_owned());
    let name = rune::text(s.name(session)).role("heading").font(text::HEADING).color(look.text).truncate();
    let project = project.map(|project| rune::text(project).font(text::SMALL).color(look.muted).truncate());
    let stop = s.store().works(session).then(|| {
        let session = session.to_owned();
        look::button(look, "stop", "Stop").min_h(TOUCH).on_press(move |s: &mut App, _: &mut Tx| {
            s.send(Command::Stop { session: session.clone() });
        })
    });
    row()
        .w_full()
        .min_h(size::HEADING.max(TOUCH + space::S))
        .shrink_by(0.0)
        .items_center()
        .gap(space::S)
        .px(space::L)
        .fill(look.side)
        .child(col().grow(1.0).min_w(0.0).child(name).children(project))
        .children(stop)
}
