//! How the overview looks: a row for each project, and below them who wrote it.

use std::collections::{HashMap, HashSet};

use host::Place;
use look::{corner, size, space, text};
use rune::{El, Tx, col, row};
use types::tracker::{Content, TaskState};
use types::{State as Doing, Time};

use crate::kept::{Failed, Said};
use crate::policy::{AN_HOUR, MINUTE};
use crate::source::{Need, Source, says_nothing_waits, sources};
use crate::{OverviewHost, change, want};

const HOUR: Time = 60 * MINUTE;
const DAY: Time = 24 * HOUR;

const WHO: &str = "A model writes this from the reports of each project's own agents. It can only read, and it can be wrong. \
                   The app counts what waits for you: requests, conversations that stand still, and tasks.";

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
        let waits = waits(s, &sources);
        for source in &sources {
            let need = source.need(s, kept, &state.models);
            news |= matches!(need, Need::Now | Need::Later(_) | Need::Models);
            // One whose report was taken back goes too.
            let said = kept.said.get(source.project).filter(|said| s.store().records.get(&said.report).is_some());
            let failed = kept.failed.get(source.project).filter(|_| need != Need::None);
            let failed = failed.map(|failed| fails(failed, now, kept.only_on_click));
            let count = waits.get(source.home).copied().unwrap_or(0);
            let hushed = said.is_some_and(|said| says_nothing_waits(&said.text)) && (count > 0 || source.names_waits());
            let about = about(source, said, &need, hushed);
            rows.push(project(s, source.home, said.filter(|_| !hushed), (count, source.names_waits()), about, failed));
        }
    } else {
        // What was written before is still there without the tracker, and without the server.
        let mut all: Vec<&Said> = kept.said.values().collect();
        if all.is_empty() {
            return None;
        }
        all.sort_by_key(|said| &said.home);
        rows.extend(all.into_iter().map(|said| project(s, &said.home, Some(said), (0, false), None, None)));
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
    let full = kept.within_an_hour(now).count() >= AN_HOUR && news && !kept.only_on_click;
    let full = full.then(|| {
        note(format!(
            "{AN_HOUR} times within an hour is enough by itself. The rest follows later, or when you ask for it."
        ))
        .key("overview-full")
    });
    let limits = (!state.wanted.is_empty() && s.store().plans.is_none())
        .then(|| note("It begins when the limits of your subscriptions are known.".into()).key("overview-limits"));
    let broken = state.broken.as_ref().map(|why| {
        note(format!("Nothing new is summed up, because the overview can't be kept: {why}"))
            .color(look.failed)
            .key("overview-broken")
    });
    let button = (news && asks.is_none())
        .then(|| look::button(look, "overview-now", "Sum up what is new").on_press(|s: &mut H, _: &mut Tx| want(s)));
    let stop = (!state.wanted.is_empty()).then(|| {
        look::button(look, "overview-stop", "Stop after this one").on_press(|s: &mut H, _: &mut Tx| {
            s.overview_mut().wanted.clear();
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
        .children(button.filter(|_| stop.is_none()))
        .children(stop)
        .child(switch);
    Some(
        col()
            .w_full()
            .gap(space::XS)
            .children(rows)
            .children(asks)
            .children(limits)
            .children(full)
            .children(broken)
            .child(foot),
    )
}

/// Why there is no newer statement. The reason is what the provider or the server says, so it stands in quotes.
fn fails(failed: &Failed, now: Time, only_on_click: bool) -> String {
    let left = failed.next() - now;
    let again = match left {
        _ if only_on_click => String::new(),
        left if !(1..=failed.pause()).contains(&left) => " It is tried again.".to_owned(),
        left => match (left + MINUTE - 1) / MINUTE {
            minutes @ ..=60 => format!(" It is tried again in {minutes} min."),
            minutes => format!(" It is tried again in {} h.", (minutes + 59) / 60),
        },
    };
    let (ago, Failed { model, why, .. }) = (ago(now, failed.at), failed);
    format!("The last try, {ago}, with the model \u{201c}{model}\u{201d} failed: \u{201c}{why}\u{201d}.{again}")
}

/// What is to be said about a statement beside how old it is.
fn about(source: &Source, said: Option<&Said>, need: &Need, hushed: bool) -> Option<String> {
    let hushed =
        hushed.then(|| "The model's statement isn't shown, because it says that nothing waits for you.".to_owned());
    let left_out = (source.strangers > 0).then(|| match source.strangers {
        1 => "1 newer report is left out, because it isn't known that an agent of this project wrote it.".to_owned(),
        n => format!("{n} newer reports are left out, because it isn't known that agents of this project wrote them."),
    });
    let new = match need {
        Need::None => None,
        Need::Now | Need::Later(_) | Need::Models if said.is_some() => {
            Some("A newer report isn't in it yet.".to_owned())
        }
        Need::Now | Need::Later(_) | Need::Models => Some("Not summed up yet.".to_owned()),
        Need::Limit(limit) => {
            Some(format!("Its new report isn't summed up, because the limit \"{limit}\" is nearly used up."))
        }
        Need::NoModel => {
            Some("Its new report isn't summed up, because it isn't known which model wrote it.".to_owned())
        }
    };
    let others = said.filter(|said| said.others > 0).map(|said| match said.others {
        1 => "1 report isn't in it, because its agent uses another provider.".to_owned(),
        n => format!("{n} reports aren't in it, because their agents use other providers."),
    });
    let all: Vec<String> = hushed.into_iter().chain(new).chain(others).chain(left_out).collect();
    (!all.is_empty()).then(|| all.join(" "))
}

/// What the newest report says waits for the user. It stands above the model's words, so that it is read before them.
const NAMED: &str = "The newest report names something that waits for you.";

/// The whole row leads to the project. `waits` is what the app counts there, and `named` whether the newest report names
/// something.
fn project<H: OverviewHost>(
    s: &H,
    home: &str,
    said: Option<&Said>,
    (waits, named): (usize, bool),
    about: Option<String>,
    failed: Option<String>,
) -> El {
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
        // Not the name of the conversation: an agent can choose it, and here it would look like the app's words.
        format!("Written {written} from {reports} by this project's agents, {newest} {reported}.")
    });
    let below = age.into_iter().chain(about).collect::<Vec<_>>().join(" ");
    // A screen reader reads only this of a row that can be pressed.
    let wrote = said.map(|said| format!("A model wrote: {}", said.text));
    let says = [
        Some(format!("Open {name}")),
        waits.clone(),
        named.then(|| NAMED.to_owned()),
        wrote,
        Some(below.clone()).filter(|words| !words.is_empty()),
        failed.clone(),
    ];
    let says = says.into_iter().flatten().collect::<Vec<_>>().join("\n");
    let title = rune::text(name.clone()).font(text::NAME).color(look.text).truncate();
    // On each row, because what stands there without it looks like the app's own words.
    let whose = said.map(|_| look::badge(look, "Model's words").key(format!("overview-model-{home}")));
    let head = row()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(space::S)
        .child(title.shrink_by(0.0).max_w_frac(1.0))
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
                .children(named.then(|| {
                    rune::text(NAMED).key(format!("overview-named-{home}")).font(text::SMALL).color(look.waits).wrap()
                }))
                .children(
                    said.map(|said| rune::text(said.text.clone()).font(text::BODY).color(look.text).wrap_anywhere()),
                )
                .child(rune::text(below).font(text::SMALL).color(look.muted).wrap())
                .children(failed.map(|words| rune::text(words).font(text::SMALL).color(look.failed).wrap_anywhere())),
        )
        .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Project(folder.clone()), tx))
}

/// How many things wait for the user in each project, by its folder: requests, sessions that stand still, and tasks that
/// need the user. Nothing that an agent says about it counts, apart from the state of its task.
fn waits<'a, H: OverviewHost>(s: &'a H, sources: &[Source<'a>]) -> HashMap<&'a str, usize> {
    let store = s.store();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    let mut asked: HashSet<&str> = HashSet::new();
    for request in store.requests() {
        asked.extend(request.session.as_deref());
        if let Some(home) = store.home_of_request(request) {
            *counts.entry(home).or_default() += 1;
        }
    }
    let stands = |id: &str| store.state(id, None) == Doing::Waits;
    for session in store.sessions().filter(|session| !asked.contains(&*session.id) && stands(&session.id)) {
        if let Some(home) = store.home(&session.id) {
            *counts.entry(home).or_default() += 1;
        }
    }
    let homes: HashMap<&str, &str> = sources.iter().map(|source| (source.project, source.home)).collect();
    for record in store.records.iter() {
        let Content::Task(task) = &record.content else { continue };
        // What its session asks for is counted already.
        let known = task.session.as_deref().is_some_and(stands);
        if task.state == TaskState::NeedsUser
            && !known
            && let Some(home) = homes.get(&*task.project)
        {
            *counts.entry(home).or_default() += 1;
        }
    }
    counts
}
