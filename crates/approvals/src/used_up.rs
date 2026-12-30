//! The one question about a limit that is used up, for all threads that it stopped. The app never switches a model or uses
//! a banked reset on its own: nothing happens before the button is pressed.

use std::collections::{HashMap, HashSet};

use look::{Ringed, badge, corner, motion, space, text};
use rune::{El, Tx, col, row, spacer};
use types::{BankedReset, Catalog, Command, Model, ModelChoice, Session, UsedUp, UsedUpBy};

use crate::card::{self, Card, Pick};
use crate::{ApprovalsHost, meant, named, time};

/// How many threads there are before they scroll, and how tall the choices get.
const THREADS: f32 = 5.2;
const CHOICES: f32 = 224.0;

/// How a thread goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Way {
    /// With the model it had, once the limit renews.
    Wait,
    /// Now, with another. The effort is left to each thread.
    Model { provider: String, id: String },
}

/// What was chosen for one limit and isn't sent yet.
#[derive(Default)]
pub struct Plan {
    /// For all threads without a choice of their own. `None`: to wait, if it's known until when.
    all: Option<Way>,
    each: HashMap<String, Way>,
    /// The thread that the choices are for now. `None`: all.
    picked: Option<String>,
}

impl Plan {
    fn way(&self, session: &str, used_up: &UsedUp) -> Option<Way> {
        let all = self.all.clone().or_else(|| used_up.renews.map(|_| Way::Wait));
        self.each.get(session).cloned().or(all)
    }

    /// Lets go of what was chosen for threads that aren't in `stopped` any more.
    pub fn keep(&mut self, stopped: &HashSet<String>) {
        self.each.retain(|session, _| stopped.contains(session));
        self.picked = self.picked.take().filter(|session| stopped.contains(session));
    }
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

/// How a choice reads at the end of a thread's row, and whether it costs money.
fn told<H: ApprovalsHost>(s: &H, by: &UsedUpBy, session: &str, way: Option<&Way>) -> (String, bool) {
    match way {
        None => ("not chosen yet".into(), false),
        Some(Way::Wait) if by.used_up.renews.is_none() => ("tries again now".into(), false),
        Some(Way::Wait) => ("waits".into(), false),
        Some(Way::Model { provider, id }) => {
            let known = catalog(s, by, Some(session)).or_else(|| catalog(s, by, None));
            let known = known.and_then(|catalog| catalog.as_ref().ok());
            let choice = ModelChoice { provider: provider.clone(), id: id.clone(), effort: None };
            let name = known.and_then(|catalog| catalog.model(&choice)).map_or(id, |model| &model.name);
            let costs = known.is_none_or(|catalog| cost(catalog, provider).1);
            (if costs { format!("{name}, costs money") } else { name.clone() }, costs)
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
    let renews = used_up.renews.map(|at| time::moment(at, s.now()));
    let count = by.sessions.len();
    let sent = by.sessions.iter().any(|session| s.approvals().goes_on(&session.id));
    let live = s.approvals().places.contains_key(place) && !sent;
    let known = s.store().plans.iter().flatten().find(|known| known.provider == used_up.provider);
    let of = known.map_or(&used_up.provider, |known| &known.name);

    let mut card = Card::new(s, place, &id);
    let limit = used_up.limit.as_ref().map_or_else(|| "a limit".to_owned(), |limit| format!("the limit “{limit}”"));
    let head = card::title(look, format!("{of}: {limit} is used up"));
    card.add(row().shrink_by(0.0).items_center().gap(space::S).child(card::waits(look, &id)).child(head.shrink()));
    let stopped = threads(count, "stopped and needs your answer", "stopped and need your answer");
    let when = match &renews {
        Some(renews) => format!("It resets {renews}. {stopped}."),
        None => format!("It isn't known when it resets. {stopped}."),
    };
    card.add(card::note(look, when).shrink_by(0.0));
    if let Some(first) = banked(s, &used_up.provider).first() {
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
            Some(session) => told(s, by, &session.id, plan.way(&session.id, used_up).as_ref()),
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
    let now = match picked {
        Some(session) => plan.way(session, used_up),
        None => plan.all.clone().or_else(|| used_up.renews.map(|_| Way::Wait)),
    };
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
    let mut choices = vec![match &renews {
        Some(renews) => choice(
            "wait".into(),
            "Wait until it resets",
            &format!("Continues by itself {renews}. Costs nothing"),
            Way::Wait,
        ),
        None => choice("wait".into(), "Try again now", "With the same model. Costs nothing", Way::Wait),
    }];
    let models = match catalog(s, by, picked) {
        None => Err("Loading the other models".to_owned()),
        Some(Err(why)) => Err(format!("The other models didn't load: {why}")),
        Some(Ok(catalog)) => {
            let mut models: Vec<&Model> = catalog.models.iter().filter(|model| free(s, used_up, model)).collect();
            // What costs nothing more comes first. Otherwise they stay as the harness has them.
            models.sort_by_key(|model| cost(catalog, &model.provider).1);
            if models.is_empty() { Err("No other model can be used now".to_owned()) } else { Ok((catalog, models)) }
        }
    };
    match models {
        Err(why) => choices.push(card::note(look, why).px(space::S)),
        Ok((catalog, models)) => choices.extend(models.into_iter().map(|model| {
            let label = format!("Continue now with {}", model.name);
            let about = format!("{} · {}", model.provider_name, cost(catalog, &model.provider).0);
            let way = Way::Model { provider: model.provider.clone(), id: model.id.clone() };
            choice(format!("{}/{}", model.provider, model.id), &label, &about, way)
        })),
    }
    let about = format!("{} choices in all", choices.len());
    let choices = col().w_full().shrink_by(0.0).gap(2.0).children(choices);
    card.long(s, "ways", CHOICES, &about, choices);

    // What the button does, in words.
    let ways: Vec<Option<Way>> = by.sessions.iter().map(|session| plan.way(&session.id, used_up)).collect();
    let costs = by.sessions.iter().zip(&ways).filter(|(session, way)| told(s, by, &session.id, way.as_ref()).1).count();
    let ready = ways.iter().all(Option::is_some);
    let waits = ways.iter().filter(|way| **way == Some(Way::Wait)).count();
    let says = match (ready, waits) {
        (false, _) => "Choose how they continue".to_owned(),
        (true, 0) => format!("{} now", threads(count, "continues", "continue")),
        (true, _) if waits == count && renews.is_some() => format!("{} for the limit", threads(count, "waits", "wait")),
        (true, _) if waits == count => format!("{} again now", threads(count, "tries", "try")),
        (true, _) if renews.is_some() => {
            format!(
                "{} for the limit, {} now",
                threads(waits, "waits", "wait"),
                threads(count - waits, "continues", "continue")
            )
        }
        (true, _) => format!("{} now", threads(count, "continues", "continue")),
    };
    let money = if costs > 0 { format!("{says}. {} money", threads(costs, "costs", "cost")) } else { says };
    let color = if costs > 0 { look.waits } else { look.muted };
    card.add(card::note(look, money).color(color).shrink_by(0.0));
    let (place, which) = (place.to_owned(), id.clone());
    let press = move |s: &mut H, tx: &mut Tx| go_on(s, &place, &which, tx);
    let button = card::button(look, format!("go-on-{id}"), "Confirm", (live && ready).then_some(press));
    card.view::<H>(vec![card::main(look, button)])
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
        // A thread that joined since the last frame wasn't in the question.
        let drawn = s.approvals().places.get(place).and_then(|stands| stands.face.as_ref());
        if drawn != Some(&named(by)) {
            return;
        }
        let none = Plan::default();
        let plan = s.approvals().plans.get(id).unwrap_or(&none);
        let command = |session: &&Session| {
            let (model, at) = match plan.way(&session.id, by.used_up)? {
                Way::Wait => (None, by.used_up.renews),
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
