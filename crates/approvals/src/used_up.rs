//! The one question about a limit that is used up, for all threads that it stopped. The app never switches a model or uses
//! a banked reset on its own: nothing happens before the button is pressed.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use look::{Ringed, badge, corner, motion, space, text};
use rune::{El, Tx, col, row, spacer};
use types::{BankedReset, Catalog, Command, Halt, Halted, Model, ModelChoice, Session, Time, UsedUp, UsedUpBy};

use crate::card::{self, Card, Pick};
use crate::{ApprovalsHost, meant, named, session_of, time};

/// How many threads there are before they scroll, and how tall the choices get.
const THREADS: f32 = 5.2;
const CHOICES: f32 = 244.0;

/// How a thread goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Way {
    /// With the model it had, once the limit renews. That can be over already.
    Wait,
    /// Now, with another. The effort is left to each thread.
    Model { provider: String, id: String },
}

/// When there is room again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Renews {
    At(Time),
    /// It happened, at this time.
    Did(Time),
    Unknown,
}

/// When the limit renews, as far as anyone told.
pub fn renews<H: ApprovalsHost>(s: &H, by: &UsedUpBy) -> Renews {
    // One that was used up again since tells so in the list of limits, or in a thread that it stopped later.
    let plans = s.store().plans.iter().flatten().filter(|plan| plan.provider == by.used_up.provider);
    let limits = plans.flat_map(|plan| &plan.limits);
    let again = limits.filter(|limit| limit.used_up && Some(&limit.name) == by.used_up.limit.as_ref());
    let last = by.used_up.renews.into_iter().chain(again.filter_map(|limit| limit.renews)).max();
    let is_unknown = |session: &&Session| match &session.halted {
        Some(Halted { why: Halt::UsedUp(used_up), .. }) => used_up.renews.is_none(),
        _ => false,
    };
    match last {
        Some(at) if at > s.now() => Renews::At(at),
        Some(at) if !by.sessions.iter().any(is_unknown) => Renews::Did(at),
        _ => Renews::Unknown,
    }
}

/// What was chosen for one limit and isn't sent yet.
#[derive(Default)]
pub struct Plan {
    /// For all threads without a choice of their own. `None`: to wait, if it's known until when.
    all: Option<Way>,
    each: HashMap<String, Way>,
    /// The thread that the choices are for now. `None`: all.
    picked: Option<String>,
    /// Whether all models stand there, and not only the first ones.
    more: bool,
    /// The threads where the person said "Not now". It stands as a line above their text box since.
    pub later: HashSet<String>,
}

/// So many models stand there at first.
const FIRST: usize = 3;

impl Plan {
    /// Lets go of what was chosen for threads that aren't in `stopped` any more.
    pub fn keep(&mut self, stopped: &HashSet<String>) {
        self.each.retain(|session, _| stopped.contains(session));
        self.later.retain(|session| stopped.contains(session));
        self.picked = self.picked.take().filter(|session| stopped.contains(session));
    }
}

/// How `session` goes on when the button is pressed now, or all without a choice of their own. A model that can't go on any more
/// was let go of.
fn way<H: ApprovalsHost>(s: &H, plan: &Plan, session: Option<&str>, by: &UsedUpBy) -> Option<Way> {
    let own = session.and_then(|session| plan.each.get(session));
    let is_there = |way: &&Way| match (way, catalog(s, by, session)) {
        (Way::Model { provider, id }, Some(Ok(catalog))) => {
            let choice = ModelChoice { provider: provider.clone(), id: id.clone(), effort: None };
            catalog.model(&choice).is_some_and(|model| free(s, by.used_up, model))
        }
        // Not known yet, so nothing speaks against it.
        (Way::Model { .. }, _) | (Way::Wait, _) => true,
    };
    let picked = own.or(plan.all.as_ref()).filter(is_there).cloned();
    picked.or_else(|| (renews(s, by) != Renews::Unknown || has_one_way(s, by)).then_some(Way::Wait))
}

/// Everything that decides what the button does, apart from what the person picks: when the limit renews, which models there are,
/// and what each costs. When it changes, a click has to be meant anew.
pub fn terms<H: ApprovalsHost>(s: &H, by: &UsedUpBy) -> u64 {
    let mut terms = DefaultHasher::new();
    renews(s, by).hash(&mut terms);
    let folders: BTreeSet<&String> = by.sessions.iter().map(|session| &session.directory).collect();
    for folder in folders {
        folder.hash(&mut terms);
        let Some(Ok(catalog)) = s.store().catalog(folder) else { continue };
        for model in catalog.models.iter().filter(|model| free(s, by.used_up, model)) {
            (&model.provider, &model.id, &model.name, cost(catalog, &model.provider)).hash(&mut terms);
        }
    }
    terms.finish()
}

/// Names a limit.
pub fn id(used_up: &UsedUp) -> String {
    format!("used-up-{}-{}", used_up.provider, used_up.limit.as_deref().unwrap_or_default())
}

/// The folder whose models are on offer for `session`, or for all of them.
fn catalog<'a, H: ApprovalsHost>(
    s: &'a H,
    by: &UsedUpBy,
    session: Option<&str>,
) -> Option<&'a Result<Catalog, String>> {
    let session = by.sessions.iter().find(|stopped| session.is_none_or(|session| stopped.id == session));
    s.store().catalog(&session?.directory)
}

/// Whether `model` can go on: no limit that it counts to is used up, as far as anyone told.
fn free<H: ApprovalsHost>(s: &H, used_up: &UsedUp, model: &Model) -> bool {
    let plans = s.store().plans.iter().flatten();
    let limits: Vec<_> = plans.filter(|plan| plan.provider == model.provider).flat_map(|plan| &plan.limits).collect();
    let told = limits.iter().any(|limit| Some(&limit.name) == used_up.limit.as_ref() && limit.used_up);
    let counts = |models: &[String]| models.is_empty() || models.contains(&model.id);
    // When it isn't known which models a limit counts, all of its provider are out.
    (model.provider != used_up.provider || told) && !limits.iter().any(|limit| limit.used_up && counts(&limit.models))
}

/// Whether nothing can be chosen: no other model can go on. Then to wait, or to try again, needs no choice before the button.
fn has_one_way<H: ApprovalsHost>(s: &H, by: &UsedUpBy) -> bool {
    let none = |session: &&Session| match catalog(s, by, Some(&session.id)) {
        Some(Ok(catalog)) => !catalog.models.iter().any(|model| free(s, by.used_up, model)),
        Some(Err(_)) | None => false,
    };
    by.sessions.iter().all(none)
}

/// What going on with it costs, and whether that is money.
fn cost(catalog: &Catalog, provider: &str) -> (&'static str, bool) {
    match catalog.providers.iter().find(|known| known.id == provider) {
        Some(known) if known.subscription => ("On your subscription", false),
        Some(_) => ("Costs money: it's paid by use", true),
        None => ("May cost money: it isn't known how it's paid", true),
    }
}

fn banked<H: ApprovalsHost>(s: &H, provider: &str) -> Vec<BankedReset> {
    let told = s.store().plans.iter().flatten().find(|plan| plan.provider == provider);
    let mut resets = told.and_then(|plan| plan.resets.clone()).unwrap_or_default();
    resets.retain(|reset| reset.until > s.now());
    resets.sort_by_key(|reset| reset.until);
    resets
}

const MONEY: &str = ", costs money";

/// How a choice reads at the end of a thread's row, and whether it costs money.
fn told<H: ApprovalsHost>(s: &H, by: &UsedUpBy, session: &str, way: Option<&Way>) -> (String, bool) {
    match way {
        None => ("not chosen yet".into(), false),
        Some(Way::Wait) => match renews(s, by) {
            Renews::At(_) => ("waits".into(), false),
            Renews::Did(_) => ("continues now".into(), false),
            Renews::Unknown => ("tries again now".into(), false),
        },
        Some(Way::Model { provider, id }) => {
            let known = catalog(s, by, Some(session)).or_else(|| catalog(s, by, None));
            let known = known.and_then(|catalog| catalog.as_ref().ok());
            let choice = ModelChoice { provider: provider.clone(), id: id.clone(), effort: None };
            let name = known.and_then(|catalog| catalog.model(&choice)).map_or(id, |model| &model.name);
            let costs = known.is_none_or(|catalog| cost(catalog, provider).1);
            (if costs { format!("{name}{MONEY}") } else { name.clone() }, costs)
        }
    }
}

/// The folder of the project that `session` belongs to.
fn home<'a, H: ApprovalsHost>(s: &'a H, session: &'a Session) -> &'a str {
    s.store().home(&session.id).unwrap_or(&session.directory)
}

pub fn view<H: ApprovalsHost>(s: &H, place: &str, by: &UsedUpBy) -> El {
    let look = s.look();
    let (used_up, id) = (by.used_up, id(by.used_up));
    let none = Plan::default();
    let plan = s.approvals().plans.get(&id).unwrap_or(&none);
    let renews = renews(s, by);
    let moment = |at: Time| time::moment(at, s.now());
    let count = by.sessions.len();
    let sent = by.sessions.iter().any(|session| s.approvals().goes_on(&session.id));
    let live = s.approvals().places.contains_key(place) && !sent;
    let known = s.store().plans.iter().flatten().find(|known| known.provider == used_up.provider);
    let of = known.map_or(&used_up.provider, |known| &known.name);

    let mut card = Card::new(s, place, &id);
    let limit = used_up.limit.as_ref().map_or_else(|| "a limit".to_owned(), |limit| format!("the limit “{limit}”"));
    let head = card::title(
        look,
        format!("{of}: {limit} {}", if matches!(renews, Renews::Did(_)) { "has reset" } else { "is used up" }),
    );
    card.add(row().shrink_by(0.0).items_center().gap(space::S).child(card::waits(look, &id)).child(head.shrink()));
    let stopped = threads(count, "stopped and needs your answer", "stopped and need your answer");
    let when = match renews {
        Renews::At(at) => format!("It resets {}. {stopped}.", moment(at)),
        Renews::Did(at) => format!("It reset {}. {stopped}.", moment(at)),
        Renews::Unknown => format!("It isn't known when it resets. {stopped}."),
    };
    card.add(card::note(look, when).shrink_by(0.0));
    let banked = if matches!(renews, Renews::Did(_)) { Vec::new() } else { banked(s, &used_up.provider) };
    if let Some(first) = banked.first() {
        let says = format!(
            "You have a saved reset for this limit, to use by {}. The app never uses one by itself.",
            time::day(first.until)
        );
        card.add(card::note(look, says).shrink_by(0.0));
    }

    // Who the choices below are for. Its project is named when there are several.
    let projects: HashSet<&str> = by.sessions.iter().map(|session| home(s, session)).collect();
    let line = |session: Option<&Session>| {
        let on = plan.picked.as_deref() == session.map(|session| &*session.id);
        let name = session
            .map_or_else(|| "All of them".to_owned(), |session| format!("# {}", card::plain(&s.name(&session.id))));
        let project = session.filter(|_| projects.len() > 1).map(|session| home(s, session));
        let (says, costs) = match session {
            Some(session) => told(s, by, &session.id, way(s, plan, Some(&session.id), by).as_ref()),
            None => (String::new(), false),
        };
        let says = rune::text(says).font(text::SMALL).color(if costs { look.waits } else { look.muted });
        let (which, picked) = (id.clone(), session.map(|session| session.id.clone()));
        row()
            .key(format!("for-{id}-{}", session.map_or("all", |session| &session.id)))
            .role("radio")
            .label(name.clone())
            .checked(on)
            .focusable(true)
            // As for [`card::button`].
            .preserve_focus_on_press(true)
            .ring(look)
            .w_full()
            .shrink_by(0.0)
            .items_center()
            .flex_wrap()
            .gap(space::S)
            .px(space::S)
            .py(space::XS)
            .min_h(look.row)
            .radius(corner::ROW)
            .fill(if on { look.selected } else { look.sunken })
            .hover(look.raised)
            .motion(motion::TOUCH)
            .on_press(move |s: &mut H, _: &mut Tx| {
                s.approvals_mut().plans.entry(which.clone()).or_default().picked = picked.clone();
            })
            .child(
                rune::text(name)
                    .font(if on { text::NAME } else { text::BODY })
                    .color(look.text)
                    .wrap_anywhere()
                    .shrink()
                    .min_w(0.0),
            )
            .children(project.map(|project| badge(look, s.store().projects.name(project))))
            .child(spacer())
            .child(says.nowrap().shrink_by(0.0))
    };
    // One thread needs no choice of threads.
    if count > 1 {
        let lines = std::iter::once(line(None)).chain(by.sessions.iter().map(|session| line(Some(session))));
        let lines = col().w_full().shrink_by(0.0).gap(2.0).children(lines);
        card.long(s, "threads", THREADS * look.row, &format!("{count} threads in all"), lines);
    }

    let picked = plan.picked.as_deref();
    let now = way(s, plan, picked, by);
    let choice = |key: String, label: &str, about: &str, way: Way| {
        let (which, on) = (id.clone(), now.as_ref() == Some(&way));
        let press = move |s: &mut H, _: &mut Tx| {
            let plan = s.approvals_mut().plans.entry(which.clone()).or_default();
            match plan.picked.clone() {
                Some(session) => drop(plan.each.insert(session, way.clone())),
                None => (plan.all, plan.each) = (Some(way.clone()), HashMap::new()),
            }
        };
        Pick { key: format!("way-{id}-{key}"), label, about, on, square: false }.view(look, live.then_some(press))
    };
    let mut choices = vec![match renews {
        Renews::At(at) => choice(
            "wait".into(),
            "Wait until it resets",
            &format!("Continues automatically {}. Costs nothing", moment(at)),
            Way::Wait,
        ),
        Renews::Did(_) => {
            choice("wait".into(), "Continue now", "With the same model, because the limit has reset", Way::Wait)
        }
        Renews::Unknown => choice("wait".into(), "Try again now", "With the same model. Costs nothing", Way::Wait),
    }];
    let models = match catalog(s, by, picked) {
        None => Err("Loading the other models".to_owned()),
        Some(Err(why)) => Err(format!("The other models didn't load: {why}")),
        Some(Ok(catalog)) => {
            let mut models: Vec<&Model> = catalog.models.iter().filter(|model| free(s, used_up, model)).collect();
            // What costs nothing more comes first. Otherwise they stay as the harness has them.
            models.sort_by_key(|model| cost(catalog, &model.provider).1);
            if models.is_empty() { Err("No other model is available now".to_owned()) } else { Ok((catalog, models)) }
        }
    };
    let mut others = 0;
    match models {
        Err(why) => choices.push(card::note(look, why).px(space::S)),
        Ok((catalog, models)) => {
            let way = |model: &Model| Way::Model { provider: model.provider.clone(), id: model.id.clone() };
            // What was picked is never out of sight.
            let first = |(at, model): &(usize, &Model)| *at < FIRST || plan.more || now.as_ref() == Some(&way(model));
            let count = models.len();
            let models: Vec<&Model> = models.into_iter().enumerate().filter(first).map(|(_, model)| model).collect();
            others = count - models.len();
            choices.extend(models.into_iter().map(|model| {
                let label = format!("Continue now with {}", model.name);
                let about = format!("{} · {}", model.provider_name, cost(catalog, &model.provider).0);
                choice(format!("{}/{}", model.provider, model.id), &label, &about, way(model))
            }));
        }
    }
    let has_one_way = has_one_way(s, by);
    let about = format!("{} choices in all", choices.len() + others);
    choices.extend((others > 0).then(|| {
        let which = id.clone();
        let press = move |s: &mut H, _: &mut Tx| {
            s.approvals_mut().plans.entry(which.clone()).or_default().more = true;
        };
        let button =
            card::button(look, format!("more-{id}"), &format!("Other models ({others})"), live.then_some(press));
        row().w_full().shrink_by(0.0).py(space::XS).child(button)
    }));
    let choices = col().w_full().shrink_by(0.0).gap(2.0).children(choices);
    // When there is only one way, the button says it.
    if has_one_way {
        card.add(card::note(look, "No other model is available now").shrink_by(0.0));
    } else {
        card.long(s, "ways", CHOICES, &about, choices);
    }

    // What the button does, in words.
    let ways: Vec<Option<Way>> = by.sessions.iter().map(|session| way(s, plan, Some(&session.id), by)).collect();
    let costs = by.sessions.iter().zip(&ways).filter(|(session, way)| told(s, by, &session.id, way.as_ref()).1).count();
    let ready = ways.iter().all(Option::is_some);
    let waits = ways.iter().filter(|way| **way == Some(Way::Wait)).count();
    let says = match (ready, waits) {
        (false, _) => "Choose how they continue".to_owned(),
        (true, 1..) if matches!(renews, Renews::At(_)) => {
            format!(
                "{} for the limit, {} now",
                threads(waits, "waits", "wait"),
                threads(count - waits, "continues", "continue")
            )
        }
        (true, _) => format!("{} now", threads(count, "continues", "continue")),
    };
    // When all go on in one way, the button says it.
    let same = ways.first().filter(|first| ways.iter().all(|way| way == *first)).and_then(Option::as_ref);
    let says = same.is_none().then_some(says);
    let money = (costs > 0).then(|| format!("{} money", threads(costs, "costs", "cost")));
    let says: Vec<String> = says.into_iter().chain(money).collect();
    let color = if costs > 0 { look.waits } else { look.muted };
    if !says.is_empty() {
        card.add(card::note(look, says.join(". ")).color(color).shrink_by(0.0));
    }
    let does = match (same, renews) {
        (Some(Way::Wait), Renews::At(at)) => format!("Continue automatically {}", moment(at)),
        (Some(Way::Wait), Renews::Did(_)) => "Continue now".to_owned(),
        (Some(Way::Wait), Renews::Unknown) => "Try again".to_owned(),
        (Some(way @ Way::Model { .. }), _) => {
            let name = told(s, by, &by.sessions[0].id, Some(way)).0;
            format!("Continue with {}", name.trim_end_matches(MONEY))
        }
        (None, _) => "Confirm".to_owned(),
    };
    let button = |key: &str, says: &str, press: fn(&mut H, &str, &str, &mut Tx), can: bool| {
        let (place, which) = (place.to_owned(), id.clone());
        let press = move |s: &mut H, tx: &mut Tx| press(s, &place, &which, tx);
        card::button(look, format!("{key}-{id}"), says, can.then_some(press))
    };
    let go_on = card::main(look, button("go-on", &does, go_on, live && ready));
    // Above the text box, its line puts it away.
    let later = (!session_of(place).1).then(|| button("later", "Not now", later, live));
    card.view::<H>(later.into_iter().chain([go_on]).collect())
}

/// Gives the text box back. What stopped goes on waiting, and a line above the text box says so.
fn later<H: ApprovalsHost>(s: &mut H, place: &str, id: &str, tx: &mut Tx) {
    if meant(s, place, tx) {
        s.approvals_mut().plans.entry(id.to_owned()).or_default().later.insert(place.to_owned());
    }
}

fn threads(count: usize, one: &str, more: &str) -> String {
    if count == 1 { format!("1 thread {one}") } else { format!("{count} threads {more}") }
}

/// Sends what was chosen for each thread that the limit `id` stopped.
fn go_on<H: ApprovalsHost>(s: &mut H, place: &str, id: &str, tx: &mut Tx) {
    if !meant(s, place, tx) {
        return;
    }
    let commands: Vec<Command> = {
        let all = s.store().used_up();
        let Some(by) = all.iter().find(|by| self::id(by.used_up) == id) else { return };
        // A thread that joined since the last frame wasn't in the question, and the button may have said something else.
        let Some(drawn) = s.approvals().places.get(place) else { return };
        if drawn.face.as_ref() != Some(&named(by)) || drawn.terms != Some(terms(s, by)) {
            return;
        }
        let none = Plan::default();
        let plan = s.approvals().plans.get(id).unwrap_or(&none);
        let at = match renews(s, by) {
            Renews::At(at) => Some(at),
            Renews::Did(_) | Renews::Unknown => None,
        };
        let command = |session: &&Session| {
            let (model, at) = match way(s, plan, Some(&session.id), by)? {
                Way::Wait => (None, at),
                Way::Model { provider, id } => {
                    let mut choice = ModelChoice { provider, id, effort: None };
                    let known = catalog(s, by, Some(&session.id)).and_then(|catalog| catalog.as_ref().ok());
                    // It goes on thinking as hard as it did, when the other model can.
                    let efforts = known.and_then(|catalog| catalog.model(&choice)).map(|model| &model.efforts);
                    let effort = session.model.as_ref().and_then(|model| model.effort.clone());
                    choice.effort = effort.filter(|effort| efforts.is_some_and(|known| known.contains(effort)));
                    (Some(choice), None)
                }
            };
            Some(Command::GoOn { session: session.id.clone(), model, at })
        };
        by.sessions.iter().filter_map(command).collect()
    };
    for command in commands {
        let Command::GoOn { session, .. } = &command else { unreachable!("made above") };
        let session = session.clone();
        let ticket = s.send(command);
        s.approvals_mut().going.insert(ticket, session);
    }
}
