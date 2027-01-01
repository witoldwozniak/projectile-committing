//! The page itself. Everything on it comes from one list ([`sections`]), and the search and the command palette read the same
//! list, so nothing can stand there that isn't found.

use std::ops::Range;

use host::Place;
use look::{Look, Part, corner, motion, size, space, text};
use rune::{Align, El, HasPopup, Key, Side, Span, TextEdit, Tx, col, el, row};
use types::agents::When;
pub(crate) use types::letters::{plain, plainly};
use types::{Colors, Command, FileLinks, Notifications, Settings, Sound, WebLinks};

use super::{Models, change, choice_of, for_all, look_for_versions, model, programs};
use crate::{ProjectsHost, bits, icons, menu};

/// The key of the page.
const PAGE: &str = "settings";
const FIELD: &str = "settings-search";
const BACK: &str = "settings-back";
const EXPLAINS: &str = "settings-explain";
/// The list of the sections, beside the page, and the least room of a window that has it. A narrower one shows the list
/// first, and then the section in its place.
const LIST: f32 = 232.0;
const WITH_LIST: f32 = 720.0;
/// How long a line stays marked that the palette or the search led to, in seconds.
const MARKED: f64 = 1.6;
/// What the words of a line get at least. A control that leaves less stands below them.
const WORDS: f32 = 200.0;
/// The least height of a line.
const HIGH: f32 = 44.0;
/// A project in the table: its picture, and the columns for its model and its notifications, in a wide and a narrow page.
const PICTURE: f32 = 28.0;
const MODEL: [f32; 2] = [240.0, 136.0];
const TELLS: [f32; 2] = [96.0, 42.0];
/// The least room of a table with headings.
const TABLE: f32 = 640.0;

/// How large everything can be, in percent.
pub(crate) const SIZES: [(Option<u16>, &str); 8] = [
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

/// What is typed in the search, which section is open, and what is marked.
#[derive(Default)]
pub struct Page {
    query: TextEdit,
    /// The key of a section or a line, and until when, on the window's clock.
    marked: Option<(String, f64)>,
    /// It was asked for before the page was drawn.
    leads: bool,
    /// The section that is open, by its key. It stays for as long as the window does. Without one, a wide page shows the
    /// first, and a narrow one the list.
    at: Option<String>,
    /// Another section opened, which is read from its top.
    tops: bool,
    /// Every line says all about itself, because the user asked for it. It stays for as long as the window does.
    explains: bool,
}

/// What another part of the window has on this page: a section of its own, or a line in one of ours.
pub struct More {
    /// The name of the section or the line. It stays the same, so that something else can lead to it.
    pub key: &'static str,
    pub title: &'static str,
    /// For a line: what stands below its name.
    pub about: &'static str,
    /// All that it says, for the search.
    pub words: String,
    /// The section that it is a line of, by its key. `content` is the control at the end of that line then.
    pub within: Option<&'static str>,
    pub content: El,
}

/// One line of the page.
struct Line {
    key: String,
    words: String,
    /// What stands below the words: only what the words don't say, and what warns.
    note: String,
    /// The rest of the explanation. It shows below a line that was looked for, and under the pointer.
    more: &'static str,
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
    /// The key of what takes the keyboard in it. Empty: it is only read, and nothing in it takes the keyboard.
    focus: String,
    /// It belongs to the line above.
    inset: bool,
    /// A line of a table: the note stands behind the words, and the control never below them.
    tight: bool,
}

/// Lines that belong together. Room stands between two groups, and nothing else.
struct Group {
    title: &'static str,
    /// One explanation for all its lines.
    about: String,
    /// The headings of a table.
    head: Option<El>,
    lines: Vec<Line>,
}

struct Section {
    /// Its name, which stays the same.
    key: &'static str,
    title: &'static str,
    about: &'static str,
    groups: Vec<Group>,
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
        let key = key.into();
        Line {
            focus: key.clone(),
            key,
            words: words.into(),
            note: note.into(),
            more: "",
            offers: Vec::new(),
            also: "",
            behind: String::new(),
            control,
            picture: None,
            inset: false,
            tight: false,
        }
    }

    fn also(self, also: &'static str) -> Line {
        Line { also, ..self }
    }

    fn more(self, more: &'static str) -> Line {
        Line { more, ..self }
    }

    fn note(self, note: &str) -> Line {
        Line { note: note.to_owned(), ..self }
    }

    /// It is only read.
    fn read(self) -> Line {
        Line { focus: String::new(), ..self }
    }

    fn focus(self, focus: impl Into<String>) -> Line {
        Line { focus: focus.into(), ..self }
    }

    fn offers<'a>(self, offers: impl IntoIterator<Item = &'a str>) -> Line {
        Line { offers: offers.into_iter().map(str::to_owned).collect(), ..self }
    }

    /// The whole explanation.
    fn says(&self) -> String {
        [&*self.note, self.more].iter().filter(|words| !words.is_empty()).copied().collect::<Vec<_>>().join(" ")
    }

    fn all(&self) -> String {
        plainly(&[&*self.words, &*self.says(), &*self.offers.join(" "), self.also, &*self.behind].join(" "))
    }

    fn fits(&self, above: &str, sought: &[String]) -> bool {
        let all = format!("{} {above}", self.all());
        sought.iter().all(|word| all.contains(word.as_str()))
    }

    /// The highest that it probably is.
    fn about(&self) -> f32 {
        let lines = (self.note.len() / 62) as f32 + f32::from(!self.note.is_empty());
        (text::BODY.line_px() + lines * text::SMALL.line_px()).max(HIGH)
    }

    /// `sought`: what somebody looks for. Such a line says all about itself, and so does every line with `all`.
    fn draw(self, look: &Look, sought: &[String], is_marked: bool, all: bool) -> El {
        let all = all || !sought.is_empty();
        let says = if all { self.says() } else { self.note.clone() };
        let note = (!says.is_empty()).then(|| marked(look, &says, text::SMALL, sought).color(look.muted));
        let words = marked(look, &self.words, text::BODY, sought).color(look.text);
        // A control that went below the words stays nearer to them than to the next line.
        let around = ((HIGH - look.row) / 2.0).max(space::XS + 2.0);
        let line = row().key(line_key(&self.key)).w_full().min_h(HIGH).py(around).items_center();
        let line = line.gaps(space::XS, space::M).radius(corner::ROW).children(self.picture);
        // What isn't in sight is under the pointer, and a screen reader reads it as the description of the control.
        let hides = !all && !self.more.is_empty();
        let words = if hides { words.help(self.more.to_owned()) } else { words };
        let control = if hides { self.control.help(self.more.to_owned()) } else { self.control };
        let control = control.shrink_by(1.0).min_w(0.0).max_w_full();
        let line = if self.tight {
            let note = note.map(|note| note.truncate().shrink().min_w(0.0));
            let name = row().grow(1.0).flex_basis(0.0).min_w(0.0).items_center().gap(space::S);
            line.child(name.child(words.truncate().shrink().min_w(0.0)).children(note)).child(control.shrink_by(0.0))
        } else if self.words.is_empty() {
            // It brings its own words.
            line.child(control.grow(1.0))
        } else {
            let words = col().grow(1.0).flex_basis(WORDS).min_w(0.0).child(words).children(note.map(El::wrap));
            line.flex_wrap().child(words).child(control)
        };
        let line = if self.inset { line.pl(space::XL) } else { line };
        shines(look, line, is_marked)
    }
}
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
    (key, words): (&'static str, &str),
    options: &[(T, &str)],
    picked: T,
    pick: fn(&mut Settings, T),
) -> Line {
    let choice = bits::choice(s.look(), (key, words), options, picked, move |s: &mut H, value, _| {
        change(s, |settings| pick(settings, value));
    });
    let at = options.iter().position(|(value, _)| *value == picked).unwrap_or(0);
    Line::new(key, words, "", choice).offers(options.iter().map(|(_, words)| *words)).focus(format!("{key}-{at}"))
}

/// A line that leads to a page of its own.
fn leads<H: ProjectsHost>(s: &H, (key, words, note): (&'static str, &str, &str), to: Place) -> Line {
    let behind = s.stands_on(&to);
    let open = look::button(s.look(), &format!("open-{key}"), "Open").label(format!("Open {words}"));
    let open = open.on_press(move |s: &mut H, tx: &mut Tx| s.go(to.clone(), tx));
    Line { behind, ..Line::new(key, words, note, open).focus(format!("open-{key}")) }
}

/// The button that says how large everything is, and opens the list of the sizes.
fn size<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let picked = s.settings().size;
    let words = SIZES.iter().find(|(size, _)| *size == picked).map_or_else(
        || picked.map_or_else(String::new, |percent| format!("{percent}%")),
        |(_, words)| (*words).to_owned(),
    );
    let button = bits::pressable(look, "size", format!("Size: {words}"))
        .h(look.row)
        .px(space::M)
        .gap(space::XS)
        .fill(look.raised)
        .hover(look.selected)
        .child(bits::body(look, words).nowrap())
        .child(bits::glyph(look, &bits::DOWN, size::ARROW));
    button.has_popup(HasPopup::Menu).on_press(|s: &mut H, tx: &mut Tx| {
        menu::open(s, menu::Of::Size, "size".to_owned(), Side::Bottom, tx);
    })
}

/// Takes the size that the menu offers at `at`.
pub(crate) fn pick_size<H: ProjectsHost>(s: &mut H, at: usize) {
    if let Some((size, _)) = SIZES.get(at) {
        change(s, |settings| settings.size = *size);
    }
}

/// Everything on the page, from the first to the last. The keys of the sections and the lines are their names for whatever
/// leads here, so they stay as they are.
fn sections<H: ProjectsHost>(s: &H) -> Vec<Section> {
    let is = s.settings();
    let look = s.look();
    let models = Models::of(s);
    let group = |title, about: &str, lines| Group { title, about: about.to_owned(), head: None, lines };
    let section = |key, title, about, groups| Section { key, title, about, groups, whole: None };
    let looks = vec![
        picks(
            s,
            ("colors", "Colors"),
            &[(Colors::Dark, "Dark"), (Colors::Lighter, "Lighter dark")],
            is.colors,
            |settings, colors| settings.colors = colors,
        )
        .also("theme dark mode light appearance contrast"),
        Line::new("size", "Size", "", size(s))
            .more("Of everything in the window, not only its text.")
            .offers(SIZES.iter().map(|(_, words)| *words))
            .also("zoom font text scale larger smaller big small dpi"),
        turns(s, "less-motion", "Less motion", "", |s| &mut s.less_motion)
            .more("Things fade instead of moving.")
            .also("animation reduce reduced effects transitions"),
    ];
    let writing = vec![
        picks(
            s,
            ("enter", "Enter, while an agent is working"),
            &[(When::Now, "Sends now"), (When::Queued, "Sends when it's done")],
            is.enter,
            |settings, enter| settings.enter = enter,
        )
        .more("Ctrl+Enter does the other one.")
        .also("send message queue queued steer keyboard shortcut"),
        picks(
            s,
            ("web-links", "Web links open"),
            &[(WebLinks::Display, "On the display"), (WebLinks::Browser, "In my browser")],
            is.web_links,
            |settings, links| settings.web_links = links,
        )
        .more("Ctrl and a click does the other one.")
        .also("url website page external"),
        picks(
            s,
            ("file-links", "File links open"),
            &[(FileLinks::Dialog, "Over the window"), (FileLinks::Display, "On the display")],
            is.file_links,
            |settings, links| settings.file_links = links,
        )
        .also("dialog tab attachments pictures"),
    ];
    let chats = vec![
        turns(s, "show-work", "Show the agents' work in every chat", "", |s| &mut s.show_work)
            .more("Without this, a right click on a message shows the work behind it.")
            .also("steps tool calls thinking details notes hide messages only"),
    ];
    let answers = vec![
        Line::new("model", "Model for new channels", "", model(s, &models, None, false))
            .more("Each project can have its own.")
            .also("llm default effort provider"),
        leads(s, ("accounts", "AI providers", ""), Place::Accounts(None))
            .more("The services whose models answer: connected with an API key, a subscription or Claude Code.")
            .also("login log in sign in sign out api key token account accounts subscription connect"),
        leads(s, ("usage", "Usage", ""), Place::Usage)
            .more("The limits of your subscriptions, and what each model, project and thread used.")
            .also("limit limits reset tokens cost money spent"),
    ];
    let mut finds = vec![
        leads(
            s,
            ("setup", "Environment", "Tools, secrets, variables, commands and rules for agents."),
            Place::Setup(None),
        )
        .more("For all projects. Each project can have its own.")
        .also("permissions env environment variables passwords mcp servers skills limits git github"),
    ];
    let mut works = vec![
        turns(s, "stay-awake", "Keep the computer awake", "", |s| &mut s.stay_awake)
            .more("While an agent is working, and a minute longer. The screen may still turn off.")
            .also("sleep suspend standby power battery"),
        turns(
            s,
            "go-on",
            "Continue after a restart",
            "A command that was running can run twice. When off, a result that arrived just then waits until a \
             message starts the Coordinator.",
            |s| &mut s.go_on,
        )
        .more("The restart is that of the app or of the computer.")
        .also("resume reboot crash go on you another"),
        turns(s, "rest", "Rest while the screen is locked", "Agents continue, and what can wait waits.", |s| {
            &mut s.rest_when_locked
        })
        .more("It also rests while the computer saves power.")
        .also("lock idle sleep power battery"),
    ];
    works.extend(s.sums_up().map(|on| {
        let words = "Sum up projects by itself";
        let switch = bits::switch(look, "sums-up", words, on).on_press(move |s: &mut H, _: &mut Tx| s.sum_up(!on));
        let note = "A model reads the agents' new reports while Home is open. When off, only when you click.";
        Line::new("sums-up", words, note, switch)
            .offers(["On", "Off"])
            .also("overview summary summaries automatic automatically cost")
    }));
    let told = vec![
        picks(
            s,
            ("notifications", "Notifications"),
            &[
                (Notifications::Off, "Off"),
                (Notifications::NeedsUser, "When an agent needs me"),
                (Notifications::Everything, "Everything"),
            ],
            is.notifications,
            |settings, level| settings.notifications = level,
        )
        .note("Reminders come unless this is off.")
        .more("An agent needs you when it asks for something or fails.")
        .also("mute alerts quiet do not disturb desktop"),
        turns(
            s,
            "notes",
            "Small notes in the window",
            "While you use the window, they take the place of the system's notifications.",
            |s| &mut s.notes_in_window,
        )
        .also("toast popup banner"),
    ];
    let mut sounds =
        vec![turns(s, "all-sounds", "Sounds", "", |s| &mut s.sounds).also("mute audio volume silent quiet")];
    sounds.extend(SOUNDS.iter().map(|(sound, words)| {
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
    let mut all = Vec::new();
    for more in s.more_settings() {
        let Some(within) = more.within else {
            all.push(Section {
                key: more.key,
                title: more.title,
                about: "",
                groups: Vec::new(),
                whole: Some((more.words, more.content)),
            });
            continue;
        };
        // Its control is a button that opens a page, with a key as those of ours.
        let line = Line::new(more.key, more.title, more.about, more.content).focus(format!("open-{}", more.key));
        let line = Line { behind: more.words, ..line };
        // Only this section takes lines of others so far.
        if within == "agents" {
            finds.push(line);
        }
    }
    let wide = s.pages().width(PAGE) - if has_list(s) { LIST } else { 0.0 } >= TABLE;
    let projects = s.store().projects.order().iter().map(|home| project(s, &models, home, wide)).collect();
    // What a project without a model of its own gets stands in sight once, for all of them.
    let all_get = format!("\"{}\" is {} now.", super::AS_ALL, for_all(s, &models));
    let projects = Group { title: "", about: all_get, head: Some(heads(look, wide)), lines: projects };
    let (own, versions) = versions(s, &models);
    let ours = vec![
        section(
            "general",
            "General",
            "",
            vec![group("Look", "", looks), group("Writing and links", "", writing), group("Chats", "", chats)],
        ),
        section(
            "agents",
            "Agents",
            "",
            vec![
                group("Models", "", answers),
                group("What agents work with", "", finds),
                group("While agents are working", "", works),
            ],
        ),
        section(
            "projects",
            "Projects",
            "What a project has for itself, in place of what is set for all.",
            vec![projects],
        ),
        section("notifications", "Notifications", "", vec![group("", "", told), group("", "", sounds)]),
    ];
    let last = section("versions", "Versions", "", vec![group("", "", own), group("", "", versions)]);
    ours.into_iter().chain(all).chain([last]).collect()
}

/// The headings of the table of the projects. A narrow one has short ones, so that a line still says what its list and its
/// switch are.
fn heads(look: &Look, wide: bool) -> El {
    let head = |words: &str| bits::note(look, words).nowrap();
    let at = usize::from(!wide);
    // Over the switches a bell says it where the word has no room.
    let (model, tells) = if wide {
        ("Model for new channels", row().justify_end().child(head("Notifications")))
    } else {
        let bell = bits::glyph(look, &bits::BELL, size::SMALL_SIGN);
        ("Model", row().justify_center().role("img").label("Notifications").child(bell))
    };
    let ends = row().shrink_by(0.0).gap(space::M);
    let ends = ends.child(el().w(MODEL[at]).child(head(model)));
    let ends = ends.child(tells.key("notifies-head").w(TELLS[at]));
    row().w_full().h(look.row.min(size::ROW)).items_center().gap(space::M).child(head("Project").grow(1.0)).child(ends)
}

/// What a project has for itself: the model of its new channels, and whether it notifies. `wide`: with room for the folder.
fn project<H: ProjectsHost>(s: &H, models: &Models, home: &String, wide: bool) -> Line {
    let look = s.look();
    let name = s.store().projects.name(home);
    let muted = s.settings().muted.contains(home);
    let folder = home.clone();
    let tells = bits::switch(look, &format!("notifies-{home}"), &format!("Notifications of {name}"), !muted);
    let tells = tells.on_press(move |s: &mut H, _: &mut Tx| menu::mute(s, &folder, !muted));
    let at = usize::from(!wide);
    let model = el().w(MODEL[at]).shrink_by(0.0).child(model(s, models, Some(home), !wide));
    let controls = row().items_center().gap(space::M).child(model);
    let controls = controls.child(row().w(TELLS[at]).shrink_by(0.0).justify_end().child(tells));
    let note = if wide { short(home) } else { String::new() };
    let line = Line::new(format!("project-{home}"), name, note, controls).also("mute model project notifications");
    let line = line.focus(format!("model-{home}"));
    let line = line.offers(["Model for new channels", "Notifications"]);
    // The folder is found also where there is no room for it.
    let behind = if wide { String::new() } else { short(home) };
    Line { picture: Some(icons::icon(s, home, PICTURE)), tight: true, behind, ..line }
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

/// What is known of the app itself, and of the programs and models.
fn versions<H: ProjectsHost>(s: &H, models: &Models) -> (Vec<Line>, Vec<Line>) {
    let look = s.look();
    let (versions, updates) = (&s.projects().versions, &s.projects().kept().updates);
    let looking = versions.asked.is_some();
    let now = look::button(look, "look-now", if looking { "Looking…" } else { "Look now" }).disabled(looking);
    let now = if looking { now } else { now.on_press(|s: &mut H, _: &mut Tx| look_for_versions(s)) };
    let last = match updates.at {
        0 => String::new(),
        at => format!("Looked {}", bits::ago(s.now(), at)),
    };
    let refused = versions.refused.as_ref().map(|why| {
        let words = format!("The versions couldn't be read: {why}");
        let words = rune::text(words).font(text::SMALL).color(look.state(look::Mark::Failed)).wrap().role("alert");
        Line::new("versions-refused", "", "", words.w_full()).read()
    });
    let programs = programs(s).into_iter().map(|(name, words, state)| {
        let state = rune::text(words.clone()).font(text::BODY).color(look.state(state)).wrap();
        Line::new(format!("version-{name}"), name, "", state).offers([&*words]).also("version update program").read()
    });
    let fresh = updates.models.iter().filter(|(_, at)| s.now() - **at < super::NEWS);
    let names: Vec<String> = fresh.map(|(model, _)| models.name(&choice_of(model))).collect();
    let fresh = (!names.is_empty()).then(|| {
        let names = names.join(", ");
        let new = bits::body(look, names.clone()).color(look.muted).wrap();
        Line::new("new-models", "New models", "", new).offers([&*names]).read()
    });
    let looks = turns(s, "updates", "Look for updates", "", |s| &mut s.look_for_updates)
        .more("Once a day. Nothing is installed by itself.")
        .also("update upgrade automatic");
    let asks = Line::new("look-now", "Programs and models", last, now).also("update upgrade check version");
    // It brings its own words and buttons. The palette leads to it by the line below.
    let own = s.own_version();
    let own = (!own.is_empty()).then(|| {
        let own = col().key("own-version").w_full().gap(space::XS).children(own);
        // Its buttons are the app's, with keys that this page doesn't know.
        Line::new("own-version", "", "", own)
            .also("projectile committing app update upgrade version restart newer")
            .read()
    });
    (own.into_iter().collect(), [looks, asks].into_iter().chain(refused).chain(programs).chain(fresh).collect())
}

impl Section {
    fn lines(&self) -> impl Iterator<Item = &Line> {
        self.groups.iter().flat_map(|group| &group.lines)
    }

    /// Whether `sought` names it, so that all of it is wanted.
    fn is_named(&self, sought: &[String]) -> bool {
        let title = plainly(self.title);
        !sought.is_empty() && sought.iter().all(|word| title.contains(word.as_str()))
    }

    /// Leaves only what fits `sought`.
    fn only(mut self, sought: &[String]) -> Section {
        if self.is_named(sought) {
            return self;
        }
        for group in &mut self.groups {
            let above = plainly(&format!("{} {}", self.title, group.title));
            group.lines.retain(|line| line.fits(&above, sought));
        }
        let title = self.title;
        let fits = |words: &str| {
            let all = plainly(&format!("{title} {words}"));
            sought.iter().all(|word| all.contains(word.as_str()))
        };
        self.whole = self.whole.take_if(|(words, _)| fits(words));
        self
    }

    fn is_empty(&self) -> bool {
        self.lines().next().is_none() && self.whole.is_none()
    }

    /// The section as a part of the page. With `sought`, it is what was found in it: its lines without their groups, below
    /// a heading that opens all of it.
    fn draw<H: ProjectsHost>(self, s: &H, sought: &[String]) -> Part {
        let look = s.look();
        let page = &s.projects().settings;
        let is_marked = |key: &str| page.marked.as_ref().is_some_and(|(marked, _)| marked == key);
        let about = 74.0 + self.lines().map(|line| line.about()).sum::<f32>();
        let about = about + if self.whole.is_some() { 420.0 } else { 0.0 };
        let key = part_key(self.key);
        let title = marked(look, self.title, text::TITLE, sought).color(look.text).role("heading");
        let found = !sought.is_empty();
        let head = if found {
            let (to, name) = (self.key, format!("Open {}", self.title));
            let head = bits::pressable(look, format!("all-of-{}", self.key), name).gap(space::S).child(title);
            let head = head.child(bits::glyph(look, &bits::RIGHT, size::SMALL_SIGN));
            row().w_full().child(head.on_press(move |s: &mut H, tx: &mut Tx| open(s, to, tx)))
        } else {
            let says = (!self.about.is_empty()).then(|| bits::note(look, self.about).wrap());
            // One quiet switch for what the lines leave out, for a finger and the keyboard too.
            let explains = self.lines().any(|line| !line.more.is_empty()).then(|| {
                let words = if page.explains { "Hide explanations" } else { "Show explanations" };
                let button = bits::pressable(look, EXPLAINS, words).h(look.row).px(space::S).expanded(page.explains);
                button.child(bits::note(look, words).nowrap()).on_press(|s: &mut H, _: &mut Tx| {
                    let page = &mut s.projects_mut().settings;
                    page.explains = !page.explains;
                })
            });
            let title = row().w_full().items_center().gap(space::M).child(title.grow(1.0)).children(explains);
            col().w_full().gap(space::XS).child(title).children(says)
        };
        let head = shines(look, head.radius(corner::ROW), is_marked(&key));
        let groups = self.groups.into_iter().filter(|group| !group.lines.is_empty()).map(|group| {
            let title = (!found && !group.title.is_empty())
                .then(|| rune::text(group.title).font(text::NAME).color(look.text).role("heading"));
            let says = (!found && !group.about.is_empty()).then(|| bits::note(look, group.about.clone()).wrap());
            let head = group.head.filter(|_| !found);
            let lines = group.lines.into_iter().map(|line| {
                let is_marked = is_marked(&line_key(&line.key));
                line.draw(look, sought, is_marked, page.explains)
            });
            let above = (title.is_some() || says.is_some())
                .then(|| col().w_full().gap(space::XS).pb(space::XS).children(title).children(says));
            col().w_full().children(above).children(head).children(lines)
        });
        // What was found stands together, and groups have room between them.
        let between = if found { space::S } else { space::XL };
        let content = col().gap(between).child(head).children(groups).children(self.whole.map(|(_, content)| content));
        Part { key, about, content }
    }
}

/// Everything that can be found, for the command palette.
pub fn hits<H: ProjectsHost>(s: &H) -> Vec<Hit> {
    let mut all = Vec::new();
    for section in sections(s) {
        if let Some((words, _)) = &section.whole {
            let all_of = plainly(&format!("{} {words}", section.title));
            all.push(Hit { key: part_key(section.key), words: section.title.into(), section: "", all: all_of });
        }
        for group in &section.groups {
            // The page "Usage" is in the palette already.
            for line in group.lines.iter().filter(|line| !line.words.is_empty() && line.key != "usage") {
                let all_of = format!("{} {}", line.all(), plainly(&format!("{} {}", section.title, group.title)));
                let (key, words) = (line_key(&line.key), line.words.clone());
                all.push(Hit { key, words, section: section.title, all: all_of });
            }
        }
    }
    all
}

/// Leads to the line or the section with the key `key`, which is marked for a moment: its section opens. The page is open,
/// or opens now.
pub fn show<H: ProjectsHost>(s: &mut H, key: String) {
    let has =
        |section: &Section| part_key(section.key) == key || section.lines().any(|line| line_key(&line.key) == key);
    let section = sections(s).iter().find(|section| has(section)).map(|section| section.key.to_owned());
    let until = s.clock() + MARKED;
    let page = &mut s.projects_mut().settings;
    page.query = TextEdit::new("");
    page.at = section.or(page.at.take());
    (page.marked, page.leads) = (Some((key, until)), true);
}

/// Opens the section with the key `key` at its top.
fn open<H: ProjectsHost>(s: &mut H, key: &str, tx: &mut Tx) {
    let narrow = !has_list(s);
    let page = &mut s.projects_mut().settings;
    page.query = TextEdit::new("");
    (page.at, page.marked, page.tops) = (Some(key.to_owned()), None, true);
    if narrow {
        // The list went, and with it what had the keyboard.
        tx.focus_when_shown(BACK, false);
    }
}

#[cfg(test)]
impl crate::State {
    /// What stands in the search of the settings.
    pub(crate) fn settings_query(&self) -> &str {
        &self.settings.query.text
    }
}

/// Writes `words` into the search, for a scene.
pub(crate) fn look_for<H: ProjectsHost>(s: &mut H, words: &str) {
    s.projects_mut().settings.query = TextEdit::new(words);
}

/// Opens the section `key`, or the list with `None`, for a scene.
pub(crate) fn open_at<H: ProjectsHost>(s: &mut H, key: Option<&str>) {
    s.projects_mut().settings.at = key.map(str::to_owned);
}

/// Shows what the lines leave out, for a scene.
pub(crate) fn explain<H: ProjectsHost>(s: &mut H) {
    s.projects_mut().settings.explains = true;
}

/// Puts the keyboard into the search. What is typed next takes the place of what stands there.
pub fn search<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    let query = &mut s.projects_mut().settings.query;
    let all = query.text.len();
    query.set_selection(0, all);
    tx.focus(FIELD, true);
}

/// Another page opens. Whoever comes back finds the section that was open, and nothing of a search.
pub fn leave<H: ProjectsHost>(s: &mut H) {
    let page = &mut s.projects_mut().settings;
    *page = Page { at: page.at.take(), explains: page.explains, ..Page::default() };
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    // Some pages open without a word to this one.
    if !s.projects().settings.query.text.is_empty() && s.place() != Place::Settings {
        leave(s);
    }
    let now = s.clock();
    let page = &mut s.projects_mut().settings;
    if std::mem::take(&mut page.tops) {
        tx.scroll_to(PAGE, 0.0, 0.0);
    }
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

/// The first line that fits what stands in the search, or the first section, and what takes the keyboard there.
fn first_found<H: ProjectsHost>(s: &H) -> Option<(String, Option<String>)> {
    let sought = sought(&s.projects().settings.query.text);
    let found = sections(s).into_iter().map(|section| section.only(&sought)).find(|section| !section.is_empty())?;
    let line = found.lines().find(|line| !line.words.is_empty());
    // Asking for a key that no element has would wait, and take the keyboard away later.
    let focus = |line: &Line| Some(line.focus.clone()).filter(|focus| !focus.is_empty());
    Some(line.map_or_else(|| (part_key(found.key), None), |line| (line_key(&line.key), focus(line))))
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
            // Enter opens the section of what was found first, at that line.
            if pressed.key == Key::Enter && !s.projects().settings.query.text.trim().is_empty() {
                if let Some((key, focus)) = first_found(s) {
                    show(s, key);
                    // Whoever came with the keyboard goes on at the line that was found.
                    match focus {
                        Some(focus) => tx.focus_when_shown(focus, true),
                        None => tx.blur(),
                    }
                }
                return true;
            }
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
    let bar = row().key("settings-field").grow(1.0).min_w(0.0).items_center().gap(space::S).pl(space::S).pr(space::XS);
    let bar = bar.radius(corner::ROW).fill(look.sunken).border(size::LINE, look.line);
    let bar = bar.child(bits::glyph(look, &bits::SEARCH, size::SMALL_SIGN)).child(field).children(clear);
    bar.child(look::ring_over(look, FIELD))
}

fn empty<H: ProjectsHost>(s: &mut H) {
    s.projects_mut().settings.query.replace_text("");
}

/// Whether the list of the sections stands beside the one that is open.
fn has_list<H: ProjectsHost>(s: &H) -> bool {
    s.pages().width(PAGE) >= WITH_LIST
}

pub fn view<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let page = &s.projects().settings;
    let sought = sought(&page.query.text);
    let has_list = has_list(s);
    let all = sections(s);
    let names: Vec<(&'static str, &'static str)> = all.iter().map(|section| (section.key, section.title)).collect();
    // A section that went, such as one of another part, leaves the first.
    let known = page.at.as_deref().filter(|at| names.iter().any(|(key, _)| key == at));
    let at = if sought.is_empty() { known.or(names.first().filter(|_| has_list).map(|(key, _)| *key)) } else { None };
    let parts: Vec<Part> = if sought.is_empty() {
        all.into_iter().filter(|section| Some(section.key) == at).map(|section| section.draw(s, &sought)).collect()
    } else {
        let found = all.into_iter().map(|section| section.only(&sought)).filter(|section| !section.is_empty());
        found.map(|section| section.draw(s, &sought)).collect()
    };
    let nothing = (parts.is_empty() && !sought.is_empty()).then(|| {
        let words = bits::body(look, "Nothing fits.").color(look.muted);
        let all = look::button(look, "settings-all", "Show all settings").on_press(|s: &mut H, _: &mut Tx| empty(s));
        row().key("settings-nothing").items_center().gap(space::M).child(words).child(all)
    });
    s.pages().looks_for(PAGE, &page.query.text);
    if has_list {
        return look::column(look, s.pages(), H::pages, PAGE, nothing, Some((list(s, &names, at), LIST)), parts);
    }
    // The way back to the list stands before the search, which is there in every section.
    let back = at.map(|at| {
        let to = format!("to-{}", part_key(at));
        let back = bits::pressable(look, BACK, "Back to all settings").h(look.row).pl(space::XS).pr(space::M);
        let back = back.gap(space::XS).child(bits::glyph(look, &bits::LEFT, size::SMALL_SIGN));
        back.child(bits::body(look, "Settings").nowrap()).on_press(move |s: &mut H, tx: &mut Tx| {
            let page = &mut s.projects_mut().settings;
            (page.at, page.tops) = (None, true);
            tx.focus_when_shown(to.clone(), false);
        })
    });
    let above = row().key("settings-above").w_full().items_center().gap(space::S).children(back).child(field(s));
    let names = (at.is_none() && sought.is_empty()).then(|| rows(s, &names, None).key("settings-names"));
    let above = col().key("settings-top").w_full().gap(space::L).child(above).children(names).children(nothing);
    look::column(look, s.pages(), H::pages, PAGE, Some(above), Some((el(), 0.0)), parts)
}

/// The names of the sections, each of which opens it. `at`: the one that is open beside them.
fn rows<H: ProjectsHost>(s: &H, names: &[(&'static str, &'static str)], at: Option<&str>) -> El {
    let look = s.look();
    let beside = s.pages().width(PAGE) >= WITH_LIST;
    let names = names.iter().map(|&(key, title)| {
        let is_open = at == Some(key);
        let says = if is_open { format!("{title}, open") } else { format!("Open {title}") };
        let color = if is_open || !beside { look.text } else { look.muted };
        let name = bits::pressable(look, format!("to-{}", part_key(key)), says).w_full();
        let name = name.h(if beside { look.row } else { look.row.max(HIGH) }).px(space::S);
        let name = if is_open { name.fill(look.selected) } else { name };
        let name = name.child(bits::body(look, title).color(color).truncate().grow(1.0));
        // Where it takes the place of the list, an arrow says so.
        let name = name.children((!beside).then(|| bits::glyph(look, &bits::RIGHT, size::SMALL_SIGN)));
        name.on_press(move |s: &mut H, tx: &mut Tx| open(s, key, tx))
    });
    col().w_full().gap(2.0).role("navigation").label("Sections of the settings").children(names)
}

/// The search and the names of the sections, beside the one that is open.
fn list<H: ProjectsHost>(s: &H, names: &[(&'static str, &'static str)], at: Option<&str>) -> El {
    col()
        .key("settings-list")
        .w(LIST)
        .h_full()
        .shrink_by(0.0)
        .pl(space::L)
        .pt(space::XL)
        .gap(space::M)
        .child(row().w_full().child(field(s)))
        .child(rows(s, names, at))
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
