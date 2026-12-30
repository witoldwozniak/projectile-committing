//! The card on Home, and the lines under "Versions".

use look::{Look, corner, space, text};
use rune::{El, Tx, col, el, row};
use types::Time;

use crate::{Building, HOUR, Newer, Stands, UpdatesHost, build, later, stop};

/// How many lines say what is new on Home, and in the settings.
const FEW: usize = 3;
const MANY: usize = 12;
const BAR: f32 = 4.0;
/// How much of a commit's name tells it from the others.
const SHORT: usize = 8;

/// The card on Home. Nothing while there is nothing to do, or while the user put it away.
pub fn card<H: UpdatesHost>(s: &H) -> Option<El> {
    let (look, state) = (s.look(), s.updates());
    let stands = state.stands.as_ref()?;
    // A build that goes on is shown whatever was put away.
    if state.building.is_none() && s.now() < state.later {
        return None;
    }
    let content = matters(s, stands, FEW, true)?;
    let card = col().key("update").role("region").label("Update of the app").w_full().gap(space::S);
    Some(card.padding(space::M).radius(corner::ROW).fill(look.raised).children(content))
}

/// What stands under "Versions" about the app itself.
pub fn lines<H: UpdatesHost>(s: &H) -> Vec<El> {
    let (look, state) = (s.look(), s.updates());
    let broken = state.broken.as_ref().map(|why| trouble(look, why).key("update-broken"));
    let Some(stands) = &state.stands else {
        let words = if broken.is_some() { "" } else { "Checking what is installed." };
        return std::iter::once(head(s, words, None)).chain(broken).collect();
    };
    let Some(installed) = &stands.installed else {
        return std::iter::once(head(s, "runs from its code", None))
            .chain(stands.why.iter().map(|why| note(look, why)))
            .chain(broken)
            .collect();
    };
    let version =
        installed.commit.as_deref().map_or("version unknown".to_owned(), |commit| format!("version {}", short(commit)));
    let version = if installed.changed { format!("{version}, with changes of its own") } else { version };
    let now = look::button(look, "update-look", if state.looks { "Looking…" } else { "Look now" });
    let now = now.disabled(state.is_busy()).on_press(|s: &mut H, _: &mut Tx| crate::look(s));
    let content = matters(s, stands, MANY, false);
    let rests = content.is_none().then(|| match (&stands.problem, stands.looked) {
        (None, Some(_)) => note(look, "Nothing newer is ready."),
        _ => note(look, "Nobody has looked for a newer version yet."),
    });
    let problem = stands.problem.as_ref().map(|why| trouble(look, why).key("update-no-look"));
    let mut all = vec![head(s, &version, Some(now))];
    all.extend(rests.filter(|_| stands.problem.is_none()));
    all.extend(content.into_iter().flatten());
    all.extend(problem.into_iter().chain(broken));
    let words = if state.unfolded { "Hide the details" } else { "Details" };
    let unfold = look::button(look, "update-details", words).on_press(|s: &mut H, _: &mut Tx| {
        let state = s.updates_mut();
        state.unfolded = !state.unfolded;
    });
    all.push(row().child(unfold));
    if state.unfolded {
        all.push(details(s, stands));
    }
    all
}

fn head<H: UpdatesHost>(s: &H, version: &str, button: Option<El>) -> El {
    let look = s.look();
    let name = rune::text("Projectile Committing").font(text::BODY).color(look.text);
    let words = col().grow(1.0).min_w(0.0).child(name).child(note(look, version));
    row().w_full().min_h(40.0).items_center().gap(space::L).child(words).children(button)
}

/// What goes on or can be done. `None`: nothing.
fn matters<H: UpdatesHost>(s: &H, stands: &Stands, most: usize, on_home: bool) -> Option<Vec<El>> {
    let (look, state) = (s.look(), s.updates());
    if let Some(building) = &state.building {
        return Some(builds(s, building));
    }
    let away = on_home.then(|| {
        look::button(look, "update-later", "Later").fill(look.selected).on_press(|s: &mut H, _: &mut Tx| later(s))
    });
    let problem = state.problem.as_ref().map(|why| trouble(look, why).key("update-problem"));
    if stands.waits.is_some() {
        let restart = look::button(look, "update-restart", "Restart to finish").fill(look.accent);
        let restart = restart.on_press(|s: &mut H, tx: &mut Tx| s.restart(tx));
        let mut all = vec![title(look, "The new version is ready")];
        all.push(note(look, "It is used from the next time that the app opens. Nothing restarts by itself."));
        all.extend(problem);
        all.push(buttons([Some(restart), away]));
        return Some(all);
    }
    let newer = stands.newer.as_ref()?;
    let mut all = vec![title(look, "An update is ready to install")];
    if newer.news.is_empty() {
        all.push(note(look, "What is new can't be said, because GitHub doesn't know the version that you use."));
    } else {
        all.push(news(look, newer, most));
    }
    let failed = stands.failed.as_ref().filter(|failed| failed.commit.as_ref() == Some(&newer.commit));
    let failed = failed.map(|failed| {
        trouble(look, &format!("This version was installed before and didn't start: {}", failed.why))
            .key("update-failed")
    });
    let tries = failed.is_some() || problem.is_some();
    all.extend(failed.into_iter().chain(problem));
    if newer.apart {
        let words = "The app that you use was built with something that isn't in the app's repository. The update doesn't have \
                     that. The folder that it came from stays as it is.";
        all.push(note(look, words));
    }
    all.push(note(look, &format!("It is built on this computer while you go on working. {}", stands.takes)));
    all.extend(stands.notes.iter().map(|words| note(look, words).color(look.waits)));
    if stands.lacks {
        all.push(note(look, "Some programs that a build needs aren't on this computer yet."));
        let get = look::button(look, "update-set-up", "Get them").fill(look.accent);
        all.push(buttons([Some(get.on_press(|s: &mut H, tx: &mut Tx| s.open_set_up(tx))), away]));
        return Some(all);
    }
    let go = look::button(look, "update-build", if tries { "Try again" } else { "Update" });
    let go = go.fill(look.accent).disabled(state.is_busy()).on_press(|s: &mut H, _: &mut Tx| build(s));
    all.push(buttons([Some(go), away]));
    Some(all)
}

fn builds<H: UpdatesHost>(s: &H, building: &Building) -> Vec<El> {
    let look = s.look();
    let (says, parts) = match &building.step {
        None => ("Getting ready".to_owned(), None),
        Some(step) => {
            let parts = step.done.zip(step.total).filter(|(done, total)| done <= total && *total > 0);
            (format!("Step {} of {}: {}", step.step, step.of, step.says), parts)
        }
    };
    let so_far = match (s.now() - building.since).max(0) / (HOUR / 60) {
        0 => String::new(),
        1 => ", 1 minute so far".to_owned(),
        minutes => format!(", {minutes} minutes so far"),
    };
    let count = parts.map_or(String::new(), |(done, total)| format!(", {done} of {total}"));
    // The whole isn't shown: nobody knows how long the other steps take beside this one.
    let bar = parts.map(|(done, total)| {
        let share = |parts: u32, color| el().h(BAR).flex_basis(0.0).grow(parts as f32).fill(color);
        let bar = row().key("update-bar").w_full().h(BAR).fill(look.sunken);
        bar.child(share(done, look.accent)).child(share(total - done, look.sunken))
    });
    let stops = look::button(look, "update-stop", if building.stops { "Stopping…" } else { "Stop" });
    let stops = stops.fill(look.selected).disabled(building.stops).on_press(|s: &mut H, _: &mut Tx| stop(s));
    let mut all = vec![title(look, "The new version is being built")];
    all.push(note(look, &format!("{says}{count}{so_far}")).key("update-step").role("status"));
    all.extend(bar);
    all.push(note(look, "You and your agents can go on working. Closing the window stops it."));
    all.push(buttons([Some(stops), None]));
    all
}

fn news(look: &Look, newer: &Newer, most: usize) -> El {
    // Whatever stands in a commit is only words.
    let line = |words: &String| {
        rune::text(format!("• {}", look::unseen::spelled(words))).font(text::BODY).color(look.text).truncate()
    };
    let more = newer.news.len().saturating_sub(most) + newer.more;
    let more = (more > 0).then(|| note(look, &format!("and {more} more")));
    let shown = newer.news.iter().take(most).map(line);
    col().key("update-news").w_full().gap(space::XS).children(shown).children(more)
}

fn details<H: UpdatesHost>(s: &H, stands: &Stands) -> El {
    let look = s.look();
    let mut all = Vec::new();
    let installed = stands.installed.iter().filter(|built| !built.from.is_empty());
    all.extend(installed.map(|built| format!("The app was built in {}.", built.from)));
    all.extend(stands.looked.map(|at| format!("Looked for a newer version {}.", ago(s.now(), at))));
    all.extend(stands.newer.iter().map(|newer| format!("The newer version is {}.", short(&newer.commit))));
    if !stands.why.is_empty() {
        all.push("Only a version whose checks on GitHub all passed is offered. These aren't:".into());
    }
    all.extend(stands.why.iter().cloned());
    let lines = all.iter().map(|words| note(look, words).wrap_anywhere().selectable(true));
    col().key("update-more").w_full().gap(space::XS).children(lines)
}

fn title(look: &Look, words: &str) -> El {
    rune::text(words.to_owned()).font(text::NAME).color(look.text).wrap()
}

fn note(look: &Look, words: &str) -> El {
    rune::text(words.replace('`', "")).font(text::SMALL).color(look.muted).wrap()
}

fn trouble(look: &Look, why: &str) -> El {
    let words = rune::text(why.replace('`', "")).font(text::SMALL).color(look.waits);
    words.wrap_anywhere().selectable(true).role("alert").w_full()
}

fn buttons(all: [Option<El>; 2]) -> El {
    row().w_full().flex_wrap().gap(space::S).children(all.into_iter().flatten())
}

fn short(commit: &str) -> &str {
    commit.get(..SHORT).unwrap_or(commit)
}

fn ago(now: Time, at: Time) -> String {
    match (now - at).max(0) / (HOUR / 60) {
        0 => "just now".into(),
        minutes @ 1..60 => format!("{minutes} minutes ago"),
        minutes @ 60..2880 => format!("{} hours ago", minutes / 60),
        minutes => format!("{} days ago", minutes / 1440),
    }
}
