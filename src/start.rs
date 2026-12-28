//! The start screen: what waits for the person first, then every project with what goes on in it.

use opencode_kit::model::Pending;
use opencode_ui::focus::FocusExt as _;
use opencode_ui::scroller::{Bar, scroller};
use opencode_ui::style::{H2, UI, UI_MED, UI_SMALL};
use rune::{El, Tx, col, icon, row, spacer, text};
use rune_theme_opencode::icons;
use session_view::palette::Pal;

use crate::app::{App, State, now_ms};
use crate::view::{state_mark, state_words, troubles};

const WIDTH: f32 = 760.0;
/// The narrowest a project's card gets before they stand in one column.
const CARD: f32 = 300.0;
/// How many conversations and threads a project's card names.
const NAMED: usize = 4;

pub fn view(s: &App, p: &Pal) -> El {
    let page = col()
        .key("start-page")
        .w_full()
        .max_w(WIDTH)
        .px(24.0)
        .py(32.0)
        .gap(28.0)
        .child(section(p, "waits", "Waits for you", waits(s, p)))
        .child(section(p, "projects-section", "Projects", projects(s, p)));
    let viewport = col().grow(1.0).min_h(0.0).w_full();
    let content = col().w_full().items_center().child(page);
    let list = scroller("start-scroll").bar(Bar::ScrollView).build::<App>(p, viewport, content);
    col().key("start").role("main").children(troubles(s, p, s.trouble())).child(list)
}

fn section(p: &Pal, key: &str, title: &str, body: Vec<El>) -> El {
    let heading = text(title.to_owned()).role("heading").font(H2).color(p.text);
    col().key(key.to_owned()).w_full().gap(8.0).child(heading).children(body)
}

fn note(p: &Pal, words: &str) -> El {
    text(words.to_owned()).font(UI).color(p.muted)
}

fn waits(s: &App, p: &Pal) -> Vec<El> {
    let mut rows: Vec<El> = s.requests.iter().map(|request| request_row(s, p, request)).collect();
    if let Some(words) = waits_note(s) {
        rows.push(note(p, words));
    }
    rows
}

/// What to say when the list may not be everything.
fn waits_note(s: &App) -> Option<&'static str> {
    if s.waits_unsure() {
        Some("Something else may wait, but the server didn't say.")
    } else if !s.waits_known() {
        Some("Looking for what waits for you.")
    } else {
        s.requests.iter().next().is_none().then_some("Nothing.")
    }
}

fn request_row(s: &App, p: &Pal, request: &Pending) -> El {
    let home = s.home_of_request(request);
    let project = home.map_or("A project", |home| s.projects.name(home));
    let from = s.sessions.get(request.session()).map(|info| s.name(&info.id));
    let place = from.map_or_else(|| project.to_owned(), |name| format!("{project}: {name}"));
    let what = request_words(request);
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(what.clone()).font(UI_MED).color(p.text).max_lines(2).wrap_anywhere())
        .child(text(place.clone()).font(UI_SMALL).color(p.muted).truncate());
    let id = request.id().to_owned();
    row()
        .key(format!("waits-{id}"))
        .role("button")
        .label(format!("{what} {place}"))
        .focusable(true)
        .focus_default(p)
        .w_full()
        .items_center()
        .gap(12.0)
        .px(12.0)
        .py(10.0)
        .radius(10.0)
        .fill(p.layer1)
        .hover(p.layer2)
        .press(p.layer3)
        .border(1.0, p.border_muted)
        .children(home.map(|home| s.project_icon(p, home, 24.0)))
        .child(words)
        .child(icon(&icons::CHEVRON_RIGHT, 16.0).color(p.icon_muted))
        .on_press(move |s: &mut App, tx: &mut Tx| s.open_request(&id, tx))
}

/// What an agent waits for, in a line.
fn request_words(request: &Pending) -> String {
    match request {
        Pending::Permission { message, .. } if !message.is_empty() => message.clone(),
        Pending::Permission { action, resources, .. } if resources.is_empty() => format!("Asks to use {action}"),
        Pending::Permission { action, resources, .. } => format!("Asks to use {action}: {}", resources.join(", ")),
        Pending::Form { title, fields, .. } => {
            let first = fields.iter().flat_map(|field| [&field.description, &field.title]).chain([title]);
            let question = first.into_iter().find(|words| !words.is_empty());
            question.map_or_else(|| "Asks a question".to_owned(), |words| format!("Asks: {words}"))
        }
    }
}

fn projects(s: &App, p: &Pal) -> Vec<El> {
    if s.projects.order().is_empty() {
        // There's always one, the folder the window was started in, once the lists are here.
        return if s.trouble().is_empty() { vec![note(p, "Loading the projects.")] } else { Vec::new() };
    }
    let cards = s.projects.order().iter().map(|home| card(s, p, home));
    vec![rune::el().key("cards").w_full().auto_fill_columns(CARD).gap(12.0).children(cards)]
}

fn card(s: &App, p: &Pal, home: &str) -> El {
    let name = s.projects.name(home).to_owned();
    let folder = home.to_owned();
    let head = row()
        .key("open")
        .role("button")
        .label(format!("Open {name}"))
        .help(home.to_owned())
        .focusable(true)
        .focus_inset(p)
        .w_full()
        .items_center()
        .gap(10.0)
        .px(12.0)
        .py(10.0)
        .radius(10.0)
        .hover(p.hover)
        .press(p.pressed)
        .child(s.project_icon(p, home, 24.0))
        .child(text(name).font(UI_MED).color(p.text).truncate())
        .child(spacer())
        .child(text(summary(s, home)).font(UI_SMALL).color(p.muted).nowrap())
        .on_press(move |s: &mut App, tx: &mut Tx| s.open_project(&folder, tx));
    let named = s.going_on(home);
    let empty = named.is_empty().then(|| row().px(12.0).py(6.0).child(note(p, "No conversations yet")));
    let rows = named.into_iter().take(NAMED).map(|(session, state)| session_row(s, p, session, state));
    col()
        .key(format!("card-{home}"))
        .role("group")
        .min_w(0.0)
        .radius(10.0)
        .fill(p.layer1)
        .border(1.0, p.border_muted)
        .child(head)
        .child(col().w_full().px(4.0).pb(6.0).children(empty).children(rows))
}

/// What goes on in the project in the folder `home`, in a few words.
fn summary(s: &App, home: &str) -> String {
    let waiting = s.requests.iter().filter(|request| s.home_of_request(request) == Some(home)).count();
    let working = s.working(home);
    let count = |n: usize, one: &str, more: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {more}")),
    };
    let going_on = s.going_on(home);
    let all = |wanted: State| going_on.iter().filter(|(_, state)| *state == wanted).count();
    let said = [
        count(waiting, "waits for you", "wait for you"),
        count(working, "working", "working"),
        count(all(State::Unsent), "not sent", "not sent"),
        count(all(State::NewReply), "new reply", "new replies"),
    ];
    let said: Vec<String> = said.into_iter().flatten().collect();
    if said.is_empty() { "Idle".to_owned() } else { said.join(", ") }
}

fn session_row(s: &App, p: &Pal, session: &str, state: State) -> El {
    let name = s.name(session);
    let aside = match s.sessions.get(session).filter(|_| state == State::Idle) {
        Some(info) => ago(now_ms(), info.active_ms()),
        None => state_words(state).to_owned(),
    };
    let id = session.to_owned();
    row()
        .key(session.to_owned())
        .role("button")
        .label(format!("{name}, {aside}"))
        .focusable(true)
        .focus_inset(p)
        .w_full()
        .items_center()
        .gap(6.0)
        .px(8.0)
        .py(6.0)
        .radius(6.0)
        .hover(p.hover)
        .press(p.pressed)
        .child(state_mark(p, state))
        .child(text(name).font(UI).color(p.text).truncate().grow(1.0).min_w(0.0))
        .child(text(aside).font(UI_SMALL).color(p.muted).nowrap())
        .on_press(move |s: &mut App, tx: &mut Tx| s.open(&id, tx))
}

/// How long ago `then` was.
fn ago(now: i64, then: i64) -> String {
    let minutes = (now - then).max(0) / 60_000;
    match minutes {
        0 => "Just now".to_owned(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        1440..2880 => "Yesterday".to_owned(),
        _ => format!("{} days ago", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opencode_kit::model::{parse_form, parse_permission};
    use serde_json::json;

    #[test]
    fn a_request_says_what_it_is_about() {
        let approval = json!({"id": "a", "sessionID": "s", "action": "shell", "resources": ["ls", "rm x"]});
        assert_eq!(request_words(&parse_permission(&approval).unwrap()), "Asks to use shell: ls, rm x");
        let field = json!({"key": "k", "type": "string", "title": "Color", "description": "Which color?"});
        let question = json!({"id": "f", "sessionID": "s", "title": "", "fields": [field]});
        assert_eq!(request_words(&parse_form(&question).unwrap()), "Asks: Which color?");
    }

    #[test]
    fn times_are_said_in_the_largest_fitting_unit() {
        let hour = 3_600_000;
        assert_eq!(ago(hour, hour + 5_000), "Just now", "the server's clock may be ahead");
        assert_eq!(ago(hour, 0), "1 h ago");
        assert_eq!(ago(hour - 1, 0), "59 min ago");
        assert_eq!(ago(24 * hour, 0), "Yesterday");
        assert_eq!(ago(48 * hour, 0), "2 days ago");
    }
}
