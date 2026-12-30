//! What the agents use up: the limits of each subscription, the banked resets that it tells, and the tokens and the money, for
//! each project, thread, task and model.

use std::collections::HashMap;

use host::Place;
use look::{Look, corner, motion, size, space, text};
use rune::{Color, El, Tx, col, el, row, spacer};
use types::tracker::Content;
use types::{BankedReset, Command, Limit, Pace, Plan, Refusal, Spent, Ticket, Time, Tokens, Update, UsageOf};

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

/// How much was used. `gone` is how much of the limit's time has gone, from 0 to 1, for a thin mark: as long as the bar ends
/// before it, the limit lasts.
fn bar(look: &Look, percent: Option<f64>, gone: Option<f64>, height: f32) -> El {
    let part = percent.unwrap_or(0.0) as f32 / 100.0;
    let filled = el().h_full().w_frac(part).fill(color(look, percent.unwrap_or(0.0))).radius(height / 2.0);
    let mark = gone.map(|gone| {
        let line = el().w(2.0).h_full().shrink_by(0.0).radius(1.0).fill(look.text);
        let before = el().w_frac(gone as f32);
        row().pin(Some(0.0), Some(-MARK), Some(0.0), Some(-MARK)).child(before).child(line)
    });
    let track = row().w_full().h(height).radius(height / 2.0).fill(look.selected).child(filled.motion(motion::GROW));
    el().w_full().h(height).child(track).children(mark)
}

/// How far the mark stands out of the bar, above and below.
const MARK: f32 = 3.0;

/// The number that stands beside a bar. One that isn't used up yet never says so.
fn used(limit: &Limit) -> Option<String> {
    let most = if limit.used_up { 100.0 } else { 99.0 };
    percent(limit).map(|percent| format!("{:.0}%", percent.round().min(most)))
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
    let said = closest.and_then(|(_, limit)| used(limit)).map_or("unknown".to_owned(), |used| format!("{used} used"));
    let said = old(s).map_or(said.clone(), |from| format!("{said}, from {from}"));
    let line = row()
        .w_full()
        .gap(space::S)
        .child(bits::note(look, words.clone()).truncate().grow(1.0).min_w(0.0))
        .child(bits::note(look, said.clone()).nowrap());
    let view = bits::pressable(look, "closest-limit", format!("{words}: {said}. Open the usage page"))
        .w_full()
        .child(col().w_full().gap(space::XS).child(line).child(bar(look, value, None, 4.0)))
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
    let period = bits::choice(look, ("period", "Period"), &periods, state.period, |s: &mut H, period, _| {
        s.projects_mut().usage.period = period;
        ask(s);
    });
    let head = row().w_full().flex_wrap().items_center().gap(space::S);
    let head = head.child(bits::title(look, "Tokens and cost")).child(spacer()).child(period.min_w(0.0).shrink());
    let all =
        col().w_full().gap(space::XS).child(bits::note(look, "By model")).child(by_model(s, &name_of(&UsageOf::All)));
    let projects = &s.store().projects;
    let by_project = projects.order().iter().filter_map(|home| projects.at(home).map(|project| (home, project)));
    let by_project = by_project.map(|(home, project)| {
        let open = state.open.as_ref() == Some(home);
        let told = state.told.get(&name_of(&UsageOf::Project(project.id.clone())));
        let folder = home.clone();
        let head = amount(s, format!("usage-{home}"), projects.name(home), told, 0.0)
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

/// What a plan's pace comes to, in one sentence, when that can be said honestly. `read` is when its numbers were read.
fn pace<H: ProjectsHost>(s: &H, plan: &Plan, read: Time) -> Option<String> {
    // While one is used up, what the others do says nothing.
    if plan.limits.iter().any(|limit| limit.used_up) {
        return None;
    }
    let told = plan.limits.iter().filter(|limit| limit.percent.is_some());
    let count = told.clone().count();
    let only = count == 1;
    let paces: Vec<(&Limit, Pace)> = told.filter_map(|limit| Some((limit, limit.pace(read)?))).collect();
    let ends = paces.iter().filter_map(|(limit, pace)| match pace {
        Pace::Ends(at) => Some((*at, *limit)),
        Pace::Lasts => None,
    });
    if let Some((at, limit)) = ends.min_by_key(|(at, _)| *at) {
        let what = if only { "it's".to_owned() } else { format!("the limit \u{201c}{}\u{201d} is", limit.name) };
        // The hour of an end that is days away is more than anybody knows.
        let day = bits::day(s.now(), at);
        let when = if day.is_empty() { bits::moment(s.now(), at) } else { day };
        return Some(format!("At this pace {what} used up {when}"));
    }
    if paces.is_empty() {
        return None;
    }
    if only {
        return Some("On track: at this pace it lasts until the reset".to_owned());
    }
    if paces.len() == count {
        return Some("On track: at this pace all of them last until they reset".to_owned());
    }
    // It is too early for the others. The longest one is what a person plans with.
    let (limit, _) = paces.iter().rev().max_by_key(|(limit, _)| limit.lasts)?;
    Some(format!("On track: at this pace the limit \u{201c}{}\u{201d} lasts until the reset", limit.name))
}

fn view_plan<H: ProjectsHost>(s: &H, plan: &Plan) -> El {
    let look = s.look();
    // Numbers that are old say nothing of the pace now.
    let read = s.projects().usage.limits.told.unwrap_or(s.now());
    let pace = pace(s, plan, read).filter(|_| old(s).is_none());
    let limits = plan.limits.iter().filter(|limit| percent(limit).is_some()).map(|limit| {
        // Once it has renewed, the number is that of the round before, until the limits are read again.
        let over = limit.renews.is_some_and(|at| at <= s.now());
        let (value, number) = if over { (None, None) } else { (percent(limit), used(limit)) };
        let gone = limit.gone(s.now());
        let resets = match limit.renews {
            Some(at) if over => {
                format!("It was reset {}. What was used since isn't known yet", bits::moment(s.now(), at))
            }
            Some(at) => format!("Resets {}", bits::moment(s.now(), at)),
            None => "The provider doesn't say when it resets".to_owned(),
        };
        let said = number.clone().map_or("unknown".to_owned(), |number| format!("{number} used"));
        let time = gone.map(|gone| format!(", {:.0}% of its time has gone", gone * 100.0)).unwrap_or_default();
        let name = col()
            .w(NAME)
            .shrink()
            .min_w(0.0)
            .child(bits::body(look, limit.name.clone()).wrap_anywhere())
            .child(bits::note(look, resets.clone()).wrap());
        row()
            .key(format!("limit-{}-{}", plan.provider, limit.name))
            .role("group")
            .label(format!("{}: {said}{time}. {resets}", limit.name))
            .w_full()
            .min_h(bits::low(look, 44.0))
            .items_center()
            .gap(space::M)
            .child(name)
            .child(el().grow(1.0).min_w(60.0).child(bar(look, value, gone, 6.0)))
            .child(bits::body(look, number.unwrap_or_default()).nowrap().w(46.0).shrink_by(0.0))
    });
    let limits: Vec<El> = limits.collect();
    let none = limits.is_empty().then(|| bits::note(look, "The provider doesn't tell its limits."));
    let sentence = pace.map(|words| rune::text(words).font(text::BODY).color(look.text).wrap());
    col()
        .key(format!("plan-{}", plan.provider))
        .w_full()
        .padding(space::M)
        .gap(space::S)
        .radius(corner::ROW)
        .fill(look.raised)
        .child(rune::text(plan.name.clone()).font(text::NAME).color(look.text))
        .children(sentence)
        .children(none)
        .children(limits)
        .children(plan.resets.as_ref().map(|resets| banked(s, resets)))
}

/// How wide the name of a limit is, with when it resets below it.
const NAME: f32 = 216.0;

/// The banked resets that a provider tells, and until when each can be used.
fn banked<H: ProjectsHost>(s: &H, resets: &[BankedReset]) -> El {
    let look = s.look();
    // One that expired is lost, and counts no more.
    let resets: Vec<&BankedReset> = resets.iter().filter(|reset| reset.until > s.now()).collect();
    let words = match resets.len() {
        0 => "No saved resets".to_owned(),
        n => format!("{}:", bits::count(n, "saved reset, lost on", "saved resets, lost on")),
    };
    let dates = resets.into_iter().map(|reset| {
        let date = rune::text(bits::date(reset.until)).font(text::SMALL).color(look.text).nowrap();
        let chip =
            row().h(bits::low(look, size::LOW)).items_center().px(space::S).radius(corner::ROW).fill(look.selected);
        chip.child(date)
    });
    row().w_full().flex_wrap().items_center().gap(space::S).child(bits::note(look, words)).children(dates)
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
    // Where both don't fit, the numbers go below the name.
    let numbers = row()
        .max_w_frac(1.0)
        .shrink()
        .items_baseline()
        .flex_wrap()
        .gap(space::M)
        .child(bits::note(look, tokens.clone()).nowrap())
        .min_w(0.0)
        .child(bits::body(look, money.clone()).key(format!("cost-{key}")).wrap().max_w_frac(1.0).shrink().min_w(0.0));
    let words = row()
        .grow(1.0)
        .min_w(0.0)
        .flex_wrap()
        .items_baseline()
        .gap(space::XS)
        .child(bits::body(look, name).wrap_anywhere().max_lines(2).min_w(0.0))
        .child(spacer())
        .child(numbers);
    bits::pressable(look, key, format!("{name}: {tokens}, {money}"))
        .w_full()
        .min_h(look.row)
        .py(space::XS)
        .gap(space::M)
        .pl(space::S + inset)
        .pr(space::S)
        .child(words)
}

/// What a model is called. One that no catalog has goes by its own id, and so does the use of a duel that runs, which is no
/// model ([`types::blind::RUNS`]).
fn named<H: ProjectsHost>(s: &H, model: &types::ModelChoice) -> String {
    s.store().model(model).map_or_else(|| model.id.clone(), |model| model.name.clone())
}

fn by_model<H: ProjectsHost>(s: &H, name: &str) -> El {
    let look = s.look();
    let mut list: Vec<Spent> = match s.projects().usage.told.get(name) {
        Some(Some(Ok(spent))) => spent.iter().filter(|spent| tokens(&spent.tokens) > 0).cloned().collect(),
        Some(Some(Err(why))) => return bits::note(look, format!("Unknown: {why}")).wrap(),
        Some(None) | None => return bits::note(look, "Asking."),
    };
    let Some(most) = list.iter().map(|spent| tokens(&spent.tokens)).max() else {
        return bits::note(look, "Nothing was used.");
    };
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
        // The same model can be paid for in two ways, through two providers.
        let name = named(s, &spent.model);
        let twice = list.iter().filter(|other| named(s, &other.model) == name).count() > 1;
        let by = s.store().model(&spent.model).map_or(&spent.model.provider, |model| &model.provider_name);
        let name = if twice && !by.is_empty() { format!("{name} ({by})") } else { name };
        let numbers = row()
            .items_baseline()
            .gap(space::M)
            .child(bits::note(look, format!("{} tokens", short(total.tokens))).nowrap().help(parts))
            .child(bits::body(look, total.money()).nowrap());
        let words = row()
            .w_full()
            .flex_wrap()
            .items_baseline()
            .gap(space::S)
            .child(bits::body(look, name).wrap_anywhere().min_w(0.0))
            .child(spacer())
            .child(numbers);
        col().w_full().gap(space::XS).px(space::S).py(space::S).child(words).child(row().w_full().child(bar))
    });
    let sum = Total::of(&list);
    let sum = row()
        .w_full()
        .flex_wrap()
        .gap(space::S)
        .px(space::S)
        .child(rune::text("Together").font(text::NAME).color(look.text))
        .child(spacer())
        .child(
            rune::text(format!("{} tokens, {}", short(sum.tokens), sum.money()))
                .key("usage-sum")
                .font(text::NAME)
                .color(look.text)
                .wrap()
                .max_w_frac(1.0)
                .shrink()
                .min_w(0.0),
        );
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
            Some(Some(Ok(spent))) => match Total::of(spent).tokens {
                // It was open in this time, and nothing was asked in it.
                0 => continue,
                used => used,
            },
            _ => 0,
        };
        rows.push((used, id, told));
    }
    rows.sort_by_key(|(used, ..)| std::cmp::Reverse(*used));
    let none = rows.is_empty().then(|| row().px(space::XL).child(bits::note(look, "Nothing was used in this time.")));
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
    fn what_is_paid_and_what_a_subscription_covers_stay_apart() {
        let spent = |cost, subscription| Spent { cost, subscription, ..Spent::default() };
        let all = [spent(Some(1.5), false), spent(Some(20.0), true), spent(None, false)];
        assert_eq!(Total::of(&all).money(), "$1.50 paid, $20.00 covered, some of unknown cost");
        assert_eq!(short(999), "999");
        assert_eq!((short(410_000), short(3_900_000)), ("410 k".into(), "3.9 M".into()));
    }
}
