//! What waits above the text box: the messages for the agent, in their order, and those that didn't get to it.

use look::{Look, corner, size, space, text};
use rune::{El, Icon, Tx, col, el, icon, row};
use rune_theme_opencode::icons;
use types::Command as Ask;
use types::agents::{Waiting, When};

use crate::draft::{Draft, Later, NOT_SENT, NOT_TRIED, Stands, Unsent};
use crate::menu::first_line;
use crate::written::Attached;
use crate::{Asked, TextBoxHost, Written, choice, for_touch, least, pressable, small_button, submit};

/// `None` when nothing waits. The harness's own messages come first, then those that are kept here for it.
pub(crate) fn view<H: TextBoxHost>(s: &H, session: &str) -> Option<El> {
    let waiting = s.store().talk(session).map_or(&[][..], |talk| &talk.waiting);
    let draft = s.text_box().draft(session)?;
    let later = draft.later();
    let count = waiting.len() + later.len();
    if count == 0 {
        return None;
    }
    let look = s.look();
    let works = s.store().works(session);
    let words = match (works, count) {
        (true, 1) => "1 queued message".to_owned(),
        (true, count) => format!("{count} queued messages"),
        (false, 1) => "1 queued message, paused".to_owned(),
        (false, count) => format!("{count} queued messages, paused"),
    };
    let here = session.to_owned();
    let go_on = (!works).then(|| {
        small_button(look, &format!("go-on-{session}"), if count == 1 { "Send it" } else { "Send them" })
            .on_press(move |s: &mut H, tx: &mut Tx| submit::go_on(s, &here, tx))
    });
    let changes = |id: &str| draft.changing() == Some(id);
    let rows = waiting.iter().enumerate();
    let rows = rows.map(|(at, waits)| {
        draw::<H>(look, session, waits, (at > 0, at + 1 < waiting.len()), changes(&waits.message.id)).animate_layout()
    });
    let kept = later.iter().enumerate();
    let kept = kept.map(|(at, one)| {
        draw_later(s, session, one, (at > 0, at + 1 < later.len()), changes(&one.id)).animate_layout()
    });
    Some(panel(look, "queue", session, words, go_on, rows.chain(kept).collect()))
}

/// One that goes out with other choices once the agent is done.
fn draw_later<H: TextBoxHost>(s: &H, session: &str, later: &Later, can: (bool, bool), changing: bool) -> El {
    let look = s.look();
    let id = &later.id;
    let up_or_down = |s: &mut H, session: &str, id: &str, up: bool| {
        s.text_box_mut().draft_mut(session).into_iter().for_each(|draft| draft.move_later(id, up));
    };
    let buttons = tools::<H>(look, session, id, can, up_or_down, |s, session, id| {
        if let Some(Err(why)) = s.text_box_mut().draft_mut(session).map(|draft| draft.take_back_later(id)) {
            s.say(why.into());
        }
    });
    let with = choice::words(s, session, &later.pick);
    let when = if s.store().works(session) { "when the agent is done" } else { "when you send the queue" };
    let says = match (changing, with.is_empty()) {
        (true, _) => "In the text box".to_owned(),
        (_, true) => format!("Sent {when}"),
        (_, false) => format!("Sent {when}, with {with}"),
    };
    let says = rune::text(says).font(text::SMALL).color(look.muted).wrap().w_full().min_w(0.0).pb(space::XS);
    let written = &later.written;
    let words = if written.text.trim().is_empty() { "Files" } else { &written.text };
    let row = entry(look, format!("waits-{session}-{id}"), words, written.files.len(), None, Some(says), buttons);
    if changing { row.fill(look.selected) } else { row }
}

/// The messages that didn't get to the agent, or may not have, and wait beside the text box.
pub(crate) fn unsent<H: TextBoxHost>(s: &H, session: &str) -> Vec<El> {
    let look = s.look();
    let all = s.text_box().draft(session).map_or(&[][..], |draft| draft.listed());
    let (maybe, not): (Vec<&Unsent>, Vec<&Unsent>) = all.iter().partition(|unsent| unsent.maybe.is_some());
    let list = |name: &str, words: &str, list: Vec<&Unsent>| {
        let rows: Vec<El> = list.into_iter().map(|unsent| didnt_arrive(s, session, unsent)).collect();
        (!rows.is_empty()).then(|| panel(look, name, session, words.into(), None, rows))
    };
    [list("unsent", "Not sent", not), list("maybe", "Maybe sent", maybe)].into_iter().flatten().collect()
}

/// The name of the list of [`left`].
const LEFT: &str = "left";

/// What was written in `session` and nobody received, for the time while that has no text box: whole, to copy or to throw
/// away. The agent doesn't get it from here.
pub fn left<H: TextBoxHost>(s: &H, session: &str) -> Option<El> {
    let look = s.look();
    let draft = s.text_box().draft(session)?;
    let row =
        |key: &str, written: &Written, why: &str, thrown: Option<u64>, discard: fn(&mut H, &str, u64), id: u64| {
            let button =
                |what: &str, says: &str| small_button(look, &format!("{what}-{session}-{key}"), says).shrink_by(0.0);
            let here = session.to_owned();
            let buttons = if let Some(id) = thrown {
                vec![button("undo", "Undo").on_press(move |s: &mut H, _: &mut Tx| {
                    if is_still(s, &here) {
                        stand(s, &here, id, Stands::Waits);
                    }
                })]
            } else {
                let words = written.text.clone();
                let copy = button("copy", "Copy").on_press(move |_: &mut H, tx: &mut Tx| tx.copy(words.clone()));
                let discard = button("discard", "Discard").on_press(move |s: &mut H, _: &mut Tx| {
                    if is_still(s, &here) {
                        discard(s, &here, id);
                    }
                });
                (!written.text.is_empty()).then_some(copy).into_iter().chain([discard]).collect()
            };
            let files: Vec<&str> = written.files.iter().map(|file| &*file.name).collect();
            let files = (!files.is_empty()).then(|| format!("With {}", files.join(", ")));
            let note = |words: String| rune::text(words).font(text::SMALL).color(look.muted).wrap_anywhere();
            let words = rune::text(written.text.clone()).font(text::BODY).color(look.text).selectable(true);
            let words = col().grow(1.0).min_w(0.0).child(words.wrap_anywhere()).children(files.map(note));
            row()
                .key(format!("left-{session}-{key}"))
                .role("listitem")
                .w_full()
                .shrink_by(0.0)
                .items_start()
                .gap(space::S)
                .px(space::S)
                .pb(space::XS)
                .child(words.child(note(why.to_owned())))
                .children(buttons)
        };
    let mut rows: Vec<El> = Vec::new();
    for unsent in draft.listed() {
        let thrown = unsent.is_thrown().then_some(unsent.id);
        let why = if thrown.is_some() { "Discarded" } else { &unsent.why };
        let discard = |s: &mut H, session: &str, id| stand(s, session, id, Stands::Thrown(None));
        rows.push(row(&unsent.id.to_string(), &unsent.written, why, thrown, discard, unsent.id));
    }
    let own = draft.written();
    if !own.is_empty() && draft.changing().is_none() {
        let why = draft.problem.as_deref().unwrap_or(NOT_TRIED);
        let why = &format!("{why} It is back in the text box when this agent asks you something.");
        rows.push(row("own", &own, why, None, |s, session, _| throw_away(s, session), 0));
    }
    // Whether it was sent is said for each of them: one may have arrived, and one was thrown away.
    let words = "What you wrote here".to_owned();
    (!rows.is_empty()).then(|| panel(look, LEFT, session, words, None, rows))
}

/// Throws away what is in the text box of `session`. For a while it can be taken back.
fn throw_away<H: TextBoxHost>(s: &mut H, session: &str) {
    s.text_box_mut().draft_mut(session).into_iter().for_each(Draft::throw_away);
}

fn stand<H: TextBoxHost>(s: &mut H, session: &str, id: u64, stands: Stands) {
    s.text_box_mut().draft_mut(session).into_iter().for_each(|draft| draft.stand(id, stands));
}

fn didnt_arrive<H: TextBoxHost>(s: &H, session: &str, unsent: &Unsent) -> El {
    let look = s.look();
    let id = unsent.id;
    let button = |what: &str, words: &str, help: &str, does: fn(&mut H, &str, u64, &mut Tx)| {
        let here = session.to_owned();
        small_button(look, &format!("{what}-{session}-{id}"), words).shrink_by(0.0).help(help.to_owned()).on_press(
            move |s: &mut H, tx: &mut Tx| {
                if is_still(s, &here) {
                    does(s, &here, id, tx);
                }
            },
        )
    };
    let whole = || unsent.why.trim_start_matches(NOT_SENT).to_owned();
    let (why, color, buttons) = match unsent.stands {
        Stands::Waits => (
            whole(),
            look.failed,
            vec![
                button("edit", "Edit", "Put it into the text box. What is there waits here", submit::bring_unsent),
                button("again", "Send again", "Send it as it is", submit::send_again),
                button("discard", "Discard", "Throw it away", |s, session, id, _| {
                    stand(s, session, id, Stands::Thrown(None));
                }),
            ],
        ),
        Stands::Asks => (
            "The agent may have it already, and would get it twice.".into(),
            look.failed,
            vec![
                button("again", "Send it anyway", "Send it as it is", submit::send_again),
                button("not", "Cancel", "Leave it here", |s, session, id, _| stand(s, session, id, Stands::Waits)),
            ],
        ),
        Stands::Thrown(_) => (
            "Discarded".into(),
            look.muted,
            vec![button("undo", "Undo", "Bring it back", |s, session, id, _| stand(s, session, id, Stands::Waits))],
        ),
    };
    let written = &unsent.written;
    let words = if written.text.trim().is_empty() { "Files" } else { &written.text };
    // What is said about it has a line of its own: beside a long message there would be no room for it.
    let why = rune::text(why).font(text::SMALL).color(color).wrap().w_full().min_w(0.0).pb(space::XS);
    let with = choice::words(s, session, &unsent.pick.within(choice::now(s, session).permissions));
    let with = (!with.is_empty() && unsent.stands == Stands::Waits)
        .then(|| rune::text(format!("Will be sent with {with}")).font(text::SMALL).color(look.muted).wrap().w_full());
    let below = col().w_full().child(why).children(with.map(|with| with.min_w(0.0).pb(space::XS)));
    entry(look, format!("unsent-{session}-{id}"), words, written.files.len(), None, Some(below), buttons)
}

/// Whether a click on a row is meant for it. The rows may have moved since the person aimed.
fn is_still<H: TextBoxHost>(s: &H, session: &str) -> bool {
    s.text_box().draft(session).is_some_and(Draft::is_still)
}

fn panel(look: &Look, name: &str, session: &str, words: String, button: Option<El>, rows: Vec<El>) -> El {
    let head = row()
        .w_full()
        .min_h(size::LOW)
        .items_center()
        .px(space::S)
        .child(rune::text(words.clone()).font(text::SMALL).color(look.muted).truncate().shrink())
        .child(rune::spacer())
        .children(button);
    let list = col()
        .key(format!("{name}-{session}"))
        .role("list")
        .label(words)
        .w_full()
        .shrink()
        .max_h(4.5 * row_height(look))
        // The newest words stand last there, and are seen first.
        .scroll(rune::ScrollSpec { stick_bottom: name == LEFT })
        .children(rows);
    col()
        .key(format!("{name}-panel-{session}"))
        .w_full()
        .padding(space::XS)
        .radius(corner::ROW)
        .border(size::LINE, look.line)
        .fill(look.sunken)
        .child(head)
        .child(list)
}

fn row_height(look: &Look) -> f32 {
    if for_touch(look) { look.row + space::XL } else { look.row }
}

/// The buttons to change a message that waits, to move it, and to take it back. `can`: whether it can go up and down.
fn tools<H: TextBoxHost>(
    look: &Look,
    session: &str,
    id: &str,
    can: (bool, bool),
    moves: fn(&mut H, &str, &str, bool),
    back: fn(&mut H, &str, &str),
) -> Vec<El> {
    let button = |what: &str, says: &str, glyph: El| {
        pressable(look, &format!("{what}-{session}-{id}"))
            .size(least(look, size::LOW), least(look, size::LOW))
            .shrink_by(0.0)
            .center()
            .label(says.to_owned())
            .help(says.to_owned())
            .child(glyph)
    };
    let glyph = |glyph: &'static Icon| icon(glyph, size::SIGN).color(look.muted);
    let here = || (session.to_owned(), id.to_owned());
    // The buttons of all rows stand below each other.
    let place = || el().size(least(look, size::LOW), least(look, size::LOW)).shrink_by(0.0);
    // The arrows move the rows themselves and lose nothing, and are pressed several times in a row.
    let step = |what: &str, says: &str, glyph: El, up: bool| {
        let (session, id) = here();
        button(what, says, glyph).on_press(move |s: &mut H, _: &mut Tx| moves(s, &session, &id, up))
    };
    let up = glyph(&icons::CHEVRON_DOWN).rotate(std::f32::consts::PI);
    let up = step("up", "Move it up", up, true);
    let down = step("down", "Move it down", glyph(&icons::CHEVRON_DOWN), false);
    let (changes, takes) = (here(), here());
    let change = button("change", "Edit it", glyph(&icons::EDIT)).on_press(move |s: &mut H, tx: &mut Tx| {
        if is_still(s, &changes.0) {
            submit::start_change(s, &changes.0, &changes.1, tx);
        }
    });
    let back =
        button("back", "Remove from the queue", glyph(&icons::CLOSE_SMALL)).on_press(move |s: &mut H, _: &mut Tx| {
            if is_still(s, &takes.0) {
                back(s, &takes.0, &takes.1);
            }
        });
    vec![change, if can.0 { up } else { place() }, if can.1 { down } else { place() }, back]
}

/// `can`: whether it can go up and down.
fn draw<H: TextBoxHost>(look: &Look, session: &str, waits: &Waiting, can: (bool, bool), changing: bool) -> El {
    let id = &waits.message.id;
    let (says, to, does, help) = match waits.when {
        When::Now => ("sends next", When::Queued, "Queue", "Send it when the agent is done"),
        When::Queued => ("queued", When::Now, "Send now", "The agent reads it while it works"),
    };
    let (here, message) = (session.to_owned(), id.clone());
    let send = small_button(look, &format!("move-{session}-{id}"), does).shrink_by(0.0).help(help).on_press(
        move |s: &mut H, _: &mut Tx| {
            if is_still(s, &here) {
                s.send(Ask::Move { session: here.clone(), message: message.clone(), when: to });
            }
        },
    );
    let note = if changing { "in the text box" } else { says };
    let note = rune::text(note).font(text::SMALL).color(look.muted).truncate().shrink_by(1000.0).min_w(0.0);
    let tools = tools::<H>(look, session, id, can, step, withdraw);
    let buttons = [send].into_iter().chain(tools).collect();
    let row = entry(
        look,
        format!("waits-{session}-{id}"),
        &types::naming::shown(&waits.message.text),
        waits.message.files.len(),
        Some(note),
        None,
        buttons,
    );
    if changing { row.fill(look.selected) } else { row }
}

/// Takes a message out of the queue. Once the harness has let go of it, it is here again: nobody else has its words.
fn withdraw<H: TextBoxHost>(s: &mut H, session: &str, id: &str) {
    let waiting = s.store().talk(session).map_or(&[][..], |talk| &talk.waiting);
    let Some(message) = waiting.iter().map(|waiting| &waiting.message).find(|message| message.id == id) else { return };
    let files = message.files.iter().cloned().map(Attached::from).collect();
    let written = Written { files, ..Written::sent(&message.text) };
    let ticket = s.send(Ask::Withdraw { session: session.to_owned(), message: id.to_owned() });
    s.text_box_mut().asked.insert(ticket, Asked::Withdraw { session: session.to_owned(), written });
}

/// A message in one of the lists: its first line, what there is to say about it, and what can be done with it.
/// `below` has a line of its own.
fn entry(
    look: &Look,
    key: String,
    words: &str,
    files: usize,
    note: Option<El>,
    below: Option<El>,
    buttons: Vec<El>,
) -> El {
    let files = (files > 0).then(|| {
        row()
            .shrink_by(0.0)
            .items_center()
            .child(icon(&icons::FILE_DOCUMENT, size::SMALL_SIGN).color(look.muted))
            .child(rune::text(files.to_string()).font(text::SMALL).color(look.muted))
    });
    let line = || row().w_full().items_center().gap(space::XS);
    let words = rune::text(first_line(words)).font(text::BODY).color(look.text).truncate().shrink();
    let words = [words].into_iter().chain(files).chain(note).chain([rune::spacer()]);
    let row = col()
        .key(key)
        .role("listitem")
        .w_full()
        .min_h(row_height(look))
        .shrink_by(0.0)
        .justify_center()
        .px(space::S)
        .radius(corner::ROW)
        .hover(look.hover)
        .transition(look::motion::arrive());
    // Buttons for a finger leave no room for the words beside them.
    if for_touch(look) {
        row.child(line().children(words)).children(below).child(line().justify_end().children(buttons))
    } else {
        row.child(line().children(words.chain(buttons))).children(below)
    }
}

/// Moves the message `id` by one place.
fn step<H: TextBoxHost>(s: &mut H, session: &str, id: &str, up: bool) {
    let waiting = s.store().talk(session).map_or(&[][..], |talk| &talk.waiting);
    let mut messages: Vec<String> = waiting.iter().map(|waiting| waiting.message.id.clone()).collect();
    // The agent may have read it since the button was drawn.
    let Some(at) = messages.iter().position(|message| message == id) else { return };
    let to = if up { at.checked_sub(1) } else { Some(at + 1).filter(|to| *to < messages.len()) };
    let Some(to) = to else { return };
    messages.swap(at, to);
    s.send(Ask::Order { session: session.to_owned(), messages });
}
