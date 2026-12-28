//! What waits above the text box: the messages for the agent, in their order, and those that didn't get to it.

use look::{Look, corner, size, space, text};
use rune::{El, Icon, Tx, col, el, icon, row};
use rune_theme_opencode::icons;
use types::Command as Ask;
use types::agents::{Waiting, When};

use crate::draft::{Draft, NOT_SENT, Stands, Unsent};
use crate::menu::first_line;
use crate::{TextBoxHost, choice, for_touch, least, pressable, small_button, submit};

/// `None` when nothing waits.
pub(crate) fn view<H: TextBoxHost>(s: &H, session: &str) -> Option<El> {
    let waiting = &s.store().talk(session)?.waiting;
    if waiting.is_empty() {
        return None;
    }
    let look = s.look();
    let works = s.store().works(session);
    let words = match (works, waiting.len()) {
        (true, 1) => "1 message waits".to_owned(),
        (true, count) => format!("{count} messages wait"),
        (false, _) => "The queue waits until you go on".to_owned(),
    };
    let here = session.to_owned();
    let go_on = (!works).then(|| {
        small_button(look, &format!("go-on-{session}"), "Go on").on_press(move |s: &mut H, _: &mut Tx| {
            s.send(Ask::GoOn { session: here.clone(), model: None, at: None });
        })
    });
    let changing = s.text_box().draft(session).and_then(|draft| draft.changing());
    let last = waiting.len() - 1;
    let rows = waiting.iter().enumerate();
    let rows = rows.map(|(at, waits)| {
        let this = changing == Some(waits.message.id.as_str());
        draw::<H>(look, session, waits, (at > 0, at < last), this).animate_layout()
    });
    Some(panel(look, "queue", session, words, go_on, rows.collect()))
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
    fn stand<H: TextBoxHost>(s: &mut H, session: &str, id: u64, stands: Stands) {
        s.text_box_mut().draft_mut(session).expect("it is drawn").stand(id, stands);
    }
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
            "Thrown away".into(),
            look.muted,
            vec![button("undo", "Undo", "Take it back", |s, session, id, _| stand(s, session, id, Stands::Waits))],
        ),
    };
    let written = &unsent.written;
    let words = if written.text.trim().is_empty() { "Files" } else { &written.text };
    // What is said about it has a line of its own: beside a long message there would be no room for it.
    let why = rune::text(why).font(text::SMALL).color(color).wrap().w_full().min_w(0.0).pb(space::XS);
    let with = choice::words(s, session, &unsent.pick.within(choice::now(s, session).permissions));
    let with = (!with.is_empty() && unsent.stands == Stands::Waits)
        .then(|| rune::text(format!("Goes out with {with}")).font(text::SMALL).color(look.muted).wrap().w_full());
    let below = col().w_full().child(why).children(with.map(|with| with.min_w(0.0).pb(space::XS)));
    entry(look, format!("unsent-{session}-{id}"), words, written.files.len(), None, Some(below), buttons)
}

/// Whether a click on a row is meant for it. The rows may have moved since the person aimed.
fn is_still<H: TextBoxHost>(s: &H, session: &str) -> bool {
    s.text_box().draft(session).is_none_or(Draft::is_still)
}

fn panel(look: &Look, name: &str, session: &str, words: String, button: Option<El>, rows: Vec<El>) -> El {
    let head = row()
        .w_full()
        .min_h(24.0)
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
        .scroll(rune::ScrollSpec::default())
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

/// `can`: whether it can go up and down.
fn draw<H: TextBoxHost>(look: &Look, session: &str, waits: &Waiting, can: (bool, bool), changing: bool) -> El {
    let id = &waits.message.id;
    let (says, to, does, help) = match waits.when {
        When::Now => ("next step", When::Queued, "Queue", "Keep it until the work is finished"),
        When::Queued => ("queued", When::Now, "Send now", "Send it into the work that goes on"),
    };
    let button = |what: &str, says: &str, glyph: El, does: fn(&mut H, &str, &str, &mut Tx)| {
        let (session, id) = (session.to_owned(), id.clone());
        // The arrows move the rows themselves and lose nothing, and are pressed several times in a row.
        let moves = matches!(what, "up" | "down");
        pressable(look, &format!("{what}-{session}-{id}"))
            .size(least(look, 24.0), least(look, 24.0))
            .shrink_by(0.0)
            .center()
            .label(says.to_owned())
            .help(says.to_owned())
            .child(glyph)
            .on_press(move |s: &mut H, tx: &mut Tx| {
                if moves || is_still(s, &session) {
                    does(s, &session, &id, tx);
                }
            })
    };
    let glyph = |glyph: &'static Icon| icon(glyph, 16.0).color(look.muted);
    let (here, message) = (session.to_owned(), id.clone());
    let send = small_button(look, &format!("move-{session}-{id}"), does).shrink_by(0.0).help(help).on_press(
        move |s: &mut H, _: &mut Tx| {
            if is_still(s, &here) {
                s.send(Ask::Move { session: here.clone(), message: message.clone(), when: to });
            }
        },
    );
    // The buttons of all rows stand below each other.
    let place = || el().size(least(look, 24.0), least(look, 24.0)).shrink_by(0.0);
    let up = glyph(&icons::CHEVRON_DOWN).rotate(std::f32::consts::PI);
    let up = button("up", "Move it up", up, |s, session, id, _| step(s, session, id, true));
    let down = glyph(&icons::CHEVRON_DOWN);
    let down = button("down", "Move it down", down, |s, session, id, _| step(s, session, id, false));
    let note = if changing { "in the text box" } else { says };
    let note = rune::text(note).font(text::SMALL).color(look.muted).truncate().shrink_by(1000.0).min_w(0.0);
    let buttons = vec![
        send,
        button("change", "Change it", glyph(&icons::EDIT), submit::start_change),
        if can.0 { up } else { place() },
        if can.1 { down } else { place() },
        button("back", "Take it back", glyph(&icons::CLOSE_SMALL), |s, session, id, _| {
            s.send(Ask::Withdraw { session: session.to_owned(), message: id.to_owned() });
        }),
    ];
    let row = entry(
        look,
        format!("waits-{session}-{id}"),
        &waits.message.text,
        waits.message.files.len(),
        Some(note),
        None,
        buttons,
    );
    if changing { row.fill(look.selected) } else { row }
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
            .child(icon(&icons::FILE_DOCUMENT, 14.0).color(look.muted))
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
