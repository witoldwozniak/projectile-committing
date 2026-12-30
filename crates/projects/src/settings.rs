//! The page with everything that the user chooses for the whole app, and for each project.

use std::collections::{HashMap, HashSet};

use host::Place;
use look::{corner, size, space, text};
use rune::{El, HasPopup, Side, Tx, col, row};
use types::agents::When;
use types::{
    Colors, Command, FileLinks, Model, ModelChoice, Notifications, Settings, Sound, Ticket, Time, Update, WebLinks,
};

use crate::kept::Program;
use crate::menu::{self, Of};
use crate::{ProjectsHost, bits, icons, keep, work};

/// How large everything can be, in percent.
const SIZES: [(Option<u16>, &str); 8] = [
    (None, "As the desktop"),
    (Some(90), "90%"),
    (Some(100), "100%"),
    (Some(110), "110%"),
    (Some(125), "125%"),
    (Some(150), "150%"),
    (Some(175), "175%"),
    (Some(200), "200%"),
];
const SOUNDS: [(Sound, &str); 5] = [
    (Sound::Merge, "A merge"),
    (Sound::Question, "A question"),
    (Sound::Failure, "A failure"),
    (Sound::Finished, "A finished task"),
    (Sound::Message, "A message from an agent"),
];

fn change<H: ProjectsHost>(s: &mut H, change: impl FnOnce(&mut Settings)) {
    let mut settings = s.settings().clone();
    change(&mut settings);
    s.change_settings(settings);
}

/// What the words of a line get at least. A control that leaves less stands below them.
const WORDS: f32 = 200.0;

/// A row with what is set, a word about it, and the control.
fn line<H: ProjectsHost>(s: &H, words: &str, note: &str, control: El) -> El {
    let look = s.look();
    let note = (!note.is_empty()).then(|| bits::note(look, note).wrap());
    let words = col().grow(1.0).flex_basis(WORDS).min_w(0.0).child(bits::body(look, words)).children(note);
    let line = row().w_full().min_h(40.0).flex_wrap().items_center().gap(space::L);
    line.child(words).child(control.shrink_by(1.0).min_w(0.0))
}

fn turns<H: ProjectsHost>(s: &H, key: &'static str, words: &str, note: &str, of: fn(&mut Settings) -> &mut bool) -> El {
    let on = *of(&mut s.settings().clone());
    let switch = bits::switch(s.look(), key, words, on).on_press(move |s: &mut H, _: &mut Tx| {
        change(s, |settings| *of(settings) = !on);
        if key == "go-on" {
            s.send(Command::GoOnAfterRestart(!on));
        }
    });
    line(s, words, note, switch)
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

pub fn view<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let is = s.settings();
    let models = Models::of(s);
    let section =
        |words: &str, lines: Vec<El>| col().w_full().gap(space::XS).child(bits::title(look, words)).children(lines);
    let looks = section(
        "Look and motion",
        vec![
            line(
                s,
                "Colors",
                "",
                bits::choice(
                    look,
                    "colors",
                    &[(Colors::Dark, "Dark"), (Colors::Lighter, "Lighter dark")],
                    is.colors,
                    |s: &mut H, colors, _| change(s, |settings| settings.colors = colors),
                ),
            ),
            line(
                s,
                "Size",
                "Of everything in the window, not only its text.",
                bits::choice(look, "size", &SIZES, is.size, |s: &mut H, size, _| {
                    change(s, |settings| settings.size = size);
                }),
            ),
            turns(s, "less-motion", "Less motion", "Things fade instead of moving.", |s| &mut s.less_motion),
        ],
    );
    let writing = section(
        "Writing and links",
        vec![
            line(
                s,
                "Enter, while an agent is working",
                "Ctrl+Enter does the other one.",
                bits::choice(
                    look,
                    "enter",
                    &[(When::Now, "Sends into its work"), (When::Queued, "Waits until it's done")],
                    is.enter,
                    |s: &mut H, enter, _| change(s, |settings| settings.enter = enter),
                ),
            ),
            line(
                s,
                "Web links open",
                "Ctrl and a click does the other one.",
                bits::choice(
                    look,
                    "web-links",
                    &[(WebLinks::Display, "On the display"), (WebLinks::Browser, "In my browser")],
                    is.web_links,
                    |s: &mut H, links, _| change(s, |settings| settings.web_links = links),
                ),
            ),
            line(
                s,
                "File links open",
                "",
                bits::choice(
                    look,
                    "file-links",
                    &[(FileLinks::Dialog, "Over the window"), (FileLinks::Display, "On the display")],
                    is.file_links,
                    |s: &mut H, links, _| change(s, |settings| settings.file_links = links),
                ),
            ),
            line(s, "Model for new threads", "Each project can have its own, below.", model(s, &models, None)),
        ],
    );
    let sounds = SOUNDS.iter().map(|(sound, words)| {
        let on = !is.silent.contains(sound);
        let switch = bits::switch(look, &format!("sound-{sound:?}"), words, on && is.sounds);
        let switch = switch.on_press(move |s: &mut H, _: &mut Tx| {
            change(s, |settings| {
                if on {
                    settings.silent.insert(*sound);
                } else {
                    settings.silent.remove(sound);
                }
            });
        });
        // Without any sounds, each of them has nothing to turn.
        let switch = if is.sounds { switch } else { switch.disabled(true).opacity(0.4) };
        row().w_full().pl(space::XL).child(line(s, words, "", switch))
    });
    let mut told = vec![
        line(
            s,
            "Notifications",
            "Approvals, questions and failures need you. Reminders come unless this is off.",
            bits::choice(
                look,
                "notifications",
                &[
                    (Notifications::Off, "Off"),
                    (Notifications::NeedsUser, "When a thread needs me"),
                    (Notifications::Everything, "Everything"),
                ],
                is.notifications,
                |s: &mut H, level, _| change(s, |settings| settings.notifications = level),
            ),
        ),
        turns(
            s,
            "notes",
            "Small notes in the window",
            "While you use the window, they take the place of the system's notifications.",
            |s| &mut s.notes_in_window,
        ),
        turns(s, "all-sounds", "Sounds", "", |s| &mut s.sounds),
    ];
    told.extend(sounds);
    let told = section("Notifications and sounds", told);
    let works = section(
        "While agents are working",
        vec![
            line(
                s,
                "AI providers",
                "The services whose models answer: connected with a subscription, an API key or Claude Code.",
                look::button(look, "open-accounts", "Open")
                    .on_press(|s: &mut H, tx: &mut Tx| s.go(Place::Accounts(None), tx)),
            ),
            line(
                s,
                "Environment",
                "Tools, secrets, variables, commands and rules for agents, in all projects. Each project can have its own, in its menu.",
                look::button(look, "open-setup", "Open")
                    .on_press(|s: &mut H, tx: &mut Tx| s.go(Place::Setup(None), tx)),
            ),
            turns(
                s,
                "stay-awake",
                "Keep the computer awake",
                "While an agent is working, and a minute longer. The screen may still turn off.",
                |s| &mut s.stay_awake,
            ),
            turns(
                s,
                "go-on",
                "Go on after a restart",
                "Of the app or the computer. A command that was running can run twice. When off, a result that \
                 arrived just then waits until you or another message starts the Coordinator.",
                |s| &mut s.go_on,
            ),
            turns(s, "updates", "Look for updates", "Nothing is installed by itself.", |s| &mut s.look_for_updates),
            turns(
                s,
                "rest",
                "Rest while the screen is locked",
                "Or while the computer saves power. Agents go on, and what can wait waits.",
                |s| &mut s.rest_when_locked,
            ),
        ],
    );
    let works = works.children(s.sums_up().map(|on| {
        let words = "Sum up projects by itself";
        let switch = bits::switch(look, "sums-up", words, on).on_press(move |s: &mut H, _: &mut Tx| s.sum_up(!on));
        let note =
            "A model reads the agents' new reports while Home is open. When off, it does so only when you click.";
        line(s, words, note, switch)
    }));
    let projects = s.store().projects.order().iter().map(|home| {
        let name = s.store().projects.name(home);
        let muted = is.muted.contains(home);
        let (folder, says) = (home.clone(), format!("Mute {name}"));
        let mute = bits::switch(look, &format!("mute-{home}"), &says, muted)
            .on_press(move |s: &mut H, _: &mut Tx| menu::mute(s, &folder, !muted));
        let controls =
            row().items_center().gap(space::S).child(model(s, &models, Some(home))).child(bits::note(look, "Mute"));
        let words =
            col().grow(1.0).min_w(0.0).child(bits::body(look, name)).child(bits::note(look, home.as_str()).truncate());
        row()
            .key(format!("settings-{home}"))
            .w_full()
            .min_h(44.0)
            .items_center()
            .gap(space::M)
            .child(icons::icon(s, home, size::PROJECT))
            .child(words)
            .child(controls.shrink_by(0.0).child(mute))
    });
    let projects = section("Projects", projects.collect());
    let versions = section("Versions", versions(s, &models));
    let more = s.more_settings().into_iter().map(|(words, content)| section(words, vec![content]));
    let all = [looks, writing, told].into_iter().chain(more).chain([works, projects, versions]);
    bits::page(look, "settings", all.collect())
}

/// The model that is kept as `provider/id`.
fn choice_of(model: &str) -> ModelChoice {
    let (provider, id) = model.split_once('/').unwrap_or(("", model));
    ModelChoice { provider: provider.into(), id: id.into(), effort: None }
}

fn versions<H: ProjectsHost>(s: &H, models: &Models) -> Vec<El> {
    let look = s.look();
    let (versions, updates) = (&s.projects().versions, &s.projects().kept().updates);
    let refused = versions.refused.as_ref().map(|why| {
        let words = format!("The versions couldn't be read: {why}");
        rune::text(words).font(text::SMALL).color(look.waits).wrap().role("alert")
    });
    let looking = versions.asked.is_some();
    let now = look::button(look, "look-now", if looking { "Looking…" } else { "Look now" })
        .h(bits::low(look, size::LOW))
        .fill(look.raised)
        .disabled(looking);
    let now = if looking { now } else { now.on_press(|s: &mut H, _: &mut Tx| look_for_versions(s)) };
    let last = match updates.at {
        0 => String::new(),
        at => format!("Looked {}", bits::ago(s.now(), at)),
    };
    let asks = line(s, "Programs and models", &last, now);
    let programs = updates.programs.iter().map(|(name, program)| {
        let (words, color) = match (&program.installed, &program.newest) {
            (None, _) => ("not installed".to_owned(), look.muted),
            (Some(installed), None) => (format!("{installed}, the newest is unknown"), look.muted),
            (Some(installed), Some(newest)) if installed == newest => (format!("{installed}, up to date"), look.done),
            (Some(installed), Some(newest)) => match higher(newest, installed) {
                Some(true) => (format!("{installed}, {newest} is out"), look.waits),
                Some(false) => (format!("{installed}, higher than {newest}, the newest for everybody"), look.muted),
                None => (format!("{installed}, the newest is {newest}"), look.muted),
            },
        };
        line(s, name, "", rune::text(words).font(text::BODY).color(color))
    });
    let fresh = updates.models.iter().filter(|(_, at)| s.now() - **at < NEWS);
    let names: Vec<String> = fresh.map(|(model, _)| models.name(&choice_of(model))).collect();
    let models = (!names.is_empty()).then(|| line(s, "New models", "", bits::body(look, names.join(", ")).wrap()));
    std::iter::once(asks).chain(refused).chain(programs).chain(models).collect()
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

/// The button that says what new threads start with, and opens the list.
fn model<H: ProjectsHost>(s: &H, models: &Models, home: Option<&String>) -> El {
    let look = s.look();
    let settings = s.settings();
    let (key, choice, none) = match home {
        Some(home) => (format!("model-{home}"), settings.project_models.get(home), "As in all projects"),
        None => ("model".to_owned(), settings.model.as_ref(), "OpenCode's default"),
    };
    let words = choice.map_or_else(|| none.to_owned(), |choice| models.name(choice));
    let button = bits::pressable(look, key.clone(), format!("Model: {words}"))
        .h(look.row)
        .px(space::M)
        .gap(space::XS)
        .radius(corner::ROW)
        .fill(look.raised)
        .hover(look.selected)
        .child(bits::body(look, words).nowrap())
        .child(bits::glyph(look, &bits::DOWN, size::ARROW));
    let (of, from) = (Of::Model(home.cloned()), key);
    button.has_popup(HasPopup::Menu).on_press(move |s: &mut H, tx: &mut Tx| {
        menu::open(s, of.clone(), from.clone(), Side::Bottom, tx);
    })
}

/// What the menu of [`Of::Model`] offers: every model with each of its efforts.
pub fn offers<H: ProjectsHost>(s: &H, home: Option<&String>) -> Vec<(String, Option<ModelChoice>)> {
    let none = if home.is_some() { "As in all projects" } else { "OpenCode's default" };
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
