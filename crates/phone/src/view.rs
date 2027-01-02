//! How the phone is laid out: one column at a time, with tabs at the bottom. The columns are those of the window.

use host::{Host as _, Place};
use look::{motion, size, space, text};
use projects::{Places, ProjectsHost as _};
use rune::{Cx, El, Icon, Tx, col, el, icon, row};
use rune_theme_opencode::icons;
use types::{Command, State};

use crate::app::{App, Tab};

/// The tabs, without the room that the phone keeps at its lower edge.
const TABS: f32 = 58.0;

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    if s.settings().less_motion {
        cx.reduced_motion(true);
    }
    projects::ProjectsHost::projects(s).less_motion(cx.is_reduced_motion());
    cx.zoom(s.scale);
    let [top, right, bottom, left] = cx.safe_area();
    let look = &s.look;
    look::rings(look, cx);
    let page = match s.tab {
        Tab::Home => home(s),
        Tab::Projects => projects_and_channels(s),
        Tab::Chat => chat(s),
    };
    let window = col()
        .key("phone")
        .on_any_press(|s: &mut App, _, _, _: &mut Tx| conversation::unmark(s))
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
        // Menus, the search and small notes hang on it.
        .child(
            rune::el()
                .key(projects::LAYER)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .overlay_target(projects::LAYER),
        );
    // What stands over the app keeps clear of the notch and the round corners too.
    let over = display::layer(s)
        .map(|over| col().key("over-app").pin(Some(top), Some(right), Some(bottom), Some(left)).child(over));
    projects::with_layers(s, window).children(over)
}

/// One line about something that is wrong.
fn alert(s: &App, key: &str, words: String) -> El {
    let look = &s.look;
    let words = rune::text(words).font(text::SMALL).color(look.text).wrap_anywhere().grow(1.0).min_w(0.0);
    row()
        .key(key.to_owned())
        .role("alert")
        .w_full()
        .min_h(32.0)
        .shrink_by(0.0)
        .items_center()
        .px(space::L)
        .py(space::XS)
        .fill(look.raised)
        .transition(motion::arrive())
        .child(words)
}

/// What is wrong, one line each. Only what doesn't mend by itself can be closed.
fn notes(s: &App) -> Vec<El> {
    let look = &s.look;
    let line = |key: &str, words: String| alert(s, key, words);
    let away = s.unreachable().map(|words| line("unreachable", words));
    let trouble = s.trouble().iter().enumerate().map(|(at, words)| line(&format!("trouble-{at}"), words.clone()));
    let problem = s.problem.clone().map(|words| {
        let close = look::icon_button(look, "close-problem", "Close this message", &icons::CLOSE_SMALL)
            .on_press(|s: &mut App, _: &mut Tx| s.problem = None);
        line("problem", words).child(close)
    });
    away.into_iter().chain(trouble).chain(problem).collect()
}

fn tabs(s: &App) -> El {
    let look = &s.look;
    let (waiting, unsure) = (projects::waiting(s), projects::waiting_unsure(s));
    // A reply in the open conversation is on screen, or one touch away.
    let news = s.store().all_conversations().iter().any(|session| {
        matches!(s.state(&session.id), State::NewReply | State::Failed) && s.session() != Some(&session.id)
    });
    let tab = |tab: Tab, key: &str, name: &str, glyph: &'static Icon, mark: Option<El>, says: String| {
        let here = s.tab == tab;
        let color = if here { look.text } else { look.muted };
        let picture = row().items_center().gap(space::XS).child(icon(glyph, 22.0).color(color)).children(mark);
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
            .on_press(move |s: &mut App, tx: &mut Tx| match tab {
                // To what needs the user, whatever was open there.
                Tab::Home => s.go(Place::Home, tx),
                Tab::Projects | Tab::Chat => s.turn_to(tab, tx),
            })
    };
    // As on the icon beside the projects. A phone that was just unlocked doesn't know yet whether there is more.
    let words = match (waiting, unsure) {
        (0, false) => None,
        (0, true) => Some("?".to_owned()),
        (10.., _) => Some("9+".to_owned()),
        (_, true) => Some(format!("{waiting}+")),
        (_, false) => Some(waiting.to_string()),
    };
    let count = words.map(|words| {
        let (fill, color) = if waiting > 0 { (look.news, look.on_fill) } else { (look.muted, look.side) };
        let number = rune::text(words).font(text::BADGE).color(color).nowrap();
        el().min_w(18.0).h(18.0).px(space::XS).radius(9.0).center().fill(fill).child(number)
    });
    let dot = news.then(|| el().size(8.0, 8.0).radius(4.0).fill(look.text));
    let waits = projects::waiting_words(s).map_or_else(|| "Home".to_owned(), |words| format!("Home, {words}"));
    let projects = if news { "Projects, something is new" } else { "Projects" };
    row()
        .key("tabs")
        .role("tablist")
        .w_full()
        .shrink_by(0.0)
        .fill(look.side)
        .child(tab(Tab::Home, "tab-home", "Home", &icons::CHECKLIST, count, waits))
        .child(tab(Tab::Projects, "tab-projects", "Projects", &icons::FOLDER, dot, projects.to_owned()))
        .child(tab(Tab::Chat, "tab-chat", "Chat", &icons::SPEECH_BUBBLE, None, "Chat".to_owned()))
}

/// What waits for the user, and below it what the parts put there. Usage and the settings open in its place.
/// OpenCode has no project before the first conversation in it, and a phone can't pick a folder of the computer.
const NO_PROJECTS: &str = "Nothing is here yet. Write the first message on the computer.";

fn home(s: &App) -> El {
    if s.has_no_projects() {
        return empty(s, NO_PROJECTS).fill(s.look.chat);
    }
    projects::view_page(s, Places { duels: duel::glance(s), ..Places::default() }).fill(s.look.chat)
}

/// The strip of projects, and beside it the channels of one.
fn projects_and_channels(s: &App) -> El {
    let look = &s.look;
    let channels = match projects::open(s) {
        Some(_) => projects::channels(s).w_full(),
        None => empty(s, NO_PROJECTS),
    };
    row()
        .fill(look.side)
        .child(projects::strip(s))
        .child(look::line_down(look))
        .child(col().grow(1.0).min_w(0.0).h_full().child(channels))
}

fn empty(s: &App, words: &str) -> El {
    let words = rune::text(words.to_owned()).key("empty").font(text::BODY).color(s.look.muted).wrap();
    col().w_full().h_full().center().padding(space::XL).child(words)
}

/// The open conversation or thread. What the display shows stands over it.
fn chat(s: &App) -> El {
    let look = &s.look;
    let Some(session) = s.session() else {
        return empty(s, "Open a conversation under Projects.").fill(look.chat);
    };
    if s.beside {
        let close = look::icon_button(look, "close-display", "Back to the chat", &icons::ARROW_LEFT)
            .on_press(|s: &mut App, _: &mut Tx| s.beside = false);
        let name = rune::text(s.name(session)).role("heading").font(text::HEADING).color(look.text).truncate();
        let heading = row().w_full().shrink_by(0.0).items_center().gap(space::S).fill(look.side);
        return col()
            .key("beside")
            .role("main")
            .fill(look.chat)
            .transition(motion::arrive())
            .child(heading.child(close).child(name))
            .child(look::line_across(look))
            .child(display::view(s, session).grow(1.0).min_h(0.0));
    }
    let directory = s.directory(session);
    let foot = match approvals::view(s, session, &directory) {
        Some(request) => request,
        None => {
            let foot = if s.writes(session) { text_box::view(s, session) } else { projects::thread_foot(s, session) };
            approvals::after(s, session, foot, |s, session, tx| {
                if s.writes(session) {
                    text_box::focus(session, tx);
                }
            })
        }
    };
    let trouble = s.chat_trouble(session).into_iter().enumerate();
    col()
        .key("chat")
        .role("main")
        .fill(look.chat)
        .child(heading(s, session))
        .child(look::line_across(look))
        .children(projects::head(s, session))
        .child(conversation::view(s, session))
        .children(trouble.map(|(at, words)| alert(s, &format!("chat-trouble-{at}"), words)))
        .children(approvals::threads(s, session, &directory))
        .children(projects::denied(s, session))
        .children(projects::still_running(s, session))
        .child(foot)
}

/// Which conversation it is, and the button that stops it.
fn heading(s: &App, session: &str) -> El {
    let look = &s.look;
    let project = s.store().home(session).map(|home| s.store().projects.name(home).to_owned());
    let name = rune::text(s.name(session)).role("heading").font(text::HEADING).color(look.text).truncate();
    let project = project.map(|project| rune::text(project).font(text::SMALL).color(look.muted).truncate());
    // The one at the task ends its agent's run too.
    let stop = (s.store().works(session) && !projects::head_stops(s, session)).then(|| {
        let session = session.to_owned();
        look::button(look, "stop", "Stop").on_press(move |s: &mut App, _: &mut Tx| {
            s.send(Command::Stop { session: session.clone() });
        })
    });
    let display = look::icon_button(look, "display", "Show the display", &icons::LAYOUT_RIGHT)
        .on_press(|s: &mut App, _: &mut Tx| s.beside = true);
    row()
        .w_full()
        .min_h(size::TOUCH + space::S)
        .shrink_by(0.0)
        .items_center()
        .gap(space::S)
        .px(space::L)
        .fill(look.side)
        .child(col().grow(1.0).min_w(0.0).child(name).children(project))
        .children(stop)
        .child(display)
}
