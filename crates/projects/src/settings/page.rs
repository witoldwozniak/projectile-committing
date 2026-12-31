//! The page itself. Everything on it comes from one list ([`sections`]), and the search and the command palette read the same
//! list, so nothing can stand there that isn't found.

use std::ops::Range;

use host::Place;
use look::{Look, Part, corner, motion, size, space, text};
use rune::{Align, El, Key, Span, TextEdit, Tx, col, el, row};
use types::agents::When;
use types::{Colors, Command, FileLinks, Notifications, Settings, Sound, WebLinks};

use super::{Models, change, choice_of, look_for_versions, model, programs};
use crate::{ProjectsHost, bits, icons, menu};

/// The key of the page.
const PAGE: &str = "settings";
const FIELD: &str = "settings-search";
/// The list of the sections, beside the page, and the least room of a window that has it.
const LIST: f32 = 232.0;
const WITH_LIST: f32 = 980.0;
/// How long a line stays marked that the palette or the list led to, in seconds.
const MARKED: f64 = 1.6;
/// What the words of a line get at least. A control that leaves less stands below them.
const WORDS: f32 = 200.0;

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

/// What is typed in the search, and what is marked.
#[derive(Default)]
pub struct Page {
    query: TextEdit,
    /// The key of a section or a line, and until when, on the window's clock.
    marked: Option<(String, f64)>,
    /// It was asked for before the page was drawn.
    leads: bool,
}

/// A section that another part of the window has on this page.
pub struct More {
    pub key: &'static str,
    pub title: &'static str,
    /// All that it says, for the search.
    pub words: String,
    pub content: El,
}

/// One line of the page.
struct Line {
    key: String,
    words: String,
    note: String,
    /// The words of the choices, or of what stands at the end of the line.
    offers: Vec<String>,
    /// Other words by which somebody may look for it.
    also: &'static str,
    /// What is on the page that it leads to.
    behind: String,
    /// The control at its end.
    control: El,
    /// In front of the words, for a project.
    picture: Option<El>,
    /// It belongs to the line above.
    inset: bool,
}

struct Section {
    key: &'static str,
    title: &'static str,
    about: &'static str,
    lines: Vec<Line>,
    /// In place of lines: what another part draws, and its words.
    whole: Option<(String, El)>,
}

/// A line that fits what somebody looks for, for the palette.
pub struct Hit {
    pub key: String,
    pub words: String,
    pub section: &'static str,
    /// Every word by which it is found.
    pub all: String,
}

/// Letters without case and accents, one for each, so that a place in one is the same place in the other.
pub(crate) fn plain(letter: char) -> char {
    let lower = letter.to_lowercase().next().unwrap_or(letter);
    match lower {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'ī' => 'i',
        'ł' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ş' => 's',
        'ť' | 'ţ' => 't',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

pub(crate) fn plainly(words: &str) -> String {
    words.chars().map(plain).collect()
}

pub(crate) fn sought(query: &str) -> Vec<String> {
    query.split_whitespace().map(plainly).collect()
}

/// Where the `sought` words stand in `words`, in bytes, from the first on and without two that overlap.
fn found_in(words: &str, sought: &[String]) -> Vec<Range<usize>> {
    let letters: Vec<(usize, char)> = words.char_indices().map(|(at, letter)| (at, plain(letter))).collect();
    let end = |at: usize| letters.get(at).map_or(words.len(), |(byte, _)| *byte);
    let (mut found, mut at) = (Vec::new(), 0);
    while at < letters.len() {
        let long = sought.iter().filter(|word| {
            let mut rest = letters[at..].iter();
            word.chars().all(|letter| rest.next().is_some_and(|(_, known)| *known == letter))
        });
        match long.map(|word| word.chars().count()).max() {
            Some(long) if long > 0 => {
                found.push(end(at)..end(at + long));
                at += long;
            }
            _ => at += 1,
        }
    }
    found
}

/// Words with what was looked for marked.
pub(crate) fn marked(look: &Look, words: &str, style: rune::TextStyle, sought: &[String]) -> El {
    let spans = found_in(words, sought);
    let spans = spans.into_iter().map(|at| Span::new(at.start, at.end).bg(look.waits.alpha(0.35), 2.0)).collect();
    rune::rich(words.to_owned(), spans).font(style)
}

impl Line {
    fn new(key: impl Into<String>, words: impl Into<String>, note: impl Into<String>, control: El) -> Line {
        Line {
            key: key.into(),
            words: words.into(),
            note: note.into(),
            offers: Vec::new(),
            also: "",
            behind: String::new(),
            control,
            picture: None,
            inset: false,
        }
    }

    fn also(self, also: &'static str) -> Line {
        Line { also, ..self }
    }

    fn offers<'a>(self, offers: impl IntoIterator<Item = &'a str>) -> Line {
        Line { offers: offers.into_iter().map(str::to_owned).collect(), ..self }
    }

    fn all(&self) -> String {
        plainly(&[&*self.words, &*self.note, &*self.offers.join(" "), self.also, &*self.behind].join(" "))
    }

    fn fits(&self, section: &Section, sought: &[String]) -> bool {
        let all = format!("{} {}", self.all(), plainly(section.title));
        sought.iter().all(|word| all.contains(word.as_str()))
    }

    /// The highest that it probably is.
    fn about(&self) -> f32 {
        let lines = (self.note.len() / 62) as f32 + f32::from(!self.note.is_empty());
        (text::BODY.line_px() + lines * text::SMALL.line_px()).max(HIGH)
    }

    fn draw(self, look: &Look, sought: &[String], is_marked: bool) -> El {
        let note =
            (!self.note.is_empty()).then(|| marked(look, &self.note, text::SMALL, sought).color(look.muted).wrap());
        let words = marked(look, &self.words, text::BODY, sought).color(look.text);
        let words = col().grow(1.0).flex_basis(WORDS).min_w(0.0).child(words).children(note);
        let line = row().key(line_key(&self.key)).w_full().min_h(HIGH).flex_wrap().items_center().gap(space::M);
        let line = line.radius(corner::ROW).children(self.picture).child(words);
        let line = line.child(self.control.shrink_by(1.0).min_w(0.0).max_w_full());
        let line = if self.inset { line.pl(space::XL) } else { line };
        shines(look, line, is_marked)
    }
}

/// The least height of a line.
const HIGH: f32 = 44.0;

/// Marks where something led to, for a moment.
fn shines(look: &Look, on: El, is_marked: bool) -> El {
    on.fill(if is_marked { look.accent.alpha(0.45) } else { look.accent.alpha(0.0) }).motion(motion::TOUCH)
}

fn line_key(key: &str) -> String {
    format!("setting-{key}")
}

fn part_key(key: &str) -> String {
    format!("settings-of-{key}")
}

/// A line with a switch.
fn turns<H: ProjectsHost>(
    s: &H,
    key: &'static str,
    words: &str,
    note: &str,
    of: fn(&mut Settings) -> &mut bool,
) -> Line {
    let on = *of(&mut s.settings().clone());
    let switch = bits::switch(s.look(), key, words, on).on_press(move |s: &mut H, _: &mut Tx| {
        change(s, |settings| *of(settings) = !on);
        if key == "go-on" {
            s.send(Command::GoOnAfterRestart(!on));
        }
    });
    Line::new(key, words, note, switch).offers(["On", "Off"])
}

/// A line with a few choices beside each other.
fn picks<H: ProjectsHost, T: Copy + PartialEq + 'static>(
    s: &H,
    (key, words, note): (&'static str, &str, &str),
    options: &[(T, &str)],
    picked: T,
    pick: fn(&mut Settings, T),
) -> Line {
    let choice = bits::choice(s.look(), (key, words), options, picked, move |s: &mut H, value, _| {
        change(s, |settings| pick(settings, value));
    });
    Line::new(key, words, note, choice).offers(options.iter().map(|(_, words)| *words))
}

/// A line that leads to a page of its own.
fn leads<H: ProjectsHost>(s: &H, (key, words, note): (&'static str, &str, &str), to: Place) -> Line {
    let behind = s.stands_on(&to);
    let open = look::button(s.look(), &format!("open-{key}"), "Open");
    let open = open.on_press(move |s: &mut H, tx: &mut Tx| s.go(to.clone(), tx));
    Line { behind, ..Line::new(key, words, note, open) }
}

/// Everything on the page, from the first to the last.
fn sections<H: ProjectsHost>(s: &H) -> Vec<Section> {
    let is = s.settings();
    let look = s.look();
    let models = Models::of(s);
    let section = |key, title, about, lines| Section { key, title, about, lines, whole: None };
    let looks = vec![
        picks(
            s,
            ("colors", "Colors", ""),
            &[(Colors::Dark, "Dark"), (Colors::Lighter, "Lighter dark")],
            is.colors,
            |settings, colors| settings.colors = colors,
        )
        .also("theme dark mode light appearance contrast"),
        picks(
            s,
            ("size", "Size", "Of everything in the window, not only its text."),
            &SIZES,
            is.size,
            |settings, size| settings.size = size,
        )
        .also("zoom font text scale larger smaller big small dpi"),
        turns(s, "less-motion", "Less motion", "Things fade instead of moving.", |s| &mut s.less_motion)
            .also("animation reduce reduced effects transitions"),
    ];
    let writing = vec![
        picks(
            s,
            ("enter", "Enter, while an agent is working", "Ctrl+Enter does the other one."),
            &[(When::Now, "Sends now"), (When::Queued, "Sends when it's done")],
            is.enter,
            |settings, enter| settings.enter = enter,
        )
        .also("send message queue queued steer keyboard shortcut"),
        picks(
            s,
            ("web-links", "Web links open", "Ctrl and a click does the other one."),
            &[(WebLinks::Display, "On the display"), (WebLinks::Browser, "In my browser")],
            is.web_links,
            |settings, links| settings.web_links = links,
        )
        .also("url website page external"),
        picks(
            s,
            ("file-links", "File links open", ""),
            &[(FileLinks::Dialog, "Over the window"), (FileLinks::Display, "On the display")],
            is.file_links,
            |settings, links| settings.file_links = links,
        )
        .also("dialog tab attachments pictures"),
        turns(
            s,
            "show-work",
            "Show the agents' work in every chat",
            "Without this, a right click on a message shows the work behind it.",
            |s| &mut s.show_work,
        )
        .also("steps tool calls thinking details notes hide messages only"),
        Line::new("model", "Model for new channels", "Each project can have its own.", model(s, &models, None))
            .also("llm default effort provider"),
    ];
    let mut told = vec![
        picks(
            s,
            (
                "notifications",
                "Notifications",
                "An agent needs you when it asks for something or fails. Reminders come unless this is off.",
            ),
            &[
                (Notifications::Off, "Off"),
                (Notifications::NeedsUser, "When an agent needs me"),
                (Notifications::Everything, "Everything"),
            ],
            is.notifications,
            |settings, level| settings.notifications = level,
        )
        .also("mute alerts quiet do not disturb desktop"),
        turns(
            s,
            "notes",
            "Small notes in the window",
            "While you use the window, they take the place of the system's notifications.",
            |s| &mut s.notes_in_window,
        )
        .also("toast popup banner"),
        turns(s, "all-sounds", "Sounds", "", |s| &mut s.sounds).also("mute audio volume silent quiet"),
    ];
    told.extend(SOUNDS.iter().map(|(sound, words)| {
        let on = !is.silent.contains(sound);
        let key = format!("sound-{sound:?}");
        let switch = bits::switch(look, &key, words, on && is.sounds).on_press(move |s: &mut H, _: &mut Tx| {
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
        Line { inset: true, ..Line::new(key, *words, "", switch).offers(["On", "Off"]).also("sound sounds") }
    }));
    let mut works = vec![
        leads(
            s,
            (
                "accounts",
                "AI providers",
                "The services whose models answer: connected with an API key, a subscription or Claude Code.",
            ),
            Place::Accounts(None),
        )
        .also("login log in sign in sign out api key token account accounts subscription connect"),
        leads(
            s,
            (
                "setup",
                "Environment",
                "Tools, secrets, variables, commands and rules for agents. For all projects. Each project can have its own.",
            ),
            Place::Setup(None),
        )
        .also("permissions env environment variables passwords mcp servers skills limits git github"),
        turns(
            s,
            "stay-awake",
            "Keep the computer awake",
            "While an agent is working, and a minute longer. The screen may still turn off.",
            |s| &mut s.stay_awake,
        )
        .also("sleep suspend standby power battery"),
        turns(
            s,
            "go-on",
            "Continue after a restart",
            "Of the app or the computer. A command that was running can run twice. When off, a result that arrived just \
             then waits until you or another message starts the Coordinator.",
            |s| &mut s.go_on,
        )
        .also("resume reboot crash go on"),
        turns(
            s,
            "rest",
            "Rest while the screen is locked",
            "Or while the computer saves power. Agents continue, and what can wait waits.",
            |s| &mut s.rest_when_locked,
        )
        .also("lock idle sleep power battery"),
    ];
    works.extend(s.sums_up().map(|on| {
        let words = "Sum up projects by itself";
        let switch = bits::switch(look, "sums-up", words, on).on_press(move |s: &mut H, _: &mut Tx| s.sum_up(!on));
        let note =
            "A model reads the agents' new reports while Home is open. When off, it does so only when you click.";
        Line::new("sums-up", words, note, switch).also("overview summary summaries automatic automatically")
    }));
    let projects = s.store().projects.order().iter().map(|home| project(s, &models, home)).collect();
    let mut all = vec![
        section("look", "Look and motion", "", looks),
        section("writing", "Writing and links", "", writing),
        section("told", "Notifications and sounds", "", told),
        section("works", "While agents are working", "", works),
        section("projects", "Projects", "What a project has for itself, in place of what is set for all.", projects),
        section("versions", "Versions", "", versions(s, &models)),
    ];
    let more = s.more_settings().into_iter().map(|more| Section {
        key: more.key,
        title: more.title,
        about: "",
        lines: Vec::new(),
        whole: Some((more.words, more.content)),
    });
    all.splice(4..4, more);
    all
}

/// What a project has for itself: the model of its new channels, and whether it notifies.
fn project<H: ProjectsHost>(s: &H, models: &Models, home: &String) -> Line {
    let look = s.look();
    let name = s.store().projects.name(home);
    let muted = s.settings().muted.contains(home);
    let folder = home.clone();
    let tells = bits::switch(look, &format!("notifies-{home}"), &format!("Notifications of {name}"), !muted);
    let tells = tells.on_press(move |s: &mut H, _: &mut Tx| menu::mute(s, &folder, !muted));
    let named = |words: &str, control: El| {
        let words = bits::note(look, words).nowrap().shrink_by(0.0);
        // The model goes below its name before it is cut.
        let line = row().max_w_full().min_w(0.0).flex_wrap().items_center().gaps(space::XS, space::S);
        line.child(words).child(control.shrink().min_w(0.0))
    };
    let model = named("Model for new channels", model(s, models, Some(home)));
    let controls = row().w_full().flex_wrap().items_center().gaps(space::XS, space::L).child(model);
    let controls = controls.child(named("Notifications", tells));
    // Below the name, where both have room for their words.
    let controls = controls.pl(size::PROJECT + space::M).pb(space::S);
    let line = Line::new(format!("project-{home}"), name, short(home), controls).also("mute model project");
    Line { picture: Some(icons::icon(s, home, size::PROJECT)), ..line }
}

/// The folder with `~` for the person's home.
fn short(folder: &str) -> String {
    let home = std::env::home_dir().and_then(|home| home.into_os_string().into_string().ok());
    let rest = home.filter(|home| home.len() > 1).and_then(|home| folder.strip_prefix(&home));
    match rest {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => folder.to_owned(),
    }
}

fn versions<H: ProjectsHost>(s: &H, models: &Models) -> Vec<Line> {
    let look = s.look();
    let (versions, updates) = (&s.projects().versions, &s.projects().kept().updates);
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
    let refused = versions.refused.as_ref().map(|why| {
        let words = format!("The versions couldn't be read: {why}");
        let words = rune::text(words).font(text::SMALL).color(look.waits).wrap().role("alert");
        Line::new("versions-refused", "", "", words.w_full())
    });
    let programs = programs(s).into_iter().map(|(name, words, color)| {
        let state = rune::text(words.clone()).font(text::BODY).color(color).wrap();
        Line::new(format!("version-{name}"), name, "", state).offers([&*words]).also("version update program")
    });
    let fresh = updates.models.iter().filter(|(_, at)| s.now() - **at < super::NEWS);
    let names: Vec<String> = fresh.map(|(model, _)| models.name(&choice_of(model))).collect();
    let fresh = (!names.is_empty()).then(|| {
        let names = names.join(", ");
        Line::new("new-models", "New models", "", bits::body(look, names.clone()).wrap()).offers([&*names])
    });
    let looks = turns(s, "updates", "Look for updates", "Nothing is installed by itself.", |s| &mut s.look_for_updates)
        .also("update upgrade automatic");
    let asks = Line::new("look-now", "Programs and models", last, now).also("update upgrade check version");
    // It brings its own words and buttons. The palette leads to it by the line below.
    let own = s.own_version();
    let own = (!own.is_empty()).then(|| {
        let own = col().key("own-version").w_full().gap(space::XS).pb(space::S).children(own);
        Line::new("own-version", "", "", own).also("projectile committing app update upgrade version restart newer")
    });
    own.into_iter().chain([looks, asks]).chain(refused).chain(programs).chain(fresh).collect()
}

/// Everything that can be found, for the command palette.
pub fn hits<H: ProjectsHost>(s: &H) -> Vec<Hit> {
    let mut all = Vec::new();
    for section in sections(s) {
        if let Some((words, _)) = &section.whole {
            let all_of = plainly(&format!("{} {words}", section.title));
            all.push(Hit { key: part_key(section.key), words: section.title.into(), section: "", all: all_of });
        }
        for line in section.lines.iter().filter(|line| !line.words.is_empty()) {
            let all_of = format!("{} {}", line.all(), plainly(section.title));
            let (key, words) = (line_key(&line.key), line.words.clone());
            all.push(Hit { key, words, section: section.title, all: all_of });
        }
    }
    all
}

/// Leads to the line or the section with the key `key`, which is marked for a moment. The page is open, or opens now.
pub fn show<H: ProjectsHost>(s: &mut H, key: String) {
    let until = s.clock() + MARKED;
    let page = &mut s.projects_mut().settings;
    page.query = TextEdit::new("");
    (page.marked, page.leads) = (Some((key, until)), true);
}

/// Writes `words` into the search, for a scene.
pub(crate) fn look_for<H: ProjectsHost>(s: &mut H, words: &str) {
    s.projects_mut().settings.query = TextEdit::new(words);
}

/// Puts the keyboard into the search. What is typed next takes the place of what stands there.
pub fn search<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    let query = &mut s.projects_mut().settings.query;
    let all = query.text.len();
    query.set_selection(0, all);
    tx.focus(FIELD, true);
}

/// Another page opens. Whoever comes back sees all of it again.
pub fn leave<H: ProjectsHost>(s: &mut H) {
    s.projects_mut().settings = Page::default();
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    // Some pages open without a word to this one.
    if !s.projects().settings.query.text.is_empty() && s.place() != Place::Settings {
        leave(s);
    }
    let now = s.clock();
    let page = &mut s.projects_mut().settings;
    let Some((key, until)) = &page.marked else { return false };
    if std::mem::take(&mut page.leads) {
        tx.scroll_center_unless_visible_in(PAGE, key.clone());
    }
    if *until > now {
        tx.wake_after(std::time::Duration::from_secs_f64(until - now));
        return false;
    }
    page.marked = None;
    true
}

fn field<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let query = &s.projects().settings.query;
    let field = rune::text_input(query, text::BODY)
        .key(FIELD)
        .label("Search the settings")
        .placeholder("Search the settings", look.muted)
        .color(look.text)
        .caret(look.text, look.accent)
        .h(look.row)
        .align_y(Align::Center)
        .grow(1.0)
        .min_w(0.0)
        .no_focus_ring()
        .on_edit(|s: &mut H| &mut s.projects_mut().settings.query)
        .on_input_key(|s: &mut H, pressed, tx: &mut Tx| {
            if pressed.key != Key::Escape {
                return false;
            }
            // The first empties it, and the next one leaves it.
            if s.projects().settings.query.text.is_empty() {
                tx.blur();
            } else {
                empty(s);
            }
            true
        });
    let clear = (!query.text.is_empty()).then(|| {
        bits::small(look, "settings-search-clear", "Empty the search", &bits::CLOSE).on_press(
            |s: &mut H, tx: &mut Tx| {
                empty(s);
                search(s, tx);
            },
        )
    });
    let bar = row().key("settings-field").w_full().items_center().gap(space::S).pl(space::S).pr(space::XS);
    let bar = bar.radius(corner::ROW).fill(look.sunken).border(size::LINE, look.line);
    let bar = bar.child(bits::glyph(look, &bits::SEARCH, size::SMALL_SIGN)).child(field).children(clear);
    bar.child(look::ring_over(look, FIELD))
}

fn empty<H: ProjectsHost>(s: &mut H) {
    s.projects_mut().settings.query.replace_text("");
}

pub fn view<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let page = &s.projects().settings;
    let sought = sought(&page.query.text);
    let is_marked = |key: &str| page.marked.as_ref().is_some_and(|(marked, _)| marked == key);
    let mut parts = Vec::new();
    let mut names = Vec::new();
    for mut section in sections(s) {
        let is_named = |section: &Section| {
            let title = plainly(section.title);
            !sought.is_empty() && sought.iter().all(|word| title.contains(word.as_str()))
        };
        // Whoever looks for the section wants all of it.
        if !is_named(&section) {
            let lines = std::mem::take(&mut section.lines);
            section.lines = lines.into_iter().filter(|line| line.fits(&section, &sought)).collect();
            let fits = |words: &str| {
                let all = plainly(&format!("{} {words}", section.title));
                sought.iter().all(|word| all.contains(word.as_str()))
            };
            section.whole = section.whole.take_if(|(words, _)| fits(words));
        }
        if section.lines.is_empty() && section.whole.is_none() {
            continue;
        }
        names.push((section.key, section.title));
        let about = 74.0 + section.lines.iter().map(|line| line.about() + space::XS).sum::<f32>();
        let about = about + if section.whole.is_some() { 420.0 } else { 0.0 };
        let title = marked(look, section.title, text::TITLE, &sought).color(look.text).role("heading");
        let says = (!section.about.is_empty()).then(|| bits::note(look, section.about).wrap());
        let lines = section.lines.into_iter().map(|line| {
            let is_marked = is_marked(&line_key(&line.key));
            line.draw(look, &sought, is_marked)
        });
        let key = part_key(section.key);
        let head = shines(look, col().w_full().radius(corner::ROW).child(title).children(says), is_marked(&key));
        let content = col().gap(space::XS).child(head.pb(space::XS));
        let content = content.children(lines).children(section.whole.map(|(_, content)| content));
        parts.push(Part { key, about, content });
    }
    let nothing = parts.is_empty().then(|| {
        let words = bits::body(look, "Nothing fits.").color(look.muted);
        let all = look::button(look, "settings-all", "Show all settings").on_press(|s: &mut H, _: &mut Tx| empty(s));
        row().key("settings-nothing").items_center().gap(space::M).child(words).child(all)
    });
    s.pages().looks_for(PAGE, &s.projects().settings.query.text);
    let has_list = s.pages().width(PAGE) >= WITH_LIST;
    let list = Some(if has_list { (list(s, &names), LIST) } else { (el(), 0.0) });
    let above = if has_list { nothing } else { Some(col().w_full().gap(space::L).child(field(s)).children(nothing)) };
    look::page(look, s.pages(), H::pages, PAGE, above, list, parts)
}

/// The search and the names of the sections, each of which leads there.
fn list<H: ProjectsHost>(s: &H, names: &[(&'static str, &'static str)]) -> El {
    let look = s.look();
    let names = names.iter().map(|(key, title)| {
        let to = part_key(key);
        bits::pressable(look, format!("to-{to}"), format!("Go to {title}"))
            .w_full()
            .h(look.row)
            .px(space::S)
            .child(bits::body(look, *title).color(look.muted).truncate())
            .on_press(move |s: &mut H, tx: &mut Tx| {
                let until = s.clock() + MARKED;
                s.projects_mut().settings.marked = Some((to.clone(), until));
                tx.scroll_into_view_in(PAGE, to.clone());
            })
    });
    let names = col().w_full().gap(2.0).children(names);
    col()
        .key("settings-list")
        .role("navigation")
        .label("Sections of the settings")
        .w(LIST)
        .h_full()
        .shrink_by(0.0)
        .pl(space::L)
        .pt(space::XL)
        .gap(space::M)
        .child(field(s))
        .child(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_found_without_case_and_accents_and_where_they_stand() {
        let at = |words: &str, query: &str| -> Vec<String> {
            found_in(words, &sought(query)).into_iter().map(|at| words[at].to_owned()).collect()
        };
        assert_eq!(at("Lighter dark, or Dark", "DARK"), ["dark", "Dark"]);
        assert_eq!(at("Zürich i Łódź", "lodz zur"), ["Zür", "Łódź"]);
        assert_eq!(at("100%", "00%"), ["00%"]);
        assert!(at("Size", "").is_empty() && at("Size", "sizes").is_empty());
    }

    #[test]
    fn the_home_folder_is_short() {
        let home = std::env::home_dir().unwrap().display().to_string();
        assert_eq!(short(&format!("{home}/lamp")), "~/lamp");
        assert_eq!(short(&format!("{home}-2/lamp")), format!("{home}-2/lamp"));
        assert_eq!(short("/work/lamp"), "/work/lamp");
    }
}
