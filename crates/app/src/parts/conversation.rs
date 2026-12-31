//! The "Conversation" part: the messages of a conversation or a thread.

use conversation::{ConversationHost, State};
use display::DisplayHost as _;
use host::Host as _;
use rune::{El, KeyEvent, Tx, col};
use types::{Item, Update, tracker};

use crate::app::App;

#[derive(Default)]
pub struct Part {
    state: State,
}

impl ConversationHost for App {
    fn conversation(&self) -> &State {
        &self.conversation.state
    }
    fn conversation_mut(&mut self) -> &mut State {
        &mut self.conversation.state
    }
    fn waker(&self) -> rune::Waker {
        App::waker(self)
    }
    fn tab_name(&self, item: &Item) -> String {
        ::display::name_of(item)
    }
    fn has_tab(&self, session: &str, item: &Item) -> bool {
        let name = self.tab_name(item);
        let here = App::here(self);
        // Such as a file of a thread that works in a folder of its own. It comes in the dialog.
        if self.directory(here) != self.directory(session) {
            return true;
        }
        let canvas = self.display().canvases.get(here);
        canvas.is_some_and(|canvas| canvas.tabs().any(|tab| ::display::name_of(&tab.item) == name))
    }
    fn on_screen(&self, session: &str) -> bool {
        self.chats().iter().any(|chat| chat == session)
    }
}

pub use ::conversation::{sent, shows_itself};

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    ::conversation::hear(s, update, tx);
}

pub fn hear_tracker(s: &mut App, update: &tracker::Update, tx: &mut Tx) {
    ::conversation::hear_tracker(s, update, tx);
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    ::conversation::poll(s, tx)
}

pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    ::conversation::key(s, ev, tx)
}

/// The messages of `session`, under `header` and what is to be said about its task.
pub fn view(s: &App, session: &str, header: Option<El>) -> El {
    let messages = ::conversation::view(s, session);
    // On the display they come with their tab.
    let messages = if header.is_some() { ::projects::messages_come(s, messages) } else { messages };
    // On their way they don't lie over the heading, or over what stands above the text box.
    let messages = col().key(format!("room-of-{session}")).grow(1.0).min_h(0.0).w_full().clip_y().child(messages);
    col()
        .key(format!("chat-of-{session}"))
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .fill(s.look().chat)
        .children(header)
        .children(::projects::head(s, session))
        .child(messages)
}

#[cfg(test)]
mod tests {
    use opencode::testing::{Asked, Incoming, session};
    use rune::{AppSpec, Env, Runtime, TextEdit};
    use serde_json::json;
    use types::agents::When;
    use types::{Author, Message, UserMessage};

    use super::*;
    use crate::launch::{Conversation, Launch};

    const HERE: &str = "ses_harbor";
    const FRAME: f64 = 1.0 / 60.0;

    /// The whole window, on a conversation with `count` messages, as `main` puts it together.
    fn window(count: usize, less_motion: bool) -> (Runtime<App>, Asked) {
        let (agents, asked) = opencode::testing::opencode();
        let mut app = App::new(Launch {
            agents,
            tracker: Box::new(::tracker::Nowhere::default()),
            directory: "/harbor".into(),
            conversation: Conversation::Open(HERE.into()),
            start: false,
            by_chance: false,
            kept: crate::kept::Kept::read(crate::kept::tests::nowhere()).unwrap(),
        });
        app.attach(std::sync::Arc::new(|| {}));
        app.agents.hear_info(session(HERE, None, "/harbor", 1));
        app.agents.hear(Incoming::Messages { session: HERE.into(), messages: Vec::new() });
        app.poll(0.0, &mut Tx::default());
        let said = |at: usize| {
            let text = "The lamp turns.\n\n".repeat(3);
            let by = Author::User;
            Message::User(UserMessage { id: format!("msg_{at:03}"), created: Some(1), text, files: Vec::new(), by })
        };
        let messages = (0..count).map(said).collect();
        app.store.apply(Update::Messages { session: HERE.into(), messages, older: false });
        app.writing_mut().edit = TextEdit::new("Light the harbor.");
        asked.take(&app.agents);
        let size = (1400.0, 900.0);
        let spec = AppSpec {
            fonts: rune_theme_opencode::FONTS,
            families: rune_theme_opencode::FAMILIES,
            poll: Some(App::poll),
            on_key: Some(App::key),
            ..AppSpec::new("test", size, || unreachable!("the state is made above"), crate::view::view)
        };
        let mut drawn = spec.with_state(app).headless_runtime(size, Env::new(true, 1.0));
        drawn.set_system_reduced_motion(less_motion);
        run(&mut drawn, 60);
        (drawn, asked)
    }

    fn run(drawn: &mut Runtime<App>, frames: usize) {
        (0..frames).for_each(|_| {
            drawn.frame(FRAME);
        });
    }

    /// Where the element with the key `key` is drawn: its upper edge.
    fn top(drawn: &Runtime<App>, key: &str) -> Option<f32> {
        drawn.presented(key).map(|([_, y, ..], _)| y)
    }

    fn sent_id(drawn: &Runtime<App>) -> String {
        drawn.state.store.talk(HERE).unwrap().messages.last().expect("a message").id().to_owned()
    }

    fn field(drawn: &Runtime<App>) -> f32 {
        top(drawn, &format!("text-box-{HERE}/prompt")).expect("there is a text box")
    }

    /// The cursor stays in the text box, where Escape stops the agent.
    #[test]
    fn escape_closes_the_menu_of_a_message_and_leaves_the_agent_at_work() {
        let (mut drawn, asked) = window(2, false);
        host::click(&mut drawn, &format!("send-{HERE}"));
        drawn.update(|s, _| {
            s.agents.hear_event("session.execution.started", &json!({ "sessionID": HERE }));
        });
        run(&mut drawn, 60);
        assert!(drawn.state.store.works(HERE) && drawn.state.writing().edit.focused);
        asked.take(&drawn.state.agents);
        let ([x, y, _, h], _) = drawn.presented("message-msg_001").expect("the message is drawn");
        drawn.secondary_down(x + 8.0, y + h / 2.0);
        drawn.secondary_up(x + 8.0, y + h / 2.0);
        run(&mut drawn, 60);
        let menu = format!("menu-{HERE}");
        let open = |drawn: &Runtime<App>| {
            drawn.elements().iter().any(|element| !element.exiting && element.key.as_deref() == Some(&menu))
        };
        assert!(open(&drawn));
        drawn.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE });
        run(&mut drawn, 60);
        assert!(!open(&drawn), "it is closed");
        assert_eq!(asked.take(&drawn.state.agents), [] as [String; 0], "nobody asked to stop");
        assert!(drawn.state.writing().edit.focused, "the cursor is back in the text box");
    }

    /// Whoever only looked at it goes on writing. By the keyboard they come back to where they were, on the file.
    #[test]
    fn after_a_file_was_looked_at_the_letters_go_where_they_went_before() {
        let look = |by_key: bool, close: fn(&mut Runtime<App>)| {
            let (mut drawn, _asked) = window(2, false);
            drawn.window_focus(true);
            drawn.update(|s, _| {
                let data = Some("bGFtcA==".into());
                let files = vec![types::Attachment { name: "lamp.txt".into(), mime: "text/plain".into(), data }];
                let says = UserMessage { id: "msg_901".into(), created: Some(2), files, ..Default::default() };
                s.store.apply(Update::Message { session: HERE.into(), message: Box::new(Message::User(says)) });
            });
            run(&mut drawn, 60);
            host::click(&mut drawn, &format!("text-box-{HERE}/prompt"));
            run(&mut drawn, 5);
            assert!(drawn.state.writing().edit.focused, "they write");
            let chip = "attached-msg_901--0";
            if by_key {
                drawn.update(move |_, tx| tx.focus(chip, true));
                run(&mut drawn, 5);
                drawn.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::NONE });
                drawn.key_up(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::NONE });
            } else {
                host::click(&mut drawn, chip);
            }
            run(&mut drawn, 60);
            assert!(drawn.state.display.state.has_dialog(), "it is open");
            close(&mut drawn);
            run(&mut drawn, 60);
            assert!(!drawn.state.display.state.has_dialog(), "it is closed");
            drawn.key(rune::KeyEvent { key: rune::Key::Text("x".into()), mods: rune::Mods::NONE });
            run(&mut drawn, 5);
            drawn.state.writing().edit.text.contains('x')
        };
        let escape = |drawn: &mut Runtime<App>| {
            drawn.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE });
        };
        assert!(look(false, escape), "after Escape");
        assert!(look(false, |drawn| host::click(drawn, "over-close")), "after the cross");
        assert!(!look(true, escape), "the file has the keyboard again");
    }

    /// What Rune warns about can be a defect that nobody sees, such as a view that stays as it was.
    #[test]
    fn the_pointer_on_its_way_through_the_window_makes_no_warnings() {
        let (mut drawn, _asked) = window(4, false);
        drawn.enable_key_warnings();
        let mut warnings = Vec::new();
        for (x, y) in (0..80).map(|at| at as f32 * 10.0).flat_map(|y| [(500.0, y), (900.0, y), (30.0, y)]) {
            drawn.pointer_move(x, y);
            run(&mut drawn, 20);
            warnings.extend(drawn.portal_warnings().iter().chain(drawn.key_warnings().unwrap()).cloned());
        }
        warnings.extend(drawn.live_only_warnings().iter().cloned());
        warnings.sort();
        warnings.dedup();
        assert!(warnings.is_empty(), "{warnings:#?}");
    }

    #[test]
    fn a_sent_message_flies_from_the_text_box_to_its_place_and_goes_out_once() {
        let (mut drawn, asked) = window(2, false);
        let from = field(&drawn);
        host::click(&mut drawn, &format!("send-{HERE}"));
        assert!(drawn.state.writing().edit.text.is_empty(), "the text box let go of it");
        let place = format!("sent-{}", sent_id(&drawn));
        let first = top(&drawn, &place).expect("it is drawn in the very next frame");
        assert!((first - from).abs() < 30.0, "it starts at {first}, and the text box is at {from}");
        run(&mut drawn, 8);
        let halfway = top(&drawn, &place).unwrap();
        run(&mut drawn, 120);
        let end = top(&drawn, &place).unwrap();
        assert!(end + 20.0 < halfway && halfway + 20.0 < first, "{first}, {halfway}, {end}");
        let went = asked.take(&drawn.state.agents);
        assert_eq!(went.iter().filter(|asked| asked.starts_with("send")).count(), 1, "{went:?}");
        assert_eq!(drawn.state.store.talk(HERE).unwrap().messages.len(), 3);
    }

    #[test]
    fn with_less_motion_it_is_in_its_place_at_once() {
        let (mut drawn, _asked) = window(2, true);
        host::click(&mut drawn, &format!("send-{HERE}"));
        let place = format!("sent-{}", sent_id(&drawn));
        let first = top(&drawn, &place).unwrap();
        run(&mut drawn, 120);
        assert!((first - top(&drawn, &place).unwrap()).abs() < 1.0);
    }

    #[test]
    fn a_message_that_waits_for_the_agent_does_not_fly() {
        let (mut drawn, _asked) = window(2, false);
        drawn.update(|s, _| {
            s.agents.hear_event("session.execution.started", &json!({ "sessionID": HERE }));
        });
        run(&mut drawn, 60);
        assert!(drawn.state.store.works(HERE));
        drawn.update(|s, tx| {
            text_box::send(s, HERE, When::Queued, tx).unwrap();
        });
        drawn.frame(FRAME);
        let talk = drawn.state.store.talk(HERE).unwrap();
        assert_eq!((talk.messages.len(), talk.waiting.len()), (2, 1));
        let id = talk.waiting[0].message.id.clone();
        assert!(top(&drawn, &format!("sent-{id}")).is_none());
        // The agent reads it later. It was sent long ago then, and comes like any other.
        drawn.update(|s, tx| {
            let read = UserMessage { id: id.clone(), created: Some(2), text: "Light".into(), ..Default::default() };
            let news = Update::Message { session: HERE.into(), message: Box::new(Message::User(read)) };
            s.store.apply(news.clone());
            hear(s, &news, tx);
        });
        drawn.frame(FRAME);
        let (at, field) = (top(&drawn, &format!("sent-{id}")).unwrap(), field(&drawn));
        assert!(at + 30.0 < field, "{at}, and the text box is at {field}");
    }

    /// The place where somebody reads is still there when they come back, and what came since is counted.
    #[test]
    fn whoever_goes_elsewhere_comes_back_to_where_they_read() {
        const OTHER: &str = "ses_other";
        let (mut drawn, _asked) = window(60, false);
        drawn.update(|s, _| {
            s.agents.hear_info(session(OTHER, None, "/harbor", 1));
        });
        run(&mut drawn, 90);
        host::click(&mut drawn, "section-away");
        run(&mut drawn, 60);
        let go = |drawn: &mut Runtime<App>, to: &'static str| {
            host::click(drawn, &format!("channel-{to}"));
            run(drawn, 90);
        };
        let button = |drawn: &Runtime<App>| {
            let elements = drawn.elements();
            let key = format!("to-the-end-{HERE}");
            elements
                .iter()
                .find(|one| one.key.as_ref() == Some(&key) && !one.exiting)
                .map(|one| one.label.clone().unwrap())
        };
        // What came while they were at the end isn't new.
        drawn.update(|s, tx| {
            let part = types::Part::Text { text: "It turns.\n\n".repeat(60) };
            let id = "msg_801".into();
            let reply = types::Reply { id, created: 2, parts: vec![part], ..Default::default() };
            // No row shows the note that the agent rests.
            let note = types::Notice { id: "msg_802".into(), ends_turn: true, ..Default::default() };
            for message in [Message::Reply(Box::new(reply)), Message::Notice(note)] {
                let news = Update::Message { session: HERE.into(), message: Box::new(message) };
                s.store.apply(news.clone());
                hear(s, &news, tx);
            }
        });
        run(&mut drawn, 90);
        assert_eq!(button(&drawn), None);
        drawn.wheel(900.0, 400.0, 900.0);
        run(&mut drawn, 90);
        assert_eq!(button(&drawn).as_deref(), Some("Jump to the newest"));
        host::click(&mut drawn, &format!("to-the-end-{HERE}"));
        run(&mut drawn, 180);
        // Whoever was at the end comes back to the end.
        go(&mut drawn, OTHER);
        go(&mut drawn, HERE);
        assert_eq!(button(&drawn), None);
        // Where each message stands that is in sight.
        let in_sight = |drawn: &Runtime<App>| {
            let all = (0..60).filter_map(|at| Some((at, top(drawn, &format!("message-msg_{at:03}"))?)));
            all.filter(|(_, y)| (100.0..500.0).contains(y)).collect::<Vec<_>>()
        };
        for far in [300.0, 1234.0, 2000.0] {
            drawn.update(move |_, tx| tx.scroll_to_y(format!("messages-{HERE}"), far));
            run(&mut drawn, 90);
            let was = in_sight(&drawn);
            assert!(was.len() > 2, "{was:?}");
            assert_eq!(button(&drawn).as_deref(), Some("Jump to the newest"));
            go(&mut drawn, OTHER);
            go(&mut drawn, HERE);
            let is = in_sight(&drawn);
            let same = |((one, was), (other, is)): (&(i32, f32), &(i32, f32))| one == other && (was - is).abs() < 1.0;
            assert!(was.len() == is.len() && was.iter().zip(&is).all(same), "{far}: {was:?}, {is:?}");
        }
        // While they glide in they come nearer to that place in each frame, and are never anywhere else.
        drawn.update(move |_, tx| tx.scroll_to_y(format!("messages-{HERE}"), 1234.0));
        run(&mut drawn, 90);
        let (at, rests) = in_sight(&drawn)[0];
        go(&mut drawn, OTHER);
        host::click(&mut drawn, &format!("channel-{HERE}"));
        let key = format!("message-msg_{at:03}");
        // They come from above, and aren't drawn over the heading.
        let [x, y, wide, _] = drawn.presented(&format!("room-of-{HERE}")).unwrap().0;
        let reaches = |drawn: &Runtime<App>, y: f32| {
            let there = drawn.elements_at(x + wide / 2.0, y);
            there.iter().any(|one| one.key.as_deref() == Some(&*format!("messages-{HERE}")))
        };
        assert!(reaches(&drawn, y + 2.0) && !reaches(&drawn, y - 2.0));
        let far: Vec<f32> = (0..30)
            .map(|_| {
                let far = drawn.presented(&key).map_or(f32::INFINITY, |(rect, _)| rect[1] - rests);
                run(&mut drawn, 1);
                far.abs()
            })
            .collect();
        assert!(far[0] > 1.0 && far[0] <= look::motion::COME_FROM, "it comes from beside its place: {far:?}");
        assert!(far.windows(2).all(|two| two[1] <= two[0] + 0.5), "{far:?}");
        assert!(far.last().unwrap() < &1.0, "{far:?}");
        for at in 0..2 {
            go(&mut drawn, OTHER);
            drawn.update(|s, tx| {
                let id = format!("msg_9{at}0");
                let said = types::Message::User(UserMessage {
                    id,
                    created: Some(3),
                    text: "Is it lit?".into(),
                    ..Default::default()
                });
                let part = types::Part::Text { text: "It is lit.".into() };
                let reply =
                    types::Reply { id: format!("msg_9{at}1"), created: 4, parts: vec![part], ..Default::default() };
                for message in [said, types::Message::Reply(Box::new(reply))] {
                    let news = Update::Message { session: HERE.into(), message: Box::new(message) };
                    s.store.apply(news.clone());
                    hear(s, &news, tx);
                }
            });
            run(&mut drawn, 5);
            go(&mut drawn, HERE);
            assert_eq!(button(&drawn), Some(format!("Jump to the newest ({} new)", at + 1)));
        }
        host::click(&mut drawn, &format!("to-the-end-{HERE}"));
        run(&mut drawn, 180);
        assert_eq!(button(&drawn), None);
        go(&mut drawn, OTHER);
        go(&mut drawn, HERE);
        assert_eq!(button(&drawn), None, "they were at the end");
    }

    #[test]
    fn whoever_reads_further_up_comes_to_the_message_that_they_send() {
        let (mut drawn, _asked) = window(60, false);
        let list = format!("messages-{HERE}");
        drawn.update(move |_, tx| tx.scroll_to_y(list, 0.0));
        run(&mut drawn, 60);
        assert!(drawn.find(&format!("to-the-end-{HERE}")).is_some(), "the newest messages are out of sight");
        host::click(&mut drawn, &format!("send-{HERE}"));
        run(&mut drawn, 180);
        let (at, field) = (top(&drawn, &format!("sent-{}", sent_id(&drawn))).expect("it is drawn"), field(&drawn));
        assert!((0.0..field).contains(&at), "{at}, and the text box is at {field}");
    }

    #[test]
    fn two_messages_right_after_each_other_both_go_out_once_and_find_their_places() {
        let (mut drawn, asked) = window(2, false);
        host::click(&mut drawn, &format!("send-{HERE}"));
        let first = sent_id(&drawn);
        drawn.update(|s, _| s.writing_mut().edit = TextEdit::new("And the pier."));
        drawn.frame(FRAME);
        host::click(&mut drawn, &format!("send-{HERE}"));
        run(&mut drawn, 180);
        assert!(drawn.state.writing().edit.text.is_empty());
        let went = asked.take(&drawn.state.agents);
        assert_eq!(went.iter().filter(|asked| asked.starts_with("send")).count(), 2, "{went:?}");
        let talk = drawn.state.store.talk(HERE).unwrap();
        let ids = talk.messages.iter().map(Message::id).chain(talk.waiting.iter().map(|one| &*one.message.id));
        let ids: Vec<String> = ids.map(str::to_owned).collect();
        assert_eq!((ids.len(), &ids[2]), (4, &first), "{ids:?}");
        let at = top(&drawn, &format!("sent-{first}")).unwrap();
        assert!(at + 30.0 < field(&drawn), "the second one doesn't keep the first in the air");
    }

    #[test]
    fn a_message_goes_out_when_the_window_turns_to_another_conversation_in_the_same_moment() {
        const OTHER: &str = "ses_pier";
        let (mut drawn, asked) = window(2, false);
        drawn.update(|s, _| s.agents.hear_info(session(OTHER, None, "/harbor", 2)));
        run(&mut drawn, 2);
        drawn.update(|s, tx| {
            text_box::send(s, HERE, When::Now, tx).unwrap();
            s.open(OTHER, tx);
        });
        run(&mut drawn, 2);
        let place = format!("sent-{}", sent_id(&drawn));
        assert!(top(&drawn, &place).is_none(), "nothing flies through another conversation");
        let went = asked.take(&drawn.state.agents);
        assert_eq!(went.iter().filter(|asked| asked.starts_with("send")).count(), 1, "{went:?}");
        // Back there, it is in its place and doesn't set off late.
        drawn.update(|s, tx| s.open(HERE, tx));
        drawn.frame(FRAME);
        let (at, field) = (top(&drawn, &place).unwrap(), field(&drawn));
        assert!(at + 30.0 < field, "{at}, and the text box is at {field}");
    }

    #[test]
    fn a_kept_message_that_goes_out_by_itself_moves_nothing() {
        let (mut drawn, asked) = window(60, false);
        let tell = |drawn: &mut Runtime<App>, update: Update| {
            drawn.update(|s, tx| {
                s.store.apply(update.clone());
                super::super::text_box::hear(s, &update, tx);
                hear(s, &update, tx);
            });
            drawn.frame(FRAME);
        };
        tell(&mut drawn, Update::Works { session: HERE.into(), works: true });
        // Another model can't come into the work that goes on, so the message waits here until that is over.
        drawn.update(|s, _| {
            let model = types::ModelChoice { provider: "standin".into(), id: "large".into(), effort: None };
            s.writing_mut().pick.model = Some(model);
        });
        run(&mut drawn, 30);
        host::click(&mut drawn, &format!("other-{HERE}"));
        assert!(drawn.state.writing().edit.text.is_empty(), "it is kept");
        let list = format!("messages-{HERE}");
        drawn.update(move |s, tx| {
            s.problem = Some("Nobody has read this.".into());
            tx.scroll_to_y(list, 0.0);
        });
        run(&mut drawn, 60);
        let first = |drawn: &Runtime<App>| top(drawn, "message-msg_000").expect("the oldest one shows");
        let before = first(&drawn);
        let known = drawn.state.store.session(HERE).unwrap().clone();
        let (outcome, idle) = (Some(types::Outcome::Succeeded), Some(crate::app::now_ms()));
        tell(&mut drawn, Update::Session(Box::new(types::Session { outcome, idle, ..known })));
        asked.take(&drawn.state.agents);
        tell(&mut drawn, Update::Works { session: HERE.into(), works: false });
        run(&mut drawn, 120);
        let went = asked.take(&drawn.state.agents);
        assert_eq!(went.iter().filter(|asked| asked.starts_with("send")).count(), 1, "{went:?}");
        assert_eq!(first(&drawn), before, "whoever reads further up stays there");
        assert_eq!(drawn.state.problem.as_deref(), Some("Nobody has read this."));
    }

    #[test]
    fn the_buttons_of_the_text_box_work_while_a_message_flies_over_them() {
        let (mut drawn, asked) = window(2, false);
        let send = format!("send-{HERE}");
        host::click(&mut drawn, &send);
        let flying = format!("sent-{}", sent_id(&drawn));
        // The button to send stands beside the messages. The one before it doesn't, and is there while the agent works.
        drawn.update(|s, _| {
            s.store.apply(Update::Works { session: HERE.into(), works: true });
            s.writing_mut().edit = TextEdit::new("And the pier.");
        });
        drawn.frame(0.002);
        let ([left, upper, wide, high], _) = drawn.presented(&format!("other-{HERE}")).unwrap();
        let ([x, y, w, h], _) = drawn.presented(&flying).unwrap();
        let (from, to) = ((left.max(x), upper.max(y)), ((left + wide).min(x + w), (upper + high).min(y + h)));
        assert!(
            from.0 + 2.0 < to.0 && from.1 + 2.0 < to.1,
            "the words lie over a part of the button: {:?} {:?}",
            (x, y, w, h),
            (left, upper, wide, high)
        );
        let at = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
        drawn.pointer_down(at.0, at.1);
        drawn.pointer_up(at.0, at.1);
        drawn.frame(FRAME);
        assert!(drawn.state.writing().edit.text.is_empty(), "the click reached the button");
        let went = asked.take(&drawn.state.agents);
        assert_eq!(went.iter().filter(|asked| asked.starts_with("send")).count(), 2, "{went:?}");
    }

    fn enter(drawn: &mut Runtime<App>, ctrl: bool) {
        let mods = if ctrl { rune::Mods { cmd: true, ctrl: true, ..rune::Mods::NONE } } else { rune::Mods::NONE };
        drawn.key(KeyEvent { key: rune::Key::Enter, mods });
        run(drawn, 3);
    }

    fn write(drawn: &mut Runtime<App>, words: &str) {
        drawn.update(|s, _| {
            s.writing_mut().edit = TextEdit::default();
            s.writing_mut().edit.focused = true;
        });
        drawn.frame(FRAME);
        drawn.key(KeyEvent { key: rune::Key::Text(words.into()), mods: rune::Mods::NONE });
        run(drawn, 3);
    }

    /// Enter presses the button with the keyboard, in the whole window. The text box and the lists have their own Enter.
    #[test]
    fn enter_in_the_text_box_does_what_the_setting_says() {
        for (setting, queued) in [(When::Now, false), (When::Queued, true)] {
            let (mut drawn, asked) = window(2, false);
            drawn.update(|s, _| {
                let settings = types::Settings { enter: setting, ..s.settings().clone() };
                s.change_settings(settings);
                s.agents.hear_event("session.execution.started", &json!({ "sessionID": HERE }));
            });
            run(&mut drawn, 30);
            write(&mut drawn, "One.");
            enter(&mut drawn, false);
            write(&mut drawn, "Two.");
            enter(&mut drawn, true);
            assert!(drawn.state.writing().edit.text.is_empty());
            let went = asked.take(&drawn.state.agents);
            assert_eq!(went.iter().filter(|asked| asked.starts_with("send")).count(), 2, "{went:?}");
            let waiting = &drawn.state.store.talk(HERE).unwrap().waiting;
            let when = |text: &str| waiting.iter().find(|one| one.message.text == text).map(|one| one.when);
            let (first, second) = if queued { ("One.", "Two.") } else { ("Two.", "One.") };
            assert_eq!(when(first), Some(When::Queued), "{setting:?}");
            assert_ne!(when(second), Some(When::Queued), "{setting:?}");
        }
    }

    #[test]
    fn enter_in_a_list_picks_what_is_marked() {
        let (mut drawn, asked) = window(2, false);
        // What a `/` offers.
        write(&mut drawn, "/cle");
        assert!(drawn.find(&format!("pick-{HERE}-app:clear")).is_some(), "the list is there");
        enter(&mut drawn, false);
        assert_ne!(drawn.state.here(), HERE, "it opened a new conversation");
        assert!(!asked.take(&drawn.state.agents).iter().any(|asked| asked.starts_with("send")));
        // The palette.
        let ctrl = rune::Mods { cmd: true, ctrl: true, ..rune::Mods::NONE };
        drawn.key(KeyEvent { key: rune::Key::Command('k'), mods: ctrl });
        run(&mut drawn, 30);
        assert!(drawn.find("finder").is_some());
        drawn.key(KeyEvent { key: rune::Key::Text("home".into()), mods: rune::Mods::NONE });
        run(&mut drawn, 3);
        enter(&mut drawn, false);
        assert_eq!((drawn.find("finder"), drawn.state.page), (None, crate::app::Page::Start));
    }

    #[test]
    fn enter_presses_the_button_that_has_the_keyboard() {
        let (mut drawn, _asked) = window(60, false);
        let list = format!("messages-{HERE}");
        drawn.update(move |_, tx| tx.scroll_to_y(list, 0.0));
        run(&mut drawn, 60);
        drawn.update(|_, tx| tx.focus(format!("to-the-end-{HERE}"), true));
        run(&mut drawn, 3);
        enter(&mut drawn, false);
        run(&mut drawn, 120);
        assert!(drawn.find(&format!("to-the-end-{HERE}")).is_none(), "the newest messages show");
    }

    /// Whoever picks something in a menu with the keys, or is done with a field, may press Enter once more by mistake. The text box has the keyboard
    /// again by then, with a message that isn't ready.
    #[test]
    fn an_enter_after_a_menu_sends_no_message() {
        type Picks = fn(&mut Runtime<App>);
        let ways: [Picks; 6] = [
            |drawn| {
                message_menu(drawn);
                drawn.update(|_, tx| tx.focus("do-copy-msg_001", true));
            },
            |drawn| {
                message_menu(drawn);
                drawn.update(|_, tx| tx.focus("do-bookmark-msg_001", true));
            },
            |drawn| drawn.update(|_, tx| tx.focus(format!("add-{HERE}"), true)),
            |drawn| host::click(drawn, &format!("add-{HERE}")),
            // A field that goes with the first Enter.
            |drawn| {
                message_menu(drawn);
                host::click(drawn, "do-edit-msg_001");
                run(drawn, 30);
                assert!(drawn.find("edit-msg_001").is_some(), "it can be corrected");
            },
            |drawn| ctrl(drawn, 'k', false),
        ];
        // When nothing else moves, there is only the frame in which the menu goes.
        for (way, frames) in (0..ways.len()).flat_map(|way| [(way, 1), (way, 3)]) {
            let (mut drawn, asked) = working();
            write(&mut drawn, "Half a");
            ways[way](&mut drawn);
            run(&mut drawn, 3);
            asked.take(&drawn.state.agents);
            for _ in 0..6 {
                drawn.key(KeyEvent { key: rune::Key::Enter, mods: rune::Mods::NONE });
                run(&mut drawn, frames);
            }
            let sent = asked.take(&drawn.state.agents);
            assert!(!sent.iter().any(|asked| asked.starts_with("send")), "way {way}, {frames} frames: {sent:?}");
        }
    }

    /// A link in a message is a stop of Tab too, so it shows that it has the keyboard.
    #[test]
    fn the_link_with_the_keyboard_has_the_ring() {
        let (mut drawn, _asked) = working();
        drawn.update(|s, _| {
            let text = "See [the lamp](https://example.com/lamp) and [the door](https://example.com/door).".to_owned();
            let said = UserMessage { id: "msg_900".into(), created: Some(2), text, ..Default::default() };
            s.store.apply(Update::Message { session: HERE.into(), message: Box::new(Message::User(said)) });
        });
        run(&mut drawn, 60);
        drawn.update(|_, tx| tx.focus("https://example.com/lamp", true));
        run(&mut drawn, 3);
        let link = |drawn: &Runtime<App>| drawn.state.keyboard.link().map(|(_, to)| to.to_owned());
        assert_eq!(link(&drawn).as_deref(), Some("https://example.com/lamp"));
        assert!(drawn.state.keyboard.link().unwrap().0.contains("/text-msg_900"));
        drawn.key(KeyEvent { key: rune::Key::Tab, mods: rune::Mods::NONE });
        run(&mut drawn, 3);
        assert_eq!(link(&drawn).as_deref(), Some("https://example.com/door"));
        drawn.update(|_, tx| tx.focus(format!("add-{HERE}"), true));
        run(&mut drawn, 3);
        assert_eq!(link(&drawn), None);
    }

    /// Something that can be open over the conversation: its key, and how it opens.
    type Opens = (&'static str, fn(&mut Runtime<App>));

    fn right_click(drawn: &mut Runtime<App>, key: &str, at: (f32, f32)) {
        let ([x, y, ..], _) = drawn.presented(key).unwrap_or_else(|| panic!("nothing has the key {key}"));
        drawn.pointer_move(x + at.0, y + at.1);
        drawn.secondary_down(x + at.0, y + at.1);
        drawn.secondary_up(x + at.0, y + at.1);
        run(drawn, 30);
    }

    fn message_menu(drawn: &mut Runtime<App>) {
        // Beside the words, which have a menu of their own.
        right_click(drawn, "message-msg_001", (20.0, 60.0));
    }

    fn ctrl(drawn: &mut Runtime<App>, letter: char, shift: bool) {
        let mods = rune::Mods { cmd: true, ctrl: true, shift, ..rune::Mods::NONE };
        drawn.key(KeyEvent { key: rune::Key::Command(letter), mods });
        run(drawn, 30);
    }

    const MENU: &str = "menu-ses_harbor";
    const OPENS: [Opens; 15] = [
        (MENU, message_menu),
        (MENU, |drawn| {
            message_menu(drawn);
            host::click(drawn, "do-react-msg_001");
        }),
        (MENU, |drawn| {
            message_menu(drawn);
            host::click(drawn, "do-forward-msg_001");
        }),
        (MENU, |drawn| {
            message_menu(drawn);
            host::click(drawn, "do-remind-msg_001");
        }),
        (MENU, |drawn| {
            message_menu(drawn);
            host::click(drawn, "do-rewind-msg_001");
        }),
        ("right-click-menu", |drawn| right_click(drawn, "sent-msg_001", (12.0, 10.0))),
        ("finder", |drawn| ctrl(drawn, 'k', false)),
        ("menu", |drawn| host::click(drawn, "project-menu")),
        ("list-ses_harbor", |drawn| ctrl(drawn, 'm', true)),
        ("over", |drawn| {
            drawn.update(|s, tx| {
                let item = Item::File { path: "lamp.md".into(), lines: None };
                super::super::display::show(s, item, host::Beside::Over, tx);
            });
        }),
        ("display-sheet", |drawn| {
            drawn.update(|s, _| {
                let tab = json!({"id": "1", "item": {"kind": "file", "path": "lamp.md"}, "by": "agent", "shown": 1});
                let sides = json!([{"open": "1", "tabs": [tab]}]);
                let canvas = json!({"revision": 1, "next": 2, "sides": sides, "front": 0, "ratio": 0.5});
                let told = json!({"sessionID": HERE, "session": HERE, "canvas": canvas});
                s.agents.hear_event("rpc.command-center.canvas.changed", &told);
            });
            run(drawn, 30);
            assert!(drawn.find("display-sheet").is_none(), "a tab is open");
            host::click(drawn, "display-plus");
        }),
        ("overwrites-ses_harbor", |drawn| {
            message_menu(drawn);
            host::click(drawn, "do-rewind-msg_001");
            run(drawn, 30);
            host::click(drawn, "rewind-files");
            drawn.update(|s, tx| {
                // The harness refuses it. Only the command that went out has one of these numbers.
                (0..100).for_each(|ticket| {
                    let (files, unclear) = (vec!["lamp.md".into()], Vec::new());
                    let why = types::Refusal::Overwrites {
                        why: "They were changed".into(),
                        files,
                        unclear,
                        stays: Vec::new(),
                        nothing: false,
                    };
                    hear(s, &Update::Refused { ticket: types::Ticket(ticket), why }, tx);
                });
            });
            // Until it could be read. Without a display nobody else says that a frame was shown.
            drawn.frame(FRAME);
            for id in drawn.core_mut().take_after_presented() {
                drawn.core_mut().answer_after_presented(id, rune::PresentedOutcome::Presented(None));
            }
            run(drawn, 60);
        }),
        ("over", |drawn| {
            drawn.update(|s, _| {
                let data = Some(
                    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
                        .into(),
                );
                let files = vec![types::Attachment { name: "plan.png".into(), mime: "image/png".into(), data }];
                let plan = UserMessage { id: "msg_901".into(), created: Some(2), files, ..Default::default() };
                s.store.apply(Update::Message { session: HERE.into(), message: Box::new(Message::User(plan)) });
            });
            run(drawn, 60);
            host::click(drawn, "attached-msg_901--0");
            run(drawn, 60);
            assert!(drawn.find("picture").is_some(), "its content came with the message");
        }),
        ("leads-to-ses_harbor", |drawn| {
            drawn.update(|s, _| {
                let text = "[example.org](https://example.com)".to_owned();
                let link = UserMessage { id: "msg_900".into(), created: Some(2), text, ..Default::default() };
                s.store.apply(Update::Message { session: HERE.into(), message: Box::new(Message::User(link)) });
            });
            run(drawn, 60);
            let ([x, y, ..], _) = drawn.presented("sent-msg_900").expect("it is drawn");
            drawn.pointer_down(x + 12.0, y + 10.0);
            drawn.pointer_up(x + 12.0, y + 10.0);
        }),
        ("closing", |drawn| drawn.state.closing = Some(std::time::Instant::now() - std::time::Duration::from_secs(2))),
    ];

    /// The agent works, and the user sent something just now, so the keyboard is in the empty text box.
    fn working() -> (Runtime<App>, Asked) {
        let (mut drawn, asked) = window(2, false);
        drawn.set_on_popup_menu(Some(crate::right_click::asked));
        drawn.window_focus(true);
        drawn.update(|s, _| s.agents.hear_event("session.execution.started", &json!({ "sessionID": HERE })));
        write(&mut drawn, "");
        run(&mut drawn, 30);
        asked.take(&drawn.state.agents);
        (drawn, asked)
    }

    fn escape(drawn: &mut Runtime<App>) {
        let key = KeyEvent { key: rune::Key::Escape, mods: rune::Mods::NONE };
        drawn.key(key.clone());
        drawn.key_up(key);
        run(drawn, 30);
    }

    #[test]
    fn escape_closes_what_is_open_and_stops_the_agent_only_after_that() {
        for (at, (key, opens)) in OPENS.into_iter().enumerate() {
            let (mut drawn, asked) = working();
            opens(&mut drawn);
            run(&mut drawn, 30);
            assert!(drawn.find(key).is_some(), "{key} ({at}) is open");
            let stops = |drawn: &Runtime<App>| {
                asked.take(&drawn.state.agents).iter().any(|asked| *asked == format!("stop {HERE}"))
            };
            assert!(!stops(&drawn));
            // The question of a window that closes takes no answer before that.
            crate::closing::is_read(&drawn.state);
            escape(&mut drawn);
            assert!(drawn.find(key).is_none(), "{key} ({at}) is closed");
            assert!(!stops(&drawn), "{key} ({at}): the agent goes on");
            escape(&mut drawn);
            assert!(stops(&drawn), "{key} ({at}): nothing is open any more");
        }
    }

    #[test]
    fn escape_leaves_what_is_written_and_the_agent_alone() {
        let (mut drawn, asked) = working();
        write(&mut drawn, "Half a thought");
        escape(&mut drawn);
        drawn.key(KeyEvent { key: rune::Key::Text("s".into()), mods: rune::Mods::NONE });
        run(&mut drawn, 3);
        assert_eq!(drawn.state.writing().edit.text, "Half a thoughts", "the keyboard stays");
        assert!(!asked.take(&drawn.state.agents).iter().any(|asked| asked.starts_with("stop")));
    }

    #[test]
    fn the_text_box_keeps_the_keyboard_when_escape_stops_the_agent() {
        let (mut drawn, asked) = working();
        escape(&mut drawn);
        assert!(asked.take(&drawn.state.agents).iter().any(|asked| *asked == format!("stop {HERE}")));
        drawn.key(KeyEvent { key: rune::Key::Text("a".into()), mods: rune::Mods::NONE });
        run(&mut drawn, 3);
        assert_eq!(drawn.state.writing().edit.text, "a");
    }

    #[test]
    fn escape_under_an_approval_does_not_stop_the_agent() {
        let (mut drawn, asked) = working();
        drawn.update(|s, _| s.agents.hear_event("permission.asked", &opencode::testing::approval(HERE)));
        run(&mut drawn, 30);
        assert!(drawn.find(&format!("request-per_{HERE}")).is_some());
        escape(&mut drawn);
        assert!(!asked.take(&drawn.state.agents).iter().any(|asked| asked.starts_with("stop")));
    }

    /// A narrow window shows the chat or the display.
    #[test]
    fn escape_stops_the_agent_also_when_no_text_box_is_on_screen() {
        // A document that is still opening gets the keyboard, and the key is for that. The other file never does.
        for (path, stops) in [("lamp.txt", true), ("lamp.md", false)] {
            let (mut drawn, asked) = working();
            drawn.set_viewport((500.0, 700.0), 1.0);
            run(&mut drawn, 1);
            drawn.update(|s, tx| {
                let item = Item::File { path: path.into(), lines: None };
                super::super::display::show(s, item, host::Beside::Tab, tx);
            });
            run(&mut drawn, 60);
            assert!(drawn.find(&format!("text-box-{HERE}")).is_none(), "only the display shows");
            asked.take(&drawn.state.agents);
            escape(&mut drawn);
            let stopped = asked.take(&drawn.state.agents).iter().any(|asked| *asked == format!("stop {HERE}"));
            assert_eq!(stopped, stops, "{path}");
        }
    }
}
