//! The rows of a conversation, and only those that can be seen. What is read stands in a column at the left that is no
//! wider than the eye follows ([`text::MEASURE`]). What needs the width takes it: code, changes and tables.

use std::rc::Rc;
use std::sync::Arc;

use host::{Beside, Place};
use look::{Look, Mark, Ringed, corner, motion, size, space, text};
use rune::{El, GrowthSpec, KeyEvent, PopupItem, ScrollSpec, SelectionChange, Tx, col, el, icon, row};
use rune_kit::markdown::{CodeFrame, Highlight};
use rune_kit::{Kit, Markdown, MarkdownStyle, TextArea};
use rune_theme_opencode::icons as shared;
use types::tracker::{Author, Content, MessageRef};
use types::{
    Command, Compaction, Failure, Item, Message, Outcome, Part, Reply, State as Doing, StepState, Talk, UserMessage,
    naming,
};

use crate::actions::{self, On};
use crate::bounds;
use crate::files::Files;
use crate::links::{self, Leads};
use crate::page::{Goes, News, Page, Row, Sight, Told, Turn, What, is_answered, place, said, when};
use crate::state::{Asks, Kind, Older, Picked, Room, Step, Way, Writing};
use crate::steps::{self, dots, files, lines, step};
use crate::{ConversationHost, dense, icons, offset, ours, state};

/// How close the top has to be for older messages to be asked for: a few screens, so that they are there in time.
const NEAR_TOP: f32 = 1500.0;
/// So far above the end, the button that leads back to it shows.
const BEHIND: f32 = 400.0;
/// How many steps of a turn are drawn before one asks for all of them.
const STEPS: usize = 40;
/// How many lines of a long message of the person are drawn before one asks for all of it.
const FOLDED: usize = 20;
/// A message that is only so many lines longer is drawn whole: the button would take about as much room.
const SLACK: usize = 5;
/// Names what the menu of selected words adds.
const MORE: &str = "more";
/// The widest that a card gets: as wide as the words above it, so that both end at the same place.
const CARD: f32 = text::MEASURE;

/// What all rows of one conversation are drawn with. It is made once for each frame that changes something.
pub(crate) struct Drawing {
    pub session: Rc<str>,
    pub kit: Arc<Kit>,
    look: Look,
    style: MarkdownStyle,
    page: Page,
    /// Only the messages show, and the work behind them where the user opened it.
    only_messages: bool,
    offset: i32,
    /// The agent's name, when a message doesn't say it.
    pub agent: String,
    /// From [`host::Host::focused_link`].
    link: Option<(String, String)>,
    /// The key of the button that code was copied with just now.
    copied: Option<String>,
    /// The message in which words are marked, and those words.
    marked: Option<(String, Vec<String>)>,
    files: Rc<Files>,
}

/// The key of the first word that is marked in the message `id`.
pub(crate) fn first_mark(id: &str) -> String {
    format!("mark-{id}")
}

/// How Markdown looks in a message. Under the pointer the whole message gets lighter, about as light as the ground that code
/// and the heads of tables have elsewhere, so here they stand on a darker one. The frame of code comes from [`with_head`].
///
/// Paragraphs, headings, lists and quotes are as wide as one can follow. A table is as wide as what stands in it, up to
/// the width of the chat.
fn markdown_style(look: &Look, kit: &Kit) -> MarkdownStyle {
    let mut kit = kit.clone();
    kit.c.layer_01 = look.sunken;
    let none = rune::Color::TRANSPARENT;
    let style = look::markdown(&kit).code_block(none, none).code_block_padding(space::M, space::S);
    style.body_font(text::PROSE).prose_width(text::MEASURE)
}

/// Words that aren't Markdown, as wide as those that are.
fn read(words: El) -> El {
    words.max_w(text::MEASURE)
}

/// How wide a block of code or of changes is at most: as wide as the words around it, and as much wider as its longest
/// line needs. So short code ends where the words end, and long code gets the width of the chat before it scrolls.
pub(crate) fn room_for(source: &str) -> f32 {
    /// A tab stands for up to so many letters.
    const TAB: usize = 8;
    let letters = |line: &str| line.chars().map(|c| if c == '\t' { TAB } else { 1 }).sum::<usize>();
    // Two letters more, so that no line scrolls for the width of a wide sign.
    let longest = source.lines().map(letters).max().unwrap_or(0) + 2;
    let needs = longest as f32 * text::CODE_LETTER * text::CODE.size + 2.0 * (space::M + size::LINE);
    needs.max(text::MEASURE)
}

/// The key of the list of the rows in the chat of `session`.
pub(crate) fn rows_key(session: &str) -> String {
    format!("rows-{session}")
}

pub fn view_key(session: &str) -> String {
    format!("conversation-{session}")
}

/// What scrolls.
pub(crate) fn list_key(session: &str) -> String {
    format!("messages-{session}")
}

/// The messages of `session`, which scroll and take all the room they get. The same view is used in the chat and for a
/// thread on the display, also both at once, so every key in it names the session or the message.
pub fn view<H: ConversationHost>(s: &H, session: &str) -> El {
    let look = s.look();
    let room = s.conversation().room(session);
    let offset = offset(s);
    let sight = state::sight(s, session);
    let kit = look.kit();
    let known = s.store().session(session);
    let agent = known.and_then(|session| session.agent.clone());
    let directory = known.map(|session| session.directory.clone()).unwrap_or_default();
    let d = Rc::new(Drawing {
        session: session.into(),
        style: markdown_style(look, &kit),
        kit: Arc::clone(&kit),
        look: *look,
        page: Page::new(&state::source(s, session), sight, room.news.as_deref(), offset),
        only_messages: matches!(sight, Sight::Words(_)),
        offset,
        agent: agent.unwrap_or_else(|| "agent".into()),
        files: s.conversation().files(s.store(), session, &directory),
        copied: room.copied.as_ref().map(|(key, _)| key.clone()),
        marked: s
            .conversation()
            .marked
            .as_ref()
            .filter(|marked| marked.on.session == session)
            .map(|marked| (marked.on.message.clone(), marked.words.clone())),
        link: s.focused_link().map(|(path, to)| (path.to_owned(), to.to_owned())),
    });
    let (keys, rows, count) = (Rc::clone(&d), Rc::clone(&d), d.page.rows.len());
    let (near, tail, chosen) = (session.to_owned(), session.to_owned(), list_key(session));
    let (sized, scrolled) = (session.to_owned(), session.to_owned());
    let list = col()
        .key(rows_key(session))
        .w_full()
        .selection_group(true)
        .growth(GrowthSpec { spring: motion::GROW, ..GrowthSpec::default() })
        .virtual_rows_key_with(
            count,
            72.0,
            move |_: &H, at, emit| emit(keys.page.rows.get(at).map_or("", |row| &row.key)),
            move |s: &H, at| rows.page.rows.get(at).map_or_else(el, |row| main_row(s, &rows, row)),
        )
        // New messages would scroll away what was selected.
        .on_selection_change(move |_: &mut H, change: &SelectionChange, tx: &mut Tx| {
            if !change.dragging() && change.selection().is_some_and(|chosen| !chosen.text().is_empty()) {
                tx.release_stick_bottom(chosen.clone());
            }
        });
    let new = room
        .seen
        .as_deref()
        .zip(s.store().talk(session))
        .map_or(0, |(seen, talk)| new_since(&d.page, talk, sight, seen));
    let scrolls = col()
        .key(list_key(session))
        .label("Messages")
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .scroll(ScrollSpec::stick_bottom())
        // What Tab goes to stops with its whole ring in sight, and not behind "Jump to the newest".
        .scroll_margin(if room.behind { look.row + 2.0 * space::M } else { size::RING })
        .focusable(true)
        .tab_index(-1)
        .no_focus_ring()
        .on_near_top_if(NEAR_TOP, move |s: &mut H, is| state::near_top(s, &near, is))
        .on_scroll_tail_gap_if(BEHIND, move |s: &mut H, is| {
            std::mem::replace(&mut s.conversation_mut().room_mut(&tail).behind, is) != is
        })
        .on_scroll_offset_state(move |_: &mut H, _, tx: &mut Tx| state::note_top::<H>(&scrolled, tx))
        .on_layout_tx(move |s: &mut H, [_, _, w, h], tx: &mut Tx| {
            let known = std::mem::replace(&mut s.conversation_mut().room_mut(&sized).size, (w, h));
            // Which messages are long depends on the width, so the first time they are drawn once more.
            if known.0 > 0.0 {
                tx.live_only();
            }
        })
        .child(top(s, session, room, &d.page))
        .child(list)
        .child(works::<H>(s, &d));
    col()
        .key(view_key(session))
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .w_full()
        .fill(look.chat)
        .child(scrolls)
        .children(room.asks.as_ref().map(|asks| overwrites::<H>(s, asks)))
        .children(hidden::<H>(s, session, &d.page).filter(|_| room.asks.is_none()))
        .children(room.behind.then(|| to_the_end::<H>(s, session, new)))
        .children(room.leads_to.as_ref().map(|to| leads_to::<H>(s, session, to)))
        .children(actions::menu(s, session, &kit))
}

/// What stands above the oldest message that is here.
fn top<H: ConversationHost>(s: &H, session: &str, room: &Room, page: &Page) -> El {
    let look = s.look();
    let note =
        |words: &str| rune::text(words.to_owned()).font(text::SMALL).color(look.muted).wrap().shrink().min_w(0.0);
    let bar = row().key(format!("top-{session}")).w_full().shrink_by(0.0).px(space::L).py(space::M).gap(space::M);
    let bar = bar.items_center().no_scroll_anchor();
    let talk = s.store().talk(session);
    let again = |key: String, does: fn(&mut H, &str)| {
        let session = session.to_owned();
        look::button(look, &key, "Try again").on_press(move |s: &mut H, _: &mut Tx| does(s, &session))
    };
    match talk {
        Some(talk) if talk.loaded => match &room.older {
            _ if !talk.older && talk.messages.is_empty() => bar.child(note("Nothing was said here yet.")),
            _ if !talk.older && page.rows.is_empty() && page.leaves_out => {
                let session = session.to_owned();
                let button = look::button(look, &format!("all-work-{session}"), "Show its work");
                bar.child(note("The agent has said nothing here yet."))
                    .child(button.on_press(move |s: &mut H, _: &mut Tx| state::show_work(s, &session, true)))
            }
            _ if !talk.older => bar.child(note("The conversation begins here.")),
            Older::Refused(why) => bar.child(note(&format!("The messages before these didn't load: {why}"))).child(
                again(format!("older-again-{session}"), |s, session| {
                    s.conversation_mut().room_mut(session).older = Older::Idle;
                    state::ask_older(s, session);
                }),
            ),
            Older::Asked(_) => bar.child(note("Loading the messages before these")).child(dots(look)),
            Older::Idle | Older::Arrived => bar.child(note("There are older messages.")),
        },
        Some(Talk { problem: Some(why), .. }) => bar.child(note(&format!("The messages didn't load: {why}"))).child(
            again(format!("load-again-{session}"), |s, session| {
                s.send(Command::Reload { session: session.to_owned() });
            }),
        ),
        _ if s.store().session(session).is_some() => bar.child(note("Loading the messages")).child(dots(look)),
        _ => bar.child(note("Nothing was said here yet.")),
    }
}

/// What the user went back over, until the next message.
fn hidden<H: ConversationHost>(s: &H, session: &str, page: &Page) -> Option<El> {
    let look = s.look();
    let words = match (page.hidden, page.hidden_older) {
        (0, false) => return None,
        (count, true) => format!("At least {count} messages are hidden, and older ones are being counted."),
        (1, false) => "1 message is hidden.".to_owned(),
        (count, false) => format!("{count} messages are hidden."),
    };
    let words = format!("{words} They are deleted when you send your next message.");
    let back = session.to_owned();
    let words = rune::text(words).font(text::SMALL).color(look.muted).wrap().shrink().min_w(0.0);
    let button = look::button(look, &format!("undo-rewind-{session}"), "Bring them back");
    let button = button.on_press(move |s: &mut H, _: &mut Tx| actions::undo_rewind(s, &back));
    let bar = row().key(format!("hidden-{session}")).mx(space::L).my(space::S).padding(space::M).gap(space::M);
    let bar = bar.items_center().radius(corner::ROW).fill(look.sunken).transition(motion::arrive());
    Some(bar.child(words.grow(1.0)).child(button))
}

/// How high the list of files can be before it scrolls, and how many of a kind are named.
const FILES: f32 = 200.0;
const NAMED: usize = 100;

/// Asks what to do when a step back or forth would overwrite files. It has the words and the order of the text box's list
/// for `/rewind`, and stands in the chat until it is answered. It doesn't take the keyboard by itself.
fn overwrites<H: ConversationHost>(s: &H, asks: &Asks) -> El {
    let look = s.look();
    let session = asks.step.session.as_str();
    let head = |words: &str| {
        let words = rune::text(words.to_owned()).font(text::SMALL).color(look.muted).wrap().shrink().min_w(0.0);
        row().w_full().px(space::S).pt(space::S).pb(space::XS).child(words)
    };
    let list = |title: &str, files: &[String]| {
        let line = |words: String, color| {
            let words = rune::text(words).font(text::BODY).color(color).selectable(true).wrap_anywhere();
            row().w_full().px(space::S).child(words.shrink().min_w(0.0))
        };
        let more = files.len().saturating_sub(NAMED);
        let more = (more > 0).then(|| line(format!("and {more} more"), look.muted));
        let named = files.iter().take(NAMED).map(|file| line(file.clone(), look.text));
        col().w_full().shrink_by(0.0).gap(space::XS).child(head(title)).children(named).children(more)
    };
    let yours = (!asks.files.is_empty()).then(|| list("Changed since", &asks.files));
    let unclear = (!asks.unclear.is_empty()).then(|| list("You or the agent changed these since", &asks.unclear));
    let leaves_out = (!asks.stays.is_empty()).then(|| list("These files stay as they are now", &asks.stays));
    let overwrites = !asks.files.is_empty() || !asks.unclear.is_empty();
    let choice = |name: &str, title: &str, says: &str, color| {
        let label = [title, says].join(" ").trim().to_owned();
        let says = (!says.is_empty()).then(|| rune::text(says.to_owned()).font(text::SMALL).color(color));
        row()
            .key(format!("{name}-{session}"))
            .role("button")
            .label(label)
            .focusable(true)
            .press_on_return()
            .w_full()
            .min_h(look.row)
            .px(space::S)
            .gap(space::S)
            .items_center()
            .radius(corner::ROW)
            .hover(look.hover)
            .ring(look)
            .child(rune::text(title.to_owned()).font(text::BODY).color(look.text).nowrap())
            .children(says.map(|says| says.truncate().shrink().min_w(0.0)))
    };
    let stays = session.to_owned();
    let close = move |s: &mut H, _: &mut Tx| s.conversation_mut().room_mut(&stays).asks = None;
    let stays = session.to_owned();
    let leaves = move |s: &mut H, tx: &mut Tx| {
        if state::can_answer(s, &stays) {
            close(s, tx);
        }
    };
    let leave = choice("leave-files", "Cancel", "", look.muted).on_press(leaves.clone());
    let step = |step: Step| {
        move |s: &mut H, _: &mut Tx| {
            if state::can_answer(s, &step.session) {
                actions::go(s, step.clone());
            }
        }
    };
    let keeps = if let Way::Back { to, words, attached, .. } = &asks.step.way {
        let (to, words, attached) = (to.clone(), words.clone(), attached.clone());
        let way = Way::Back { to, files: false, words, attached, typed: false };
        let row = choice("keep-files", "Keep the files as they are", "Only the messages are removed", look.muted);
        Some(row.on_press(step(Step { way, ..asks.step.clone() })))
    } else {
        None
    };
    let anyway = match (asks.nothing, overwrites) {
        (true, _) => None,
        (false, true) => Some(choice("overwrite", "Overwrite the files", "What is in them now is lost", look.waits)),
        (false, false) => {
            Some(choice("overwrite", "Undo the other files", "They go back to what they were then", look.muted))
        }
    };
    let anyway = anyway.map(|row| row.on_press(step(Step { overwrite: true, ..asks.step.clone() })));
    let why = asks.nothing.then(|| {
        let why = "There is no older version of what the agent changed. That is so for what a thread changed, for \
                   files that Git ignores, without Git, and where Git can't read the whole folder.";
        let why = rune::text(why).font(text::SMALL).color(look.muted).wrap();
        row().w_full().px(space::S).pb(space::XS).child(why.shrink().min_w(0.0))
    });
    let files = col()
        .key(format!("files-{session}"))
        .w_full()
        .max_h(FILES)
        .pb(space::S)
        .scroll(ScrollSpec::default())
        .children(yours)
        .children(unclear)
        .children(leaves_out);
    let title = match (asks.nothing, overwrites) {
        (true, _) => "The file changes can't be undone",
        (false, true) => "Files would be overwritten",
        (false, false) => "Some file changes can't be undone",
    };
    let choices = col().w_full().focus_group().child(leave).children(keeps).children(anyway);
    let panel = col()
        .key(format!("overwrites-{session}"))
        .role("alertdialog")
        .label(title)
        .padding(space::XS)
        .radius(corner::MENU)
        .fill(look.raised)
        .border(size::LINE, look.selected)
        .transition(motion::arrive())
        .on_escape(leaves);
    el().w_full()
        .px(space::L)
        .py(space::S)
        .child(panel.w_full().child(head(title)).children(why).child(choices).child(files))
}

/// `new`: how many answers came since the newest messages were in sight.
fn to_the_end<H: ConversationHost>(s: &H, session: &str, new: usize) -> El {
    let list = list_key(session);
    let says = if new == 0 { "Jump to the newest".to_owned() } else { format!("Jump to the newest ({new} new)") };
    let button = look::button(s.look(), &format!("to-the-end-{session}"), &says);
    let button = button.border(size::LINE, s.look().line).press_scale(motion::PRESSED);
    // It lies over code as well, which has about the same color.
    let button = button.shadow(2.0, 10.0, rune::Color::BLACK.alpha(0.4));
    let button = button.on_press(move |_: &mut H, tx: &mut Tx| tx.scroll_to_bottom(list.clone()));
    let button = button.pin(None, None, Some(space::L), Some(space::M));
    button.transition(motion::arrive())
}

/// How many answers stand below the message `seen`.
fn new_since(page: &Page, talk: &Talk, sight: Sight, seen: &str) -> usize {
    // By their places, because the message can be one that no row shows.
    let seen = place(talk, seen);
    let is_new =
        |row: &&Row| matches!(&row.what, What::Turn(turn) if turn.first(talk, sight).is_some_and(|at| at > seen));
    page.rows.iter().filter(is_new).count()
}

/// How high an address can be before it scrolls.
const ADDRESS: f32 = 90.0;

/// Where a link leads, before it opens: for a finger, which can't rest on it, and for one that names another address.
fn leads_to<H: ConversationHost>(s: &H, session: &str, to: &Leads) -> El {
    let look = s.look();
    let (stays, opens, stay) = (session.to_owned(), session.to_owned(), to.address.clone());
    let close = move |s: &mut H, _: &mut Tx| s.conversation_mut().room_mut(&stays).leads_to = None;
    let line = |words: String| rune::text(words).selectable(true).wrap_anywhere();
    // The host decides whose page it is, so it stands alone and can't be pushed out of sight.
    let host = to.host.clone().map(|host| line(host).key(format!("host-{session}")).font(text::NAME).color(look.text));
    let careful = to.careful.clone().map(|words| line(words).font(text::BODY).color(look.waits));
    let whole = line(to.address.clone()).font(text::SMALL).color(look.muted);
    let open =
        look::button(look, &format!("open-link-{session}"), "Open it").on_press(move |s: &mut H, tx: &mut Tx| {
            s.conversation_mut().room_mut(&opens).leads_to = None;
            let other = tx.mods().cmd;
            s.follow(&opens, &stay, None, other, tx);
        });
    let stay = look::button(look, &format!("leave-link-{session}"), "Don't").on_press(close.clone());
    col()
        .key(format!("leads-to-{session}"))
        .role("alertdialog")
        .pin(Some(space::L), None, Some(space::L), Some(space::M))
        .padding(space::M)
        .gap(space::S)
        .radius(corner::MENU)
        .fill(look.raised)
        .border(size::LINE, look.line)
        .shadow(6.0, 20.0, rune::Color::BLACK.alpha(0.4))
        .transition(motion::arrive())
        .on_escape(close)
        .child(line("This link leads to".to_owned()).font(text::BODY).color(look.text))
        .children(host)
        .children(careful)
        .child(
            col()
                .key(format!("address-{session}"))
                .w_full()
                .max_h(ADDRESS)
                .scroll(ScrollSpec::default())
                .child(whole.w_full().shrink_by(0.0)),
        )
        .child(row().flex_wrap().gap(space::S).child(open).child(stay))
}

/// A button that is no higher than a line.
fn small_button(look: &Look, key: &str, words: &str) -> El {
    el().key(key.to_owned())
        .role("button")
        .label(words.to_owned())
        .focusable(true)
        .shrink_by(0.0)
        .h(dense(look, size::LOW))
        .px(space::S)
        .center()
        .radius(corner::ROW)
        .fill(look.raised)
        .hover(look.selected)
        .press_scale(motion::PRESSED)
        .ring(look)
        .child(rune::text(words.to_owned()).font(text::SMALL).color(look.text).nowrap())
}

/// What opens and closes: `inside` is there while any of it can be seen.
pub(crate) fn fold(key: String, open: bool, inside: Option<El>) -> El {
    let inside = inside.map(|inside| inside.w_full().shrink_by(0.0));
    el().key(key).w_full().clip_y().animated_height_auto(open, motion::FOLD).children(inside)
}

// Rows

fn main_row<H: ConversationHost>(s: &H, d: &Rc<Drawing>, one: &Row) -> El {
    let look = s.look();
    let day = one.day.map(|at| {
        let words = crate::when::day(at, s.now(), d.offset);
        let line = || el().h(size::LINE).grow(1.0).fill(look.line);
        let words = rune::text(words).font(text::SMALL).color(look.muted).nowrap();
        row().w_full().px(space::L).py(space::S).gap(space::S).items_center().child(line()).child(words).child(line())
    });
    let news = one.news.then(|| {
        let mark = new_mark(look);
        let line = el().h(size::LINE).grow(1.0).fill(look.news);
        row().key(format!("news-{}", d.session)).w_full().px(space::L).items_center().child(line).child(mark)
    });
    let row = col().w_full().children(day).children(news).child(message(s, d, one, &MAIN));
    if s.conversation().room(&d.session).is_fresh(&one.key) { row.transition(state::arrives()) } else { row }
}

fn new_mark(look: &Look) -> El {
    let mark = rune::text("NEW").font(text::BADGE).color(look.on_fill);
    el().shrink_by(0.0).px(6.0).py(2.0).radius(corner::ROW).fill(look.news).child(mark)
}

/// A row of the main chat, or of a reply thread.
fn message<H: ConversationHost>(s: &H, d: &Rc<Drawing>, one: &Row, room: &Frame) -> El {
    let Some(talk) = s.store().talk(&d.session) else { return el() };
    match (&one.what, at(talk, &one.what)) {
        (What::Turn(turn), _) => turn_row(s, d, talk, one, turn, room),
        (What::Told(told), _) => told_row(s, d, &one.key, told),
        (_, Some(Message::User(message))) => user_row(s, d, talk, message, room),
        (_, Some(Message::Notice(notice))) => {
            let kind = if notice.failed { Aside::Failed } else { Aside::Quiet };
            aside(s, &notice.id, &notice.text, kind, notice.about.clone().map(Place::Session))
        }
        (_, Some(Message::Compaction(compaction))) => compaction_row(s, d, compaction),
        _ => el(),
    }
}

fn at<'a>(talk: &'a Talk, what: &What) -> Option<&'a Message> {
    match what {
        What::User(at) | What::Notice(at) | What::Compaction(at) => talk.messages.get(*at),
        What::Turn(_) | What::Told(_) => None,
    }
}

/// How much room the picture beside a message and the edges take.
struct Frame {
    picture: f32,
    gap: f32,
    side: f32,
}

const MAIN: Frame = Frame { picture: size::PICTURE, gap: space::L, side: space::L };
/// In a reply thread, whose card is narrower.
const INNER: Frame = Frame { picture: 24.0, gap: space::S, side: space::XS };

/// The picture on the left and everything else beside it, with the bar of the message when the pointer is on it.
fn framed<H: ConversationHost>(
    s: &H,
    d: &Drawing,
    frame: &Frame,
    (key, id, also): (&str, Option<&str>, &[&str]),
    picture: El,
    inside: Vec<El>,
) -> El {
    let look = s.look();
    let marks = id.and_then(|id| d.page.marks.get(id));
    let above = marks.and_then(|marks| marks.answers.as_deref()).map(|on| answered(s, d, frame, on));
    let row = row()
        .w_full()
        .gap(frame.gap)
        .child(el().shrink_by(0.0).pt(2.0).child(picture))
        .child(col().grow(1.0).min_w(0.0).children(inside));
    let framed = col().w_full().px(frame.side).py(6.0).children(above).child(row).hover(look.hover);
    match id {
        Some(id) => touched(s, d, format!("message-{key}"), (id, also), framed),
        // In the same box, so that the row stays the same one when its first reply comes.
        None => col().w_full().child(framed).key(format!("message-{key}")),
    }
}

/// Makes `block` the message `id`: it shows the bar under the pointer, opens the menu, and stands out after a jump. The
/// key of a turn isn't that of its answer, because the answer changes while the agent works and the row has to stay.
/// `also` are the other replies of the turn that have no block of their own.
fn touched<H: ConversationHost>(s: &H, d: &Drawing, key: String, (id, also): (&str, &[&str]), block: El) -> El {
    let room = s.conversation().room(&d.session);
    let on = On::new(&d.session, id);
    let pointed = room.pointed.as_deref().is_some_and(|pointed| pointed == id || also.contains(&pointed));
    let shows = pointed || s.conversation().menu_on(&d.session, id).is_some();
    let bar = shows.then(|| actions::bar(s, &on, d.page.marks.get(id)));
    let flash = room.flash.as_ref().is_some_and(|(message, _)| message == id || also.contains(&message.as_str()));
    let (over, enter, right, tapped, asked) = (on.clone(), on.clone(), on.clone(), on.clone(), on.clone());
    let focused = key.clone();
    let block = if flash { block.fill(s.look().accent.alpha(0.22)) } else { block };
    // Holding a finger on words selects one and opens a small menu of its own, which leads on to this one. A right click
    // opens this one at once.
    let words = on.clone();
    let block = if pointed && room.by_mouse {
        block
    } else {
        block.selection_menu(
            |_: &H, _, menu| menu.separator().item(PopupItem::new(MORE, "More for this message")),
            move |s: &mut H, picked, from, _: &mut Tx| {
                if picked == MORE {
                    let at = from.point();
                    actions::open_all(s, &words, Some([at.x, at.y]));
                }
            },
        )
    };
    let selected = key.clone();
    col()
        .w_full()
        .child(block)
        .key(key)
        .motion(motion::TOUCH)
        .focusable(true)
        .tab_index(-1)
        .ring_inside(s.look())
        .on_hover_change(move |s: &mut H, is, _: &mut Tx| {
            let room = s.conversation_mut().room_mut(&over.0.session);
            if is {
                room.pointed = Some(over.0.message.clone());
                room.by_mouse = true;
            } else {
                room.pointed.take_if(|known| *known == over.0.message);
            }
        })
        .on_key(move |s: &mut H, ev: &KeyEvent, tx: &mut Tx| {
            // A button inside it has its own Enter.
            let here = tx.focused() == Some(&*focused);
            let opens = here && ev.key == rune::Key::Enter && ev.mods == rune::Mods::NONE;
            if opens {
                actions::open_all(s, &enter, None);
            }
            opens
        })
        .on_secondary_press(move |s: &mut H, at, tx: &mut Tx| {
            actions::open_on(s, &right, [at.x, at.y], Picked { words: selected_in(tx, &selected), link: None });
        })
        // For a screen reader, which reads a message with buttons in it by its parts and has none for the message itself.
        .a11y_action("actions", "What can be done with this message", move |s: &mut H, _: &mut Tx| {
            actions::open_all(s, &asked, None);
        })
        // A finger has no place over a message without touching it, so a tap shows the bar. Holding still selects text.
        .on_press(move |s: &mut H, tx: &mut Tx| {
            let room = s.conversation_mut().room_mut(&tapped.0.session);
            room.pointed = Some(tapped.0.message.clone());
            room.by_mouse &= !tx.touch_tap();
        })
        .role("group")
        .children(bar)
}

/// The words that are selected in the element `key`.
fn selected_in(tx: &Tx, key: &str) -> Option<String> {
    let selection = tx.text_selection()?;
    let is_here = selection.texts().iter().all(|text| text.path().split('/').any(|part| part == key));
    (is_here && !selection.text().trim().is_empty()).then(|| selection.text().to_owned())
}

/// The name, the label beside it, the time, and what the user keeps about the messages `ids` of the row.
fn heading<H: ConversationHost>(s: &H, d: &Drawing, who: &Who, time: String, ids: &[&str]) -> El {
    let look = s.look();
    let marks = || ids.iter().filter_map(|id| Some((*id, d.page.marks.get(*id)?)));
    // A press on what is kept takes it back or shows what there is.
    let sign = |key: String, says: String, glyph: &'static rune::Icon, color| {
        el().key(key)
            .role("button")
            .label(says.clone())
            .help(says)
            .focusable(true)
            .shrink_by(0.0)
            .size(dense(look, 20.0), dense(look, 20.0))
            .center()
            .radius(corner::ROW)
            .hover(look.selected)
            .ring(look)
            .child(icon(glyph, size::ARROW).color(color))
    };
    let keep = marks().find(|(_, marks)| !marks.bookmarks.is_empty()).map(|(id, _)| {
        let on = On::new(&d.session, id);
        sign(on.key("kept"), "You bookmarked this. Remove the bookmark".into(), &icons::BOOKMARK, look.accent)
            .on_press(move |s: &mut H, _: &mut Tx| actions::bookmark(s, &on))
    });
    let next = marks().flat_map(|(id, marks)| marks.reminders.iter().map(move |one| (id, one)));
    let remind = next.min_by_key(|(_, (_, _, at))| *at).map(|(id, (by, _, at))| {
        let on = On::new(&d.session, id);
        let time = format!("{} {}", crate::when::day(*at, s.now(), d.offset), crate::when::clock(*at, d.offset));
        let says = match by {
            Author::User => format!("You are reminded: {time}"),
            by => format!("{} set a reminder: {time}", author(s, by)),
        };
        sign(on.key("reminded"), says, &icons::CLOCK, look.waits)
            .on_press(move |s: &mut H, _: &mut Tx| actions::open(s, &on, Kind::Remind))
    });
    let name = rune::text(who.name.clone()).font(text::NAME).color(look.tint(&who.name).name);
    let corrected = marks().any(|(_, marks)| matches!(marks.edit, Some((_, Some(_)))));
    let time = if corrected { format!("{time} (edited)") } else { time };
    let time = (!time.is_empty()).then(|| rune::text(time).font(text::SMALL).color(look.muted).nowrap());
    row()
        .items_center()
        .gap(space::S)
        .child(name.truncate().shrink().min_w(0.0))
        .children(who.label.as_deref().map(|label| look::badge(look, label)))
        .children(time)
        .children(keep)
        .children(remind)
}

/// Who says something.
struct Who {
    name: String,
    /// The model, or that it is a program: it can call itself anything, also "You".
    label: Option<String>,
}

/// Stands for a name when it can't be told who wrote a message. It must never pass for the user's.
const NOBODY_KNOWS: &str = "Sent from another program";

/// What the message says, with its correction, or that it was deleted.
fn words<H: ConversationHost>(s: &H, d: &Drawing, id: &str, original: &str, live: bool) -> Vec<El> {
    let look = s.look();
    if let Some(writing) = s.conversation().room(&d.session).edits.get(id) {
        return vec![editor::<H>(s, d, id, writing)];
    }
    let small = |words: &str| rune::text(words.to_owned()).font(text::SMALL).color(look.muted);
    match d.page.marks.get(id).and_then(|marks| marks.edit.as_ref()) {
        Some((record, None)) => {
            let talk = s.store().talk(&d.session);
            let mine = talk.and_then(|talk| said_by(s, d, talk, id)) == Some(Author::User);
            let back = mine.then(|| {
                let record = record.clone();
                small_button(look, &format!("undelete-{id}"), "Bring it back")
                    .on_press(move |s: &mut H, _: &mut Tx| actions::undelete(s, &record))
            });
            vec![
                row()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap(space::S)
                    .child(small("This message was deleted."))
                    .children(back),
            ]
        }
        Some((_, Some(text))) => {
            let text = &naming::shown(text);
            let words = said_in::<H>(d, id, text);
            std::iter::once(drawn(d, words)).chain(disguised(look, text)).collect()
        }
        None => std::iter::once(markdown(s, d, id, original, live)).chain(disguised(look, original)).collect(),
    }
}

fn markdown<H: ConversationHost>(s: &H, d: &Drawing, id: &str, words: &str, live: bool) -> El {
    let view = said_in::<H>(d, id, words).streaming(live);
    let Some(fade) = s.conversation().room(&d.session).pace.fade(id, live, s.clock()) else { return drawn(d, view) };
    // A table opens downward, and that too would fall behind.
    drawn(d, view.reveal(fade).streaming_motion(fade > 0.0))
}

/// Each text would be a selection of its own. Without that, one goes on across messages.
fn drawn(d: &Drawing, words: Markdown) -> El {
    words.render(&d.style).w_full().selection_group(false)
}

/// Says where links lead that name another address.
fn disguised(look: &Look, words: &str) -> Option<El> {
    let found = links::disguised(words);
    let line = |(says, leads): (String, String)| {
        let words = format!("Careful: \u{201c}{says}\u{201d} leads to {leads}");
        read(rune::text(words).font(text::SMALL).color(look.waits).selectable(true).wrap_anywhere())
    };
    (!found.is_empty()).then(|| col().w_full().pt(space::XS).children(found.into_iter().map(line)))
}

/// What somebody said, as Markdown. Pictures in it show only their description, so nothing is fetched because an agent
/// wrote it.
fn said_in<H: ConversationHost>(d: &Drawing, id: &str, words: &str) -> Markdown {
    let session = Rc::clone(&d.session);
    let (look, coded, files) = (d.look, On::new(&d.session, id), Rc::clone(&d.files));
    let on = coded.clone();
    let ticked = d.copied.clone().filter(|copied| copied.starts_with(&coded.key("copy-code")));
    let key_of_frames = (format!("{:?}", look.sunken), look.row.to_bits(), ticked.clone());
    let careful: Vec<String> = links::disguised(words).into_iter().map(|(_, leads)| leads).collect();
    let key = format!("text-{id}");
    let link = d.link.as_ref().filter(|(path, _)| path.split('/').any(|part| part == key));
    let marked = d.marked.as_ref().filter(|(message, _)| message == id);
    let marks = marked.map(|(_, sought)| state::found_in(words, sought)).unwrap_or_default();
    let marks = marks.into_iter().enumerate().map(|(at, place)| {
        let mark = Highlight::new().bg(look.waits.alpha(0.35)).radius(2.0);
        (place, if at == 0 { mark.key(first_mark(id)) } else { mark })
    });
    let marks: Vec<_> = marks.collect();
    let words = &*bounds::within(words.trim());
    look::ringed_link(Markdown::new(words), &d.look, link.map(|(_, to)| &**to))
        .key(key)
        .highlights(marks)
        .selectable(true)
        .hard_breaks(true)
        .html_as_text(true)
        .wrap_anywhere(true)
        .scroll_wide(true)
        .diff_frame(|card, diff| card.w_full().max_w(room_for(diff.source)))
        .windowed(bounds::is_cut(words))
        // For a pointer that rests on it, and for a screen reader.
        .link_help(|address| Some(format!("Leads to {address}")))
        .code_link(look.link, move |code| files.link(code))
        .code_frame(move |card, code| with_head::<H>(&look, &coded, card, code, ticked.as_deref()))
        .code_frame_key(key_of_frames)
        .on_link_tx(move |s: &mut H, link, tx| {
            let to = Leads::new(link);
            if tx.touch_tap() || to.careful.is_some() || careful.iter().any(|leads| leads == link) {
                s.conversation_mut().room_mut(&session).leads_to = Some(to);
                return;
            }
            let other = tx.mods().cmd;
            s.follow(&session, link, None, other, tx);
        })
        .on_link_secondary(move |s: &mut H, link, at, _: &mut Tx| {
            actions::open_on(s, &on, [at.x, at.y], Picked { words: None, link: Some(link.to_owned()) });
        })
        .on_link_secondary_key(id)
}

/// A block of code with a head that says its language and copies it. The head stays in sight while one scrolls through the
/// code. Its button isn't at the right, where the bar of the message would lie over it.
fn with_head<H: ConversationHost>(look: &Look, on: &On, card: El, code: &CodeFrame, copied: Option<&str>) -> El {
    let key = format!("{}-{}", on.key("copy-code"), code.index);
    let (says, glyph) = match copied == Some(key.as_str()) {
        true => ("Copied", &shared::CHECK),
        false => ("Copy this code", &shared::COPY),
    };
    let (session, name, source) = (on.0.session.clone(), key.clone(), code.source.to_owned());
    let copy = look::icon_button(look, &key, says, glyph).size(dense(look, 24.0), dense(look, 24.0)).on_press(
        move |s: &mut H, tx: &mut Tx| {
            tx.copy(source.clone());
            state::copied(s, &session, &name, tx);
        },
    );
    let language = code.language.unwrap_or("code").to_owned();
    let language = rune::text(language).font(text::SMALL).color(look.muted).truncate().shrink().min_w(0.0);
    let head = row()
        .w_full()
        .items_center()
        .gap(space::XS)
        .pl(space::M)
        .py(2.0)
        .fill(look.sunken)
        .corners([corner::ROW, corner::ROW, 0.0, 0.0])
        .sticky_top(0.0)
        .child(language)
        .child(copy);
    col()
        .key(format!("code-{}", code.index))
        .w_full()
        .max_w(room_for(code.source))
        .radius(corner::ROW)
        .fill(look.sunken)
        .border(size::LINE, look.line)
        // The head would cover the line otherwise.
        .padding(size::LINE)
        .child(head)
        .child(card)
}

fn editor<H: ConversationHost>(s: &H, d: &Drawing, id: &str, writing: &Writing) -> El {
    let look = s.look();
    let (field, submit) = (On::new(&d.session, id).0, On::new(&d.session, id).0);
    let stop = field.clone();
    let area = TextArea::new(&writing.edit)
        .read_only(writing.saving)
        .label("What the message says")
        .pill_colors(look.selected, Some(look.link))
        .auto_grow(1, 12)
        .width(None)
        .on_edit_opt(move |s: &mut H| {
            let edits = &mut s.conversation_mut().room_mut(&field.session).edits;
            edits.get_mut(&field.message).map(|writing| &mut writing.edit)
        })
        .on_submit(move |s: &mut H, _: &mut Tx| actions::save_edit(s, &submit.session, &submit.message))
        .build(&d.kit)
        .min_h(look.row)
        .key(format!("edit-{id}"));
    let about = if writing.saving { "Saving" } else { "Enter: save it and tell the agent. Escape: cancel." };
    let about = rune::text(about);
    col()
        .w_full()
        .max_w(text::MEASURE)
        .gap(space::XS)
        .on_escape(move |s: &mut H, _: &mut Tx| {
            s.conversation_mut().room_mut(&stop.session).edits.remove(&stop.message);
        })
        .child(area)
        .child(about.font(text::SMALL).color(look.muted).wrap())
}

fn user_row<H: ConversationHost>(s: &H, d: &Rc<Drawing>, talk: &Talk, message: &UserMessage, frame: &Frame) -> El {
    let look = s.look();
    let by = said_by(s, d, talk, &message.id);
    let long = matches!(by, Some(Author::Program(_))) && is_long_of_program(s, d, message);
    let is_mine = by == Some(Author::User);
    let who = match by {
        Some(Author::User) => Who { name: "You".into(), label: None },
        Some(Author::Program(name)) if !name.trim().is_empty() => Who { name, label: Some("Program".into()) },
        Some(Author::Program(_)) | None => Who { name: NOBODY_KNOWS.into(), label: None },
        Some(by) => Who { name: author(s, &by), label: None },
    };
    let files = (!message.files.is_empty())
        .then(|| el().w_full().pt(space::XS).child(files(s, d, (&message.id, None), &message.files)));
    let time = message.created.map_or_else(|| "sending".to_owned(), |at| crate::when::clock(at, d.offset));
    let fold = state::program_fold(&message.id);
    let open = !long || s.conversation().room(&d.session).is_open(&fold);
    let text = naming::shown(&message.text);
    let said = if open { words(s, d, &message.id, &text, false) } else { vec![first_lines(look, &text)] };
    let turn = long.then(|| {
        let (session, says) = (Rc::clone(&d.session), if open { "Show less" } else { "Show all of it" });
        let button = small_button(look, &fold, says).expanded(open).on_press(move |s: &mut H, _: &mut Tx| {
            let now = s.clock();
            s.conversation_mut().room_mut(&session).toggle(&fold, now);
        });
        row().w_full().pt(space::XS).child(button)
    });
    let said = col().key(sent_key(&message.id)).w_full().children(said);
    // The person knows what they wrote, and the answer to it would stand far below.
    let room = s.conversation().room(&d.session);
    let folds = is_mine && !room.edits.contains_key(&message.id) && is_long(&message.text, room.size.0);
    let (said, more) = if folds { shortened::<H>(s, d, &message.id, said) } else { (said, turn) };
    // On its way it lies over the text box, whose buttons have to work.
    let said = if s.conversation().room(&d.session).flies(&message.id) { said.inert() } else { said };
    let mut inside = vec![heading(s, d, &who, time, &[&message.id]), said];
    inside.extend(more);
    inside.extend(files);
    inside.extend(below(s, d, &message.id));
    framed(s, d, frame, (&message.id, Some(&message.id), &[]), look::picture(look, &who.name, frame.picture), inside)
}

/// Whether what a program wrote takes more room than it is worth to the person: it is meant for the agent. What was
/// corrected is always shown.
fn is_long_of_program<H: ConversationHost>(s: &H, d: &Drawing, message: &UserMessage) -> bool {
    let changed = d.page.marks.get(&message.id).is_some_and(|marks| marks.edit.is_some());
    let writes = s.conversation().room(&d.session).edits.contains_key(&message.id);
    !changed && !writes && (message.text.lines().count() > 4 || message.text.chars().count() > 400)
}

/// The first two lines of a folded message.
fn first_lines(look: &Look, words: &str) -> El {
    let words = words.split_whitespace().take(80).collect::<Vec<_>>().join(" ");
    read(rune::text(look::plain(&words)).font(text::PROSE).color(look.muted).wrap_anywhere().max_lines(2))
}

/// Whether `words` take clearly more than [`FOLDED`] lines in a chat that is `width` wide.
fn is_long(words: &str, width: f32) -> bool {
    // Before the first frame nobody knows the width.
    let lines =
        if width > 0.0 { state::height(words, width) / text::PROSE.line_height } else { words.lines().count() as f32 };
    lines > (FOLDED + SLACK) as f32
}

/// The first lines of what a long message says, and the button that opens it.
fn shortened<H: ConversationHost>(s: &H, d: &Drawing, id: &str, said: El) -> (El, Option<El>) {
    let (session, fold) = (Rc::clone(&d.session), state::long_fold(id));
    let open = s.conversation().room(&session).is_open(&fold);
    let says = if open { "Show less" } else { "Show all of it" };
    let button = small_button(s.look(), &fold.clone(), says).expanded(open).on_press(move |s: &mut H, _: &mut Tx| {
        let now = s.clock();
        s.conversation_mut().room_mut(&session).toggle(&fold, now);
    });
    let said = if open { said } else { said.max_h(FOLDED as f32 * text::PROSE.line_height).clip_y() };
    (said, Some(row().pt(space::XS).child(button)))
}

/// The words of a message of the person, which fly here from where they were written.
pub(crate) fn sent_key(message: &str) -> String {
    format!("sent-{message}")
}

/// Who said the message `id`.
fn said_by<H: ConversationHost>(s: &H, d: &Drawing, talk: &Talk, id: &str) -> Option<Author> {
    let message = talk.messages.iter().rfind(|message| message.id() == id)?;
    state::source(s, &d.session).author(message)
}

/// The reactions and the reply thread of a message.
fn below<H: ConversationHost>(s: &H, d: &Rc<Drawing>, id: &str) -> Vec<El> {
    let look = s.look();
    let mut below = Vec::new();
    if let Some(marks) = d.page.marks.get(id).filter(|marks| !marks.reactions.is_empty()) {
        let chips = marks.reactions.iter().map(|(emoji, given)| {
            let (on, one) = (On::new(&d.session, id), emoji.clone());
            let mine = given.iter().any(|(by, _)| *by == Author::User);
            let mut people: Vec<&Author> = Vec::new();
            // Two windows can have stored the same one twice.
            for (by, _) in given {
                if !people.contains(&by) {
                    people.push(by);
                }
            }
            let chip = look::reaction(look, emoji, people.len())
                .h(dense(look, size::LOW))
                .key(format!("reaction-{emoji}-{id}"))
                .role("button")
                .label(format!("{emoji} {}, by {}", people.len(), givers(s, &people)))
                .help(givers(s, &people))
                .focusable(true)
                .press_scale(motion::PRESSED)
                .transition(motion::pop())
                .on_press(move |s: &mut H, _: &mut Tx| actions::react(s, &on, &one));
            if mine { chip.border(size::LINE, look.accent) } else { chip }
        });
        let on = On::new(&d.session, id);
        let more = el()
            .key(format!("react-more-{id}"))
            .role("button")
            .label("React with another emoji")
            .help("React")
            .focusable(true)
            .h(dense(look, size::LOW))
            .px(space::S)
            .center()
            .radius(corner::MENU)
            .fill(look.raised)
            .hover(look.selected)
            .press_scale(motion::PRESSED)
            .child(icon(&icons::SMILE, size::SMALL_SIGN).color(look.muted))
            .on_press(move |s: &mut H, _: &mut Tx| actions::open(s, &on, Kind::Emoji));
        below.push(row().flex_wrap().gap(space::XS).pt(space::XS).children(chips).child(more));
    }
    let rules = d.page.marks.get(id).map(|marks| marks.rules.as_slice()).unwrap_or_default();
    below.extend(rules.iter().map(|(rule, words)| suggestion(s, d, rule, words)));
    below.extend(thread(s, d, id));
    below
}

/// The note about a rule that an agent suggests out of a correction. Nothing becomes a rule without the user.
fn suggestion<H: ConversationHost>(s: &H, d: &Drawing, id: &str, words: &str) -> El {
    let look = s.look();
    let does = |act: fn(&mut H, &str, &str)| {
        let (session, id) = (Rc::clone(&d.session), id.to_owned());
        move |s: &mut H, _: &mut Tx| act(s, &session, &id)
    };
    let edit = s.conversation().room(&d.session).wordings.get(id);
    let words = match edit {
        Some(writing) => {
            let (field, rule) = (Rc::clone(&d.session), id.to_owned());
            let (stop, stopped) = (Rc::clone(&d.session), id.to_owned());
            let area = TextArea::new(&writing.edit)
                .read_only(writing.saving)
                .label("What the rule says")
                .auto_grow(1, 6)
                .width(None)
                .on_edit_opt(move |s: &mut H| {
                    let wordings = &mut s.conversation_mut().room_mut(&field).wordings;
                    wordings.get_mut(&rule).map(|writing| &mut writing.edit)
                })
                .on_submit(does(actions::save_wording))
                .build(&d.kit)
                .min_h(look.row)
                .key(format!("wording-{id}"));
            el().w_full().child(area).on_escape(move |s: &mut H, _: &mut Tx| {
                s.conversation_mut().room_mut(&stop).wordings.remove(&stopped);
            })
        }
        None => {
            let words = rune::text(words.to_owned()).font(text::BODY).color(look.text).selectable(true);
            row().w_full().child(words.wrap_anywhere().shrink().min_w(0.0))
        }
    };
    let record = s.store().records.get(id).map(|record| &record.content);
    let rule = if let Some(Content::Rule(rule)) = record { Some(rule) } else { None };
    let others = rule.map(|rule| actions::contradicts(s.store(), id, rule)).unwrap_or_default();
    let others = others.into_iter().map(|(other, says)| {
        let line = |words: String| rune::text(words).selectable(true).wrap_anywhere();
        col()
            .key(format!("against-{id}-{}", other.id))
            .w_full()
            .gap(space::XS)
            .child(line(says).font(text::SMALL).color(look.waits))
            .child(line(other.text).font(text::BODY).color(look.text))
    });
    let title = rune::text("Suggested rule. Should agents keep to it from now on?").font(text::SMALL).color(look.muted);
    let project = rule.and_then(|rule| types::rules::project_of(s.store(), rule));
    let here = project.map_or_else(|| "For this project".to_owned(), |(_, name)| format!("For {name}"));
    let button = |name: &str, words: &str, act| small_button(look, &format!("{name}-{id}"), words).on_press(does(act));
    let buttons = row()
        .w_full()
        .flex_wrap()
        .gap(space::XS)
        .child(button("rule-here", &here, |s, session, id| actions::accept_rule(s, session, id, false)))
        .child(button("rule-all", "For all projects", |s, session, id| actions::accept_rule(s, session, id, true)))
        .children(edit.is_none().then(|| button("rule-edit", "Edit", actions::begin_wording)))
        .child(button("rule-away", "Dismiss", actions::wave_away));
    col()
        .key(format!("suggestion-{id}"))
        .w_full()
        .max_w(CARD)
        .mt(space::S)
        .padding(space::M)
        .gap(space::S)
        .radius(corner::ROW)
        .fill(look.sunken)
        .transition(motion::arrive())
        .child(title.wrap())
        .child(words)
        .children(others)
        .child(buttons)
}

fn givers<H: ConversationHost>(s: &H, given: &[&Author]) -> String {
    given.iter().map(|by| author(s, by)).collect::<Vec<_>>().join(", ")
}

fn author<H: ConversationHost>(s: &H, by: &Author) -> String {
    match by {
        Author::User => "you".into(),
        Author::Agent(session) => {
            let Some(known) = s.store().session(session) else { return "An agent".into() };
            known.agent.as_ref().map_or_else(|| s.name(session), |id| s.store().agent_name(session, id))
        }
        Author::Program(name) if name.trim().is_empty() => "a program".into(),
        // It can call itself anything, also "you".
        Author::Program(name) => format!("{name} (program)"),
    }
}

/// The message that this one answers, above it and joined to it by a line.
fn answered<H: ConversationHost>(s: &H, d: &Drawing, frame: &Frame, on: &str) -> El {
    let look = s.look();
    let talk = s.store().talk(&d.session);
    let found = talk.and_then(|talk| talk.messages.iter().rfind(|message| message.id() == on));
    let (name, words) = match found {
        Some(message) => (speaker(s, d, message), one_line(&now_says(d, message))),
        None => (String::new(), "a message further up".to_owned()),
    };
    let half = frame.picture / 2.0;
    let join = el().size(half + frame.gap - space::S, 10.0).shrink_by(0.0).ml(half).mt(8.0);
    let join = join.border_sides([2.0, 0.0, 0.0, 2.0], look.selected);
    let name = (!name.is_empty())
        .then(|| rune::text(format!("@{name}")).font(text::SMALL).color(look.tint(&name).name).nowrap());
    let words = rune::text(words).font(text::SMALL).color(look.muted).truncate().shrink().min_w(0.0);
    let to = MessageRef { session: d.session.to_string(), message: on.to_owned() };
    row()
        .key(format!("answers-{on}"))
        .role("link")
        .focusable(true)
        .ring(look)
        .min_h(dense(look, 0.0))
        .w_full()
        .gap(space::S)
        .items_center()
        .child(join)
        .children(name)
        .child(words)
        .on_press(move |s: &mut H, _: &mut Tx| state::seek(s, &to))
}

fn speaker<H: ConversationHost>(s: &H, d: &Drawing, message: &Message) -> String {
    match message {
        Message::User(_) => match state::source(s, &d.session).author(message) {
            Some(Author::User) => "You".into(),
            Some(Author::Program(name)) if name.trim().is_empty() => NOBODY_KNOWS.into(),
            Some(by) => author(s, &by),
            None => NOBODY_KNOWS.into(),
        },
        Message::Reply(reply) => s.store().agent_name(&d.session, reply.agent.as_deref().unwrap_or(&d.agent)),
        Message::Notice(_) | Message::Compaction(_) => String::new(),
    }
}

/// What a message says after its correction.
fn now_says(d: &Drawing, message: &Message) -> String {
    match d.page.marks.get(message.id()).and_then(|marks| marks.edit.as_ref()) {
        Some((_, text)) => text.as_deref().map_or_else(|| "This message was deleted.".into(), naming::shown),
        None => naming::shown(&said(message)),
    }
}

fn one_line(words: &str) -> String {
    let words = words.split_whitespace().take(40).collect::<Vec<_>>().join(" ");
    words.replace(['`', '*'], "")
}

// Reply threads

/// The replies to a message: a card with how many there are, which opens in its place.
fn thread<H: ConversationHost>(s: &H, d: &Rc<Drawing>, id: &str) -> Option<El> {
    let look = s.look();
    let room = s.conversation().room(&d.session);
    let rows = d.page.threads.get(id).map(Vec::as_slice).unwrap_or_default();
    let draft = room.drafts.get(id);
    let unsent = draft.is_some_and(|draft| !draft.text.trim().is_empty());
    let key = state::thread_fold(id);
    if rows.is_empty() && !unsent && !room.draws(&key) {
        return None;
    }
    let talk = s.store().talk(&d.session)?;
    let open = room.is_open(&key);
    let small = |words: String, color| rune::text(words).font(text::SMALL).color(color);
    let last = rows.iter().rev().find_map(|row| last_of(talk, row));
    let name = rows.first().and_then(|row| at(talk, &row.what)).map(|message| one_line(&now_says(d, message)));
    let title = rune::text(name.unwrap_or_else(|| "Replies".into())).font(text::NAME).color(look.text);
    let count = match rows.len() {
        0 => "No replies yet".to_owned(),
        1 => "1 reply".to_owned(),
        count => format!("{count} replies"),
    };
    let sight = state::sight(s, &d.session);
    let newest = rows.iter().rev().find_map(|row| row.newest_reply(talk, sight));
    let newest = newest.filter(|reply| reply.completed.is_some());
    let news = newest.is_some_and(|reply| room.is_news(talk, id, &reply.id)).then(|| new_mark(look));
    let unsent = (unsent && !open).then(|| small("not sent yet".to_owned(), look.waits).nowrap());
    let says = [news.is_some().then_some("new messages"), unsent.is_some().then_some("a reply that is not sent yet")];
    let says = says.into_iter().flatten().fold(format!("Replies, {count}"), |all, one| format!("{all}, {one}"));
    let works = d.page.live.as_ref().is_some_and(|live| live.thread.as_deref() == Some(id));
    let arrow = if open { &shared::CHEVRON_DOWN } else { &shared::CHEVRON_RIGHT };
    let (session, toggled, root) = (Rc::clone(&d.session), key.clone(), id.to_owned());
    let head = row()
        .key(key.clone())
        .role("button")
        .label(says)
        .min_h(dense(look, 0.0))
        .expanded(open)
        .focusable(true)
        .w_full()
        .gap(space::S)
        .items_center()
        .radius(corner::ROW)
        .ring(look)
        .child(title.truncate().shrink().min_w(0.0))
        .child(small(count, look.link).nowrap())
        .children(news)
        .children(unsent)
        .children(works.then(|| dots(look)))
        .child(icon(arrow, size::ARROW).color(look.link))
        .on_press(move |s: &mut H, _: &mut Tx| {
            let now = s.clock();
            let room = s.conversation_mut().room_mut(&session);
            room.toggle(&toggled, now);
            if room.is_open(&toggled) {
                room.drafts.entry(root.clone()).or_default().focused = true;
            }
        });
    let last = last.filter(|_| !open).map(|message| {
        let who = speaker(s, d, message);
        let time = when(message).map_or(String::new(), |at| format!(" · {}", crate::when::clock(at, d.offset)));
        let words = one_line(&now_says(d, message));
        row()
            .w_full()
            .child(small(format!("{who}: {words}"), look.muted).truncate().shrink().min_w(0.0))
            .child(small(time, look.muted).nowrap())
    });
    let inside = room.draws(&key).then(|| {
        let field = draft.map(|edit| composer::<H>(d, look.row, id, edit));
        col().w_full().pt(space::S).children(rows.iter().map(|row| message(s, d, row, &INNER))).children(field)
    });
    let card = col()
        .key(format!("card-{key}"))
        .w_full()
        .mt(space::S)
        .padding(space::M)
        .radius(corner::ROW)
        .fill(look.sunken)
        .child(head)
        .children(last)
        .child(fold(format!("inside-{key}"), open, inside));
    Some(if open { card } else { card.max_w(CARD) })
}

/// What a row says: its message, or the answer of a turn that has one.
fn last_of<'a>(talk: &'a Talk, row: &Row) -> Option<&'a Message> {
    match &row.what {
        What::Turn(turn) => {
            let answer = turn.answer(talk)?;
            talk.messages.iter().rfind(|message| message.id() == answer.id)
        }
        what => at(talk, what),
    }
}

/// The field at the end of an open reply thread.
fn composer<H: ConversationHost>(d: &Drawing, row: f32, root: &str, edit: &rune::TextEdit) -> El {
    let here = || (Rc::clone(&d.session), root.to_owned());
    let (field, submit, other) = (here(), here(), here());
    let area = TextArea::new(edit)
        .label("Reply in this thread")
        .placeholder("Reply in this thread")
        .auto_grow(1, 8)
        .width(None)
        .on_edit_opt(move |s: &mut H| s.conversation_mut().room_mut(&field.0).drafts.get_mut(&field.1))
        .on_key_preview(move |s: &mut H, ev: &KeyEvent, _: &mut Tx| {
            let sends = ev.key == rune::Key::Enter && ev.mods.cmd;
            if sends {
                actions::send_reply(s, &other.0, &other.1, true);
            }
            sends
        })
        .on_submit(move |s: &mut H, _: &mut Tx| actions::send_reply(s, &submit.0, &submit.1, false))
        .build(&d.kit)
        .min_h(row)
        .key(format!("reply-{root}"));
    el().w_full().pt(space::S).child(area)
}

// Turns

fn turn_row<H: ConversationHost>(s: &H, d: &Rc<Drawing>, talk: &Talk, one: &Row, turn: &Turn, frame: &Frame) -> El {
    let look = s.look();
    let room = s.conversation().room(&d.session);
    let last = turn.replies(talk).next_back();
    let answer = turn.answer(talk);
    let ids: Vec<&str> = turn.replies(talk).map(|reply| reply.id.as_str()).collect();
    let id = answer.or(last).map(|reply| reply.id.as_str());
    // Replies with only steps have no block of their own, so the row stands for them too. A menu that is open on one stays
    // open when the next reply begins.
    let silent = |reply: &&Reply| Some(reply.id.as_str()) != id && !reply.speaks();
    let silent: Vec<&str> = turn.replies(talk).filter(silent).map(|reply| reply.id.as_str()).collect();
    let menu = silent.iter().copied().find(|id| s.conversation().menu_on(&d.session, id).is_some());
    let agent = s.store().agent_name(&d.session, last.and_then(|last| last.agent.as_deref()).unwrap_or(&d.agent));
    let model = last.and_then(|last| last.model.as_ref()).map(|choice| {
        let catalog = s.store().session(&d.session).and_then(|session| s.store().catalog(&session.directory));
        let known = catalog.and_then(|catalog| catalog.as_ref().ok()).and_then(|catalog| catalog.model(choice));
        known.map_or_else(|| choice.id.clone(), |model| model.name.clone())
    });
    let doing = turn.live.then(|| s.store().state(&d.session, None));
    let who = Who { name: agent, label: model };
    let time = turn.began(talk, state::sight(s, &d.session)).or_else(|| turn.live.then(|| s.now()));
    let time = time.map_or_else(String::new, |at| crate::when::clock(at, d.offset));
    let mut inside = vec![heading(s, d, &who, time, &ids)];

    // A thought alone is one line already, so it stays as it is, and the answer doesn't move when the turn ends.
    let folds = turn.worked(talk) && (d.only_messages || !turn.only_thought(talk));
    let open = room.is_open(&one.key) || !d.only_messages && (turn.live || !folds);
    let draws = open || room.draws(&one.key);
    let has_line = folds && !turn.live && (open || !d.only_messages);
    // It grows while the work folds, so that the answer under them only goes up.
    let line = (has_line || folds && !turn.live && draws).then(|| {
        let (session, key) = (Rc::clone(&d.session), one.key.clone());
        let words = format!("Worked for {}", turn.took(talk).map_or("a while".into(), crate::when::took));
        let arrow = if open { &shared::CHEVRON_DOWN } else { &shared::CHEVRON_RIGHT };
        let failed = turn.failed(talk);
        let failed = (failed > 0).then(|| format!("{failed} failed"));
        let label = failed.iter().fold(words.clone(), |words, failed| format!("{words}, {failed}"));
        let line = row()
            .key(format!("worked-{}", one.key))
            .role("button")
            .label(label)
            .expanded(open)
            .focusable(true)
            .self_start()
            .h(dense(look, 24.0))
            .gap(space::XS)
            .items_center()
            .radius(corner::ROW)
            .ring(look)
            .child(rune::text(words).font(text::SMALL).color(look.muted))
            .children(failed.map(|failed| rune::text(failed).font(text::SMALL).color(look.failed)))
            .child(icon(arrow, size::ARROW).color(look.muted))
            .on_press(move |s: &mut H, _: &mut Tx| {
                let now = s.clock();
                s.conversation_mut().room_mut(&session).toggle(&key, now);
            });
        col().child(line)
    });
    inside.push(fold(format!("line-{}", one.key), has_line, line));
    inside.extend(course(s, d, talk, one, turn, doing, (open, draws)));
    if let Some(retry) = last.and_then(|last| last.retry.as_ref()).filter(|_| turn.live) {
        let words = if s.store().session(&d.session).is_some_and(|info| info.no_network) {
            format!("Waits for the network, and goes on when it is back: {}", retry.message)
        } else {
            format!("Trying again at {}: {}", crate::when::clock(retry.at, d.offset), retry.message)
        };
        inside.push(read(rune::text(words).font(text::SMALL).color(look.waits).wrap_anywhere()));
    }
    // What failed after the answer was written would otherwise be out of sight, and the answer would mislead.
    if !turn.live && !open {
        let after = turn.failed_after(talk);
        inside.extend(after.iter().map(|(reply, step)| {
            let why = step.error.as_deref().and_then(|error| error.lines().next());
            let why = why.map_or_else(String::new, |why| format!(". {why}"));
            let how = match turn.goes(talk, reply, step) {
                Goes::BrokeOff => "was cut off",
                Goes::Denied => "wasn't allowed",
                _ => "failed",
            };
            failure_line(look, &format!("This step {how}: {}{why}", steps::name(s.store(), step)))
        }));
    }
    let failures = turn.failures(talk);
    // A key that the service refuses is said by nobody before this.
    let is_refused = failures.iter().any(|failure| failure.kind == "provider.auth");
    inside.extend(failures.into_iter().map(|failure| reason(look, failure)));
    inside.extend(is_refused.then(|| {
        let model = turn.replies(talk).next_back().and_then(|last| last.model.as_ref());
        let service = model.map(|model| model.provider.clone());
        small_button(look, &format!("accounts-{}", one.key), "Sign in again under \"AI providers\"")
            .self_start()
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Accounts(service.clone()), tx))
    }));
    if turn.broke_off(talk) {
        inside.push(failure_line(look, "The answer was cut off."));
    }
    // Otherwise the line at the end says it.
    let shows_work = open || !d.only_messages;
    inside.extend((shows_work && doing == Some(Doing::Waits)).then(|| look::mark(look, Mark::Waits, "Needs you")));
    let cards = if shows_work { workers(s, d, talk, turn) } else { Vec::new() };
    let above = if cards.is_empty() { space::S } else { space::XS };
    if !cards.is_empty() {
        inside.push(col().w_full().pt(space::S).gap(space::XS).children(cards));
    }
    // It comes at the end of the turn, and grows so that the answer doesn't leap up.
    let card = (shows_work && !turn.live).then(|| changed(s, d, talk, one, turn)).flatten();
    let card = card.map(|card| col().w_full().pt(above).child(card));
    inside.push(fold(format!("changed-{}", one.key), card.is_some(), card));
    // What was given to a reply whose block can't be seen stands here, so that it never gets lost.
    inside.extend(silent.iter().flat_map(|id| below(s, d, id)));
    inside.extend(id.into_iter().flat_map(|id| below(s, d, id)));

    let picture = look::picture(look, &who.name, frame.picture);
    let picture = match doing.filter(|_| shows_work) {
        Some(Doing::Waits) => picture.key(format!("waits-{}", d.session)).sequence(motion::waits()),
        Some(_) if !runs(talk, turn) => picture.key(format!("thinks-{}", d.session)).looping(motion::THINKS),
        _ => picture,
    };
    framed(s, d, frame, (&one.key, menu.or(id), &silent), picture, inside)
}

/// Why something failed, in a row or between steps.
fn failure_line(look: &Look, words: &str) -> El {
    let words = rune::text(words.to_owned()).font(text::BODY).color(look.failed).selectable(true).wrap_anywhere();
    row()
        .role("alert")
        .w_full()
        .gap(space::S)
        .py(space::XS)
        .child(
            el().shrink_by(0.0).pt(3.0).child(icon(&shared::CIRCLE_EXCLAMATION, size::SMALL_SIGN).color(look.failed)),
        )
        .child(read(words).shrink().min_w(0.0))
}

/// Why a reply ended early. What somebody stopped is no error.
fn reason(look: &Look, failure: &Failure) -> El {
    if !failure.stopped {
        return failure_line(look, &failure.message);
    }
    let words = rune::text(failure.message.clone()).font(text::BODY).color(look.muted).selectable(true);
    row().w_full().py(space::XS).child(read(words.wrap_anywhere()).shrink().min_w(0.0))
}

/// Whether a tool runs right now.
fn runs(talk: &Talk, turn: &Turn) -> bool {
    let last = turn.replies(talk).next_back();
    last.is_some_and(|last| last.steps().last().is_some_and(|step| turn.goes(talk, last, step) == Goes::Runs))
}

/// Whether the agent thinks, and nothing else in the row says it. What it writes, and what it thinks aloud, say it. After
/// them something else comes at once, or the turn ends.
fn thinks(talk: &Talk, turn: &Turn, doing: Option<Doing>) -> bool {
    let shows = turn.replies(talk).next_back().is_some_and(|last| match last.parts.last() {
        Some(Part::Text { text }) => !text.trim().is_empty() && !last.is_quiet(),
        Some(Part::Reasoning { text, .. }) => !text.trim().is_empty(),
        _ => false,
    });
    doing.is_some_and(|doing| doing != Doing::Waits) && !shows && !runs(talk, turn)
}

/// A part of what an agent did in a turn, as it is drawn.
enum Piece<'a> {
    /// The place of a thought or a step, or why the reply failed when there is none.
    Work(&'a Reply, usize, Option<&'a Part>),
    /// The words of a reply.
    Said(&'a Reply),
    /// A question that the user answered.
    Asked(&'a types::Step),
}

/// All of a turn in the order in which it happened. What the agent said stays where it is while the work between opens and
/// closes. `open` and `draws`: whether the work shows, and whether any of it can still be seen.
fn course<H: ConversationHost>(
    s: &H,
    d: &Rc<Drawing>,
    talk: &Talk,
    one: &Row,
    turn: &Turn,
    doing: Option<Doing>,
    (open, draws): (bool, bool),
) -> Vec<El> {
    let look = s.look();
    let answer = turn.answer(talk).map(|reply| reply.id.as_str());
    let mut pieces: Vec<Piece> = Vec::new();
    for reply in turn.replies(talk) {
        // Each reply can have several texts, and they stand together where the last one is.
        let last = reply.parts.iter().rposition(|part| matches!(part, Part::Text { text } if !text.trim().is_empty()));
        for (at, part) in reply.parts.iter().enumerate() {
            match part {
                Part::Text { .. } if Some(at) == last && reply.speaks() => pieces.push(Piece::Said(reply)),
                Part::Text { .. } => {}
                Part::Reasoning { text, .. } if text.trim().is_empty() => {}
                Part::Reasoning { .. } if draws => pieces.push(Piece::Work(reply, at, Some(part))),
                Part::Reasoning { .. } => {}
                Part::Step(step) => {
                    if draws {
                        pieces.push(Piece::Work(reply, at, Some(part)));
                    }
                    if is_answered(step) {
                        pieces.push(Piece::Asked(step));
                    }
                }
            }
        }
        // The last failure stands below everything.
        if draws && reply.failure.is_some() && !turn.is_last(talk, reply) {
            pieces.push(Piece::Work(reply, reply.parts.len(), None));
        }
    }
    let all = format!("all-{}", one.key);
    let is_work = |piece: &&Piece| matches!(piece, Piece::Work(..));
    let mut left = pieces.iter().filter(is_work).count().saturating_sub(STEPS);
    if s.conversation().room(&d.session).is_open(&all) {
        left = 0;
    }
    let mut earlier = (left > 0).then(|| {
        let session = Rc::clone(&d.session);
        small_button(look, &all.clone(), &format!("Show {left} earlier steps")).self_start().on_press(
            move |s: &mut H, _: &mut Tx| {
                s.conversation_mut().room_mut(&session).open.insert(all.clone());
            },
        )
    });
    let mut course: Vec<El> = Vec::new();
    let mut work: Vec<El> = Vec::new();
    // How many texts and answers stand above. It names what is between them, so that it stays the same while more comes.
    let mut above = 0;
    let part = |work: &mut Vec<El>, above: usize| {
        let key = if above == 0 { format!("work-{}", one.key) } else { format!("work-{}-{above}", one.key) };
        let inside = (!work.is_empty()).then(|| col().w_full().py(space::XS).children(std::mem::take(work)));
        fold(key, open, inside)
    };
    for piece in pieces {
        let words = match piece {
            Piece::Work(..) if left > 0 => {
                left -= 1;
                continue;
            }
            Piece::Work(reply, at, what) => {
                work.extend(earlier.take());
                work.push(worked(s, d, talk, turn, reply, at, what));
                continue;
            }
            Piece::Said(reply) => said_by_agent(s, d, turn, reply, answer),
            Piece::Asked(step) => steps::answer(look, step, !open),
        };
        course.push(part(&mut work, above));
        course.push(words);
        above += 1;
    }
    // It stands where the thought or the step will stand that comes next.
    if draws && thinks(talk, turn, doing) {
        work.push(thought_line(look, "Thinking"));
    }
    course.push(part(&mut work, above));
    course
}

/// What a reply says. The row itself stands for the last one of a turn, and the others can be answered and marked too.
fn said_by_agent<H: ConversationHost>(s: &H, d: &Rc<Drawing>, turn: &Turn, reply: &Reply, answer: Option<&str>) -> El {
    let said = words(s, d, &reply.id, &reply.text(), turn.live && reply.completed.is_none());
    if answer == Some(&reply.id) {
        return col().w_full().children(said);
    }
    // The room to what comes next belongs to it, so that nothing above moves when that comes.
    let block = col().w_full().min_h(dense(s.look(), 0.0)).pb(space::S);
    let block = block.children(said).children(below(s, d, &reply.id));
    col().w_full().child(touched(s, d, format!("message-{}", reply.id), (&reply.id, &[]), block))
}

/// A thought, a step, or why a reply failed on the way.
fn worked<H: ConversationHost>(
    s: &H,
    d: &Drawing,
    talk: &Talk,
    turn: &Turn,
    reply: &Reply,
    at: usize,
    part: Option<&Part>,
) -> El {
    match part {
        None | Some(Part::Text { .. }) => reply.failure.as_ref().map_or_else(el, |failure| reason(s.look(), failure)),
        Some(Part::Step(one)) => step(s, d, reply, one, turn.goes(talk, reply, one)),
        Some(Part::Reasoning { text, started, completed }) => {
            let label = match completed {
                Some(end) => format!("Thought for {}", crate::when::took(end - started)),
                // Some models say that a thought ended only at the end of the whole reply.
                None if turn.live && turn.is_last(talk, reply) && at + 1 == reply.parts.len() => "Thinking".to_owned(),
                None => "Thought".to_owned(),
            };
            thought(s, d, &state::thought_fold(&reply.id, at), text, label)
        }
    }
}

/// Says at the end of the messages that the agent works, or waits for the user, while its work itself is out of sight. It
/// has its place there all the time, so nothing moves when it comes and goes.
fn works<H: ConversationHost>(s: &H, d: &Drawing) -> El {
    let look = s.look();
    let place = row().key(format!("end-{}", d.session)).w_full().shrink_by(0.0).pl(space::MESSAGE).pr(space::L);
    if !d.only_messages {
        return place.h(space::L);
    }
    let place = place.h(dense(look, size::LOW) + space::S).items_start();
    let Some(live) = &d.page.live else { return place };
    let waits = s.store().state(&d.session, None) == Doing::Waits;
    // The line right above says so already.
    if waits && d.page.rows.last().is_some_and(Row::waits) {
        return place;
    }
    let (mark, words) = if waits { (Mark::Waits, "Needs you") } else { (Mark::Works, "Working") };
    let room = s.conversation().room(&d.session);
    // In a reply thread that is closed nobody sees it.
    let thread = live.thread.clone().filter(|root| !room.is_open(&state::thread_fold(root)));
    let open = room.is_open(&live.key) && thread.is_none();
    let toggle = {
        let (session, key) = (Rc::clone(&d.session), live.key.clone());
        move |s: &mut H| {
            let now = s.clock();
            let room = s.conversation_mut().room_mut(&session);
            if open || !room.is_open(&key) {
                room.toggle(&key, now);
            }
            if let Some(root) = &thread {
                room.open.insert(state::thread_fold(root));
                room.drafts.entry(root.clone()).or_default();
            }
        }
    };
    let right = toggle.clone();
    let hint = if open { "Hide work" } else { "Show work" };
    let line = row()
        .key(format!("works-{}", d.session))
        .role("button")
        .label(format!("{words}. {hint}"))
        .help(hint)
        .expanded(open)
        .focusable(true)
        .h(dense(look, size::LOW))
        .gap(space::S)
        .items_center()
        .radius(corner::ROW)
        .ring(look)
        .transition(motion::arrive())
        .child(look::mark(look, mark, words))
        .children((!waits).then(|| dots(look)))
        .on_secondary_press(move |s: &mut H, _, _: &mut Tx| right(s))
        .on_press(move |s: &mut H, _: &mut Tx| toggle(s));
    place.child(line)
}

fn thought_line(look: &Look, label: &str) -> El {
    row()
        .w_full()
        .min_h(dense(look, size::LOW))
        .px(space::XS)
        .gap(space::S)
        .items_center()
        .child(icon(&shared::OUTLINE_BRAIN, size::SMALL_SIGN).color(look.muted))
        .child(rune::text(label.to_owned()).font(text::SMALL).color(look.muted))
}

/// What the model thought: a line that opens.
fn thought<H: ConversationHost>(s: &H, d: &Drawing, key: &str, words: &str, label: String) -> El {
    let look = s.look();
    let room = s.conversation().room(&d.session);
    let open = room.is_open(key);
    let (session, toggled) = (Rc::clone(&d.session), key.to_owned());
    let line = thought_line(look, &label)
        .key(key.to_owned())
        .role("button")
        .label(label)
        .expanded(open)
        .focusable(true)
        .radius(corner::ROW)
        .hover(look.hover)
        .ring(look)
        .on_press(move |s: &mut H, _: &mut Tx| {
            let now = s.clock();
            s.conversation_mut().room_mut(&session).toggle(&toggled, now);
        });
    let inside = room.draws(key).then(|| {
        let words = rune::text(look::plain(words.trim())).font(text::SMALL).color(look.muted).selectable(true);
        row()
            .w_full()
            .pl(space::XS + size::SMALL_SIGN + space::S)
            .pb(space::S)
            .child(read(words.wrap_anywhere()).shrink().min_w(0.0))
    });
    col().w_full().child(line).child(fold(format!("inside-{key}"), open, inside))
}

// Cards

/// A card for each thread that the turn started, with what its Worker is up to.
fn workers<H: ConversationHost>(s: &H, d: &Drawing, talk: &Talk, turn: &Turn) -> Vec<El> {
    let look = s.look();
    let mut seen: Vec<&str> = Vec::new();
    for step in turn.steps(talk) {
        for thread in step.thread.as_deref().into_iter().chain(ours::workers(s.store(), step)) {
            if !seen.contains(&thread) {
                seen.push(thread);
            }
        }
    }
    let card = |thread: &&str| {
        let thread = *thread;
        let store = s.store();
        let (mark, words) = match store.state(thread, None) {
            Doing::Waits => (Mark::Waits, "needs you"),
            Doing::Works if store.session(thread).is_some_and(|known| known.no_network) => {
                (Mark::Quiet, "waiting for the network")
            }
            Doing::Works => (Mark::Works, "working"),
            Doing::Failed => (Mark::Failed, "failed"),
            Doing::Later => (Mark::Quiet, "continues later"),
            _ if store.is_gone(thread) => (Mark::Quiet, "deleted"),
            _ => match store.session(thread).filter(|known| known.idle.is_some()) {
                Some(known) if store.outcome(known) == Some(Outcome::Stopped) => (Mark::Quiet, "stopped"),
                Some(_) => (Mark::Done, "done"),
                None => (Mark::Quiet, ""),
            },
        };
        let agent = store.session(thread).and_then(|known| known.agent.as_deref());
        let agent = agent.map(|agent| store.agent_name(thread, agent));
        let name = s.name(thread);
        let works = mark == Mark::Works;
        let picture = look::picture(look, &name, size::LOW);
        let picture = if works { picture.looping(motion::THINKS) } else { picture };
        let (go, beside) = (thread.to_owned(), thread.to_owned());
        let open = look::icon_button(look, &format!("beside-{thread}"), "Open beside this chat", &shared::SPLIT);
        row()
            .key(format!("worker-{}-{thread}", d.session))
            .role("button")
            .label(format!("Open the thread {name}, {words}"))
            .focusable(true)
            .w_full()
            .max_w(CARD)
            .py(space::S)
            .px(space::M)
            .gap(space::S)
            .items_center()
            .radius(corner::ROW)
            .fill(look.sunken)
            .hover(look.raised)
            .press_scale(0.99)
            .ring(look)
            .child(picture)
            .child(rune::text(format!("# {name}")).font(text::NAME).color(look.text).truncate().shrink().min_w(0.0))
            .children(agent.map(|agent| look::badge(look, &agent)))
            .child(rune::spacer())
            .child(look::mark(look, mark, words).truncate().shrink().min_w(0.0))
            .children(works.then(|| dots(look)))
            .child(open.on_press(move |s: &mut H, tx: &mut Tx| {
                s.show(Item::Chat { session: beside.clone() }, Beside::Side, tx);
            }))
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Session(go.clone()), tx))
    };
    seen.iter().map(card).collect()
}

/// The files that a finished turn changed.
fn changed<H: ConversationHost>(s: &H, d: &Drawing, talk: &Talk, one: &Row, turn: &Turn) -> Option<El> {
    /// Without a click, no more files than this stand on the card.
    const FILES: usize = 5;
    let look = s.look();
    let files = turn.changes(talk);
    if files.is_empty() {
        return None;
    }
    let counts = files.iter().filter_map(|file| file.lines).reduce(|(a, b), (c, d)| (a + c, b + d));
    let title = if files.len() == 1 { "1 file changed".to_owned() } else { format!("{} files changed", files.len()) };
    let see = small_button(look, &format!("changes-{}", one.key), "See all changes");
    let see = see.on_press(|s: &mut H, tx: &mut Tx| {
        s.show(Item::Changes { since: types::agents::Since::LastCommit }, Beside::Tab, tx);
    });
    let head = row()
        .w_full()
        .gap(space::S)
        .items_center()
        .child(rune::text(title).font(text::NAME).color(look.text).truncate().shrink().min_w(0.0))
        .children(counts.map(|counts| lines(look, Some(counts))))
        .child(rune::spacer())
        .child(see);
    let all = format!("files-{}", one.key);
    let shown = if s.conversation().room(&d.session).is_open(&all) { files.len() } else { FILES.min(files.len()) };
    let more = (shown < files.len()).then(|| {
        let (session, all) = (Rc::clone(&d.session), all.clone());
        let words = format!("Show {} more", files.len() - shown);
        small_button(look, &all.clone(), &words).self_start().on_press(move |s: &mut H, _: &mut Tx| {
            s.conversation_mut().room_mut(&session).open.insert(all.clone());
        })
    });
    let rows = files.iter().take(shown).map(|file| {
        let item = Item::File { path: file.path.clone(), lines: None };
        let (key, name) = (format!("file-{}-{}", one.key, file.path), s.tab_name(&item));
        let what = row()
            .h_full()
            .shrink()
            .min_w(0.0)
            .gap(space::S)
            .items_center()
            .child(icon(&shared::FILE_DOCUMENT, size::SMALL_SIGN).color(look.muted))
            .child(
                rune::text(file.path.clone()).font(text::SMALL).color(look.text).truncate_head().shrink().min_w(0.0),
            );
        // The tab grows out of what stands here, and back into it. For that this has to be another element while there is
        // no tab.
        let turns = s.conversation().room(&d.session).cards.get(&name).is_some_and(|card| card.key == key)
            && !s.has_tab(&d.session, &item);
        let what = if turns {
            what.key("becomes-tab").matched(name.clone()).matched_motion(motion::TURN)
        } else {
            what.key("stays")
        };
        let session = Rc::clone(&d.session);
        row()
            .key(key.clone())
            .role("button")
            .label(format!("Open {}", file.path))
            .focusable(true)
            .w_full()
            .h(dense(look, size::LOW))
            .radius(corner::ROW)
            .hover(look.hover)
            .px(space::XS)
            .gap(space::S)
            .items_center()
            .ring(look)
            .child(what)
            .child(rune::spacer())
            .child(lines(look, file.lines))
            .on_press(move |s: &mut H, tx: &mut Tx| {
                let clock = s.clock();
                let room = s.conversation_mut().room_mut(&session);
                if room.shows(&name, clock) {
                    s.conversation_mut().turns(&session, name.clone(), key.clone(), item.clone());
                    s.show(item.clone(), Beside::Tab, tx);
                }
            })
    });
    let card = col().w_full().max_w(CARD).py(space::S).px(space::M).gap(space::XS);
    Some(card.radius(corner::ROW).fill(look.sunken).child(head).children(rows).children(more))
}

// What nobody said

/// How much a line between the messages asks of the user.
#[derive(Clone, Copy)]
enum Aside {
    Quiet,
    Waits,
    Failed,
}

/// `about`: the session that a click opens.
fn aside<H: ConversationHost>(s: &H, id: &str, words: &str, kind: Aside, about: Option<Place>) -> El {
    let look = s.look();
    let (color, glyph) = match kind {
        Aside::Quiet => (look.muted, &shared::INFO),
        Aside::Waits => (look.waits, &shared::CIRCLE_EXCLAMATION),
        Aside::Failed => (look.failed, &shared::CIRCLE_EXCLAMATION),
    };
    let leads = about.filter(|to| !matches!(to, Place::Session(session) if s.store().session(session).is_none()));
    let label = match &leads {
        Some(Place::Home) => format!("{words} Open Home"),
        _ => format!("{words} Open its thread"),
    };
    let words = rune::text(words.to_owned()).font(text::SMALL).color(color).selectable(true).wrap_anywhere();
    row()
        .key(format!("message-{id}"))
        .w_full()
        .px(space::L)
        .py(space::XS)
        .gap(space::L)
        .items_center()
        .child(row().w(size::PICTURE).shrink_by(0.0).justify_center().child(icon(glyph, size::SMALL_SIGN).color(color)))
        .child(read(words).shrink().min_w(0.0))
        .children(leads.map(|to| {
            small_button(look, &format!("about-{id}"), "Open")
                .label(label)
                .on_press(move |s: &mut H, tx: &mut Tx| s.go(to.clone(), tx))
        }))
}

/// What the tracker knows and no message says. The words of an agent stand in quotation marks, because the rest is what this
/// app says.
fn told_row<H: ConversationHost>(s: &H, d: &Drawing, key: &str, told: &Told) -> El {
    let time = crate::when::clock(told.at, d.offset);
    match &told.news {
        News::Failed { thread, goal, why, unstarted, still } => {
            let what = if *unstarted { "couldn't start" } else { "failed" };
            let again = if *still { "" } else { " and was taken up again" };
            let why = if why.is_empty() { String::new() } else { format!(" The reason given: {}", quoted(why)) };
            let words = format!("{time} A task {what}{again}: {}.{why}", quoted(goal));
            let kind = if *still { Aside::Failed } else { Aside::Quiet };
            aside(s, key, &words, kind, thread.clone().map(Place::Session))
        }
        News::Passed { on, words } => {
            let words = format!("{time} You passed on a message: {}", quoted(&one_line(&naming::shown(words))));
            aside(s, key, &words, Aside::Quiet, Some(Place::Session(on.session.clone())))
        }
        News::Asks { thread, goal, words, .. } => {
            let says = words.as_ref().map(|(words, is_question)| {
                let begin = if *is_question { "It asks" } else { "The reason given" };
                format!(" {begin}: {}", quoted(&start(words)))
            });
            let words = format!("{time} A task needs you: {}.{}", quoted(goal), says.unwrap_or_default());
            aside(s, key, &words, Aside::Waits, Some(Place::Session(thread.clone())))
        }
        News::Proposed(goals) => {
            /// The rest stands on Home, where they are agreed to.
            const MOST: usize = 3;
            let named = goals.iter().take(MOST).map(|goal| quoted(goal)).collect::<Vec<_>>().join(", ");
            let more = goals.len().saturating_sub(MOST);
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            let words = match goals.len() {
                1 => format!("{time} A task starts once you agree: {named}"),
                count => format!("{time} {count} tasks start once you agree: {named}{more}"),
            };
            aside(s, key, &words, Aside::Waits, Some(Place::Home))
        }
    }
}

/// What an agent wrote, in the middle of what this app says. It can't end the quotation itself.
fn quoted(words: &str) -> String {
    format!("\u{201c}{}\u{201d}", look::plain(&words.replace(['\u{201c}', '\u{201d}'], "\"")))
}

/// The start of a long question. All of it stands in the thread.
fn start(question: &str) -> String {
    const MOST: usize = 600;
    match question.char_indices().nth(MOST) {
        Some((end, _)) => format!("{}…", question[..end].trim_end()),
        None => question.to_owned(),
    }
}

fn compaction_row<H: ConversationHost>(s: &H, d: &Drawing, one: &Compaction) -> El {
    let look = s.look();
    let key = format!("summary-{}", one.id);
    let room = s.conversation().room(&d.session);
    let open = room.is_open(&key);
    let (words, color) = match (&one.failure, one.state) {
        (Some(failure), _) => (format!("Older messages couldn't be summed up: {}", failure.message), look.failed),
        (None, StepState::Done) => ("Older messages were summed up to make room".to_owned(), look.muted),
        (None, _) if s.store().works(&d.session) => ("Summing up older messages to make room".to_owned(), look.muted),
        (None, _) => ("Summing up older messages was cut off".to_owned(), look.failed),
    };
    let runs = one.failure.is_none() && one.state != StepState::Done && s.store().works(&d.session);
    let (session, toggled) = (Rc::clone(&d.session), key.clone());
    let line = row()
        .key(key.clone())
        .role("button")
        .label(words.clone())
        .expanded(open)
        .focusable(true)
        .w_full()
        .min_h(dense(look, size::LOW))
        .gap(space::L)
        .items_center()
        .ring(look)
        .child(
            row()
                .w(size::PICTURE)
                .shrink_by(0.0)
                .justify_center()
                .child(icon(&shared::COLLAPSE, size::SMALL_SIGN).color(color)),
        )
        .child(read(rune::text(words).font(text::SMALL).color(color).wrap()).shrink().min_w(0.0))
        .children(runs.then(|| dots(look)))
        .on_press(move |s: &mut H, _: &mut Tx| {
            let now = s.clock();
            s.conversation_mut().room_mut(&session).toggle(&toggled, now);
        });
    let inside = room
        .draws(&key)
        .then(|| el().w_full().pl(space::MESSAGE - space::L).child(markdown(s, d, &one.id, &one.summary, false)));
    let row = col().key(format!("message-{}", one.id)).w_full().px(space::L).py(space::XS);
    row.child(line).child(fold(format!("inside-{key}"), open, inside))
}
