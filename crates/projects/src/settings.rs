//! The page with everything that the user chooses for the whole app, and for each project.

use std::collections::{HashMap, HashSet};

use look::{Mark, corner, size, space};
use rune::{El, HasPopup, Side, Tx};
use types::{Command, Model, ModelChoice, Settings, Ticket, Time, Update};

use crate::kept::Program;
use crate::menu::{self, Of};
use crate::{ProjectsHost, bits, keep, work};

mod page;

pub use page::{More, Page, hits, leave, poll as poll_page, search, show, view};
pub(crate) use page::{SIZES, explain, look_for, marked, open_at, pick_size, plain, plainly, sought};

fn change<H: ProjectsHost>(s: &mut H, change: impl FnOnce(&mut Settings)) {
    let mut settings = s.settings().clone();
    change(&mut settings);
    s.change_settings(settings);
}

/// How the versions of the programs are kept current. What was found is in [`kept::Updates`].
#[derive(Default)]
pub struct Versions {
    /// The harness was heard.
    connected: bool,
    /// When this window asked last.
    tried: Option<Time>,
    /// The question that wasn't answered yet.
    asked: Option<Ticket>,
    /// An answer that wasn't kept yet.
    came: Option<(types::Versions, bool)>,
    /// The program that delivers to agents looks for them, so this window doesn't.
    delivers: bool,
    /// Nothing that can wait is looked for: the screen is locked, or the computer saves power.
    rests: bool,
    /// The last look found no newest version of anything, as without a network.
    empty: bool,
    /// Why the last look failed.
    refused: Option<String>,
}

/// How often the app looks for updates by itself.
const LOOKS: Time = bits::DAY;
/// The same after a look that found nothing or failed.
const SOONER: Time = bits::HOUR;
/// How long a new model is news. Opening the page doesn't end that: it stands at the very bottom.
const NEWS: Time = 7 * bits::DAY;

impl Versions {
    pub fn asked_for(&self, ticket: Ticket) -> bool {
        self.asked == Some(ticket)
    }
}

fn look_for_versions<H: ProjectsHost>(s: &mut H) {
    let (tried, asked) = (Some(s.now()), Some(s.send(Command::Versions)));
    // What was refused before stays true until an answer comes.
    let versions = &mut s.projects_mut().versions;
    (versions.tried, versions.asked) = (tried, asked);
}

pub fn hear<H: ProjectsHost>(s: &mut H, update: &Update) {
    let versions = &mut s.projects_mut().versions;
    match update {
        // What was asked before the connection was lost gets no answer any more.
        Update::Connected => (versions.connected, versions.asked) = (true, None),
        Update::Versions(found) => {
            (versions.came, versions.asked, versions.refused) = (Some((found.clone(), true)), None, None);
        }
        Update::Refused { ticket, why } if versions.asked == Some(*ticket) => {
            (versions.asked, versions.refused) = (None, Some(why.words().to_owned()));
        }
        _ => {}
    }
}

/// Whether the program that delivers to agents is there. It looks for versions for every window, and the harness tells a new
/// model only to whoever asks first.
pub fn delivers<H: ProjectsHost>(s: &mut H, there: bool) {
    s.projects_mut().versions.delivers = there;
}

/// That program found these. `now`: just now, and not before this window came.
pub fn delivered<H: ProjectsHost>(s: &mut H, found: types::Versions, now: bool) {
    s.projects_mut().versions.came = Some((found, now));
}

/// Whether to look for nothing that can wait.
pub fn rest<H: ProjectsHost>(s: &mut H, rests: bool) {
    s.projects_mut().versions.rests = rests;
}

pub fn rests<H: ProjectsHost>(s: &H) -> bool {
    s.projects().versions.rests
}

/// When to look next. A time that is still to come, from a clock that was wrong, counts for nothing.
fn due<H: ProjectsHost>(s: &H) -> Time {
    let (now, versions) = (s.now(), &s.projects().versions);
    let past = |at: Time| if at <= now { at } else { 0 };
    let again = if versions.empty || versions.refused.is_some() { SOONER } else { LOOKS };
    let tried = versions.tried.map_or(0, |at| past(at) + again);
    tried.max(past(s.projects().kept().updates.at) + LOOKS)
}

/// Keeps what was found, and looks for updates once a day, when the user wants that and is at the window. Returns whether
/// something changed that is drawn.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let now = s.now();
    let came = s.projects_mut().versions.came.take();
    let changed = came.is_some();
    if let Some((found, just_now)) = came {
        let empty = found.programs.iter().all(|one| one.newest.is_none());
        s.projects_mut().versions.empty = empty;
        keep(s, |kept| {
            let updates = &mut kept.updates;
            // Nobody says when an older one was found, and one that found nothing doesn't count.
            if !empty && (just_now || updates.at == 0) {
                updates.at = now;
            }
            let before = std::mem::take(&mut updates.programs);
            let programs = found.programs.into_iter().map(|one| {
                // Without a network the newest that was known still is.
                let newest = one.newest.or_else(|| before.get(&one.program)?.newest.clone());
                (one.program, Program { installed: one.installed, newest })
            });
            updates.programs = programs.collect();
            // One that is told again stays as it is, so that it isn't news twice.
            let told: Vec<String> =
                found.models.iter().map(|model| format!("{}/{}", model.provider, model.id)).collect();
            updates.models.retain(|model, at| told.contains(model) || now - *at < NEWS);
            for model in told {
                updates.models.entry(model).or_insert(now);
            }
        });
    }
    let versions = &s.projects().versions;
    let looks = versions.connected && !versions.delivers && !versions.rests;
    if !(looks && s.settings().look_for_updates && s.focused()) {
        return changed;
    }
    if now >= due(s) {
        // Another window may have looked meanwhile. This takes in what it kept.
        keep(s, |_| {});
        if now >= due(s) {
            look_for_versions(s);
        }
    }
    tx.wake_after(std::time::Duration::from_millis((due(s) - now).max(1_000) as u64));
    changed
}

/// Whether the version `a` is higher than `b`: number by number, and one that is only a preview comes before the version
/// itself. `None` when that can't be told.
fn higher(a: &str, b: &str) -> Option<bool> {
    let parts = |version: &str| {
        let version = version.trim_start_matches('v').split('+').next()?;
        let (numbers, preview) =
            version.split_once('-').map_or((version, None), |(numbers, name)| (numbers, Some(name)));
        let numbers: Option<Vec<u64>> = numbers.split('.').map(|part| part.parse().ok()).collect();
        Some((numbers?, preview.map(str::to_owned)))
    };
    let ((mut a, preview_a), (mut b, preview_b)) = (parts(a)?, parts(b)?);
    let long = a.len().max(b.len());
    a.resize(long, 0);
    b.resize(long, 0);
    match (preview_a, preview_b) {
        _ if a != b => Some(a > b),
        (None, preview) => Some(preview.is_some()),
        (Some(_), None) => Some(false),
        (Some(a), Some(b)) if a == b => Some(false),
        // Names such as rc.9 and rc.10 have no order that everybody keeps.
        _ => None,
    }
}

/// The model that is kept as `provider/id`.
fn choice_of(model: &str) -> ModelChoice {
    let (provider, id) = model.split_once('/').unwrap_or(("", model));
    ModelChoice { provider: provider.into(), id: id.into(), effort: None }
}

/// The color of a state on this page: only what needs the user and what failed has one. `Look::state` takes its place
/// once all views get the color of a state from there.
fn state_color(look: &look::Look, state: Mark) -> rune::Color {
    match state {
        Mark::Waits => look.waits,
        Mark::Failed => look.failed,
        Mark::Works | Mark::Done | Mark::Quiet => look.muted,
    }
}

/// What stands behind the name of each program: its version, and whether there is a newer one, which is a state.
fn programs<H: ProjectsHost>(s: &H) -> Vec<(String, String, Mark)> {
    let programs = s.projects().kept().updates.programs.iter().map(|(name, program)| {
        let (words, state) = match (&program.installed, &program.newest) {
            (None, _) => ("not installed".to_owned(), Mark::Quiet),
            (Some(installed), None) => (format!("{installed}, the newest is unknown"), Mark::Quiet),
            (Some(installed), Some(newest)) if installed == newest => (format!("{installed}, up to date"), Mark::Quiet),
            (Some(installed), Some(newest)) => match higher(newest, installed) {
                Some(true) => (format!("{installed}, {newest} is out"), Mark::Waits),
                Some(false) => (format!("{installed}, higher than {newest}, the newest for everybody"), Mark::Quiet),
                None => (format!("{installed}, the newest is {newest}"), Mark::Quiet),
            },
        };
        (name.to_string(), words, state)
    });
    programs.collect()
}

// Models

/// Everything that can be picked, in the order of the projects that offer it. It is read once for a page.
struct Models<'a> {
    all: Vec<&'a Model>,
    by_id: HashMap<(&'a str, &'a str), &'a Model>,
}

impl Models<'_> {
    fn of<H: ProjectsHost>(s: &H) -> Models<'_> {
        let store = s.store();
        // A worktree has a list of its own.
        let folders = store.projects.order().iter().chain(store.sessions().map(|info| &info.directory));
        let (mut seen, mut models) = (HashSet::new(), Models { all: Vec::new(), by_id: HashMap::new() });
        for folder in folders.filter(|folder| seen.insert(folder.as_str())) {
            let Some(Ok(catalog)) = store.catalog(folder) else { continue };
            for model in &catalog.models {
                work::did("model");
                if models.by_id.insert((&model.provider, &model.id), model).is_none() {
                    models.all.push(model);
                }
            }
        }
        models
    }

    fn name(&self, choice: &ModelChoice) -> String {
        let model = self.by_id.get(&(choice.provider.as_str(), choice.id.as_str()));
        let name = model.map_or_else(|| format!("{}/{}", choice.provider, choice.id), |model| model.name.clone());
        match &choice.effort {
            Some(effort) => format!("{name}, {effort}"),
            None => name,
        }
    }
}

const AS_ALL: &str = "Same as all projects";
/// The same in a narrow table.
const AS_ALL_SHORT: &str = "Same as all";
const DEFAULT: &str = "OpenCode's default";

/// The button that says what new channels start with, and opens the list. That of a project is as wide as its place in the
/// table, and one that has nothing of its own is quiet. `short`: with little room for its words.
fn model<H: ProjectsHost>(s: &H, models: &Models, home: Option<&String>, short: bool) -> El {
    let look = s.look();
    let settings = s.settings();
    let (key, choice, none) = match home {
        Some(home) => (format!("model-{home}"), settings.project_models.get(home), AS_ALL),
        None => ("model".to_owned(), settings.model.as_ref(), DEFAULT),
    };
    // What it comes to then is said to whoever asks: under the pointer, and to a screen reader.
    let becomes =
        choice.is_none().then(|| home.and(settings.model.as_ref()).map_or(DEFAULT.to_owned(), |all| models.name(all)));
    let becomes = becomes.filter(|name| name != none);
    let words = choice.map_or_else(|| none.to_owned(), |choice| models.name(choice));
    let says = becomes.iter().fold(words.clone(), |words, all| format!("{words}, {all}"));
    let says = match home {
        Some(home) => format!("Model for new channels in {}: {says}", s.store().projects.name(home)),
        None => format!("Model: {says}"),
    };
    let color = if home.is_some() && choice.is_none() { look.muted } else { look.text };
    let words = if short && choice.is_none() { AS_ALL_SHORT.to_owned() } else { words };
    let name = bits::body(look, words).color(color).truncate().shrink().min_w(0.0);
    let button = bits::pressable(look, key.clone(), says)
        .h(look.row)
        .px(space::M)
        .gap(space::XS)
        .radius(corner::ROW)
        .fill(look.raised)
        .hover(look.selected)
        .max_w_full();
    let button = match home {
        Some(_) => button.w_full().child(name.grow(1.0)),
        None => button.child(name),
    };
    let button = button.child(bits::glyph(look, &bits::DOWN, size::ARROW));
    let button = match becomes {
        Some(all) => button.help(all),
        None => button,
    };
    let (of, from) = (Of::Model(home.cloned()), key);
    button.has_popup(HasPopup::Menu).on_press(move |s: &mut H, tx: &mut Tx| {
        menu::open(s, of.clone(), from.clone(), Side::Bottom, tx);
    })
}

/// What a project gets that has no model of its own, in words.
fn for_all<H: ProjectsHost>(s: &H, models: &Models) -> String {
    s.settings().model.as_ref().map_or(DEFAULT.to_owned(), |all| models.name(all))
}

/// What the menu of [`Of::Model`] offers: every model with each of its efforts.
pub fn offers<H: ProjectsHost>(s: &H, home: Option<&String>) -> Vec<(String, Option<ModelChoice>)> {
    let none = if home.is_some() { AS_ALL } else { DEFAULT };
    let mut all = vec![(none.to_owned(), None)];
    for model in Models::of(s).all {
        let efforts = std::iter::once(None).chain(model.efforts.iter().cloned().map(Some));
        for effort in efforts {
            let how = effort.as_ref().map(|effort| format!(", {effort}")).unwrap_or_default();
            let choice = ModelChoice { provider: model.provider.clone(), id: model.id.clone(), effort };
            all.push((format!("{}{how} ({})", model.name, model.provider_name), Some(choice)));
        }
    }
    all
}

pub fn pick<H: ProjectsHost>(s: &mut H, home: Option<String>, choice: Option<ModelChoice>) {
    change(s, |settings| match (home, choice) {
        (None, choice) => settings.model = choice,
        (Some(home), Some(choice)) => {
            settings.project_models.insert(home, choice);
        }
        (Some(home), None) => {
            settings.project_models.remove(&home);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_their_numbers() {
        // From the lowest to the highest.
        let order = ["0.9", "1.0.0-rc.1", "1.0.0", "1.0.9", "1.0.10", "2.1.358", "v9.1.0", "10.0"];
        for (at, a) in order.iter().enumerate() {
            for (other, b) in order.iter().enumerate() {
                assert_eq!(higher(a, b), Some(at > other), "{a} and {b}");
            }
        }
        assert_eq!(higher("1.0", "1.0.0"), Some(false), "the same");
        assert_eq!(higher("1.0.0-rc.10", "1.0.0-rc.9"), None);
        assert_eq!(higher("nightly", "1.0.0"), None);
    }
}
