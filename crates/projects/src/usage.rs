//! What the agents use up: the limits of each subscription with its banked resets, and the tokens and the money, for each
//! project, thread, task and model.

use std::collections::HashMap;

use host::Place;
use look::{Look, corner, motion, size, space, text};
use rune::{Align, Color, El, LocalTime, TextEdit, Tx, col, el, row, spacer};
use types::tracker::Content;
use types::{BankedReset, Command, Limit, Plan, Refusal, Spent, Ticket, Time, Tokens, Update, UsageOf};

use crate::bits::{self, DAY};
use crate::doing::home_of;
use crate::{ProjectsHost, settings, work};

/// The most threads of one project that are asked about. The latest count.
const THREADS: usize = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
    Day,
    #[default]
    Week,
    Month,
    Quarter,
}

const PERIODS: [(Period, &str, Time); 4] = [
    (Period::Day, "Day", DAY),
    (Period::Week, "Week", 7 * DAY),
    (Period::Month, "Month", 30 * DAY),
    (Period::Quarter, "Three months", 91 * DAY),
];

#[derive(Default)]
pub struct State {
    period: Period,
    /// By [`name_of`]. `None` is on its way.
    told: HashMap<String, Option<Result<Vec<Spent>, String>>>,
    asked: HashMap<Ticket, String>,
    /// The project whose threads are shown.
    open: Option<String>,
    /// The provider that a banked reset is entered for, and its date.
    entering: Option<(String, TextEdit)>,
    wrong_date: bool,
    limits: Limits,
}

/// How the limits are kept current without anybody asking.
#[derive(Default)]
struct Limits {
    /// When to ask next. `None` before the harness was heard, and when it can't tell them.
    next: Option<Time>,
    asked: Option<Ticket>,
    /// When they were read last.
    told: Option<Time>,
    /// Something came for the last question. A refusal after that is about the rest.
    answered: bool,
    /// Why some of them couldn't be read, while the others are new.
    missing: Option<String>,
    /// Why none could be read since.
    refused: Option<String>,
}

/// How often the limits are read again while the window is in use.
const AGAIN: Time = 5 * bits::MINUTE;

impl State {
    /// Whether this part shows itself what comes back for `ticket`.
    pub fn asked_for(&self, ticket: Ticket) -> bool {
        self.asked.contains_key(&ticket) || self.limits.asked == Some(ticket)
    }

    #[cfg(test)]
    pub fn open_threads(&mut self, home: &str) {
        self.open = Some(home.to_owned());
    }

    #[cfg(test)]
    pub fn write_date(&mut self, date: &str) {
        self.entering.as_mut().expect("a reset is entered").1 = TextEdit::new(date);
    }

    #[cfg(test)]
    pub(crate) fn date(&self) -> Option<&str> {
        self.entering.as_ref().map(|(_, date)| &*date.text)
    }

    /// The questions that weren't answered yet.
    pub fn waiting(&self) -> Vec<Ticket> {
        self.asked.keys().copied().collect()
    }
}

fn name_of(of: &UsageOf) -> String {
    match of {
        UsageOf::All => "all".to_owned(),
        UsageOf::Project(id) => format!("project {id}"),
        UsageOf::Session(id) => format!("session {id}"),
    }
}

/// Asks for everything that the page shows.
pub fn ask<H: ProjectsHost>(s: &mut H) {
    let usage = &mut s.projects_mut().usage;
    usage.told.clear();
    usage.asked.clear();
    let projects = &s.store().projects;
    let ids = projects.order().iter().filter_map(|home| projects.at(home)).map(|project| project.id.clone());
    let all: Vec<UsageOf> = std::iter::once(UsageOf::All).chain(ids.map(UsageOf::Project)).collect();
    ask_limits(s);
    all.into_iter().for_each(|of| ask_for(s, of));
    if let Some(home) = s.projects().usage.open.clone() {
        ask_threads(s, &home);
    }
}

fn ask_limits<H: ProjectsHost>(s: &mut H) {
    let next = Some(s.now() + AGAIN);
    let asked = Some(s.send(Command::Limits));
    // What was refused before stays true until an answer comes.
    let limits = &mut s.projects_mut().usage.limits;
    (limits.next, limits.asked, limits.answered) = (next, asked, false);
}

/// Reads the limits again after a while, as long as the user is at the window.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    let Some(next) = s.projects().usage.limits.next.filter(|_| s.focused() && !settings::rests(s)) else { return };
    if s.now() >= next {
        ask_limits(s);
    }
    let left = s.projects().usage.limits.next.map_or(AGAIN, |next| next - s.now());
    tx.wake_after(std::time::Duration::from_millis(left.max(1_000) as u64));
}

fn ask_for<H: ProjectsHost>(s: &mut H, of: UsageOf) {
    let (to, name) = (s.now(), name_of(&of));
    let long = length(s.projects().usage.period);
    s.projects_mut().usage.told.insert(name.clone(), None);
    let ticket = s.send(Command::Usage { of, from: to - long, to });
    s.projects_mut().usage.asked.insert(ticket, name);
}

fn length(period: Period) -> Time {
    PERIODS.iter().find(|(known, ..)| *known == period).expect("every period is listed").2
}

/// The conversations and threads of a project that were active in the period, the latest first, and how many more there
/// are than are asked about.
fn sessions<H: ProjectsHost>(s: &H, home: &str) -> (Vec<String>, usize) {
    let from = s.now() - length(s.projects().usage.period);
    let ours = |info: &&types::Session| home_of(s, &info.id) == Some(home);
    let recent = |info: &&types::Session| info.active() >= from || s.store().works(&info.id);
    let mut found: Vec<_> = s.store().sessions().filter(ours).filter(recent).collect();
    found.sort_by_key(|info| (std::cmp::Reverse(info.active()), info.id.clone()));
    let left = found.len().saturating_sub(THREADS);
    (found.into_iter().take(THREADS).map(|info| info.id.clone()).collect(), left)
}

fn ask_threads<H: ProjectsHost>(s: &mut H, home: &str) {
    for id in sessions(s, home).0 {
        ask_for(s, UsageOf::Session(id));
    }
}

pub fn hear<H: ProjectsHost>(s: &mut H, update: &Update) {
    let now = s.now();
    let usage = &mut s.projects_mut().usage;
    match update {
        // At the start, and when the harness is back.
        Update::Connected => usage.limits.next = Some(0),
        Update::Refused { ticket, why } if usage.limits.asked == Some(*ticket) => {
            let limits = &mut usage.limits;
            let why_not = if limits.answered { &mut limits.missing } else { &mut limits.refused };
            *why_not = Some(why.words().to_owned());
            if let Refusal::NotSupported(_) = why {
                usage.limits.next = None;
            }
        }
        Update::Limits(_) => {
            let limits = &mut usage.limits;
            (limits.told, limits.answered) = (Some(now), true);
            (limits.missing, limits.refused) = (None, None);
        }
        Update::Usage { ticket, spent } => {
            if let Some(name) = usage.asked.remove(ticket) {
                usage.told.insert(name, Some(Ok(spent.clone())));
            }
        }
        Update::Refused { ticket, why } => {
            if let Some(name) = usage.asked.remove(ticket) {
                usage.told.insert(name, Some(Err(why.words().to_owned())));
            }
        }
        _ => {}
    }
}

/// From when the limits are, when they may have changed since: they couldn't be read again, or weren't for a while.
fn old<H: ProjectsHost>(s: &H) -> Option<String> {
    let limits = &s.projects().usage.limits;
    let late = limits.told.is_some_and(|told| s.now() - told > 2 * AGAIN);
    let from = || limits.told.map_or("an unknown time".to_owned(), |told| bits::when(s.now(), told));
    (late || limits.refused.is_some()).then(from)
}

fn percent(limit: &Limit) -> Option<f64> {
    if limit.used_up { Some(100.0) } else { limit.percent.map(|percent| percent.clamp(0.0, 100.0)) }
}

fn color(look: &Look, percent: f64) -> Color {
    match percent {
        ..75.0 => look.accent,
        75.0..95.0 => look.waits,
        _ => look.failed,
    }
}

fn bar(look: &Look, percent: Option<f64>, height: f32) -> El {
    let part = percent.unwrap_or(0.0) as f32 / 100.0;
    let filled = el().h_full().w_frac(part).fill(color(look, percent.unwrap_or(0.0))).radius(height / 2.0);
    row().w_full().h(height).radius(height / 2.0).fill(look.selected).child(filled.motion(motion::GROW))
}

/// The limit that is closest to running out, for the panel at the bottom left. `None` until the harness told of any.
pub fn closest<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let plans = s.store().plans.as_ref()?;
    let known = plans.iter().filter_map(|plan| plan.closest().map(|limit| (plan, limit)));
    let closest = known.max_by(|(_, a), (_, b)| percent(a).unwrap_or(0.0).total_cmp(&percent(b).unwrap_or(0.0)));
    let (words, value) = match closest {
        Some((plan, limit)) => (format!("{}, {}", plan.name, limit.name), percent(limit)),
        None if plans.is_empty() => return None,
        None => ("Limits".to_owned(), None),
    };
    let said = value.map_or("unknown".to_owned(), |value| format!("{value:.0}% used"));
    let said = old(s).map_or(said.clone(), |from| format!("{said}, from {from}"));
    let line = row()
        .w_full()
        .gap(space::S)
        .child(bits::note(look, words.clone()).truncate().grow(1.0).min_w(0.0))
        .child(bits::note(look, said.clone()).nowrap());
    let view = bits::pressable(look, "closest-limit", format!("{words}: {said}. Open the usage page"))
        .w_full()
        .child(col().w_full().gap(space::XS).child(line).child(bar(look, value, 4.0)))
        .on_press(|s: &mut H, tx: &mut Tx| s.go(Place::Usage, tx));
    Some(view)
}

pub fn view<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let state = &s.projects().usage;
    let limits = match &s.store().plans {
        None => {
            let why = state.limits.refused.as_ref().map(|why| format!("Unknown: {why}"));
            vec![bits::note(look, why.unwrap_or_else(|| "The limits aren't known yet.".into())).wrap()]
        }
        Some(plans) if plans.is_empty() => vec![bits::note(look, "No subscription is known.")],
        Some(plans) => plans.iter().map(|plan| view_plan(s, plan)).collect(),
    };
    let old = old(s).filter(|_| s.store().plans.is_some()).map(|from| {
        let why = state.limits.refused.as_ref().map(|why| format!(" They couldn't be read again: {why}"));
        format!("The limits are from {from}.{}", why.unwrap_or_default())
    });
    let missing = state.limits.missing.as_ref().map(|why| format!("Not all limits could be read: {why}"));
    let notes = [old, missing].into_iter().flatten();
    let notes = notes.map(|words| rune::text(words).font(text::SMALL).color(look.waits).wrap().role("alert"));
    let limits = col().w_full().gap(space::S).child(bits::title(look, "Limits")).children(notes).children(limits);
    let periods: Vec<(Period, &str)> = PERIODS.iter().map(|(period, words, _)| (*period, *words)).collect();
    let period = bits::choice(look, "period", &periods, state.period, |s: &mut H, period, _| {
        s.projects_mut().usage.period = period;
        ask(s);
    });
    let head = row().w_full().flex_wrap().items_center().justify_between().gap(space::S);
    let head = head.child(bits::title(look, "Tokens and cost")).child(period.max_w_full());
    let all =
        col().w_full().gap(space::XS).child(bits::note(look, "By model")).child(by_model(s, &name_of(&UsageOf::All)));
    let projects = &s.store().projects;
    let by_project = projects.order().iter().filter_map(|home| projects.at(home).map(|project| (home, project)));
    let by_project = by_project.map(|(home, project)| {
        let open = state.open.as_ref() == Some(home);
        let told = state.told.get(&name_of(&UsageOf::Project(project.id.clone())));
        let folder = home.clone();
        let head = amount(s, format!("usage-{home}"), &project.name, told, 0.0)
            .expanded(open)
            .child(bits::glyph(look, if open { &bits::DOWN } else { &bits::RIGHT }, size::ARROW))
            .on_press(move |s: &mut H, _: &mut Tx| {
                s.projects_mut().usage.open = (!open).then(|| folder.clone());
                if !open {
                    ask_threads(s, &folder);
                }
            });
        let inside = open.then(|| threads(s, home));
        let inside = col().w_full().clip_soft(0.0).animated_height_auto(open, motion::FOLD).children(inside);
        col().key(format!("usage-of-{home}")).w_full().child(head).child(inside)
    });
    let by_project =
        col().w_full().child(bits::note(look, "By project. Open one for its threads and tasks")).children(by_project);
    let about = "With a subscription, the cost is what the same work would have cost through the API. What a model used to \
                 write the overview on Home isn't counted, because OpenCode doesn't tell it.";
    let spent =
        col().w_full().gap(space::M).child(head).child(all).child(by_project).child(bits::note(look, about).wrap());
    let part = |key: &str, about, content| look::Part { key: key.to_owned(), about, content };
    let parts = vec![part("limits", 400.0, limits), part("spent", 500.0, spent)];
    look::page(look, s.pages(), H::pages, "usage", None, None, parts)
}

fn view_plan<H: ProjectsHost>(s: &H, plan: &Plan) -> El {
    let look = s.look();
    let limits = plan.limits.iter().map(|limit| {
        let value = percent(limit);
        let left = value.map_or("unknown".to_owned(), |value| format!("{:.0}% left", 100.0 - value));
        let renews =
            limit.renews.map_or("renews: unknown".to_owned(), |at| format!("renews {}", bits::when(s.now(), at)));
        let name = bits::body(look, limit.name.clone()).truncate().w(170.0).shrink_by(0.0);
        row()
            .w_full()
            .h(bits::low(look, size::LOW))
            .items_center()
            .gap(space::M)
            .child(name)
            .child(el().grow(1.0).child(bar(look, value, 6.0)))
            .child(bits::body(look, left).nowrap().w(82.0).shrink_by(0.0))
            .child(bits::note(look, renews).nowrap().w(152.0).shrink_by(0.0))
    });
    let none = plan.limits.is_empty().then(|| bits::note(look, "The provider doesn't tell its limits."));
    let ours = plan.resets.is_none();
    let entered = s.settings().resets.get(&plan.provider);
    let resets = plan.resets.as_ref().or(entered).map(Vec::as_slice).unwrap_or_default();
    // One that expired is lost, and counts no more.
    let resets: Vec<&BankedReset> = resets.iter().filter(|reset| reset.until > s.now()).collect();
    let words = match (resets.len(), ours) {
        (0, true) => "Banked resets: the provider doesn't tell. Enter yours, if you have any.".to_owned(),
        (0, false) => "No banked resets".to_owned(),
        (n, _) => format!("{}:", bits::count(n, "banked reset, lost on", "banked resets, lost on")),
    };
    let dates = resets.into_iter().enumerate().map(|(at, reset)| {
        let date = rune::text(bits::date(reset.until)).font(text::SMALL).color(look.text).nowrap();
        let chip = row()
            .h(bits::low(look, size::LOW))
            .items_center()
            .gap(space::XS)
            .px(space::S)
            .radius(corner::ROW)
            .fill(look.selected);
        let (provider, gone) = (plan.provider.clone(), reset.clone());
        let remove = ours.then(|| {
            look::icon_button(look, &format!("drop-reset-{}-{at}", plan.provider), "Remove", &bits::CLOSE)
                .size(bits::low(look, 22.0), bits::low(look, 22.0))
                .on_press(move |s: &mut H, _: &mut Tx| {
                    let mut settings = s.settings().clone();
                    if let Some(resets) = settings.resets.get_mut(&provider)
                        && let Some(at) = resets.iter().position(|reset| *reset == gone)
                    {
                        resets.remove(at);
                    }
                    s.change_settings(settings);
                })
        });
        chip.child(date).children(remove)
    });
    let state = &s.projects().usage;
    let field = state.entering.as_ref().filter(|(provider, _)| *provider == plan.provider).map(|(_, date)| {
        let wrong = state.wrong_date.then(|| {
            rune::text("Write the last day as 2027-01-31.").font(text::SMALL).color(look.failed).role("alert")
        });
        let edits = plan.provider.clone();
        let field = rune::text_input(date, text::SMALL)
            .key("reset-date")
            .label("The last day of the reset, such as 2027-01-31")
            .placeholder("2027-01-31", look.muted)
            .color(look.text)
            .caret(look.text, look.accent)
            .w(128.0)
            .h(bits::low(look, size::LOW))
            .align_y(Align::Center)
            .px(space::S)
            .radius(corner::ROW)
            .fill(look.sunken)
            .border(size::LINE, look.line)
            .on_edit_opt(move |s: &mut H| {
                // A letter can be on its way while the field goes.
                let usage = &mut s.projects_mut().usage;
                usage.wrong_date = false;
                usage.entering.as_mut().filter(|(provider, _)| *provider == edits).map(|(_, date)| date)
            })
            .on_submit(|s: &mut H, _: &mut Tx| enter(s));
        let save = look::button(look, "save-reset", "Save")
            .h(bits::low(look, size::LOW))
            .fill(look.selected)
            .on_press(|s: &mut H, _: &mut Tx| enter(s));
        row().items_center().gap(space::S).child(field).child(save).children(wrong)
    });
    let provider = plan.provider.clone();
    let add = (ours && field.is_none()).then(|| {
        look::button(look, &format!("add-reset-{provider}"), "Enter a banked reset")
            .h(bits::low(look, size::LOW))
            .fill(look.selected)
            .on_press(move |s: &mut H, tx: &mut Tx| {
                s.projects_mut().usage.entering = Some((provider.clone(), TextEdit::new("")));
                s.projects_mut().usage.wrong_date = false;
                tx.focus_when_shown("reset-date", true);
            })
    });
    let banked = row()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(space::S)
        .child(bits::note(look, words))
        .children(dates)
        .children(field)
        .children(add);
    col()
        .key(format!("plan-{}", plan.provider))
        .w_full()
        .padding(space::M)
        .gap(space::XS)
        .radius(corner::ROW)
        .fill(look.raised)
        .child(rune::text(plan.name.clone()).font(text::NAME).color(look.text))
        .children(none)
        .children(limits)
        .child(banked)
}

fn enter<H: ProjectsHost>(s: &mut H) {
    let Some((provider, date)) = &s.projects().usage.entering else { return };
    let Some(until) = end_of(date.text.trim()).filter(|until| *until > s.now()) else {
        s.projects_mut().usage.wrong_date = true;
        return;
    };
    let mut settings = s.settings().clone();
    let resets = settings.resets.entry(provider.clone()).or_default();
    resets.push(BankedReset::new(until));
    resets.sort_by_key(|reset| reset.until);
    s.projects_mut().usage.entering = None;
    s.change_settings(settings);
}

/// The last minute of a day such as "2027-01-31" on the user's clock.
fn end_of(date: &str) -> Option<Time> {
    let mut parts = date.split('-').map(|part| part.parse::<i64>().ok());
    let (Some(Some(year)), Some(Some(month)), Some(Some(day)), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if !(1970..3000).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days since 1970, counted in years that begin in March, so that the leap day is the last.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468;
    let end = (days + 1) * DAY - bits::MINUTE;
    let end = end - i64::from(LocalTime::at(end).offset) * 1000;
    let read = LocalTime::at(end);
    // The 31st of a month with 30 days would be the next month's first.
    (i64::from(read.day) == day && i64::from(read.month) == month).then_some(end)
}

// Tokens and money

#[derive(Clone, Copy, Default)]
struct Total {
    tokens: u64,
    /// Through an API key.
    paid: f64,
    /// What a subscription covered.
    covered: f64,
    /// Something in it has no known price.
    unpriced: bool,
}

fn tokens(tokens: &Tokens) -> u64 {
    tokens.input + tokens.output + tokens.reasoning + tokens.cache_read + tokens.cache_write
}

impl Total {
    fn of<'a>(spent: impl IntoIterator<Item = &'a Spent>) -> Total {
        let mut total = Total::default();
        for spent in spent {
            total.tokens += tokens(&spent.tokens);
            match (spent.cost, spent.subscription) {
                (Some(cost), true) => total.covered += cost,
                (Some(cost), false) => total.paid += cost,
                (None, _) => total.unpriced = true,
            }
        }
        total
    }

    fn money(&self) -> String {
        let covered = (self.covered > 0.0).then(|| format!("${:.2} covered", self.covered));
        let paid = (self.paid > 0.0).then(|| format!("${:.2} paid", self.paid));
        let priced = paid.is_some() || covered.is_some();
        let unpriced = self.unpriced.then(|| if priced { "some of unknown cost" } else { "unknown cost" }.to_owned());
        let said: Vec<String> = [paid, covered, unpriced].into_iter().flatten().collect();
        if said.is_empty() { "$0".to_owned() } else { said.join(", ") }
    }
}

/// "3.9 M" for 3,900,000.
fn short(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{:.0} k", n as f64 / 1e3),
        _ => format!("{:.1} M", n as f64 / 1e6),
    }
}

type Told<'a> = Option<&'a Option<Result<Vec<Spent>, String>>>;

/// A row with a name, and what it used.
fn amount<H: ProjectsHost>(s: &H, key: String, name: &str, told: Told, inset: f32) -> El {
    let look = s.look();
    let (tokens, money) = match told {
        Some(Some(Ok(spent))) => {
            let total = Total::of(spent);
            (format!("{} tokens", short(total.tokens)), total.money())
        }
        Some(Some(Err(_))) => ("unknown".to_owned(), String::new()),
        Some(None) => ("…".to_owned(), String::new()),
        None => (String::new(), String::new()),
    };
    bits::pressable(look, key, format!("{name}: {tokens}, {money}"))
        .w_full()
        .h(look.row)
        .gap(space::M)
        .pl(space::S + inset)
        .pr(space::S)
        .child(bits::body(look, name).truncate().grow(1.0).min_w(0.0))
        .child(bits::note(look, tokens).nowrap())
        .child(bits::body(look, money).nowrap())
}

/// Without a provider it is no model, but the use of a duel that runs ([`types::blind::RUNS`]).
fn named(model: &types::ModelChoice) -> String {
    if model.provider.is_empty() { model.id.clone() } else { format!("{}/{}", model.provider, model.id) }
}

fn by_model<H: ProjectsHost>(s: &H, name: &str) -> El {
    let look = s.look();
    let list = match s.projects().usage.told.get(name) {
        Some(Some(Ok(spent))) if spent.is_empty() => return bits::note(look, "Nothing was used."),
        Some(Some(Ok(spent))) => spent.clone(),
        Some(Some(Err(why))) => return bits::note(look, format!("Unknown: {why}")).wrap(),
        Some(None) | None => return bits::note(look, "Asking."),
    };
    let most = list.iter().map(|spent| tokens(&spent.tokens)).max().unwrap_or(1).max(1);
    let mut list = list;
    list.sort_by_key(|spent| std::cmp::Reverse(tokens(&spent.tokens)));
    let rows = list.iter().map(|spent| {
        let total = Total::of([spent]);
        let share = total.tokens as f32 / most as f32;
        let t = &spent.tokens;
        let parts = format!(
            "{} read, {} from the cache, {} written",
            short(t.input),
            short(t.cache_read + t.cache_write),
            short(t.output + t.reasoning)
        );
        let bar = el().h(6.0).w_frac(share.max(0.004)).radius(3.0).fill(look.accent);
        row()
            .w_full()
            .h(look.row)
            .items_center()
            .gap(space::M)
            .px(space::S)
            .child(bits::body(look, named(&spent.model)).truncate().w(216.0).shrink_by(0.0))
            .child(row().grow(1.0).items_center().child(bar))
            .child(bits::note(look, format!("{} tokens", short(total.tokens))).nowrap().help(parts))
            .child(bits::body(look, total.money()).nowrap())
    });
    let sum = Total::of(&list);
    let sum = row()
        .w_full()
        .px(space::S)
        .child(rune::text("Together").font(text::NAME).color(look.text))
        .child(spacer())
        .child(rune::text(format!("{} tokens, {}", short(sum.tokens), sum.money())).font(text::NAME).color(look.text));
    col().w_full().children(rows).child(sum)
}

/// The conversations and threads of a project, those that used the most first. A task goes by its goal.
fn threads<H: ProjectsHost>(s: &H, home: &str) -> El {
    let look = s.look();
    let told = &s.projects().usage.told;
    let mut rows: Vec<(u64, String, Told)> = Vec::new();
    let (sessions, left) = sessions(s, home);
    for id in sessions {
        let told = told.get(&name_of(&UsageOf::Session(id.clone())));
        let used = match told {
            Some(Some(Ok(spent))) => Total::of(spent).tokens,
            _ => 0,
        };
        rows.push((used, id, told));
    }
    rows.sort_by_key(|(used, ..)| std::cmp::Reverse(*used));
    let none = rows.is_empty().then(|| row().px(space::XL).child(bits::note(look, "Nothing ran in this time.")));
    work::did("records");
    let tasks = s.store().records.iter().filter_map(|record| match &record.content {
        Content::Task(task) => Some((task.session.as_deref()?, task.goal.as_str())),
        _ => None,
    });
    let tasks: HashMap<&str, &str> = tasks.collect();
    let more = (left > 0).then(|| {
        let words = format!("{left} more threads ran in this time. They count in the sum of the project.");
        row().px(space::XL).py(space::XS).child(bits::note(look, words))
    });
    let rows = rows.into_iter().map(|(_, id, told)| {
        let task = tasks.get(id.as_str());
        let name = task.map_or_else(|| format!("#{}", s.name(&id)), |goal| format!("Task: {goal}"));
        let place = Place::Session(id.clone());
        amount(s, format!("usage-session-{id}"), &name, told, space::L)
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(place.clone(), tx))
    });
    col().w_full().children(none).children(rows).children(more)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_the_end_of_that_day_on_the_users_clock() {
        for (date, wanted) in
            [("2027-01-31", (2027, 1, 31)), ("2028-02-29", (2028, 2, 29)), ("2027-12-1", (2027, 12, 1))]
        {
            let at = LocalTime::at(end_of(date).unwrap());
            assert_eq!((at.year, at.month, at.day, at.hour, at.minute), (wanted.0, wanted.1, wanted.2, 23, 59));
        }
        for wrong in ["", "2027-02-29", "2027-04-31", "2027-13-01", "31.01.2027", "2027-01", "2027-01-31-1"] {
            assert_eq!(end_of(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn what_is_paid_and_what_a_subscription_covers_stay_apart() {
        let spent = |cost, subscription| Spent { cost, subscription, ..Spent::default() };
        let all = [spent(Some(1.5), false), spent(Some(20.0), true), spent(None, false)];
        assert_eq!(Total::of(&all).money(), "$1.50 paid, $20.00 covered, some of unknown cost");
        assert_eq!(short(999), "999");
        assert_eq!((short(410_000), short(3_900_000)), ("410 k".into(), "3.9 M".into()));
    }
}
