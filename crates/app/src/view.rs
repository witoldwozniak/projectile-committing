//! What the window draws, put together from its parts.

use host::Host as _;
use look::{Look, corner};
use rune::{Cx, El, HelpLook, Tx, el, row, text};
use rune_theme_opencode::icons;

use crate::app::{App, Page};
use crate::back;
use crate::closing;
use crate::keyboard;
use crate::larger;
use crate::missing;
use crate::no_github;
use crate::parts::{approvals, conversation, display, overview, pointing, projects, text_box, tools, voice};
use crate::right_click;

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    if s.settings().less_motion {
        cx.reduced_motion(true);
    }
    // Only `keyboard.rs` decides where the keyboard goes when what had it is gone.
    cx.no_focus_rescue();
    look::rings(s.look(), cx);
    s.keyboard.draws();
    // Enter presses the button that has the keyboard, as Space does.
    cx.press_on_return();
    projects::less_motion(s, cx.is_reduced_motion());
    let (larger, [width, height]) = larger::draw(cx, s.settings().size, s.larger);
    s.display.larger.set(larger);
    let look = s.look();
    // The words beside a button that the pointer rests on.
    let help = HelpLook::system(true).fill(look.raised).ink(look.text);
    cx.help_look(help.radius(corner::ROW).font(::look::text::SMALL));
    // Until it is drawn: a narrow window shows only the chat.
    s.display.hidden.set(true);
    s.display.drawn.set(false);
    s.display.alone.set(false);
    // Nothing else is to be seen then, so nobody can point at the display either.
    if let Some(page) = display::presented(s) {
        s.display.alone.set(true);
        return keyboard::heard(row())
            .key("window")
            .w_full()
            .h_full()
            .child(page)
            .children(closing::layer(s))
            .children(voice::sign(s, false, true));
    }
    let room = ::projects::beside(s, width);
    s.pages.room(width - ::look::size::STRIP - ::look::size::LINE);
    // Before anything is drawn, because what the main chat shows depends on the chats on the display.
    s.display.drawn.set(s.page == Page::Talk && projects::shows_display(s, room));
    s.display.alone.set(s.page == Page::Talk && !projects::shows_chat(s, room));
    let page = match s.page {
        Page::Start => {
            let places = ::projects::Places {
                update: updates::card(s),
                overview: overview::view(s),
                overview_action: overview::action(s),
                duels: ::duel::list(s),
                ..Default::default()
            };
            projects::home(s, places)
        }
        Page::Setup => {
            let said = troubles(s, s.trouble());
            rune::col().key("setup").child(back::way(s)).child(tools::view(s).grow(1.0).min_h(0.0)).children(said)
        }
        Page::SetUp => {
            let said = troubles(s, s.trouble());
            rune::col().key("set-up-page").child(back::way(s)).child(setup::view(s).grow(1.0).min_h(0.0)).children(said)
        }
        Page::Accounts => {
            let said = troubles(s, s.trouble());
            rune::col()
                .key("accounts")
                .child(back::way(s))
                .child(::tools::accounts::view(s).grow(1.0).min_h(0.0))
                .children(said)
        }
        Page::Talk => projects::columns(s, room, |alone| chat(s, alone), || display::view(s)),
    };
    let page = page.w_full().grow(1.0).min_h(0.0);
    // Of a conversation only the messages come.
    let page = if s.page == Page::Talk { page } else { ::projects::comes(s, page) };
    let bar = s.chats().iter().any(|session| voice::is_on(s, session));
    let line = voice::line(s, bar);
    let (duel, closing) = (::duel::layer(s), closing::layer(s));
    let covered = duel.is_some() || closing.is_some() || s.right_click.is_some() || ::projects::covers(s);
    s.display.window.set(Some([width, height]));
    s.display.hidden.set(s.display.hidden.get() || covered);
    let dialog = display::layer(s);
    let sign = voice::sign(s, bar, covered || dialog.is_some() || ::conversation::covers(s));
    keyboard::heard(row())
        .on_button(crate::back::button)
        .key("window")
        // Only the root hears a paste that no text field takes.
        .on_paste(|s: &mut App, words, tx: &mut Tx| approvals::paste(s, words, tx))
        .w_full()
        .h_full()
        .fill(look.side)
        .child(projects::taskbar(s))
        // A page that comes from the left stays out of the strip.
        .child(rune::col().grow(1.0).min_w(0.0).h_full().fill(look.chat).clip_x().children(line).child(page))
        .children(dialog)
        .children(duel)
        .children(closing)
        .child(
            el().key(::projects::LAYER)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .overlay_target(::projects::LAYER),
        )
        // Last, because a text field on that layer has such a menu too.
        .children(right_click::layer(s))
        .children(sign)
}

/// The open conversation or thread, with the text box under it, or the request that waits in its place. `alone`: there is
/// no room for the canvas beside it.
fn chat(s: &App, alone: bool) -> El {
    let session = s.here();
    measured(rune::col().key("chat"), display::MAIN)
        .child(conversation::view(s, session, Some(projects::heading(s, alone))))
        .children(troubles(s, s.chat_trouble()))
        .children(pointing::view(s))
        .child(foot(s, session))
}

/// Notes how large the `chat` of `session` is, or the main one. That doesn't depend on what waits in it, so it can't go back and forth.
/// One that comes into sight is new here, so another look follows, by which its cards know since when they can be read.
fn measured(chat: El, session: &str) -> El {
    let session = session.to_owned();
    chat.on_layout_tx(move |s: &mut App, [_, _, width, height], tx: &mut Tx| {
        if s.display.rooms.insert(session.clone(), [width, height]) == Some([width, height]) {
            tx.live_only();
        }
    })
}

/// The chat of another conversation or thread, on the display beside that. Its tab has its name.
pub fn chat_beside(s: &App, session: &str) -> El {
    let look = s.look();
    let chat = rune::col().key(beside_key(session)).w_full().h_full().min_h(0.0);
    let note = |words: &str| {
        let words = text(words.to_owned()).font(::look::text::BODY).color(look.muted).wrap();
        rune::col().w_full().padding(24.0).items_center().child(words)
    };
    if session == s.here() {
        return chat.child(note("This is the conversation that is open beside the display."));
    }
    if s.store.is_gone(session) {
        return chat.child(note("This conversation or thread was deleted."));
    }
    if s.directory_of(session).is_none() {
        return chat.child(note("Loading"));
    }
    let there = session.to_owned();
    measured(chat, session)
        .on_focus_within_change(move |s: &mut App, within, tx: &mut Tx| keyboard::in_chat_beside(s, &there, within, tx))
        .child(conversation::view(s, session, None))
        .children(said(look, s.trouble_in(session)))
        .child(foot(s, session))
}

/// The key of the chat of `session` on the display.
pub fn beside_key(session: &str) -> String {
    format!("beside-{session}")
}

/// The key of what stands under the messages of `session`.
pub fn foot_key(session: &str) -> String {
    format!("foot-of-{session}")
}

/// What stands under the messages of `session`: its text box, or what waits there. That stands above the bar of a thread
/// that is switched to voice, because the microphone stays open.
fn foot(s: &App, session: &str) -> El {
    let request = approvals::request(s, session);
    // They stand above whatever else is there, so nobody is kept from writing.
    let threads = approvals::threads(s, session);
    let write = || if s.writes_in(session) { text_box::view(s, session) } else { projects::thread_foot(s, session) };
    let voice = voice::view(s, session);
    // Above the text box it is drawn there.
    let writes = voice.is_none() && request.is_none() && s.writes_in(session);
    let go_on = if writes { None } else { ::projects::go_on(s, session) };
    // The bar under a thread leads to its conversation.
    let has_bar = voice.is_none() && request.is_none();
    let foot_of = voice.or_else(|| request.is_none().then(write)).map(|foot| approvals::after(s, session, foot));
    let beside = approvals::waits_beside(s, session).map(|words| {
        let words = text(words).font(::look::text::SMALL).color(s.look().waits).truncate().min_w(0.0).shrink();
        row().key("waits-beside").role("status").w_full().shrink_by(0.0).px(24.0).py(4.0).child(words)
    });
    // Whoever writes stays here, and what a thread of this conversation waits for comes first.
    let is_written = || s.text_box.state.draft(session).is_some_and(|draft| !draft.edit.text.trim().is_empty());
    let next =
        if request.is_none() && threads.is_none() && !is_written() { ::projects::next_line(s, session) } else { None };
    let foot = rune::col().key(foot_key(session)).w_full().min_h(0.0).shrink().children(beside);
    let foot = if approvals::holds_still(s, session) { foot.instant_changes() } else { foot };
    // Only a text box has the button that asks for voice.
    let no_voice = if writes { voice::card(s, session) } else { None };
    let foot = foot
        .children(go_on)
        .children(threads)
        .children(::projects::denied(s, session))
        .children(notes(s, session, has_bar));
    let running = ::projects::still_running(s, session);
    foot.children(request).children(no_voice).children(running).children(next).children(foot_of)
}

/// That notes about the thread `session`, such as comments on its changes, wait in the message to another conversation.
/// `has_bar`: below it stands a button that opens the conversation which the thread belongs to.
fn notes(s: &App, session: &str, has_bar: bool) -> Option<El> {
    let look = s.look();
    let to = s.takes_words_for(session).to_owned();
    let notes = if to == session { 0 } else { ::text_box::notes_about(s, &to, session) };
    let (notes, wait) = match notes {
        0 => return None,
        1 => ("1 note".to_owned(), "waits"),
        many => (format!("{many} notes"), "wait"),
    };
    let words = format!("{notes} about this thread {wait} in your message to #{}, which isn't sent yet.", s.name(&to));
    let words = text(words).font(::look::text::SMALL).color(look.waits).wrap_anywhere().min_w(0.0).shrink();
    // On the display it may stand beside that message.
    let leads = has_bar && s.store.root(session) == to;
    let goes = (s.here() != to && !leads).then(|| {
        ::look::button(look, "to-notes", "Go there").on_press(move |s: &mut App, tx: &mut Tx| s.open(&to, tx))
    });
    let line = row().key("notes").role("status").w_full().shrink_by(0.0).items_center();
    Some(line.gap(::look::space::S).px(24.0).py(4.0).child(words).children(goes))
}

/// How high the messages before the newest one can be before they scroll.
const EARLIER: f32 = 240.0;

/// What went wrong, one line each. Only what doesn't mend by itself can be closed.
pub fn troubles(s: &App, words: Vec<String>) -> Vec<El> {
    let look = s.look();
    // When the team ended, everything else that is wrong comes from that.
    let missing = missing::view(s).filter(|_| !s.team_ended());
    let nowhere = s.keyboard.says_nowhere(::display::opens_page(s)).map(|says| {
        let words = text(says.to_owned()).font(::look::text::NAME).color(look.waits);
        let line = row().key("nowhere").role("alert").w_full().center().px(24.0).py(8.0).fill(look.raised);
        line.child(words.wrap().shrink().min_w(0.0))
    });
    let nowhere = nowhere.into_iter();
    let mut lines: Vec<El> = nowhere.chain(missing).chain(no_github::view(s)).chain(said(look, words)).collect();
    // It stays the same line when another one comes above it, and whoever is on its button stays there.
    let line = |at: usize, problem: &String| {
        let of = if at == 0 { String::new() } else { format!("-{at}") };
        let close = ::look::icon_button(look, &format!("close-problem{of}"), "Close this message", &icons::CLOSE_SMALL)
            .on_press(move |s: &mut App, _: &mut Tx| s.closes(at));
        said(look, vec![problem.clone()])
            .into_iter()
            .map(move |line| line.shrink_by(0.0).key(format!("problem{of}")).child(close.clone()))
    };
    // The newest is the closest to where the person writes. However long the others are, there is room to write.
    if !s.earlier.is_empty() {
        let earlier = s.earlier.iter().enumerate().rev().flat_map(|(at, problem)| line(at + 1, problem));
        let earlier = rune::col().key("earlier-problems").w_full().max_h(EARLIER).min_h(40.0).children(earlier);
        lines.push(earlier.scroll(rune::ScrollSpec::default()));
    }
    lines.extend(s.problem.iter().flat_map(|problem| line(0, problem)));
    lines
}

fn said(look: &Look, words: Vec<String>) -> Vec<El> {
    let line = |words: String| {
        row().px(24.0).py(4.0).gap(8.0).w_full().center().role("alert").child(
            text(words).selectable(true).font(::look::text::BODY).color(look.muted).wrap_anywhere().shrink().min_w(0.0),
        )
    };
    words.into_iter().map(line).collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use host::Place;
    use rune::{AppSpec, Color, Env, Runtime};
    use types::{Colors, Settings};

    use super::*;
    use crate::kept::Kept;
    use crate::launch::{Conversation, Launch};

    /// The window on `page`, on a desktop that prefers dark windows or light ones.
    fn drawn(page: Page, colors: Colors, dark: bool) -> Runtime<App> {
        drawn_in((1200.0, 700.0), page, colors, dark)
    }

    fn drawn_in(size: (f32, f32), page: Page, colors: Colors, dark: bool) -> Runtime<App> {
        let (agents, _) = opencode::testing::opencode();
        let mut app = App::new(Launch {
            agents,
            tracker: Box::new(tracker::Nowhere::default()),
            directory: "/work".into(),
            conversation: Conversation::New("ses_new".into()),
            start: false,
            by_chance: false,
            kept: Kept::read(crate::kept::tests::nowhere()).unwrap(),
        });
        app.attach(std::sync::Arc::new(|| {}));
        app.change_settings(Settings { colors, ..app.settings().clone() });
        app.page = page;
        app.problem = Some("Something is wrong".into());
        // The dialog of a window that waits to close.
        app.closing = Instant::now().checked_sub(Duration::from_secs(5));
        let spec = AppSpec {
            fonts: look::FONTS,
            families: look::FAMILIES,
            ..AppSpec::new("test", size, || unreachable!("the state is made above"), view)
        };
        let mut drawn = spec.with_state(app).headless_runtime(size, Env::new(dark, 1.0));
        settle(&mut drawn);
        drawn
    }

    fn settle(drawn: &mut Runtime<App>) {
        (0..90).for_each(|_| {
            drawn.frame(1.0 / 60.0);
        });
    }

    /// The window doesn't get larger with the text, so what doesn't fit any more makes room, and nothing is cut off.
    #[test]
    fn with_larger_text_less_fits_into_the_window() {
        let both = |drawn: &Runtime<App>| drawn.find("chat").is_some() && drawn.find("display-column").is_some();
        let within = |drawn: &Runtime<App>| {
            let [left, _, width, _] = drawn.presented("chat").expect("it is drawn").0;
            left + width
        };
        // Something is on the display.
        let drawn_in = |size: (f32, f32)| {
            let mut drawn = drawn_in(size, Page::Talk, Colors::Dark, true);
            drawn.update(|s, _| {
                let here = s.here().to_owned();
                ::display::open_empty(s, &here);
                s.projects.canvas_first = false;
            });
            settle(&mut drawn);
            drawn
        };
        let mut plain = drawn_in((1200.0, 700.0));
        assert!(both(&plain));
        plain.set_system_text_scale(1.6);
        settle(&mut plain);
        assert!(!both(&plain) && (within(&plain) - 750.0).abs() < 1.0, "{}", within(&plain));
        // What still fits stays: 1500 points are 1200 of these, as much as before.
        let mut wide = drawn_in((1500.0, 875.0));
        wide.set_system_text_scale(1.25);
        settle(&mut wide);
        assert!(both(&wide) && wide.find("show-channels").is_none());
        assert_eq!(wide.state.display.window.get(), Some([1200.0, 700.0]));
        // What the user marks in a recording is found by it.
        assert_eq!(::display::DisplayHost::larger(&wide.state), 1.25);
        // The font of Plasma does the same.
        plain.set_system_text_scale(1.0);
        plain.update(|s, _| s.larger = 1.6);
        settle(&mut plain);
        assert!(!both(&plain) && (within(&plain) - 750.0).abs() < 1.0, "{}", within(&plain));
        // The user's own choice comes before both. One that somebody wrote into the file has limits.
        for (size, within_it) in [(100, true), (150, false), (1000, false), (0, true)] {
            plain.update(|s, _| s.change_settings(Settings { size: Some(size), ..s.settings().clone() }));
            settle(&mut plain);
            assert_eq!(both(&plain), within_it, "{size}");
        }
    }

    /// Every color on screen, with where it is.
    fn colors_of(drawn: &Runtime<App>) -> Vec<(String, [Option<Color>; 4])> {
        let elements = drawn.elements().into_iter();
        elements.map(|e| (e.path, [Some(e.fill), e.effective_fill, e.border_color, e.text_color])).collect()
    }

    /// The window with the conversation `ses_here`, the keyboard in its text box, and `text` there.
    fn talks(text: &str) -> Runtime<App> {
        let mut drawn = drawn_in((1300.0, 800.0), Page::Talk, Colors::Dark, true);
        drawn.update(|s, tx| {
            (s.closing, s.problem) = (None, None);
            for id in ["ses_there", "ses_here"] {
                let info = types::Session { id: id.into(), directory: "/work".into(), ..Default::default() };
                s.store.apply(types::Update::Session(Box::new(info)));
                s.go(Place::Session(id.into()), tx);
            }
        });
        looks(&mut drawn);
        drawn.update(|s, _| {
            s.writing_mut().edit = rune::TextEdit::new(text);
            s.writing_mut().edit.focused = true;
        });
        looks(&mut drawn);
        assert_eq!(drawn.state.place(), Place::Session("ses_here".into()));
        drawn
    }

    /// Draws, and lets the parts look at what is new.
    fn looks(drawn: &mut Runtime<App>) {
        for _ in 0..3 {
            drawn.update(|s, tx| _ = s.poll(1.0, tx));
            settle(drawn);
        }
    }

    #[test]
    fn alt_left_leads_back_from_an_empty_text_box_and_moves_by_words_in_a_text() {
        let alt = |key: rune::Key| rune::KeyEvent { key, mods: rune::Mods { alt: true, ..rune::Mods::NONE } };
        for (text, leads) in [("", true), ("Light the lamp", false)] {
            let mut drawn = talks(text);
            drawn.key(alt(rune::Key::Left));
            settle(&mut drawn);
            let place = if leads { "ses_there" } else { "ses_here" };
            assert_eq!(drawn.state.place(), Place::Session(place.into()), "with {text:?}");
        }
    }

    #[test]
    fn what_waits_next_is_said_to_nobody_who_writes() {
        for (text, says) in [("", true), ("Light the lamp", false)] {
            let mut drawn = talks(text);
            let asks = |id: &str, session: &str| {
                let request = types::recordings::approval();
                types::Update::Asked(types::Request { id: id.into(), session: Some(session.into()), ..request })
            };
            drawn.update(|s, _| {
                s.store.apply(asks("per_here", "ses_here"));
                s.store.apply(asks("per_there", "ses_there"));
            });
            looks(&mut drawn);
            assert!(drawn.find("next-waits").is_none());
            drawn.update(|s, _| s.store.apply(types::Update::Answered("per_here".into())));
            looks(&mut drawn);
            assert_eq!(drawn.find("next-waits").is_some(), says, "with {text:?}");
        }
    }

    #[test]
    fn a_window_with_room_for_one_leads_from_the_display_back_to_the_chat() {
        let mut drawn = drawn_in((700.0, 700.0), Page::Talk, Colors::Dark, true);
        drawn.update(|s, _| {
            s.closing = None;
            s.projects.canvas_first = true;
        });
        settle(&mut drawn);
        assert!(drawn.find("chat").is_none() && drawn.find("show-channels").is_some());
        host::click(&mut drawn, "show-chat");
        settle(&mut drawn);
        assert!(drawn.find("chat").is_some() && drawn.find("show-chat").is_none());
        assert!(drawn.find("show-display").is_some());
        // So does the list, also with the conversation that is open.
        host::click(&mut drawn, "show-display");
        settle(&mut drawn);
        host::click(&mut drawn, "show-channels");
        settle(&mut drawn);
        host::click(&mut drawn, "channel-ses_new");
        settle(&mut drawn);
        assert!(drawn.find("chat").is_some() && drawn.find("show-chat").is_none());
    }

    #[test]
    fn the_desktop_does_not_change_the_colors() {
        for page in [Page::Start, Page::Talk, Page::Setup, Page::SetUp, Page::Accounts] {
            for (colors, look) in [(Colors::Dark, Look::dark()), (Colors::Lighter, Look::lighter())] {
                let mut dark = drawn(page, colors, true);
                let mut light = drawn(page, colors, false);
                let expected = colors_of(&dark);
                assert!(expected.len() > 40 && expected.iter().any(|(path, _)| path.contains("closing")));
                assert_eq!(colors_of(&light), expected);
                // The preference changes while the window is open.
                for (drawn, prefers_dark) in [(&mut dark, false), (&mut light, true)] {
                    drawn.set_system_dark(prefers_dark);
                    settle(drawn);
                    assert_eq!(colors_of(drawn), expected);
                }
                let ground =
                    expected.iter().find(|(path, _)| path.ends_with("window")).expect("the window has a ground");
                assert_eq!(ground.1[0], Some(look.side));
            }
        }
    }

    /// Where the page `key` stands in the first frame after a click on `on`, and how much of it is seen.
    fn after(drawn: &mut Runtime<App>, on: &str, key: &str) -> (f32, f32) {
        host::click(drawn, on);
        let ([_, y, ..], seen) = drawn.presented(key).unwrap_or_else(|| panic!("{key} is drawn at once"));
        (y, seen)
    }

    fn on_home(less_motion: bool) -> Runtime<App> {
        let mut drawn = drawn_in((1300.0, 700.0), Page::Start, Colors::Dark, true);
        drawn.update(|s, tx| {
            s.closing = None;
            s.change_settings(Settings { less_motion, ..s.settings().clone() });
            ::projects::poll(s, tx);
        });
        settle(&mut drawn);
        drawn
    }

    #[test]
    fn a_page_comes_from_the_side_of_its_button_and_is_there_at_once() {
        let mut drawn = on_home(false);
        for (on, key, below) in [
            ("to-settings", "start-settings", true),
            ("to-usage", "start-usage", false),
            ("to-settings", "start-settings", true),
            ("to-home", "start", false),
        ] {
            let (y, seen) = after(&mut drawn, on, key);
            assert!((5.0..30.0).contains(&if below { y } else { -y }), "{key} starts at {y}");
            assert!((0.3..0.9).contains(&seen), "{key} is seen, but not whole yet: {seen}");
            settle(&mut drawn);
            assert_eq!(drawn.presented(key).unwrap(), (drawn.presented(key).unwrap().0, 1.0));
            assert!(drawn.presented(key).unwrap().0[1].abs() < 0.1);
        }
    }

    /// Whoever aims at the text box, a card or a channel in the first frame hits it: only the messages glide.
    #[test]
    fn around_the_messages_everything_stands_in_its_place_from_the_first_frame() {
        let mut drawn = talks("");
        drawn.update(|s, _| {
            // Nothing more is to come of what is there.
            s.lists = (true, true);
            for (id, home) in [("ses_there", "/work"), ("ses_here", "/work"), ("ses_far", "/far")] {
                s.agents.hear_info(opencode::testing::session(id, None, home, 1));
                s.agents.hear(opencode::testing::Incoming::Messages { session: id.into(), messages: Vec::new() });
            }
            let asks = types::Request {
                id: "per_1".into(),
                session: Some("ses_there".into()),
                ..types::recordings::approval()
            };
            s.store.apply(types::Update::Asked(asks));
        });
        looks(&mut drawn);
        // Where each element stands that isn't a message or on the strip, and how much of it is seen.
        let around = |drawn: &Runtime<App>| {
            let all = drawn.elements().into_iter().filter(|one| !one.exiting && !one.path.contains("/room-of-"));
            let all = all.filter(|one| one.path.contains("/columns/") || one.path.contains("/channels-side/"));
            all.map(|one| (one.path, (one.rect, one.opacity))).collect::<std::collections::BTreeMap<_, _>>()
        };
        for (on, has, comes) in [
            ("to-home", None, false),
            ("project-/work", Some("text-box-ses_here"), true),
            ("channel-ses_there", Some("per_1"), true),
            ("channel-ses_here", Some("text-box-ses_here"), true),
            ("project-/far", Some("text-box-ses_far"), true),
            ("to-settings", None, false),
            ("project-/work", Some("text-box-ses_here"), true),
        ] {
            host::click(&mut drawn, on);
            let first = around(&drawn);
            let messages = |drawn: &Runtime<App>| {
                let key = format!("messages-{}", drawn.state.here());
                comes.then(|| drawn.presented(&key).expect("they are there").0[1])
            };
            let from = messages(&drawn);
            settle(&mut drawn);
            let rests = around(&drawn);
            for (path, stands) in &rests {
                if let Some(was) = first.get(path) {
                    assert_eq!(was, stands, "after {on}: {path}");
                }
            }
            assert!(
                has.is_none_or(|has| first.keys().any(|path| path.contains(has))),
                "{on}: {has:?} is there at once"
            );
            assert!(!comes || from != messages(&drawn), "{on}: the messages glide");
        }
    }

    /// Nobody clicked for it: it comes when the server has answered, or when saving takes long.
    #[test]
    fn the_question_before_the_window_closes_fades_in_in_its_place() {
        let mut drawn = talks("");
        drawn.update(|s, tx| {
            s.leaves = Some(crate::closing::Leaves::Runs(None));
            s.poll(1.0, tx);
        });
        drawn.frame(1.0 / 60.0);
        let (place, seen) = drawn.presented("closing-anyway").expect("it can be clicked at once");
        assert!((0.0..0.9).contains(&seen), "{seen}");
        settle(&mut drawn);
        assert_eq!(drawn.presented("closing-anyway"), Some((place, 1.0)));
    }

    #[test]
    fn a_click_in_the_middle_goes_straight_on() {
        let mut drawn = on_home(false);
        for on in ["to-settings", "to-usage", "to-settings", "to-usage", "to-home", "to-settings"] {
            host::click(&mut drawn, on);
            drawn.frame(1.0 / 60.0);
        }
        // What is typed is for the page that came last.
        host::click(&mut drawn, "settings-search");
        drawn.key(rune::KeyEvent { key: rune::Key::Text("zoom".into()), mods: rune::Mods::NONE });
        settle(&mut drawn);
        assert!(drawn.find("setting-size").is_some() && drawn.find("setting-colors").is_none());
        let pages = ["start", "start-usage", "start-settings"].map(|key| drawn.presented(key).is_some());
        assert_eq!(pages, [false, false, true]);
    }

    #[test]
    fn with_less_motion_a_page_only_fades() {
        let mut drawn = on_home(true);
        let (y, _) = after(&mut drawn, "to-settings", "start-settings");
        assert_eq!(y, 0.0);
        settle(&mut drawn);
        assert_eq!(drawn.presented("start-settings").unwrap().1, 1.0);
    }
}
