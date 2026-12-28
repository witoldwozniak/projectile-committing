//! How the overview looks: a row for each project, and below them who wrote it.

use std::collections::{BTreeMap, HashMap, HashSet};

use host::Place;
use look::{corner, size, space, text};
use rune::{El, Tx, col, row};
use types::tracker::{Content, TaskState};
use types::{State as Doing, Time};

use crate::kept::Said;
use crate::policy::{AT_MOST_EVERY, MINUTE};
use crate::source::{Need, Source, plain, sources};
use crate::{OverviewHost, change};

const HOUR: Time = 60 * MINUTE;
const DAY: Time = 24 * HOUR;

const WHO: &str = "A model writes this from the reports of each project's own agents. It can only read, and it can be wrong. \
                   What waits for you is counted by the app.";

fn ago(now: Time, then: Time) -> String {
    match (now - then).max(0) {
        ..MINUTE => "just now".to_owned(),
        past @ MINUTE..HOUR => format!("{} min ago", past / MINUTE),
        past @ HOUR..DAY => format!("{} h ago", past / HOUR),
        past if past < 2 * DAY => "yesterday".to_owned(),
        past => format!("{} days ago", past / DAY),
    }
}

/// `None` when no project has a report or a statement. Then there is no heading either.
pub fn view<H: OverviewHost>(s: &H) -> Option<El> {
    let (look, state, now) = (s.look(), s.overview(), s.now());
    let note = |words: String| rune::text(words).font(text::SMALL).color(look.muted).wrap();
    let kept = &state.kept;
    let mut rows = Vec::new();
    let mut news = false;
    if state.tracked && !s.store().projects.order().is_empty() {
        let sources = sources(s);
        if sources.is_empty() {
            return None;
        }
        if state.cannot {
            let words = "This OpenCode server can't have a model sum up the reports. They stand below as the agents wrote them.";
            return Some(note(words.to_owned()).key("overview-cannot"));
        }
        let waits = waits(s);
        for source in &sources {
            let said = kept.said.get(source.project);
            let need = source.need(s, said);
            news |= matches!(need, Need::Now | Need::Later(_));
            let count = waits.get(source.home).copied().unwrap_or(0);
            // One whose report was taken back goes too.
            let shown = said.filter(|said| s.store().records.get(&said.report).is_some());
            rows.push(project(s, source.home, shown, count, about(source, shown, &need)));
        }
    } else {
        // What was written before is still there without the tracker, and without the server.
        let mut all: Vec<&Said> = kept.said.values().collect();
        if all.is_empty() {
            return None;
        }
        all.sort_by_key(|said| &said.home);
        rows.extend(all.into_iter().map(|said| project(s, &said.home, Some(said), 0, None)));
        rows.push(
            note("The projects or their reports aren't known right now, so this may be old.".into())
                .key("overview-old"),
        );
    }

    let asks = kept.asked.as_ref().filter(|asked| asked.runs(now)).map(|asked| {
        let project = s.store().records.get(&asked.project).map(|record| &record.content);
        let name = match project {
            Some(Content::Project(project)) => s.store().projects.name(project.directory.trim_end_matches('/')),
            _ => "a project",
        };
        note(format!("A model is reading the reports of {name}.")).key("overview-asks")
    });
    let failed = kept.failed.as_ref().map(|failed| {
        let left = (failed.at + AT_MOST_EVERY - now).clamp(0, AT_MOST_EVERY);
        let again = match (kept.only_on_click, (left + MINUTE - 1) / MINUTE) {
            (true, _) => String::new(),
            (_, 0) => " It is tried again.".to_owned(),
            (_, minutes) => format!(" It is tried again in {minutes} min."),
        };
        let why = failed.why.trim_end_matches('.');
        note(format!("The last try, {}, failed: {why}.{again}", ago(now, failed.at)))
            .color(look.failed)
            .key("overview-failed")
    });
    let broken = state.broken.as_ref().map(|why| {
        note(format!("Nothing new is summed up, because the overview can't be kept: {why}"))
            .color(look.failed)
            .key("overview-broken")
    });
    let button = (news && asks.is_none()).then(|| {
        look::button(look, "overview-now", "Sum up what is new").on_press(|s: &mut H, _: &mut Tx| {
            let state = s.overview_mut();
            (state.wanted, state.next) = (true, 0.0);
        })
    });
    let says = if kept.only_on_click { "Sum up by itself" } else { "Only when I ask" };
    let switch = look::button(look, "overview-switch", says).on_press(|s: &mut H, _: &mut Tx| {
        change(s, |kept| kept.only_on_click = !kept.only_on_click);
        s.overview_mut().next = 0.0;
    });
    let who = if kept.only_on_click {
        format!("{WHO} It is written when you ask for it.")
    } else {
        format!("{WHO} It is written while you look at this page, when there is something new.")
    };
    let foot = row()
        .key("overview-foot")
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(space::S)
        .child(note(who).key("overview-who").grow(1.0).flex_basis(320.0).min_w(0.0))
        .children(button)
        .child(switch);
    Some(col().w_full().gap(space::XS).children(rows).children(asks).children(failed).children(broken).child(foot))
}

/// What is to be said about a statement beside how old it is.
fn about(source: &Source, said: Option<&Said>, need: &Need) -> Option<String> {
    let left_out = (source.strangers > 0).then(|| match source.strangers {
        1 => "1 report is left out, because it isn't known that an agent of this project wrote it.".to_owned(),
        n => format!("{n} reports are left out, because it isn't known that agents of this project wrote them."),
    });
    let new = match need {
        Need::None | Need::Catalog => None,
        Need::Now | Need::Later(_) if said.is_some() => Some("A newer report isn't in it yet.".to_owned()),
        Need::Now | Need::Later(_) => Some("Not summed up yet.".to_owned()),
        Need::Limit(limit) => {
            Some(format!("Its new report isn't summed up, because the limit \"{limit}\" is nearly used up."))
        }
        Need::NoModel => {
            Some("Its new report isn't summed up, because it isn't known which model its agents use.".to_owned())
        }
    };
    let all: Vec<String> = new.into_iter().chain(left_out).collect();
    (!all.is_empty()).then(|| all.join(" "))
}

/// The whole row leads to the project.
fn project<H: OverviewHost>(s: &H, home: &str, said: Option<&Said>, waits: usize, about: Option<String>) -> El {
    let (look, now) = (s.look(), s.now());
    let name = s.store().projects.name(home).to_owned();
    let waits = match waits {
        0 => None,
        1 => Some("1 waits for you".to_owned()),
        n => Some(format!("{n} wait for you")),
    };
    let age = said.map(|said| {
        let reports = if said.reports == 1 { "a report".to_owned() } else { format!("{} reports", said.reports) };
        let newest = if said.reports == 1 { "made" } else { "the newest made" };
        let (written, reported) = (ago(now, said.at), ago(now, said.reported));
        // An agent's words too: it can name its conversation.
        let by = s.store().session(&said.by).map(|_| format!(" by #{}", plain(&s.name(&said.by)))).unwrap_or_default();
        format!("Written {written} from {reports}{by}, {newest} {reported}.")
    });
    let below = age.into_iter().chain(about).collect::<Vec<_>>().join(" ");
    // A screen reader reads only this of a row that can be pressed.
    let wrote = said.map(|said| format!("A model wrote: {}", said.text));
    let says =
        [Some(format!("Open {name}")), waits.clone(), wrote, Some(below.clone()).filter(|words| !words.is_empty())];
    let says = says.into_iter().flatten().collect::<Vec<_>>().join("\n");
    let title = rune::text(name.clone()).font(text::NAME).color(look.text).truncate();
    // On each row, because what stands there without it looks like the app's own words.
    let whose = said.map(|_| look::badge(look, "Model's words").key(format!("overview-model-{home}")));
    let head = row()
        .w_full()
        .items_center()
        .gap(space::S)
        .child(title.min_w(0.0))
        .children(whose)
        .children(waits.map(|words| rune::text(words).font(text::SMALL).color(look.waits).nowrap()));
    let folder = home.to_owned();
    row()
        .key(format!("overview-{home}"))
        .role("button")
        .label(says)
        .focusable(true)
        .w_full()
        .min_h(look.row)
        .gap(space::M)
        .padding(space::M)
        .radius(corner::ROW)
        .fill(look.raised)
        .hover(look.selected)
        .focus_ring(2.0, -2.0, look.accent)
        .child(look::project(look, &name, size::PROJECT))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(space::XS)
                .child(head)
                .children(
                    said.map(|said| rune::text(said.text.clone()).font(text::BODY).color(look.text).wrap_anywhere()),
                )
                .child(rune::text(below).font(text::SMALL).color(look.muted).wrap()),
        )
        .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Project(folder.clone()), tx))
}

/// How many things wait for the user in each project, by its folder: requests, sessions that stand still, and tasks that
/// need the user. Nothing that an agent says about it counts, apart from the state of its task.
fn waits<H: OverviewHost>(s: &H) -> HashMap<&str, usize> {
    let store = s.store();
    let mut found: BTreeMap<String, &str> = BTreeMap::new();
    let mut asked: HashSet<&str> = HashSet::new();
    for request in store.requests() {
        asked.extend(request.session.as_deref());
        if let Some(home) = store.home_of_request(request) {
            found.insert(format!("request {}", request.id), home);
        }
    }
    let stands = |id: &str| store.state(id, None) == Doing::Waits;
    for session in store.sessions().filter(|session| !asked.contains(&*session.id) && stands(&session.id)) {
        found.extend(store.home(&session.id).map(|home| (format!("session {}", session.id), home)));
    }
    for source in sources(s) {
        for record in store.records.of_project(source.project) {
            let Content::Task(task) = &record.content else { continue };
            // What its session asks for is counted already.
            let known = task.session.as_deref().is_some_and(stands);
            if task.state == TaskState::NeedsUser && !known {
                found.insert(format!("task {}", record.id), source.home);
            }
        }
    }
    let mut counts = HashMap::new();
    found.into_values().for_each(|home| *counts.entry(home).or_default() += 1);
    counts
}
