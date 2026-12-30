use std::collections::BTreeMap;

use host::{Host, Place, Scene, Stage};
use look::Look;
use rune::{Cx, El, Tx, col, row, spacer};
use types::recordings;
use voice_wire::{Ask, Choices, Files, Heard, License, Measured, State as Now, Tell, Voice};

use crate::{State, VoiceHost, card, hear_voice, settings, sign, switch, view};

/// The part, and what it asked of the program.
#[derive(Default)]
pub struct Part {
    state: State,
    asked: Vec<Ask>,
    /// The folder that the program isn't in.
    lacks: Option<String>,
}

pub type Window = Stage<Part>;

impl Part {
    /// What the program was asked to listen for.
    #[cfg(any(test, feature = "live"))]
    pub fn listening(&self) -> Option<String> {
        self.state.listening.clone()
    }
}

impl VoiceHost for Window {
    fn voice(&self) -> &State {
        &self.part.state
    }
    fn voice_mut(&mut self) -> &mut State {
        &mut self.part.state
    }
    fn ask_voice(&mut self, ask: Ask) {
        self.part.asked.push(ask);
    }
    fn lacks_program(&self) -> Option<String> {
        self.part.lacks.clone()
    }
}

pub fn scenes() -> Vec<Scene> {
    let bar = (760.0, 90.0);
    vec![
        Scene::new("voice/conversation", "Listening, hearing, thinking and speaking", (760.0, 330.0), all, four),
        Scene::new("voice/begins", "It has just begun to speak, so talking can't interrupt it yet", bar, begins, draw),
        Scene::new("voice/key", "It speaks, and a key is held to interrupt", bar, key_interrupts, draw),
        Scene::new("voice/unsure", "Nobody knows whether the screen is locked", bar, unsure, draw),
        Scene::new("voice/elsewhere", "Voice is on in another window", bar, elsewhere, draw),
        Scene::new("voice/interrupted", "The user talks over the answer", bar, interrupted, draw),
        Scene::new("voice/check", "The beginning of what the user said may be missing", (760.0, 130.0), check, draw),
        Scene::new("voice/sign", "The microphone is on, seen from elsewhere", (400.0, 60.0), on, |s, _| row_of_sign(s)),
        Scene::new("voice/waits", "What goes on with a message that hasn't arrived yet", bar, waits_for_it, draw),
        Scene::new("voice/hold", "A key is held to talk", bar, holding, draw),
        Scene::new("voice/paused", "The user talked for as long as one message can be", bar, paused, draw),
        Scene::new("voice/first", "Voice is switched on for the first time", (760.0, 540.0), first, draw),
        Scene::new("voice/missing", "The program isn't installed", bar, lacks, lacking),
        Scene::new("voice/install", "The settings when it isn't installed", (760.0, 260.0), lacks, page),
        Scene::new(
            "voice/settings",
            "The voices, one that is too slow and one about to load",
            (760.0, 860.0),
            set,
            page,
        ),
    ]
}

fn tell(s: &mut Window, told: Tell) {
    hear_voice(s, told, &mut Tx::default());
}

fn session(s: &Window) -> String {
    let Place::Session(session) = &s.place else { unreachable!("the scenes open one") };
    session.clone()
}

fn window(look: Look) -> Window {
    let told = recordings::lighthouse();
    let store = recordings::store(&told);
    let session = store.sessions().find(|session| session.parent.is_none()).expect("there is a conversation");
    Stage::new(Part::default(), look, &told, Place::Session(session.id.clone()))
}

fn license(name: &str, of: &str) -> License {
    License { name: name.into(), of: of.into(), url: "https://example.com/license".into() }
}

pub fn setup(listening: bool) -> Tell {
    let voice = |id: &str, name: &str, language: &str, missing: u64, measured: Option<(f32, f32)>| Voice {
        id: id.into(),
        name: name.into(),
        language: language.into(),
        files: Files {
            installed: missing == 0,
            missing,
            licenses: vec![
                license(if id == "reverb" { "CC-BY-NC-4.0" } else { "Apache-2.0" }, name),
                license("MIT", "llama.cpp"),
            ],
        },
        chosen: matches!(id, "phonon" | "supertonic-f"),
        graphics: id == "voxcpm2",
        added: false,
        measured: measured.map(|(begins, speed)| Measured { begins, speed }),
        keeps_up: measured.map(|(begins, speed)| begins < 1.5 && speed > 1.1),
    };
    let there = |bytes: u64| if listening { 0 } else { bytes };
    Tell::Setup {
        choices: Choices { voices: BTreeMap::new(), language: Some("pl".into()), ..Choices::default() },
        listening: Files {
            installed: listening,
            missing: there(24_000_000),
            licenses: vec![
                license("MIT", "Silero VAD"),
                license("BSD-2-Clause", "Smart Turn"),
                license("MIT", "ONNX Runtime"),
            ],
        },
        voices: vec![
            voice("phonon", "Phonon", "en", there(65_300_000), listening.then_some((0.08, 4.4))),
            voice("kokoro", "Kokoro", "en", 299_800_000, None),
            voice("zonos", "ZONOS3-Mini", "en", 2_026_000_000, None),
            voice("voxcpm2", "VoxCPM2", "pl", 3_603_000_000, None),
            voice("reverb", "Reverb", "pl", there(1_031_000_000), listening.then_some((4.4, 1.0))),
            voice("supertonic-f", "Supertonic 3, female", "pl", there(398_000_000), listening.then_some((0.9, 4.5))),
            voice("supertonic-m", "Supertonic 3, male", "pl", there(398_000_000), None),
        ],
    }
}

/// Voice is on and ready.
fn on(look: Look) -> Window {
    let mut s = window(look);
    tell(&mut s, setup(true));
    let session = session(&s);
    switch(&mut s, &session, &mut Tx::default());
    tell(&mut s, Tell::Microphone { open: true });
    tell(&mut s, Tell::State { state: Now::Listening });
    s
}

fn all(look: Look) -> Window {
    let mut s = on(look);
    s.part.state.said = "Uruchom jeszcze raz wszystkie testy i powiedz, co nie przeszło.".into();
    s
}

fn interrupted(look: Look) -> Window {
    let mut s = on(look);
    let heard =
        Heard { answer: "a".into(), text: "All of the tests pass now. The first one was too slow, because".into() };
    tell(&mut s, Tell::Interrupted { heard });
    tell(&mut s, Tell::State { state: Now::Hearing });
    s
}

fn holding(look: Look) -> Window {
    let mut s = on(look);
    s.part.state.setup.as_mut().expect("it was told").choices.hold = true;
    s
}

fn check(look: Look) -> Window {
    let mut s = on(look);
    let to = s.part.state.listening.clone().expect("it listens");
    tell(
        &mut s,
        Tell::Turn { to, text: "Only show me what is in it.".into(), heard: None, check: true, follows: false },
    );
    s
}

/// The connection is slow.
fn waits_for_it(look: Look) -> Window {
    let mut s = on(look);
    let to = s.part.state.listening.clone().expect("it listens");
    for (text, follows) in [("Do not delete the branch.", false), ("Only the old recordings in it.", true)] {
        tell(&mut s, Tell::Turn { to: to.clone(), text: text.into(), heard: None, check: false, follows });
    }
    tell(&mut s, Tell::State { state: Now::Thinking });
    s.clock += 2.0;
    s
}

fn begins(look: Look) -> Window {
    let mut s = on(look);
    tell(&mut s, Tell::State { state: Now::OnlySpeaking });
    s
}

fn key_interrupts(look: Look) -> Window {
    let mut s = holding(look);
    tell(&mut s, Tell::State { state: Now::OnlySpeaking });
    s
}

/// The voices have just been downloaded.
fn unsure(look: Look) -> Window {
    let mut s = window(look);
    tell(&mut s, setup(false));
    let session = session(&s);
    switch(&mut s, &session, &mut Tx::default());
    tell(&mut s, setup(true));
    tell(&mut s, Tell::Unsure);
    s
}

fn elsewhere(look: Look) -> Window {
    let mut s = window(look);
    tell(&mut s, setup(true));
    let session = session(&s);
    switch(&mut s, &session, &mut Tx::default());
    tell(&mut s, Tell::Elsewhere { name: "Rooms".into(), dictates: false });
    s
}

fn paused(look: Look) -> Window {
    let mut s = on(look);
    tell(&mut s, Tell::TooLong);
    tell(&mut s, Tell::State { state: Now::Paused });
    s
}

fn first(look: Look) -> Window {
    let mut s = window(look);
    tell(&mut s, setup(false));
    let session = session(&s);
    switch(&mut s, &session, &mut Tx::default());
    s.part.state.agreeing = Some(voice_wire::LISTENING.into());
    s
}

fn set(look: Look) -> Window {
    let mut s = window(look);
    tell(&mut s, setup(true));
    s.part.state.agreeing = Some("kokoro".into());
    tell(&mut s, Tell::Installing { what: "zonos".into(), done: 900_000_000, total: 2_026_000_000 });
    s
}

/// The button was pressed, and the program isn't there.
fn lacks(look: Look) -> Window {
    let mut s = window(look);
    s.part.lacks = Some("/home/user/.cargo/bin".into());
    let session = session(&s);
    switch(&mut s, &session, &mut Tx::default());
    s
}

/// The card leads to the settings.
fn lacking(s: &Window, cx: &mut Cx<Window>) -> El {
    let Place::Session(session) = &s.place else { return page(s, cx) };
    col().w_full().h_full().fill(s.look.chat).child(spacer()).children(card(s, session))
}

fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    col().w_full().h_full().fill(s.look.chat).child(spacer()).children(view(s, &session(s)))
}

fn row_of_sign(s: &Window) -> El {
    row().w_full().h_full().items_center().padding(look::space::S).fill(s.look.chat).children(sign(s))
}

fn page(s: &Window, _: &mut Cx<Window>) -> El {
    col().w_full().h_full().fill(s.look.chat).padding(look::space::XL).child(settings(s))
}

/// The bar as it is at four moments, one below the other.
fn four(s: &Window, _: &mut Cx<Window>) -> El {
    let bars = [Now::Listening, Now::Hearing, Now::Thinking, Now::Speaking].map(|now| {
        let mut one = on(*s.look());
        one.part.state.said.clone_from(&s.part.state.said);
        tell(&mut one, Tell::State { state: now });
        let session = format!("{now:?}");
        one.part.state.session = Some(session.clone());
        view(&one, &session).expect("voice is on")
    });
    col().w_full().h_full().fill(s.look.chat).children(bars)
}

#[cfg(test)]
mod tests {
    use host::{Done, Insert, click, words};
    use rune::{KeyEvent, Runtime};
    use types::agents::Command;
    use types::{
        Approval, Ask as Asked, Draft, Message, Part as Piece, Reply, Request, Session, Step, StepState, Update,
    };
    use voice_wire::{Doing, Patience, Reading};

    use super::*;
    use crate::HOLD;

    fn drawn(s: Window) -> Runtime<Window> {
        host::draw(s, (760.0, 1000.0), draw)
    }

    /// What the program gives back for the thread that is listened for now.
    fn listening(s: &Window) -> String {
        s.part.listening().unwrap()
    }

    fn listens(count: u64, pressed: bool) -> Ask {
        let s = window(Look::dark());
        let session = session(&s);
        Ask::Listen { to: format!("{count} {session}"), pressed, name: s.name(&session), take: false }
    }

    fn sent(s: &Window) -> Vec<(&str, &str)> {
        let sent = |done| match done {
            &Done::Sent(Command::Send { ref session, ref prompt, .. }) => Some((&**session, &*prompt.text)),
            _ => None,
        };
        s.done.iter().filter_map(sent).collect()
    }

    fn kept(s: &Window) -> Vec<(&str, &str)> {
        let kept = |done| match done {
            &Done::Inserted(ref session, Insert::Text(ref text)) => Some((&**session, &**text)),
            _ => None,
        };
        s.done.iter().filter_map(kept).collect()
    }

    fn asked(s: &mut Window) -> Vec<Ask> {
        std::mem::take(&mut s.part.asked)
    }

    fn poll(s: &mut Window) -> Vec<Ask> {
        crate::poll(s, &mut Tx::default());
        asked(s)
    }

    fn reply(s: &mut Window, parts: Vec<Piece>, done: bool) {
        let session = session(s);
        let reply = Reply { id: "msg_zzz".into(), parts, completed: done.then_some(9), ..Reply::default() };
        s.hear(Update::Message { session, message: Box::new(Message::Reply(Box::new(reply))) });
    }

    fn text(text: &str) -> Piece {
        Piece::Text { text: text.into() }
    }

    #[test]
    fn what_was_said_goes_to_the_agent_and_stands_in_the_chat() {
        let mut s = on(Look::dark());
        let to = session(&s);
        let turn =
            Tell::Turn { to: listening(&s), text: "Run the tests.".into(), heard: None, check: false, follows: false };
        tell(&mut s, turn);
        let heard = Heard { answer: "x".into(), text: "They pass".into() };
        let turn =
            Tell::Turn { to: listening(&s), text: "Stop.".into(), heard: Some(heard), check: false, follows: false };
        tell(&mut s, turn);
        let sent: Vec<(String, bool)> = s
            .done
            .iter()
            .map(|done| match done {
                Done::Sent(Command::Send { session, prompt, .. }) if *session == to => (prompt.text.clone(), true),
                Done::Sent(Command::Tell { session, text, wake: false, .. }) if *session == to => (text.clone(), false),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(sent.len(), 4);
        assert_eq!(sent[0], (voice_wire::LISTENED_TO.to_owned(), false), "only once, and not in the user's words");
        assert_eq!(sent[1], ("Run the tests.".into(), true));
        assert!(!sent[2].1 && sent[2].0.contains("They pass"));
        assert_eq!(sent[3], ("Stop.".into(), true));
    }

    #[test]
    fn new_text_is_handed_over_as_it_comes_and_old_text_is_not() {
        let mut s = on(Look::dark());
        assert_eq!(asked(&mut s), [listens(1, true)]);
        assert_eq!(poll(&mut s), [], "the thread already had answers");
        reply(&mut s, vec![text("The tests")], false);
        let answer = |part, text: &str| Ask::Answer { answer: "msg_zzz".into(), part, text: text.into() };
        assert_eq!(poll(&mut s), [answer(0, "The tests")]);
        assert_eq!(poll(&mut s), []);
        let step =
            |state| Piece::Step(Box::new(Step { id: "s".into(), tool: "shell".into(), state, ..Step::default() }));
        reply(&mut s, vec![text("The tests pass."), step(StepState::Running)], false);
        let done = |part| Ask::AnswerDone { answer: "msg_zzz".into(), part };
        assert_eq!(poll(&mut s), [answer(0, " pass."), done(0), Ask::Doing { what: Doing::Running }]);
        reply(&mut s, vec![text("The tests pass."), step(StepState::Done), text("Żółw")], true);
        assert_eq!(poll(&mut s), [answer(2, "Żółw"), done(2)]);
    }

    #[test]
    fn an_approval_is_read_once_and_words_do_not_answer_it() {
        let mut s = on(Look::dark());
        poll(&mut s);
        let approval =
            Approval { action: "shell".into(), resources: vec!["cargo publish".into()], ..Approval::default() };
        let ask = Asked::Approval(approval);
        s.hear(Update::Asked(Request { id: "r".into(), session: Some(session(&s)), directory: None, ask }));
        let read = Ask::Read { what: Reading::Approval { of: "cargo publish".into(), cut: false } };
        assert_eq!(poll(&mut s), [read]);
        assert_eq!(poll(&mut s), []);
        let turn =
            Tell::Turn { to: listening(&s), text: "Yes, allow it.".into(), heard: None, check: false, follows: false };
        tell(&mut s, turn);
        assert!(!s.done.iter().any(|done| matches!(done, Done::Sent(Command::Answer { .. }))));
    }

    #[test]
    fn nothing_is_downloaded_before_its_licenses_were_shown() {
        let mut s = window(Look::dark());
        tell(&mut s, setup(false));
        let id = session(&s);
        switch(&mut s, &id, &mut Tx::default());
        let mut drawn = drawn(s);
        assert_eq!(drawn.state.part.asked, [], "the microphone stays closed until it can listen");
        click(&mut drawn, "voice-get-listening");
        assert_eq!(drawn.state.part.asked, []);
        let shown = words(&mut drawn);
        assert!(shown.contains("BSD-2-Clause") && shown.contains("Agree and download"), "{shown}");
        click(&mut drawn, "voice-agree-listening");
        let licenses = vec!["MIT".to_owned(), "BSD-2-Clause".into(), "MIT".into()];
        assert_eq!(drawn.state.part.asked, [Ask::Install { what: "listening".into(), licenses }]);
        // Once it is there, it begins by itself.
        asked(&mut drawn.state);
        tell(&mut drawn.state, setup(true));
        assert_eq!(drawn.state.part.asked, [listens(1, false)], "nobody has to be there any more");
        // If that isn't known, it waits for the user.
        drawn.update(|s, _| {
            tell(s, Tell::Unsure);
            asked(s);
        });
        drawn.frame(FRAME);
        assert!(words(&mut drawn).contains("Are you there?"));
        click(&mut drawn, &format!("voice-again-{id}"));
        assert_eq!(drawn.state.part.asked, [listens(1, true)]);
        assert!(!words(&mut drawn).contains("Are you there?"));
    }

    #[test]
    fn a_voice_is_chosen_and_the_other_choices_stay() {
        let mut drawn = host::draw(set(Look::dark()), (760.0, 1000.0), page);
        click(&mut drawn, "voice-use-supertonic-m");
        click(&mut drawn, "voice-patient");
        let [Ask::Choose { choices: first }, Ask::Choose { choices: second }] = &drawn.state.part.asked[..] else {
            panic!("{:?}", drawn.state.part.asked)
        };
        assert_eq!((first.voices["pl"].as_str(), first.language.as_deref()), ("supertonic-m", Some("pl")));
        assert_eq!(second.patience, Patience::Patient);
    }

    #[test]
    fn the_key_is_held_and_let_go() {
        let mut s = holding(Look::dark());
        asked(&mut s);
        let (key, mut tx) = (KeyEvent::from(HOLD), Tx::default());
        assert!(crate::key(&mut s, &key, &mut tx) && crate::key(&mut s, &key, &mut tx));
        assert!(crate::key_up(&mut s, &key, &mut tx) && !crate::key_up(&mut s, &key, &mut tx));
        assert_eq!(asked(&mut s), [Ask::Hold { down: true }, Ask::Hold { down: false }]);
        let mut free = on(Look::dark());
        assert!(!crate::key(&mut free, &key, &mut tx), "the key does nothing unless it was chosen");
    }

    #[test]
    fn writing_again_closes_the_microphone_and_the_agent_knows() {
        let mut s = on(Look::dark());
        let turn = Tell::Turn { to: listening(&s), text: "Hello.".into(), heard: None, check: false, follows: false };
        tell(&mut s, turn);
        let id = session(&s);
        let mut drawn = drawn(s);
        click(&mut drawn, &format!("voice-off-{id}"));
        assert_eq!(drawn.state.part.asked, [listens(1, true), Ask::Stop]);
        let Some(Done::Sent(Command::Tell { text, .. })) = drawn.state.done.last() else { panic!("nothing was told") };
        assert_eq!(text, voice_wire::READ_AGAIN);
        assert!(view(&drawn.state, &id).is_none(), "the text box is back");
    }

    const FRAME: f64 = 1.0 / 60.0;

    #[test]
    fn a_click_in_the_middle_of_a_movement_works() {
        for less in [false, true] {
            let mut drawn = drawn(on(Look::dark()));
            let id = session(&drawn.state);
            drawn.set_system_reduced_motion(less);
            drawn.frame(FRAME);
            click(&mut drawn, &format!("voice-settings-{id}"));
            for _ in 0..3 {
                drawn.frame(FRAME);
            }
            click(&mut drawn, "voice-sample-phonon");
            assert_eq!(
                drawn.state.part.asked,
                [listens(1, true), Ask::Sample { voice: "phonon".into() }],
                "less: {less}"
            );
            click(&mut drawn, &format!("voice-settings-{id}"));
            assert!(!drawn.state.part.state.open);
        }
    }

    #[test]
    fn only_what_goes_on_moves() {
        for (now, less, moves) in [
            (Now::Listening, false, false),
            (Now::Off, false, false),
            (Now::Hearing, false, true),
            (Now::Thinking, false, true),
            (Now::Speaking, false, true),
            (Now::Speaking, true, false),
        ] {
            let mut s = on(Look::dark());
            tell(&mut s, Tell::State { state: now });
            let mut drawn = drawn(s);
            drawn.set_system_reduced_motion(less);
            (0..120).for_each(|_| {
                drawn.frame(FRAME);
            });
            let busy = (0..60).filter(|_| drawn.frame(FRAME)).count();
            assert_eq!(busy > 0, moves, "{now:?}, less motion: {less}: {busy} frames");
        }
    }

    #[test]
    fn words_that_come_too_late_are_kept_where_they_were_said() {
        let mut s = on(Look::dark());
        let (first, before) = (session(&s), listening(&s));
        let turn = |to: &str, text: &str| Tell::Turn {
            to: to.into(),
            text: text.into(),
            heard: None,
            check: false,
            follows: false,
        };
        switch(&mut s, "ses_first_room", &mut Tx::default());
        tell(&mut s, turn(&before, "For the first."));
        assert_eq!((sent(&s), kept(&s)), (vec![], vec![(&*first, "For the first.")]));
        assert!(matches!(s.done.last(), Some(Done::Said(_))), "it isn't silent");
        // Back in the first one, it is still not what is listened for now.
        switch(&mut s, &first.clone(), &mut Tx::default());
        tell(&mut s, turn(&before, "Late."));
        let now = listening(&s);
        switch(&mut s, &first.clone(), &mut Tx::default());
        tell(&mut s, turn(&now, "After it was switched off."));
        assert_eq!(sent(&s), []);
        assert_eq!(kept(&s).len(), 3);
    }

    #[test]
    fn a_locked_screen_ends_it_and_nothing_is_sent() {
        let mut s = on(Look::dark());
        let (id, before) = (session(&s), listening(&s));
        tell(&mut s, Tell::Locked);
        tell(&mut s, Tell::State { state: Now::Off });
        tell(
            &mut s,
            Tell::Turn { to: before, text: "Half a sentence".into(), heard: None, check: false, follows: false },
        );
        poll(&mut s);
        assert!(s.part.state.session().is_none() && view(&s, &id).is_none());
        assert_eq!((sent(&s), kept(&s)), (vec![], vec![(&*id, "Half a sentence")]));
        tell(&mut s, setup(true));
        assert!(!asked(&mut s).iter().any(|ask| matches!(ask, Ask::Listen { .. })), "it doesn't begin again");
    }

    #[test]
    fn a_new_conversation_starts_once() {
        let new = "ses_new";
        let made = |look| {
            let mut s = window(look);
            s.drafts = vec![Draft {
                session: new.into(),
                directory: "/work".into(),
                words: None,
                unsent: false,
                was_in: None,
                replaces: false,
                afresh: false,
            }];
            tell(&mut s, setup(true));
            switch(&mut s, new, &mut Tx::default());
            for text in ["First.", "Second.", "Third."] {
                let turn =
                    Tell::Turn { to: listening(&s), text: text.into(), heard: None, check: false, follows: false };
                tell(&mut s, turn);
            }
            poll(&mut s);
            s
        };
        let starts = |s: &Window| {
            s.done
                .iter()
                .filter(|done| matches!(done, Done::Sent(Command::Start(start)) if start.session == new))
                .count()
        };
        let mut s = made(Look::dark());
        assert_eq!((starts(&s), sent(&s)), (1, vec![]));
        s.hear(Update::Session(Box::new(Session { id: new.into(), ..Session::default() })));
        poll(&mut s);
        assert_eq!(sent(&s), [(new, "Second."), (new, "Third.")]);
        // When it couldn't start, the window gives the first back, and the others go there too.
        let mut s = made(Look::dark());
        let failed = Update::NotSent {
            session: new.into(),
            message: "m".into(),
            text: "First.".into(),
            files: Vec::new(),
            why: types::agents::Refusal::Failed("no".into()),
        };
        crate::hear(&mut s, &failed, &mut Tx::default());
        assert_eq!((sent(&s), kept(&s)), (vec![], vec![(new, "Second."), (new, "Third.")]));
    }

    #[test]
    fn what_was_said_in_one_new_conversation_never_goes_to_another() {
        let mut s = window(Look::dark());
        let draft = |new: &str| Draft {
            session: new.into(),
            directory: "/work".into(),
            words: None,
            unsent: false,
            was_in: None,
            replaces: false,
            afresh: false,
        };
        s.drafts = vec![draft("ses_a"), draft("ses_b")];
        tell(&mut s, setup(true));
        for (new, words) in [("ses_a", ["A one.", "A two."]), ("ses_b", ["B one.", "B two."])] {
            switch(&mut s, new, &mut Tx::default());
            for text in words {
                let turn =
                    Tell::Turn { to: listening(&s), text: text.into(), heard: None, check: false, follows: false };
                tell(&mut s, turn);
            }
        }
        // The second one is there first.
        for new in ["ses_b", "ses_a"] {
            s.hear(Update::Session(Box::new(Session { id: new.into(), ..Session::default() })));
            poll(&mut s);
        }
        assert_eq!(sent(&s), [("ses_b", "B two."), ("ses_a", "A two.")]);
        // Only the agent of the first one is told that it isn't listened to any more.
        let told: Vec<_> = s
            .done
            .iter()
            .filter_map(|done| match done {
                Done::Sent(Command::Tell { session, text, .. }) => Some((&**session, &**text)),
                _ => None,
            })
            .collect();
        assert_eq!(told, [("ses_a", voice_wire::READ_AGAIN)]);
    }

    /// The user said something that has to be looked at.
    fn doubtful(text: &str) -> Window {
        let mut s = on(Look::dark());
        let heard = Some(Heard { answer: "a".into(), text: "All of".into() });
        let turn = Tell::Turn { to: listening(&s), text: text.into(), heard, check: true, follows: false };
        tell(&mut s, turn);
        asked(&mut s);
        s
    }

    #[test]
    fn words_that_may_be_incomplete_are_sent_only_as_they_are_shown() {
        let long = format!("Do not {} delete it.", "ever ".repeat(300));
        let s = doubtful(&long);
        let id = session(&s);
        assert_eq!((sent(&s), kept(&s)), (vec![], vec![]));
        let told = |done: &Done| matches!(done, Done::Sent(Command::Tell { text, .. }) if text.contains("All of"));
        assert!(s.done.iter().any(told), "the agent knows how much was heard");
        let mut drawn = drawn(s);
        assert!(words(&mut drawn).contains(long.trim()), "all of it can be read");
        click(&mut drawn, &format!("voice-send-{id}"));
        assert_eq!((sent(&drawn.state), kept(&drawn.state)), (vec![(&*id, &*long)], vec![]));
        assert_eq!(drawn.state.part.asked, [Ask::Settled], "it isn't asked aloud any more");
        assert!(drawn.find(&format!("voice-send-{id}")).is_none());
        // Neither does the next window find them again.
        let mut next = window(Look::dark());
        next.kept = drawn.state.kept.clone();
        poll(&mut next);
        assert_eq!((kept(&next), next.done.len()), (vec![], 0));
        // A "yes" that was said at the same moment sends nothing twice.
        tell(&mut drawn.state, Tell::Checked { send: true });
        assert_eq!(sent(&drawn.state).len(), 1);
    }

    #[test]
    fn words_can_be_changed_in_the_text_box() {
        let s = doubtful("Delete it.");
        let id = session(&s);
        let mut drawn = drawn(s);
        click(&mut drawn, &format!("voice-change-{id}"));
        assert_eq!((sent(&drawn.state), kept(&drawn.state)), (vec![], vec![(&*id, "Delete it.")]));
        assert!(view(&drawn.state, &id).is_none(), "the text box is back");
        assert_eq!(drawn.state.part.asked, [Ask::Stop]);
    }

    #[test]
    fn words_that_wait_are_never_lost() {
        let id = session(&window(Look::dark()));
        let next = |s: &Window, check| Tell::Turn {
            to: listening(s),
            text: "Next.".into(),
            heard: None,
            check,
            follows: false,
        };
        type End = (&'static str, fn(&mut Window));
        let ends: [End; 5] = [
            ("a no", |s| tell(s, Tell::Checked { send: false })),
            ("the lock", |s| tell(s, Tell::Locked)),
            ("another thread", |s| switch(s, "ses_first_room", &mut Tx::default())),
            ("the same thread", |s| {
                let id = session(s);
                switch(s, &id, &mut Tx::default());
            }),
            ("a new window", |s| {
                // All that is left of the old one is what it kept.
                let mut new = window(Look::dark());
                new.kept = std::mem::take(&mut s.kept);
                *s = new;
                poll(s);
            }),
        ];
        for (what, end) in ends {
            let mut s = doubtful("Delete it.");
            end(&mut s);
            assert_eq!((sent(&s), kept(&s)), (vec![], vec![(&*id, "Delete it.")]), "{what}");
            poll(&mut s);
            assert_eq!(kept(&s).len(), 1, "{what}: only once");
        }
        // What can't be read any more is at least told.
        let mut s = window(Look::dark());
        s.kept.insert("voice".into(), serde_json::json!({ "words": "Delete it." }));
        poll(&mut s);
        poll(&mut s);
        assert!(matches!(&s.done[..], [Done::Said(said)] if said.contains("Delete it.")), "{:?}", s.done);
        // What they say next goes its own way.
        let mut s = doubtful("Delete it.");
        let turn = next(&s, false);
        tell(&mut s, turn);
        assert_eq!((sent(&s), kept(&s)), (vec![(&*id, "Next.")], vec![(&*id, "Delete it.")]));
        let mut s = doubtful("Delete it.");
        let turn = next(&s, true);
        tell(&mut s, turn);
        tell(&mut s, Tell::Checked { send: true });
        assert_eq!((sent(&s), kept(&s)), (vec![(&*id, "Next.")], vec![(&*id, "Delete it.")]));
    }

    #[test]
    fn every_place_says_that_the_microphone_is_on() {
        for scene in [on as fn(Look) -> Window, holding] {
            // Whatever the program does, only the microphone counts.
            for now in [Now::Listening, Now::Hearing, Now::Thinking, Now::OnlySpeaking, Now::Paused, Now::Off] {
                for open in [false, true] {
                    let mut s = scene(Look::dark());
                    tell(&mut s, Tell::TooLong);
                    tell(&mut s, Tell::Microphone { open });
                    tell(&mut s, Tell::State { state: now });
                    assert_eq!(crate::sign(&s).is_some(), open, "{now:?}");
                }
            }
        }
        // It leads to the thread, and closes the microphone.
        let s = on(Look::dark());
        let id = session(&s);
        let mut drawn = host::draw(s, (400.0, 60.0), |s, _| row_of_sign(s));
        click(&mut drawn, "voice-sign");
        assert!(matches!(drawn.state.done.last(), Some(Done::Went(Place::Session(there))) if *there == id));
        click(&mut drawn, "voice-sign-off");
        assert_eq!(drawn.state.part.asked.last(), Some(&Ask::Stop));
        assert!(crate::sign(&drawn.state).is_some(), "it is open until the program has closed it");
        tell(&mut drawn.state, Tell::Microphone { open: false });
        assert!(crate::sign(&drawn.state).is_none());
    }

    #[test]
    fn a_download_can_be_cancelled_and_does_not_seem_to_go_on() {
        let mut drawn = host::draw(set(Look::dark()), (760.0, 1000.0), page);
        click(&mut drawn, "voice-cancel-zonos");
        assert_eq!(drawn.state.part.asked, [Ask::Cancel { what: "zonos".into() }]);
        drawn.update(|s, _| tell(s, Tell::InstallEnded { what: "zonos".into() }));
        drawn.frame(FRAME);
        assert!(drawn.find("voice-get-zonos").is_some() && !words(&mut drawn).contains("Downloading"));
    }

    fn says(s: &mut Window, text: &str, follows: bool) {
        let to = listening(s);
        tell(s, Tell::Turn { to, text: text.into(), heard: None, check: false, follows });
    }

    /// Says "Do not delete the branch." and gives back the id of that message.
    fn first(s: &mut Window) -> String {
        says(s, "Do not delete the branch.", false);
        let Some(Done::Sent(Command::Send { prompt, .. })) = s.done.last() else { panic!("nothing was sent") };
        let id = prompt.id.clone();
        // Not cleared, because the stage makes tickets of their number.
        s.done.iter_mut().for_each(|done| *done = Done::Said(String::new()));
        id
    }

    /// The list of what waits in this thread.
    fn waits(s: &mut Window, session: &str, all: &[(&str, &str)]) {
        let waiting = all.iter().map(|(id, text)| {
            let message = types::UserMessage { id: (*id).into(), text: (*text).into(), ..Default::default() };
            types::agents::Waiting { message, when: types::agents::When::Now }
        });
        s.hear(Update::Queue { session: session.into(), waiting: waiting.collect() });
    }

    /// It stands in the conversation, which the adapter shows before the server has it.
    fn shows(s: &mut Window, session: &str, id: &str) {
        waits(s, session, &[]);
        let message = Message::User(types::UserMessage { id: id.into(), ..Default::default() });
        s.hear(Update::Message { session: session.into(), message: Box::new(message) });
        poll(s);
    }

    /// The agent reads it.
    fn reads(s: &mut Window, session: &str, id: &str) {
        shows(s, session, id);
        crate::hear(s, &Update::Sent { session: session.into(), message: id.into() }, &mut Tx::default());
    }

    /// The changes that were asked for, with their texts.
    fn changes(s: &Window) -> Vec<&str> {
        let text = |done| if let &Done::Sent(Command::Rewrite { ref text, .. }) = done { Some(&**text) } else { None };
        s.done.iter().filter_map(text).collect()
    }

    /// The stage doesn't tell the ticket, but counts them.
    fn answers(s: &mut Window, session: &str, why: Option<types::agents::Refusal>) {
        let ticket = s.part.state.messages[session].ticket().expect("a change was asked for");
        let update = why.map_or(Update::Done(ticket), |why| Update::Refused { ticket, why });
        crate::hear(s, &update, &mut Tx::default());
    }

    const HALF: &str = "Only the old recordings in it.";
    const WHOLE: &str = "Do not delete the branch. Only the old recordings in it.";

    #[test]
    fn what_goes_on_after_a_pause_becomes_one_message_while_it_waits() {
        // The list with the change can come before the answer or after it, and the user can have changed the text.
        for (stands, list_first) in
            [("Do not delete the branch.", true), ("Do not delete the branch.", false), ("Do not…", false)]
        {
            let mut s = on(Look::dark());
            let (here, id) = (session(&s), first(&mut s));
            waits(&mut s, &here, &[(&id, stands)]);
            says(&mut s, HALF, true);
            let whole = format!("{} {HALF}", stands.trim_end_matches('…'));
            assert_eq!(changes(&s), [&*whole]);
            // They go on once more before that is done.
            says(&mut s, "Thanks.", true);
            assert_eq!(changes(&s).len(), 1);
            if list_first {
                waits(&mut s, &here, &[(&id, &whole)]);
            }
            answers(&mut s, &here, None);
            assert_eq!(changes(&s)[1..], [format!("{whole} Thanks.")], "nothing of it is lost");
            waits(&mut s, &here, &[(&id, &format!("{whole} Thanks."))]);
            answers(&mut s, &here, None);
            poll(&mut s);
            assert_eq!((changes(&s).len(), sent(&s), kept(&s)), (2, vec![], vec![]));
        }
    }

    #[test]
    fn a_message_that_is_being_changed_was_not_read_though_it_does_not_wait() {
        let mut s = on(Look::dark());
        let (here, id) = (session(&s), first(&mut s));
        // The adapter shows it in the conversation whenever it isn't in the list.
        let stands = |s: &mut Window, text: &str| {
            let message = types::UserMessage { id: id.clone(), text: text.into(), ..Default::default() };
            s.hear(Update::Message { session: here.clone(), message: Box::new(Message::User(message)) });
        };
        waits(&mut s, &here, &[(&id, "Do not delete the branch.")]);
        crate::hear(&mut s, &Update::Sent { session: here.clone(), message: id.clone() }, &mut Tx::default());
        says(&mut s, HALF, true);
        says(&mut s, "Thanks.", true);
        waits(&mut s, &here, &[]);
        stands(&mut s, "Do not delete the branch.");
        answers(&mut s, &here, None);
        poll(&mut s);
        assert_eq!((sent(&s), changes(&s).len()), (vec![], 1), "it comes back with the new text");
        waits(&mut s, &here, &[(&id, WHOLE)]);
        poll(&mut s);
        assert_eq!((sent(&s), changes(&s)[1..].to_vec()), (vec![], vec![&*format!("{WHOLE} Thanks.")]));
        // Once it is there with the new text, the agent has read it.
        answers(&mut s, &here, None);
        waits(&mut s, &here, &[]);
        stands(&mut s, &format!("{WHOLE} Thanks."));
        says(&mut s, "Really.", true);
        assert_eq!(sent(&s), [(&*here, "Really.")]);
    }

    #[test]
    fn without_the_program_nothing_is_switched_on_and_the_settings_say_how_to_get_it() {
        let mut s = lacks(Look::dark());
        let here = session(&s);
        assert!(s.part.state.session().is_none() && view(&s, &here).is_none() && s.part.asked.is_empty());
        assert!(card(&s, &here).is_some() && card(&s, "ses_first_room").is_none(), "it stands where it was pressed");
        // The same button takes the card away, and brings it back.
        for stands in [false, true] {
            switch(&mut s, &here, &mut Tx::default());
            assert_eq!(card(&s, &here).is_some(), stands);
        }
        assert!(s.done.is_empty(), "the agent hears nothing of it");

        let mut drawn = host::draw(s, (760.0, 1000.0), page);
        assert!(words(&mut drawn).contains("cp target/release/projectile-committing-voice '/home/user/.cargo/bin/'"));
        click(&mut drawn, "voice-look");
        assert!(words(&mut drawn).contains("isn't installed") && drawn.state.part.asked.is_empty());
        // It was installed meanwhile, while the window stayed open.
        drawn.update(|s, _| s.part.lacks = None);
        click(&mut drawn, "voice-look");
        assert_eq!(asked(&mut drawn.state), [Ask::Quiet]);
        assert!(card(&drawn.state, &here).is_none() && !words(&mut drawn).contains("isn't installed"));
        switch(&mut drawn.state, &here, &mut Tx::default());
        assert_eq!(drawn.state.part.state.session(), Some(&*here));
    }

    #[test]
    fn voice_can_be_left_after_the_program_was_removed() {
        let mut s = on(Look::dark());
        let here = session(&s);
        s.part.lacks = Some("/gone".into());
        switch(&mut s, &here, &mut Tx::default());
        assert!(s.part.state.session().is_none() && card(&s, &here).is_none());
        assert_eq!(s.part.asked.last(), Some(&Ask::Stop));
    }

    #[test]
    fn a_key_that_is_stuck_opens_nothing_until_it_was_let_go() {
        let mut drawn = drawn(holding(Look::dark()));
        let holds = |drawn: &Runtime<Window>| {
            drawn.state.part.asked.iter().filter(|ask| matches!(ask, Ask::Hold { down: true })).count()
        };
        let f9 = || KeyEvent { key: HOLD, mods: rune::Mods::default() };
        let down = |drawn: &mut Runtime<Window>| drawn.update(move |s, tx| _ = crate::key(s, &f9(), tx));
        down(&mut drawn);
        assert_eq!(holds(&drawn), 1);
        tell(&mut drawn.state, Tell::TooLong);
        // It repeats itself, also after the user was in another window.
        (0..5).for_each(|_| down(&mut drawn));
        drawn.update(|s, _| crate::focus(s, false));
        down(&mut drawn);
        assert_eq!(holds(&drawn), 1);
        // Something may lie on that key. Typing a space elsewhere lets nothing go.
        let space = || KeyEvent { key: rune::Key::Text(" ".into()), mods: rune::Mods::default() };
        drawn.update(move |s, tx| assert!(!crate::key_up(s, &space(), tx)));
        down(&mut drawn);
        assert_eq!(holds(&drawn), 1);
        drawn.update(move |s, tx| _ = crate::key_up(s, &f9(), tx));
        down(&mut drawn);
        assert_eq!(holds(&drawn), 2, "it was let go and pressed again");
    }

    #[test]
    fn voice_that_is_on_in_another_window_can_be_moved_here_and_away() {
        let mut drawn = drawn(elsewhere(Look::dark()));
        let words = words(&mut drawn);
        assert!(words.contains("Voice is on in another window") && words.contains("“Rooms”"), "{words}");
        let here = session(&drawn.state);
        click(&mut drawn, &format!("voice-again-{here}"));
        assert!(matches!(drawn.state.part.asked.last(), Some(Ask::Listen { pressed: true, take: true, .. })));
        tell(&mut drawn.state, Tell::State { state: Now::Listening });
        tell(&mut drawn.state, Tell::Moved { dictates: false });
        assert_eq!(drawn.state.part.state.session(), None);
        assert!(matches!(drawn.state.done.last(), Some(Done::Said(why)) if why.contains("Another window listens now")));
    }

    #[test]
    fn a_dictation_in_another_window_is_never_taken_the_microphone() {
        let mut drawn = drawn(elsewhere(Look::dark()));
        drawn.update(|s, _| tell(s, Tell::Elsewhere { name: String::new(), dictates: true }));
        drawn.frame(0.1);
        let here = session(&drawn.state);
        assert!(words(&mut drawn).contains("You dictate in another window"));
        click(&mut drawn, &format!("voice-again-{here}"));
        assert!(matches!(drawn.state.part.asked.last(), Some(Ask::Listen { take: false, .. })));
        tell(&mut drawn.state, Tell::Moved { dictates: true });
        assert!(matches!(drawn.state.done.last(), Some(Done::Said(why)) if why.contains("You dictate")));
    }

    #[test]
    fn the_first_click_asks_once_and_says_that_somebody_is_there() {
        // The program starts with that click, and only then tells what there is.
        let mut s = window(Look::dark());
        let here = session(&s);
        switch(&mut s, &here, &mut Tx::default());
        tell(&mut s, setup(true));
        let to = listening(&s);
        let asked: Vec<&Ask> = s.part.asked.iter().filter(|ask| matches!(ask, Ask::Listen { .. })).collect();
        assert_eq!(asked, [&Ask::Listen { to, pressed: true, name: s.name(&here), take: false }]);
    }

    #[test]
    fn what_goes_on_after_the_agent_has_read_says_so() {
        for quicker in [false, true] {
            let mut s = on(Look::dark());
            let (here, id) = (session(&s), first(&mut s));
            if quicker {
                waits(&mut s, &here, &[(&id, "Do not delete the branch.")]);
            } else {
                // Nobody knows yet whether it arrived.
                says(&mut s, HALF, true);
                assert_eq!((sent(&s), changes(&s)), (vec![], vec![]));
            }
            if quicker {
                says(&mut s, HALF, true);
                let why = types::agents::Refusal::Changed("It has been read.".into());
                let ticket = s.part.state.messages[&here].ticket().expect("it was asked");
                let refused = |ticket| Update::Refused { ticket, why: why.clone() };
                assert!(crate::shows_itself(&s, &refused(ticket)), "it is no error, because the words go on");
                answers(&mut s, &here, Some(why.clone()));
                assert!(!crate::shows_itself(&s, &refused(ticket)), "it is answered");
                assert_eq!((sent(&s), changes(&s).len()), (vec![], 1), "it waits until that shows");
            }
            reads(&mut s, &here, &id);
            assert_eq!(sent(&s), [(&*here, HALF)]);
            let marked = |done: &Done| {
                matches!(done, Done::Sent(Command::Tell { text, label: Some(label), .. })
                    if text == voice_wire::GOES_ON && label.contains("message before"))
            };
            assert_eq!(s.done.iter().filter(|done| marked(done)).count(), 1, "the user sees it in the chat too");
            poll(&mut s);
            assert_eq!(sent(&s).len(), 1);
        }
    }

    #[test]
    fn the_second_half_never_goes_out_without_the_first() {
        use types::agents::Refusal;
        // What happens to the first half, with its id and what makes it come back.
        type Back<'a> = &'a dyn Fn(&Window, &str, &str) -> Update;
        type Case = (&'static str, fn(&mut Window, &str, Back));
        let back = |s: &Window, id: &str, text: &str| Update::NotSent {
            session: session(s),
            message: id.into(),
            text: text.into(),
            files: Vec::new(),
            why: Refusal::Failed("no".into()),
        };
        let cases: [Case; 7] = [
            ("it was shown and came back", |s, id, back| {
                let here = session(s);
                shows(s, &here, id);
                says(s, HALF, true);
                poll(s);
                assert_eq!(sent(s), [], "the server may still not take it");
                let update = back(s, id, "Do not delete the branch.");
                crate::hear(s, &update, &mut Tx::default());
            }),
            ("a change was never answered", |s, id, _| {
                let here = session(s);
                waits(s, &here, &[(id, "Do not delete the branch.")]);
                says(s, HALF, true);
                s.clock += 59.0;
                poll(s);
                assert_eq!(kept(s), []);
                s.clock += 2.0;
                poll(s);
            }),
            ("it came back before", |s, id, back| {
                let update = back(s, id, "Do not delete the branch.");
                crate::hear(s, &update, &mut Tx::default());
                says(s, HALF, true);
            }),
            ("it came back after", |s, id, back| {
                says(s, HALF, true);
                let update = back(s, id, "Do not delete the branch.");
                crate::hear(s, &update, &mut Tx::default());
            }),
            ("nothing was heard of it", |s, _, _| {
                says(s, HALF, true);
                s.clock += 6.0;
                poll(s);
            }),
            ("the user took it back meanwhile", |s, id, _| {
                let here = session(s);
                waits(s, &here, &[(id, "Do not delete the branch.")]);
                says(s, HALF, true);
                answers(s, &here, Some(Refusal::Changed("It doesn't wait.".into())));
                s.clock += 6.0;
                poll(s);
            }),
            ("nobody knows whether it was changed", |s, id, _| {
                let here = session(s);
                waits(s, &here, &[(id, "Do not delete the branch.")]);
                says(s, HALF, true);
                waits(s, &here, &[(id, WHOLE)]);
                answers(s, &here, Some(Refusal::Unsure("The connection broke.".into())));
            }),
        ];
        for (what, case) in cases {
            let mut s = on(Look::dark());
            let (here, id) = (session(&s), first(&mut s));
            case(&mut s, &id, &back);
            // Whatever still comes, such as a third part, stays there too.
            says(&mut s, "Really.", true);
            reads(&mut s, &here, "msg_of_somebody");
            assert_eq!(sent(&s), [], "{what}");
            assert_eq!(kept(&s), [(&*here, HALF), (&*here, "Really.")], "{what}");
            // A sentence of its own is a new beginning.
            says(&mut s, "Run the tests.", false);
            assert_eq!(sent(&s), [(&*here, "Run the tests.")], "{what}");
        }
    }

    #[test]
    fn a_change_that_comes_back_is_whole_and_nothing_goes_twice() {
        let mut s = on(Look::dark());
        let (here, id) = (session(&s), first(&mut s));
        waits(&mut s, &here, &[(&id, "Do not delete the branch.")]);
        says(&mut s, HALF, true);
        says(&mut s, "Thanks.", true);
        let ticket = s.part.state.messages[&here].ticket().unwrap();
        let why = types::agents::Refusal::Failed("no".into());
        let text = WHOLE.into();
        let back = Update::NotSent { session: here.clone(), message: id, text, files: Vec::new(), why: why.clone() };
        for update in [back, Update::Refused { ticket, why }] {
            crate::hear(&mut s, &update, &mut Tx::default());
        }
        // The window itself puts the message into the text box, with what was added.
        assert_eq!((sent(&s), kept(&s)), (vec![], vec![(&*here, "Thanks.")]));
    }

    #[test]
    fn a_change_in_one_thread_survives_what_happens_in_another() {
        let mut s = on(Look::dark());
        let (here, there) = (session(&s), "ses_first_room");
        let id = first(&mut s);
        waits(&mut s, &here, &[(&id, "Do not delete the branch.")]);
        says(&mut s, HALF, true);
        switch(&mut s, there, &mut Tx::default());
        let other = first(&mut s);
        waits(&mut s, there, &[(&other, "Do not delete the branch.")]);
        says(&mut s, "Not at all.", true);
        // An unsure answer for the first, and a good one for the second.
        answers(&mut s, &here, Some(types::agents::Refusal::Unsure("The connection broke.".into())));
        answers(&mut s, there, None);
        assert_eq!((sent(&s), kept(&s)), (vec![], vec![(&*here, HALF)]));
        // What is on its way when the window is closed isn't lost either.
        waits(&mut s, there, &[(&other, "Do not delete the branch. Not at all.")]);
        says(&mut s, "Never.", true);
        let mut next = window(Look::dark());
        next.kept = s.kept.clone();
        poll(&mut next);
        poll(&mut next);
        assert_eq!(kept(&next), [(there, "Never.")]);
    }

    #[test]
    fn text_that_the_user_took_out_again_stays_out() {
        for list_first in [true, false] {
            let mut s = on(Look::dark());
            let (here, id) = (session(&s), first(&mut s));
            let list = |s: &mut Window, text: &str| {
                waits(s, &here, &[(&id, text)]);
                let update =
                    Update::Queue { session: here.clone(), waiting: s.store.talk(&here).unwrap().waiting.clone() };
                crate::hear(s, &update, &mut Tx::default());
            };
            list(&mut s, "Do not delete the branch.");
            says(&mut s, HALF, true);
            if list_first {
                list(&mut s, WHOLE);
            }
            answers(&mut s, &here, None);
            list(&mut s, WHOLE);
            list(&mut s, "Do not delete the branch.");
            says(&mut s, "Thanks.", true);
            assert_eq!(changes(&s)[1..], ["Do not delete the branch. Thanks."], "{list_first}");
        }
    }

    #[test]
    fn who_waits_for_a_slow_connection_sees_it() {
        let mut s = waits_for_it(Look::dark());
        assert!(crate::poll(&mut s, &mut Tx::default()), "it is drawn again");
        let shown = words(&mut drawn(s));
        assert!(shown.contains("Not sent yet") && shown.contains(HALF), "{shown}");
        // Mostly it takes no time at all, and nothing flickers.
        let mut s = waits_for_it(Look::dark());
        s.clock -= 1.5;
        assert!(!words(&mut drawn(s)).contains("Not sent yet"));
        let mut s = waits_for_it(Look::dark());
        let (here, id) = (session(&s), s.part.state.messages[&session(&s)].message().to_owned());
        reads(&mut s, &here, &id);
        assert!(!crate::poll(&mut s, &mut Tx::default()));
        assert!(!words(&mut drawn(s)).contains("Not sent yet"));
    }

    #[test]
    fn a_new_sentence_does_not_overtake_what_is_on_its_way() {
        let mut s = on(Look::dark());
        let (here, id) = (session(&s), first(&mut s));
        says(&mut s, HALF, true);
        says(&mut s, "Then run the tests.", false);
        assert_eq!(sent(&s), []);
        reads(&mut s, &here, &id);
        assert_eq!(sent(&s), [(&*here, &*format!("{HALF} Then run the tests."))]);
    }

    #[test]
    fn talking_is_offered_only_when_it_interrupts() {
        for (scene, offers) in [(begins as fn(Look) -> Window, false), (key_interrupts, false), (on, true)] {
            let mut s = scene(Look::dark());
            if offers {
                tell(&mut s, Tell::State { state: Now::Speaking });
            }
            let shown = words(&mut drawn(s));
            assert_eq!(shown.contains("Talk to interrupt"), offers, "{shown}");
            assert!(shown.contains("Speaking"));
        }
    }

    #[test]
    fn losing_the_focus_counts_as_letting_go() {
        let mut s = holding(Look::dark());
        asked(&mut s);
        crate::key(&mut s, &KeyEvent::from(HOLD), &mut Tx::default());
        crate::focus(&mut s, false);
        crate::focus(&mut s, true);
        assert_eq!(asked(&mut s), [Ask::Hold { down: true }, Ask::Hold { down: false }]);
    }

    #[test]
    fn after_a_very_long_turn_the_user_is_asked_before_it_listens_again() {
        let mut s = on(Look::dark());
        let (id, before) = (session(&s), listening(&s));
        tell(&mut s, Tell::TooLong);
        assert!(matches!(s.done.last(), Some(Done::Said(_))));
        tell(&mut s, Tell::State { state: Now::Paused });
        asked(&mut s);
        let mut drawn = drawn(s);
        click(&mut drawn, &format!("voice-again-{id}"));
        let name = drawn.state.name(&session(&drawn.state));
        assert_eq!(drawn.state.part.asked, [Ask::Listen { to: before, pressed: true, name, take: false }]);
    }

    #[test]
    fn a_long_approval_says_that_there_is_more() {
        let mut s = on(Look::dark());
        poll(&mut s);
        let long = format!("rm -rf {}", "folder ".repeat(40));
        for (id, resources, whole) in
            [("a", vec![long], false), ("b", vec!["ls".into(), "rm x".into()], false), ("c", vec!["ls".into()], true)]
        {
            let ask = Asked::Approval(Approval { action: "shell".into(), resources, ..Approval::default() });
            s.hear(Update::Asked(Request { id: id.into(), session: Some(session(&s)), directory: None, ask }));
            let [Ask::Read { what: Reading::Approval { cut, .. } }] = &poll(&mut s)[..] else {
                panic!("nothing is read")
            };
            assert_eq!(*cut, !whole, "{id}");
        }
    }
}
