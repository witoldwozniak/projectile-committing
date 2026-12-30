//! From where to where the user goes in the window, so that what comes into sight comes from the side where its button lies:
//! from below when that is further down on the strip or in the list of channels.

use std::cmp::Ordering;

use host::Place;
use look::motion::From;

use crate::{ProjectsHost, channels, doing, strip};

#[derive(Default)]
pub struct Travel {
    /// Where the user is.
    at: Option<Place>,
    /// From where that came into sight.
    pub from: Option<From>,
    /// Only another conversation of the same project came, so everything around its messages stays.
    pub within: bool,
    /// How far above its place the bar of the strip was before.
    pub bar: Option<f32>,
    /// When, on the window's clock.
    when: f64,
}

/// For how long that says how something comes. What comes later comes for another reason, such as a folder that opens.
const LASTS: f64 = 1.0;

/// How the user came here, while that is under way.
pub fn now<H: ProjectsHost>(s: &H) -> Option<&Travel> {
    let travel = &s.projects().travel;
    (travel.at.is_some() && s.clock() - travel.when < LASTS).then_some(travel)
}

/// Where the button of a place lies: Home, the projects and the pages at the bottom, from the top. The second is the place
/// among the projects. What is reached from a page lies behind it.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct Lies {
    part: u8,
    down: f32,
    behind: u8,
}

fn lies<H: ProjectsHost>(s: &H, place: &Place) -> Option<Lies> {
    let page = |down, behind| Some(Lies { part: 2, down, behind });
    match place {
        Place::Home => Some(Lies { part: 0, down: 0.0, behind: 0 }),
        Place::Usage => page(0.0, 0),
        Place::Settings => page(1.0, 0),
        Place::SetUp | Place::Accounts(_) | Place::Setup(None) => page(1.0, 1),
        _ => {
            let (home, behind) = project(s, place)?;
            strip::lies(s, home).map(|down| Lies { part: 1, down, behind })
        }
    }
}

/// The project that a place belongs to, also when it isn't on the strip, and whether its settings stand there: they lie
/// behind the project.
fn project<'a, H: ProjectsHost>(s: &'a H, place: &'a Place) -> Option<(&'a str, u8)> {
    match place {
        Place::Setup(Some(home)) => Some((home, 1)),
        Place::Project(home) | Place::New(home) | Place::Afresh(home) => Some((home, 0)),
        Place::Session(session) => Some((doing::home_of(s, session)?, 0)),
        Place::Message(message) => Some((doing::home_of(s, &message.session)?, 0)),
        _ => None,
    }
}

/// Where the user was when the window opened.
pub fn poll<H: ProjectsHost>(s: &mut H) {
    if s.projects().travel.at.is_none() {
        s.projects_mut().travel.at = Some(s.place());
    }
}

/// Where the user is now. The window calls it when it shows something else.
pub fn went<H: ProjectsHost>(s: &mut H) {
    let to = s.place();
    let Some(from) = s.projects_mut().travel.at.replace(to.clone()).filter(|from| *from != to) else { return };
    let (before, now) = (lies(s, &from), lies(s, &to));
    let mut travel = Travel { at: Some(to.clone()), when: s.clock(), ..Travel::default() };
    travel.within = project(s, &from).is_some_and(|before| project(s, &to) == Some(before));
    if travel.within {
        travel.from = channel(s, &from, &to);
    } else if let (Some(before), Some(now)) = (before, now) {
        travel.from = if (before.part, before.down) == (now.part, now.down) {
            match now.behind.cmp(&before.behind) {
                Ordering::Greater => Some(From::Right),
                Ordering::Less => Some(From::Left),
                Ordering::Equal => None,
            }
        } else {
            Some(if now > before { From::Below } else { From::Above })
        };
        let bar = |lies: Lies| match lies.part {
            0 => Some(strip::home_lies(s)),
            1 if lies.behind == 0 => Some(lies.down),
            _ => None,
        };
        travel.bar = bar(before).zip(bar(now)).map(|(before, now)| now - before).filter(|far| *far != 0.0);
    }
    s.projects_mut().travel = travel;
}

/// From where the conversation `to` comes after `from`, in the list of the channels. A thread that isn't there lies behind
/// its conversation.
fn channel<H: ProjectsHost>(s: &H, from: &Place, to: &Place) -> Option<From> {
    let (Place::Session(from), Place::Session(to)) = (from, to) else { return None };
    let all = channels::in_order(s, doing::home_of(s, to)?);
    let at = |session: &str| all.iter().position(|one| one == session);
    match (at(from), at(to)) {
        (Some(before), Some(now)) => Some(if now > before { From::Below } else { From::Above }),
        (Some(_), None) => Some(From::Right),
        (None, Some(_)) => Some(From::Left),
        (None, None) => None,
    }
}
