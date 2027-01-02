//! The lists behind Home. Home itself shows what needs the user, what ended while they were away and what works now. Each
//! of the others is one line there, which opens it in Home's place, and "Home" above it or Escape leads back.

use std::collections::HashSet;

use look::{Mark, Part, size, space, text};
use rune::{El, Tx, col, row, spacer};
use types::tracker::{Content, TaskState};

use crate::steady::Steady;
use crate::{Places, ProjectsHost, asks, bits, home, task, timeline, work};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Tasks,
    Happened,
    Reports,
    Overview,
    Duels,
    Reminders,
    Bookmarks,
}

impl List {
    /// In the order of their lines on Home.
    pub const ALL: [List; 7] =
        [List::Tasks, List::Happened, List::Reports, List::Overview, List::Duels, List::Reminders, List::Bookmarks];

    /// The key of its content. Its line on Home has it with "to-" before it.
    pub fn key(self) -> &'static str {
        match self {
            List::Tasks => "tasks",
            List::Happened => "happened",
            List::Reports => "reports",
            List::Overview => "overview",
            List::Duels => "duels",
            List::Reminders => "reminders",
            List::Bookmarks => "bookmarks",
        }
    }

    /// The key of its page. Each has its own, so that one doesn't open where another was scrolled to.
    fn page(self) -> &'static str {
        match self {
            List::Tasks => "home-tasks",
            List::Happened => "home-happened",
            List::Reports => "home-reports",
            List::Overview => "home-overview",
            List::Duels => "home-duels",
            List::Reminders => "home-reminders",
            List::Bookmarks => "home-bookmarks",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            List::Tasks => "Tasks",
            List::Happened => "What happened",
            List::Reports => "Reports",
            List::Overview => "Overview",
            List::Duels => "Duels",
            List::Reminders => "Reminders",
            List::Bookmarks => "Bookmarks",
        }
    }

    fn line(self) -> String {
        format!("to-{}", self.key())
    }
}

#[derive(Default)]
pub struct Shelf {
    open: Option<List>,
    /// What was open when the user turned to Home, for the way back there.
    was: Option<List>,
    /// What works right now is listed on Home, and not only counted.
    pub works: bool,
    /// Everything that went wrong is listed there, and not only the first ones.
    pub wrong: bool,
    /// The reports that are shown whole, by their records.
    pub reports: HashSet<String>,
}

impl Shelf {
    /// `leaves`: Home was open until now. On the way from one other page to the next, what was open there stays known.
    pub fn turns_to_front(&mut self, leaves: bool) {
        let open = self.open.take();
        if open.is_some() {
            host::trace::did("list closes, for the front of home");
        }
        if leaves {
            self.was = open;
        }
    }

    pub fn comes_back(&mut self) {
        self.open = self.open.or(self.was.take());
        if let Some(list) = self.open {
            host::trace::did(&format!("list {} is open again", list.key()));
        }
    }
}

const BACK: &str = "home-back";

pub fn is_open<H: ProjectsHost>(s: &H) -> bool {
    s.projects().shelf.open.is_some()
}

pub fn open<H: ProjectsHost>(s: &mut H, list: List, tx: &mut Tx) {
    host::trace::did(&format!("list {} opens", list.key()));
    let state = s.projects_mut();
    state.shelf.open = Some(list);
    // Nobody was at the rows of the page that comes.
    state.steady = Steady::default();
    // The line went, and with it what had the keyboard.
    tx.focus_when_shown(BACK, false);
}

pub fn close<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    let state = s.projects_mut();
    state.steady = Steady::default();
    if let Some(list) = state.shelf.open.take() {
        host::trace::did(&format!("list {} closes", list.key()));
        tx.focus_when_shown(list.line(), false);
    }
}

/// Opens a list for a scene or a test.
pub fn show<H: ProjectsHost>(s: &mut H, list: List) {
    s.projects_mut().shelf.open = Some(list);
}

/// Shows all of the report with this record.
pub fn unfold<H: ProjectsHost>(s: &mut H, report: String) {
    s.projects_mut().shelf.reports.insert(report);
}

/// What the line of each list says beside its name.
#[derive(Default)]
struct Counts {
    tasks: bool,
    /// Tasks that nobody started.
    next: usize,
    happened: bool,
    reports: bool,
    /// How many of them say that they need something from the user.
    asking: usize,
    duels: usize,
    reminders: bool,
    /// Reminders whose time has come.
    due: usize,
    bookmarks: bool,
}

fn counts<H: ProjectsHost>(s: &H) -> Counts {
    let mut counts = Counts::default();
    let parts = types::blind::parts(&s.store().records);
    work::did("records");
    for record in s.store().records.iter() {
        match &record.content {
            Content::Task(task) if !parts.contains_key(&*record.id) && !home::is_removed(s, record) => {
                counts.next += usize::from(task.state == TaskState::Next);
            }
            Content::Event(_) => counts.happened = true,
            Content::Duel(duel) => counts.duels += usize::from(types::blind::is_open(record, duel)),
            Content::Reminder(reminder) if !reminder.done => {
                counts.reminders = true;
                counts.due += usize::from(reminder.at <= s.now());
            }
            Content::Bookmark(_) => counts.bookmarks = true,
            _ => {}
        }
    }
    counts.asking = home::asking_reports(s);
    counts.reports = !home::newest_reports(s).is_empty() || !asks::can_report(s).is_empty();
    counts.tasks = task::can_add(s) || !home::listed(s).is_empty() || asks::without_record(s).is_some();
    counts
}

impl Counts {
    /// Whether `list` has anything to show. The overview and the duels are drawn by others, who know that.
    fn has(&self, list: List) -> bool {
        match list {
            List::Tasks => self.tasks,
            List::Happened => self.happened,
            List::Reports => self.reports,
            List::Overview | List::Duels => false,
            List::Reminders => self.reminders,
            List::Bookmarks => self.bookmarks,
        }
    }

    /// What stands at the end of its line: only what asks for something or goes on. How much there is in a list, the list
    /// shows.
    fn says(&self, list: List) -> Option<(Mark, String)> {
        let quiet = |count: usize, words: String| (count > 0).then_some((Mark::Quiet, words));
        match list {
            List::Tasks => quiet(self.next, format!("{} not started", self.next)),
            List::Duels => quiet(self.duels, format!("{} open", self.duels)),
            List::Reminders if self.due > 0 => Some((Mark::Waits, format!("{} due", self.due))),
            List::Reports if self.asking > 0 => {
                let needs = if self.asking == 1 { "needs" } else { "need" };
                Some((Mark::Waits, format!("{} {needs} something from you", self.asking)))
            }
            List::Happened | List::Reports | List::Overview | List::Reminders | List::Bookmarks => None,
        }
    }
}

/// The lists that the palette offers. Whether they have something isn't looked up there, because that goes through all
/// records. The others are drawn by other parts, which may have nothing to draw.
pub const OFFERED: [List; 5] = [List::Tasks, List::Happened, List::Reports, List::Reminders, List::Bookmarks];

/// The lines on Home that open the lists.
pub fn lines<H: ProjectsHost>(s: &H, places: &Places) -> Option<El> {
    let look = s.look();
    let counts = counts(s);
    let has = |list: &List| match list {
        List::Overview => places.overview.is_some(),
        List::Duels => places.duels.is_some(),
        list => counts.has(*list),
    };
    let lines: Vec<El> = List::ALL
        .into_iter()
        .filter(has)
        .map(|list| {
            let says = counts.says(list);
            let label = [Some(list.title().to_owned()), says.as_ref().map(|(_, words)| words.clone())];
            bits::pressable(look, list.line(), label.into_iter().flatten().collect::<Vec<_>>().join(", "))
                .w_full()
                .h(look.row)
                .gap(space::S)
                .px(space::S)
                .child(bits::body(look, list.title()).truncate())
                .child(spacer())
                .children(says.map(|(mark, words)| look::mark(look, mark, &words)))
                .child(bits::glyph(look, &bits::RIGHT, size::ARROW))
                .on_press(move |s: &mut H, tx: &mut Tx| open(s, list, tx))
        })
        .collect();
    (!lines.is_empty()).then(|| col().key("lists").role("group").label("More").w_full().children(lines))
}

/// The page of the list that is open. `None`: Home itself is.
pub fn view<H: ProjectsHost>(s: &H, places: &mut Places) -> Option<El> {
    let look = s.look();
    let list = s.projects().shelf.open?;
    let none = || bits::note(look, "None now.");
    // Whoever looks for those of a project that can have none finds out why.
    let without =
        || asks::without_record(s).map(|words| row().px(space::S).child(bits::note(look, words).wrap().shrink()));
    let button = |key: &str, words: &str| look::button(look, key, words);
    let (content, action) = match list {
        List::Tasks => {
            let add = task::can_add(s).then(|| button("new-task", "New task").on_press(task::add::<H>));
            (col().w_full().gap(space::S).child(home::tasks(s).unwrap_or_else(none)).children(without()), add)
        }
        List::Happened => (timeline::view(s).unwrap_or_else(none), None),
        List::Reports => {
            (col().w_full().gap(space::S).child(home::reports(s).unwrap_or_else(none)).children(without()), None)
        }
        List::Overview => match places.overview.take() {
            Some(overview) => (overview, places.overview_action.take()),
            None => (none(), None),
        },
        List::Duels => (places.duels.take().unwrap_or_else(none), None),
        List::Reminders => (home::reminders(s).unwrap_or_else(none), None),
        List::Bookmarks => (home::bookmarks(s).unwrap_or_else(none), None),
    };
    let back = bits::pressable(look, BACK, "Back to Home (Escape)")
        .help("Back to Home (Escape)")
        .self_start()
        .h(bits::low(look, size::LOW))
        .gap(space::XS)
        .pl(space::XS)
        .pr(space::S)
        .child(bits::glyph(look, &bits::LEFT, size::ARROW))
        .child(rune::text("Home").font(text::SMALL).color(look.muted))
        .on_press(|s: &mut H, tx: &mut Tx| close(s, tx));
    let title = row().w_full().min_h(look.row).items_center().gap(space::S).px(space::S);
    let title = title.child(bits::title(look, list.title())).child(spacer()).children(action);
    let content = col().gap(space::S).child(col().w_full().gap(space::XS).child(back).child(title)).child(content);
    // The button beside the name keeps its place under the pointer, as the rows do.
    let content = if list == List::Tasks { crate::steady::watch::<H>(content) } else { content };
    let part = Part { key: list.key().to_owned(), about: 600.0, content };
    Some(look::column(look, s.pages(), H::pages, list.page(), None, None, vec![part]))
}
