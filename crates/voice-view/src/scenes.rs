use std::collections::BTreeMap;

use host::{Host, Place, Scene, Stage};
use look::Look;
use rune::{Cx, El, col, spacer};
use types::recordings;
use voice_wire::{Ask, Choices, Files, Heard, License, Measured, State as Now, Tell, Voice};

use crate::{State, VoiceHost, hear_voice, settings, switch, view};

/// The part, and what it asked of the program.
#[derive(Default)]
pub struct Part {
    state: State,
    asked: Vec<Ask>,
}

type Window = Stage<Part>;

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
}

pub fn scenes() -> Vec<Scene> {
    let bar = (760.0, 90.0);
    vec![
        Scene::new("voice/conversation", "Listening, hearing, thinking and speaking", (760.0, 330.0), all, four),
        Scene::new("voice/interrupted", "The user talks over the answer", bar, interrupted, draw),
        Scene::new("voice/hold", "A key is held to talk", bar, holding, draw),
        Scene::new("voice/first", "Voice is switched on for the first time", (760.0, 540.0), first, draw),
        Scene::new(
            "voice/settings",
            "The voices, one that is too slow and one about to load",
            (760.0, 860.0),
            set,
            page,
        ),
    ]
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

fn setup(listening: bool) -> Tell {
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
    hear_voice(&mut s, setup(true));
    let session = session(&s);
    switch(&mut s, &session);
    hear_voice(&mut s, Tell::State { state: Now::Listening });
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
    hear_voice(&mut s, Tell::Interrupted { heard });
    hear_voice(&mut s, Tell::State { state: Now::Hearing });
    s
}

fn holding(look: Look) -> Window {
    let mut s = on(look);
    s.part.state.setup.as_mut().expect("it was told").choices.hold = true;
    s
}

fn first(look: Look) -> Window {
    let mut s = window(look);
    hear_voice(&mut s, setup(false));
    let session = session(&s);
    switch(&mut s, &session);
    s.part.state.agreeing = Some(voice_wire::LISTENING.into());
    s
}

fn set(look: Look) -> Window {
    let mut s = window(look);
    hear_voice(&mut s, setup(true));
    s.part.state.agreeing = Some("kokoro".into());
    hear_voice(&mut s, Tell::Installing { what: "zonos".into(), done: 900_000_000, total: 2_026_000_000 });
    s
}

fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    col().w_full().h_full().fill(s.look.chat).child(spacer()).children(view(s, &session(s)))
}

fn page(s: &Window, _: &mut Cx<Window>) -> El {
    col().w_full().h_full().fill(s.look.chat).padding(look::space::XL).child(settings(s))
}

/// The bar as it is at four moments, one below the other.
fn four(s: &Window, _: &mut Cx<Window>) -> El {
    let bars = [Now::Listening, Now::Hearing, Now::Thinking, Now::Speaking].map(|now| {
        let mut one = on(*s.look());
        one.part.state.said.clone_from(&s.part.state.said);
        hear_voice(&mut one, Tell::State { state: now });
        let session = format!("{now:?}");
        one.part.state.session = Some(session.clone());
        view(&one, &session).expect("voice is on")
    });
    col().w_full().h_full().fill(s.look.chat).children(bars)
}

#[cfg(test)]
mod tests {
    use host::{Done, click, words};
    use rune::{KeyEvent, Runtime, Tx};
    use types::agents::Command;
    use types::{Approval, Ask as Asked, Message, Part as Piece, Reply, Request, Step, StepState, Update};
    use voice_wire::{Doing, Patience, Reading};

    use super::*;
    use crate::HOLD;

    fn drawn(s: Window) -> Runtime<Window> {
        host::draw(s, (760.0, 1000.0), draw)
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
        hear_voice(&mut s, Tell::Turn { text: "Run the tests.".into(), heard: None });
        let heard = Heard { answer: "x".into(), text: "They pass".into() };
        hear_voice(&mut s, Tell::Turn { text: "Stop.".into(), heard: Some(heard) });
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
        assert_eq!(asked(&mut s), [Ask::Listen]);
        assert_eq!(poll(&mut s), [], "the thread already had answers");
        reply(&mut s, vec![text("The tests")], false);
        let answer = |id: &str, text: &str| Ask::Answer { id: id.into(), text: text.into() };
        assert_eq!(poll(&mut s), [answer("msg_zzz:0", "The tests")]);
        assert_eq!(poll(&mut s), []);
        let step =
            |state| Piece::Step(Box::new(Step { id: "s".into(), tool: "shell".into(), state, ..Step::default() }));
        reply(&mut s, vec![text("The tests pass."), step(StepState::Running)], false);
        let done = |id: &str| Ask::AnswerDone { id: id.into() };
        assert_eq!(
            poll(&mut s),
            [answer("msg_zzz:0", " pass."), done("msg_zzz:0"), Ask::Doing { what: Doing::Running }]
        );
        reply(&mut s, vec![text("The tests pass."), step(StepState::Done), text("Żółw")], true);
        assert_eq!(poll(&mut s), [answer("msg_zzz:2", "Żółw"), done("msg_zzz:2")]);
    }

    #[test]
    fn an_approval_is_read_once_and_words_do_not_answer_it() {
        let mut s = on(Look::dark());
        poll(&mut s);
        let approval =
            Approval { action: "shell".into(), resources: vec!["cargo publish".into()], ..Approval::default() };
        let ask = Asked::Approval(approval);
        s.hear(Update::Asked(Request { id: "r".into(), session: Some(session(&s)), directory: None, ask }));
        let read = Ask::Read { what: Reading::Approval { of: "cargo publish".into() } };
        assert_eq!(poll(&mut s), [read]);
        assert_eq!(poll(&mut s), []);
        hear_voice(&mut s, Tell::Turn { text: "Yes, allow it.".into(), heard: None });
        assert!(!s.done.iter().any(|done| matches!(done, Done::Sent(Command::Answer { .. }))));
    }

    #[test]
    fn nothing_is_downloaded_before_its_licenses_were_shown() {
        let mut s = window(Look::dark());
        hear_voice(&mut s, setup(false));
        let id = session(&s);
        switch(&mut s, &id);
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
        hear_voice(&mut drawn.state, setup(true));
        assert_eq!(drawn.state.part.asked, [Ask::Listen]);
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
        hear_voice(&mut s, Tell::Turn { text: "Hello.".into(), heard: None });
        let id = session(&s);
        let mut drawn = drawn(s);
        click(&mut drawn, &format!("voice-off-{id}"));
        assert_eq!(drawn.state.part.asked, [Ask::Listen, Ask::Stop]);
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
            assert_eq!(drawn.state.part.asked, [Ask::Listen, Ask::Sample { voice: "phonon".into() }], "less: {less}");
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
            hear_voice(&mut s, Tell::State { state: now });
            let mut drawn = drawn(s);
            drawn.set_system_reduced_motion(less);
            (0..120).for_each(|_| {
                drawn.frame(FRAME);
            });
            let busy = (0..60).filter(|_| drawn.frame(FRAME)).count();
            assert_eq!(busy > 0, moves, "{now:?}, less motion: {less}: {busy} frames");
        }
    }
}
