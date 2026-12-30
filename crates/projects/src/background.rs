//! The commands that an agent left running, such as a server: a line above the text box of its conversation. The agent has ended
//! its turn by then, and nothing else would say that something still runs.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use look::{corner, size, space, text};
use rune::{El, ScrollSpec, Tx, col, row};
use types::agents::Background;
use types::{Command, Ticket, Update};

use crate::{ProjectsHost, asks, bits, settled};

/// How often the output is read again while it is shown, in seconds.
const AGAIN: f64 = 2.0;
/// How high it may get.
const HIGH: f32 = 200.0;

#[derive(Default)]
pub struct Shown {
    /// The conversations whose list is open.
    lists: HashSet<String>,
    /// The commands whose output is shown, by their ids.
    outputs: HashMap<String, Output>,
    /// Those that are being stopped, by their ids.
    stopping: HashMap<Ticket, String>,
}

impl Shown {
    /// Shows the list of `session` and the output of the command `id`.
    pub fn open(&mut self, session: &str, id: &str) {
        self.lists.insert(session.to_owned());
        self.outputs.insert(id.to_owned(), Output { session: session.to_owned(), ..Output::default() });
    }

    /// The question for the output of `id` that is on its way.
    pub fn asked(&self, id: &str) -> Option<Ticket> {
        self.outputs.get(id)?.asked
    }
}

#[derive(Default)]
struct Output {
    session: String,
    /// The question that is on its way.
    asked: Option<Ticket>,
    /// When it is asked again, on the window's clock.
    next: f64,
    /// `None`: nothing came yet.
    text: Option<Result<(String, bool), String>>,
}

pub fn hear<H: ProjectsHost>(s: &mut H, update: &Update) {
    let clock = s.clock();
    let shown = &mut s.projects_mut().background;
    let asked = |output: &&mut Output, ticket| output.asked == Some(ticket);
    match update {
        Update::BackgroundOutput { ticket, text, cut } => {
            if let Some(output) = shown.outputs.values_mut().find(|output| asked(output, *ticket)) {
                *output = Output {
                    session: std::mem::take(&mut output.session),
                    asked: None,
                    next: clock + AGAIN,
                    text: Some(Ok((text.clone(), *cut))),
                };
            }
        }
        Update::Done(ticket) => _ = shown.stopping.remove(ticket),
        Update::Refused { ticket, why } => {
            if let Some(output) = shown.outputs.values_mut().find(|output| asked(output, *ticket)) {
                (output.asked, output.next) = (None, clock + AGAIN);
                // What was there can still be read.
                if !matches!(output.text, Some(Ok(_))) {
                    output.text = Some(Err(why.words().to_owned()));
                }
            } else if shown.stopping.remove(ticket).is_some() {
                let why = format!("The command still runs: {}", why.words());
                s.say(why);
            }
        }
        Update::Background(commands) => {
            let runs: HashSet<&str> = commands.iter().map(|command| &*command.id).collect();
            shown.outputs.retain(|id, _| runs.contains(&**id));
            shown.stopping.retain(|_, id| runs.contains(&**id));
        }
        // Whatever was asked may never be answered.
        Update::Offline(_) => {
            shown.stopping.clear();
            shown.outputs.values_mut().for_each(|output| output.asked = None);
        }
        _ => {}
    }
}

/// Reads again what is shown, while its conversation is open.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) {
    if s.store().offline.is_some() || !s.focused() {
        return;
    }
    let clock = s.clock();
    let host::Place::Session(here) = s.place() else { return };
    // Its threads can stand beside it.
    let is_here = |session: &str| session == here || s.store().family.descends(session, &here);
    let due = |output: &Output| output.asked.is_none() && is_here(&output.session);
    let waiting = s.projects().background.outputs.iter().filter(|(_, output)| due(output));
    let (now, later): (Vec<_>, Vec<_>) = waiting.partition(|(_, output)| output.next <= clock);
    if let Some(next) = later.iter().map(|(_, output)| output.next).min_by(f64::total_cmp) {
        tx.wake_after(Duration::from_secs_f64(next - clock));
    }
    let now: Vec<(String, String)> = now.into_iter().map(|(id, output)| (id.clone(), output.session.clone())).collect();
    for (id, session) in now {
        let ticket = s.send(Command::BackgroundOutput { session, id: id.clone() });
        s.projects_mut().background.outputs.get_mut(&id).expect("it was just there").asked = Some(ticket);
    }
}

pub fn line<H: ProjectsHost>(s: &H, session: &str) -> Option<El> {
    let commands: Vec<&Background> = s.store().background(session).collect();
    let all = match &commands[..] {
        [] => return None,
        [one] => col().child(command(s, one, "Still running:")),
        several => {
            let open = s.projects().background.lists.contains(session);
            let look = s.look();
            let of = session.to_owned();
            let words = format!("{} commands still running", several.len());
            let turn = asks::small(look, "running-all", if open { "Hide" } else { "Show" })
                .label(if open { "Hide the commands" } else { "Show the commands" })
                .on_press(move |s: &mut H, _: &mut Tx| {
                    // It comes to the place of the first command when that one goes.
                    if !settled::settled(s, "running-all") {
                        return;
                    }
                    let lists = &mut s.projects_mut().background.lists;
                    if !lists.remove(&of) {
                        lists.insert(of.clone());
                    }
                });
            let turn = settled::follow::<H>(turn, "running-all".into());
            let head = row().w_full().gap(space::S).items_center().child(bits::note(look, words).grow(1.0)).child(turn);
            let rows = open.then(|| several.iter().map(|one| command(s, one, "")).collect::<Vec<_>>());
            col().child(head).children(rows.into_iter().flatten())
        }
    };
    let all = all.key(format!("running-{session}")).role("status").w_full().shrink_by(0.0).gap(space::XS);
    Some(all.px(space::L).py(space::XS))
}

/// One command: what it is, and its buttons. An agent wrote it.
fn command<H: ProjectsHost>(s: &H, one: &Background, says: &str) -> El {
    let look = s.look();
    let shown = s.projects().background.outputs.get(&one.id);
    let stops = s.projects().background.stopping.values().any(|id| *id == one.id);
    // A second line isn't what the first one says, such as a comment.
    let line = look::plain(&types::unseen::name(one.command.trim()));
    let words = rune::text(line.clone()).font(text::CODE).color(look.text).truncate().min_w(0.0).shrink();
    let show = asks::small(look, &format!("show-{}", one.id), if shown.is_some() { "Hide" } else { "Show" });
    let show =
        show.label(format!("{} what it wrote: {line}", if shown.is_some() { "Hide" } else { "Show" })).on_press({
            let (id, session) = (one.id.clone(), one.session.clone());
            move |s: &mut H, _: &mut Tx| {
                let outputs = &mut s.projects_mut().background.outputs;
                if outputs.remove(&id).is_none() {
                    outputs.insert(id.clone(), Output { session: session.clone(), ..Output::default() });
                }
            }
        });
    let says_stop = if stops { "Stopping\u{2026}" } else { "Stop" };
    let key = format!("end-{}", one.id);
    let stop = asks::small(look, &key, says_stop);
    let stop = stop.label(format!("{says_stop} {line}")).help("Ends it, and tells the agent that you did").on_press({
        let (id, session, key) = (one.id.clone(), one.session.clone(), key.clone());
        move |s: &mut H, _: &mut Tx| {
            // The second of two clicks.
            if s.projects().background.stopping.values().any(|stopping| *stopping == id) {
                return;
            }
            // Another command stood here a moment ago, and the click may be meant for that one.
            if !settled::settled(s, &key) {
                return settled::miss(s, &id, &key);
            }
            if s.store().offline.is_some() {
                return s.say("The server can't be reached, so nobody can stop the command.".into());
            }
            let ticket = s.send(Command::StopBackground { session: session.clone(), id: id.clone() });
            s.projects_mut().background.stopping.insert(ticket, id.clone());
        }
    });
    let stop = settled::follow::<H>(stop, key);
    let missed = settled::missed(s, &one.id).map(|words| bits::note(look, words).color(look.waits));
    let label = (!says.is_empty()).then(|| bits::note(look, says).nowrap().shrink_by(0.0));
    let line = row().w_full().gap(space::S).items_center().children(label).child(words).child(rune::spacer());
    col()
        .key(format!("running-{}", one.id))
        .w_full()
        .gap(space::XS)
        .child(line.child(show).child(stop))
        .children(missed)
        .children(shown.map(|output| written(s, one, output)))
}

/// The whole command, and the end of what it wrote.
fn written<H: ProjectsHost>(s: &H, one: &Background, output: &Output) -> El {
    let look = s.look();
    let (words, cut) = match &output.text {
        None => ("Loading", false),
        Some(Err(why)) => (why.as_str(), false),
        Some(Ok((words, _))) if words.trim().is_empty() => ("It has written nothing yet.", false),
        Some(Ok((words, cut))) => (words.trim_end(), *cut),
    };
    let cut = cut.then(|| bits::note(look, "The beginning is left out"));
    let code = |words: &str| {
        let words = look::plain(&types::unseen::spelled(words));
        rune::text(words).font(text::CODE).selectable(true).wrap_anywhere().w_full()
    };
    col()
        .key(format!("wrote-{}", one.id))
        .label("What the command wrote")
        .w_full()
        .max_h(HIGH)
        .scroll(ScrollSpec::stick_bottom())
        .padding(space::S)
        .gap(space::XS)
        .radius(corner::ROW)
        .fill(look.sunken)
        .border(size::LINE, look.line)
        .child(code(one.command.trim()).color(look.muted))
        .children(cut)
        .child(code(words).color(look.text))
}
