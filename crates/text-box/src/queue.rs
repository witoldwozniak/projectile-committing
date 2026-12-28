//! What waits above the text box: the messages for the agent, in their order, and those that didn't get to it.

use look::{Look, corner, size, space, text};
use rune::{El, Icon, Tx, col, el, icon, row};
use rune_theme_opencode::icons;
use types::Command as Ask;
use types::agents::{Waiting, When};

use crate::draft::NOT_SENT;
use crate::menu::first_line;
use crate::{TextBoxHost, for_touch, least, pressable, small_button, submit};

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

/// The messages that didn't get to the agent and found the text box in use. `None` when there are none.
pub(crate) fn unsent<H: TextBoxHost>(s: &H, session: &str) -> Option<El> {
    let unsent = s.text_box().draft(session)?.waiting();
    if unsent.is_empty() {
        return None;
    }
    let look = s.look();
    let rows = unsent.iter().enumerate().map(|(at, unsent)| {
        let button = |what: &str, words: &str, help: &str, does: fn(&mut H, &str, usize, &mut Tx)| {
            let here = session.to_owned();
            small_button(look, &format!("{what}-{session}-{at}"), words)
                .shrink_by(0.0)
                .help(help.to_owned())
                .on_press(move |s: &mut H, tx: &mut Tx| does(s, &here, at, tx))
        };
        let buttons = vec![
            button("edit", "Edit", "Put it into the text box. What is there waits here", submit::bring_unsent),
            button("again", "Send again", "Send it as it is", submit::send_again),
            button("discard", "Discard", "Throw it away", |s, session, at, _| {
                let draft = s.text_box_mut().draft_mut(session).expect("it is drawn");
                draft.take_unsent(at);
            }),
        ];
        let written = &unsent.written;
        let words = if written.text.trim().is_empty() { "Files" } else { &written.text };
        let why = rune::text(unsent.why.trim_start_matches(NOT_SENT).to_owned())
            .font(text::SMALL)
            .color(look.failed)
            .truncate()
            .min_w(0.0);
        entry(look, format!("unsent-{session}-{at}"), words, written.files.len(), why.shrink_by(1000.0), buttons)
            .help(unsent.why.clone())
    });
    Some(panel(look, "unsent", session, "Not sent".into(), None, rows.collect()))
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
        pressable(look, &format!("{what}-{session}-{id}"))
            .size(least(look, 24.0), least(look, 24.0))
            .shrink_by(0.0)
            .center()
            .label(says.to_owned())
            .help(says.to_owned())
            .child(glyph)
            .on_press(move |s: &mut H, tx: &mut Tx| does(s, &session, &id, tx))
    };
    let glyph = |glyph: &'static Icon| icon(glyph, 16.0).color(look.muted);
    let (here, message) = (session.to_owned(), id.clone());
    let send = small_button(look, &format!("move-{session}-{id}"), does).shrink_by(0.0).help(help).on_press(
        move |s: &mut H, _: &mut Tx| {
            s.send(Ask::Move { session: here.clone(), message: message.clone(), when: to });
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
    let row =
        entry(look, format!("waits-{session}-{id}"), &waits.message.text, waits.message.files.len(), note, buttons);
    if changing { row.fill(look.selected) } else { row }
}

/// A message in one of the lists: its first line, what there is to say about it, and what can be done with it.
fn entry(look: &Look, key: String, words: &str, files: usize, note: El, buttons: Vec<El>) -> El {
    let files = (files > 0).then(|| {
        row()
            .shrink_by(0.0)
            .items_center()
            .child(icon(&icons::FILE_DOCUMENT, 14.0).color(look.muted))
            .child(rune::text(files.to_string()).font(text::SMALL).color(look.muted))
    });
    let line = || row().w_full().items_center().gap(space::XS);
    let words = rune::text(first_line(words)).font(text::BODY).color(look.text).truncate().shrink();
    let words = [words].into_iter().chain(files).chain([note, rune::spacer()]);
    let row = col()
        .key(key)
        .role("listitem")
        .w_full()
        .h(row_height(look))
        .shrink_by(0.0)
        .justify_center()
        .px(space::S)
        .radius(corner::ROW)
        .hover(look.hover)
        .transition(look::motion::arrive());
    // Buttons for a finger leave no room for the words beside them.
    if for_touch(look) {
        row.child(line().children(words)).child(line().justify_end().children(buttons))
    } else {
        row.child(line().children(words.chain(buttons)))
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
