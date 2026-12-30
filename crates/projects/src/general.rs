//! The main channel of a project: the conversation with its Coordinator, which stands on top and mostly is called "general".
//! Here it begins afresh: a new one takes its name and its Coordinator, and the old one goes to the archive with its threads.

use host::Place;
use look::Mark;
use rune::Tx;
use types::{COORDINATOR, Command, Session, State as Doing};

use crate::doing::{home_of, state, was_put_away};
use crate::notes::{self, Note};
use crate::{ProjectsHost, bits, channels, keep};

/// What it is called at first.
const FIRST: &str = "general";
/// The most of those that are named which still need it.
const NAMED: usize = 4;

/// What the conversation `session` will be called, when nothing was sent from it yet: the main channel has a name from the
/// start. Without a Coordinator on the server, that is the first conversation of a project, and those that the user archived
/// don't count. `another`: the first message of another one there is on its way.
pub fn starts_as<H: ProjectsHost>(s: &H, session: &str, another: bool) -> Option<String> {
    let store = s.store();
    if !s.listed() || store.session(session).is_some() {
        return None;
    }
    let home = home_of(s, session)?;
    match s.leads(session) {
        Some(leads) => leads.then(|| name(s, home)),
        None => {
            let first = !another && store.conversations(home).iter().all(|info| was_put_away(s, info));
            first.then(|| FIRST.to_owned())
        }
    }
}

/// What the main channel of the project in the folder `home` is called, or will be.
fn name<H: ProjectsHost>(s: &H, home: &str) -> String {
    let title = s.store().coordinator(home).map(|main| main.title.trim()).filter(|title| !title.is_empty());
    title.unwrap_or(FIRST).to_owned()
}

/// The words of a menu for beginning the main channel of the project in the folder `home` afresh. `None`: it has none.
pub fn afresh<H: ProjectsHost>(s: &H, home: &str) -> Option<String> {
    s.store().coordinator(home).filter(|main| s.leads(&main.id) == Some(true))?;
    Some(format!("Start #{} afresh", name(s, home)))
}

/// Whether the main channel of the project in the folder `home` can begin afresh. When it is still needed, a note says by
/// whom, and leads there: what those threads find out goes to the conversation that started them.
pub fn may_begin_afresh<H: ProjectsHost>(s: &mut H, home: &str, _: &mut Tx) -> bool {
    let store = s.store();
    let Some(main) = store.coordinator(home).map(|main| main.id.clone()) else { return true };
    let called = format!("#{}", name(s, home));
    if store.threads_note(&main).is_some() {
        s.say(format!(
            "The threads of {called} are still loading, so it can't start afresh yet. Try again in a moment."
        ));
        return false;
    }
    let threads = store.threads(&main);
    let all = threads.iter().map(|info| &*info.id).chain([&*main]);
    let mut busy: Vec<(Doing, &str)> = all.map(|id| (state(s, id), id)).filter(|(state, _)| needs(*state)).collect();
    busy.sort_by_key(|(state, _)| *state);
    let Some((_, first)) = busy.first() else { return true };
    let opens = Place::Session((*first).to_owned());
    let named = busy.iter().take(NAMED).map(|(_, id)| {
        let doing = crate::doing::words(s, id).1;
        let called = if **id == *main { called.clone() } else { format!("#{}", crate::rename::name(s, id)) };
        (format!("{called}: {doing}"), Place::Session((*id).to_owned()))
    });
    let named = named.collect();
    let more = busy.len().saturating_sub(NAMED);
    let more = if more > 0 { format!(" {more} more do too.") } else { String::new() };
    let note = Note {
        key: format!("afresh-{main}"),
        title: format!("{called} can't start afresh yet"),
        words: format!("These still need it.{more}"),
        mark: Mark::Waits,
        opens,
        choices: Vec::new(),
    };
    notes::show_with_ways(s, note, named);
    false
}

/// Whether something that is in this state still comes back to the main channel.
fn needs(state: Doing) -> bool {
    matches!(state, Doing::Waits | Doing::Works | Doing::Later)
}

/// Whether `session` is the main channel of its project and a new one is about to take its place.
pub fn makes_way<H: ProjectsHost>(s: &H, session: &str) -> bool {
    let store = s.store();
    let info = store.session(session).filter(|info| info.agent.as_deref() == Some(COORDINATOR));
    let Some(home) = info.map(|info| store.projects.home(info)) else { return false };
    if store.coordinator(home).is_none_or(|main| main.id != session) {
        return false;
    }
    let here = s.place();
    s.drafts().iter().any(|draft| {
        let shows = draft.words.is_some() || here == Place::Session(draft.session.clone());
        draft.afresh && shows && draft.directory == home && store.session(&draft.session).is_none()
    })
}

/// What `info` is called once another one has its place.
pub fn until<H: ProjectsHost>(s: &H, info: &Session) -> String {
    let title = Some(info.title.trim()).filter(|title| !title.is_empty()).unwrap_or(FIRST);
    let name = format!("{title}, until {}", bits::long_date(s.now()));
    let store = s.store();
    let others: Vec<&Session> = store.conversations(store.projects.home(info));
    let taken = |name: &str| others.iter().any(|other| other.id != info.id && other.title == name);
    let more = (2..).map(|at| format!("{name} ({at})"));
    std::iter::once(name.clone()).chain(more).find(|name| !taken(name)).expect("there are fewer sessions than numbers")
}

/// Whether the first message of `session` can go out. One that takes the main channel's place asks again whether that is still
/// needed: it can have been given work since the new one was opened.
pub fn may_begin<H: ProjectsHost>(s: &mut H, session: &str, tx: &mut Tx) -> bool {
    let Some(draft) = s.draft(session).filter(|draft| draft.afresh) else { return true };
    let may = may_begin_afresh(s, &draft.directory, tx);
    if may && let Some(old) = s.store().coordinator(&draft.directory).map(|main| main.id.clone()) {
        keep(s, |kept| _ = kept.succeeds.insert(session.to_owned(), old));
    }
    may
}

/// Once a new main channel is there, the one before it goes to the archive. The window that began it can be closed by then, so
/// any window does it that knows both.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let store = s.store();
    let mut began = s.projects().kept().succeeds.iter();
    let both = began.find(|(new, old)| store.session(new).is_some() && store.session(old).is_some());
    let Some(new) = both.map(|(new, _)| new.clone()) else { return false };
    // Another window can have done it already, and `keep` reads that first.
    let mut old = None;
    keep(s, |kept| old = kept.succeeds.remove(&new));
    let Some(old) = old.and_then(|old| s.store().session(&old).cloned()) else { return true };
    let title = until(s, &old);
    s.send(Command::Rename { session: old.id.clone(), title });
    channels::put(s, &old.id, true, tx);
    true
}
