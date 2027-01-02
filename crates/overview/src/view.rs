//! How the overview looks: a row for each project, and below them who wrote it.

use std::collections::{HashMap, HashSet};

use host::Place;
use look::{Ringed, corner, size, space, text};
use rune::{El, Tx, col, row};
use types::tracker::{Content, TaskState};
use types::{State as Doing, Time};

use crate::kept::{Failed, Said};
use crate::policy::{AN_HOUR, MINUTE};
use crate::source::{Need, Source, says_nothing_waits, sources};
use crate::{OverviewHost, stop, want};

const HOUR: Time = 60 * MINUTE;
const DAY: Time = 24 * HOUR;

/// Under what a model wrote. When that happens and what the model can do is in the settings and in the README.
const WHO: &str = "Written by a model from the agents' reports. It can be wrong.";

fn ago(now: Time, then: Time) -> String {
    match (now - then).max(0) {
        ..MINUTE => "just now".to_owned(),
        past @ MINUTE..HOUR => format!("{} min ago", past / MINUTE),
        past @ HOUR..DAY => format!("{} h ago", past / HOUR),
        past if past < 2 * DAY => "yesterday".to_owned(),
        past => format!("{} days ago", past / DAY),
    }
}

/// Whether a model reads reports, or is about to. A click stops that.
fn sums_up<H: OverviewHost>(s: &H) -> bool {
    let state = s.overview();
    !state.stopped && (reads(s).is_some() || !state.wanted.is_empty())
}

/// The project whose reports a model reads right now, by the id of its record, also for another window.
fn reads<H: OverviewHost>(s: &H) -> Option<&str> {
    let asked = s.overview().kept.asked.as_ref().filter(|asked| asked.runs(s.now()));
    asked.map(|asked| &*asked.project)
}

/// Why nobody can sum up anything now, when that isn't about one project. The reports are there all the same.
fn held_up<H: OverviewHost>(s: &H) -> Option<&'static str> {
    if s.overview().cannot {
        return Some(
            "Projects can't be summed up here. The agents' reports are on Home, under \u{201c}Reports\u{201d}.",
        );
    }
    s.store().offline.is_some().then_some("There is no connection right now, so nothing new is summed up.")
}

/// The button beside the heading: it sums up what is new, or stops that. `None` when there is nothing to do.
pub fn action<H: OverviewHost>(s: &H) -> Option<El> {
    let (look, state) = (s.look(), s.overview());
    if !state.tracked || held_up(s).is_some() {
        return None;
    }
    if sums_up(s) {
        let button =
            look::button(look, "overview-stop", "Summing up\u{2026}").label("Summing up\u{2026} Click to stop");
        return Some(button.help("Click to stop").on_press(|s: &mut H, _: &mut Tx| stop(s)));
    }
    let is_new = |source: &Source| {
        matches!(source.need(s, &state.kept, &state.models), Need::Now | Need::Later(_) | Need::Models)
    };
    sources(s).iter().any(is_new).then(|| {
        look::button(look, "overview-now", "Sum up now")
            .help("Has a model read the new reports")
            .on_press(|s: &mut H, _: &mut Tx| want(s))
    })
}

/// `None` when no project has a report or a statement. Then there is no heading either.
pub fn view<H: OverviewHost>(s: &H) -> Option<El> {
    let (look, state, now) = (s.look(), s.overview(), s.now());
    let note = |words: String| rune::text(words).font(text::SMALL).color(look.muted).wrap();
    let kept = &state.kept;
    let held_up = held_up(s).map(|words| note(words.to_owned()).key("overview-held-up"));
    let mut rows = Vec::new();
    let (mut news, mut wrote) = (false, false);
    if state.tracked && !s.store().projects.order().is_empty() {
        let sources = sources(s);
        if sources.is_empty() {
            return None;
        }
        if state.cannot {
            return held_up;
        }
        let waits = waits(s, &sources);
        let reads = reads(s).filter(|_| sums_up(s));
        for source in &sources {
            let need = source.need(s, kept, &state.models);
            news |= matches!(need, Need::Now | Need::Later(_) | Need::Models);
            // One whose report was taken back goes too.
            let said = kept.said.get(source.project).filter(|said| s.store().records.get(&said.report).is_some());
            let failed = kept.failed.get(source.project).filter(|_| need != Need::None);
            let failed = failed.map(|failed| fails(failed, now, kept.only_on_click));
            let count = waits.get(source.home).copied().unwrap_or(0);
            let hushed = said.is_some_and(|said| says_nothing_waits(&said.text)) && (count > 0 || source.names_waits());
            let about = about(source, said, &need, hushed, reads == Some(source.project));
            let shown = said.filter(|_| !hushed);
            wrote |= shown.is_some();
            // What the app counts itself says enough.
            let named = count == 0 && source.names_waits();
            rows.push(project(s, source.home, shown, (count, named), about, failed));
        }
    } else {
        // What was written before is still there without the tracker, and without the server.
        let mut all: Vec<&Said> = kept.said.values().collect();
        if all.is_empty() {
            return None;
        }
        all.sort_by_key(|said| &said.home);
        wrote = true;
        rows.extend(all.into_iter().map(|said| project(s, &said.home, Some(said), (0, false), None, None)));
        rows.push(note("The agents' reports can't be read right now, so this may be old.".into()).key("overview-old"));
    }

    let full = kept.within_an_hour(now).count() >= AN_HOUR && news && !kept.only_on_click && !sums_up(s);
    let full = full.then(|| {
        note("That's enough for this hour. The rest follows later, or with \u{201c}Sum up now\u{201d}.".into())
            .key("overview-full")
    });
    let limits = (!state.wanted.is_empty() && s.store().plans.is_none())
        .then(|| note("It begins once the limits of your subscriptions are known.".into()).key("overview-limits"));
    let broken = state.broken.as_ref().map(|why| {
        note(format!("Nothing new is summed up, because it couldn't be saved: {why}"))
            .color(look.failed)
            .key("overview-broken")
    });
    let who = wrote.then(|| note(WHO.to_owned()).key("overview-who"));
    let notes = [held_up, limits, full, broken, who];
    Some(col().w_full().gap(space::XS).children(rows).children(notes.into_iter().flatten()))
}

/// Why there is no newer statement. The reason is what the provider or the server says, so it stands in quotes.
fn fails(failed: &Failed, now: Time, only_on_click: bool) -> String {
    let left = failed.next() - now;
    let again = match left {
        _ if only_on_click => String::new(),
        left if !(1..=failed.pause()).contains(&left) => " It is tried again soon.".to_owned(),
        left => match (left + MINUTE - 1) / MINUTE {
            minutes @ ..=60 => format!(" The next try is in {minutes} min."),
            minutes => format!(" The next try is in {} h.", (minutes + 59) / 60),
        },
    };
    let (ago, Failed { model, why, .. }) = (ago(now, failed.at), failed);
    format!("Summing up failed {ago}, with the model \u{201c}{model}\u{201d}: \u{201c}{why}\u{201d}.{again}")
}

/// What is to be said about a project beside its statement. `reads`: a model reads its reports right now.
fn about(source: &Source, said: Option<&Said>, need: &Need, hushed: bool, reads: bool) -> Option<String> {
    let hushed =
        hushed.then(|| "The model's words aren't shown, because they may say that nothing needs you.".to_owned());
    let new = match need {
        _ if reads && said.is_some() => Some("A newer report is being summed up\u{2026}".to_owned()),
        _ if reads => Some("Being summed up\u{2026}".to_owned()),
        Need::Now | Need::Later(_) | Need::Models if said.is_some() => Some("There is a newer report.".to_owned()),
        Need::Now | Need::Later(_) | Need::Models => Some("Not summed up yet.".to_owned()),
        Need::Limit(limit) => Some(format!(
            "The new report isn't summed up, because the limit \u{201c}{limit}\u{201d} is nearly used up."
        )),
        Need::NoModel => Some("The new report isn't summed up, because nobody knows which model wrote it.".to_owned()),
        // When only others wrote about it, what is left out says so.
        Need::None => None,
    };
    let others = said.filter(|said| said.others > 0).map(|said| match said.others {
        1 => "1 report is missing here, because it came from a model of another provider.".to_owned(),
        n => format!("{n} reports are missing here, because they came from models of other providers."),
    });
    let left_out = (source.strangers > 0).then(|| match source.strangers {
        1 => "1 report is left out, because it may come from another project.".to_owned(),
        n => format!("{n} reports are left out, because they may come from other projects."),
    });
    let all: Vec<String> = hushed.into_iter().chain(new).chain(others).chain(left_out).collect();
    (!all.is_empty()).then(|| all.join(" "))
}

/// What the newest report says waits for the user. It stands above the model's words, so that it is read before them.
const NAMED: &str = "The newest report says that something needs you.";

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
        1 => Some("1 needs you".to_owned()),
        n => Some(format!("{n} need you")),
    };
    let age = said.map(|said| {
        let reports = if said.reports == 1 { "a report".to_owned() } else { format!("{} reports", said.reports) };
        // Not the name of the conversation: an agent can choose it, and here it would look like the app's words.
        format!("Written {} from {reports}.", ago(now, said.at))
    });
    // Nobody needs it at first sight, so it stands in the tooltip.
    let reported = said.map(|said| format!("The newest report is from {}.", ago(now, said.reported)));
    let below = age.into_iter().chain(about).collect::<Vec<_>>().join(" ");
    // A screen reader reads only this of a row that can be pressed.
    let wrote = said.map(|said| format!("A model wrote: {}", said.text));
    let says = [
        Some(format!("Open {name}")),
        waits.clone(),
        named.then(|| NAMED.to_owned()),
        wrote,
        Some(below.clone()).filter(|words| !words.is_empty()),
        reported.clone(),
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
        .ring_inside(look)
        .child(s.project_icon(home, size::PROJECT))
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
                .child(match reported {
                    Some(words) => rune::text(below).font(text::SMALL).color(look.muted).wrap().help(words),
                    None => rune::text(below).font(text::SMALL).color(look.muted).wrap(),
                })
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
