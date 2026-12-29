//! Whole conversations with stand-ins for the models. A made-up voice gives each word a tenth of a second and a value of
//! its own, so what came out of the speaker can be read back word by word.

use voice_wire::Patience;

use super::*;

const WORD: usize = SPEAKS / 10;

struct Room {
    talk: Talk,
    /// What the user will have said, and whether the model thinks that a sentence is finished.
    says: Result<String, String>,
    finished: f32,
    /// The voice that speaks now. Each word it says gets its own number.
    voice: &'static str,
    words: Vec<(String, &'static str)>,
    played: Vec<(String, &'static str)>,
    last: usize,
    told: Vec<Tell>,
    /// Sentences that were made, with those that were then thrown away.
    made: Vec<String>,
    /// Holds back what the models answer.
    slow: bool,
    /// The voice says that it's done, and has said nothing.
    mute: bool,
    waiting: Vec<Do>,
    /// Whether the microphone is open.
    microphone: bool,
    /// What the recording shows of somebody who began earlier, and how often it was asked for.
    began: Option<Vec<f32>>,
    looked: usize,
}

fn room() -> Room {
    let mut talk = Talk::new(Policy::read(), Choices::default(), 0);
    talk.listen("here".into());
    // It has been listening for a while.
    talk.open = 1000;
    // The room is known already.
    talk.policy.learns_echo = 0.0;
    Room {
        talk,
        says: Ok("Run the tests.".into()),
        finished: 0.9,
        voice: "first",
        words: vec![(String::new(), "")],
        played: Vec::new(),
        last: 0,
        told: Vec::new(),
        made: Vec::new(),
        slow: false,
        mute: false,
        waiting: Vec::new(),
        microphone: false,
        began: None,
        looked: 0,
    }
}

impl Room {
    fn work(&mut self) {
        loop {
            let todo = self.talk.take();
            if todo.is_empty() {
                return;
            }
            for one in todo {
                match one {
                    Do::Tell(tell) => self.told.push(tell),
                    Do::Microphone { open } => self.microphone = open,
                    one if self.slow && !matches!(one, Do::LookBack { .. }) => self.waiting.push(one),
                    one => self.carry_out(one),
                }
            }
        }
    }

    fn carry_out(&mut self, one: Do) {
        match one {
            Do::Judge { pause, .. } => self.talk.judged(pause, self.finished),
            Do::Write { turn, .. } => self.talk.written(turn, self.says.clone()),
            Do::Speak { line, text, .. } => {
                let mut sound = Vec::new();
                for word in text.split(' ') {
                    self.words.push((word.to_owned(), self.voice));
                    sound.extend(vec![self.words.len() as f32 - 1.0; WORD]);
                }
                self.made.push(text);
                self.talk.sound(line, if self.mute { &[] } else { &sound });
                self.talk.spoken(line, Ok(()));
            }
            Do::LookBack { .. } => {
                self.looked += 1;
                self.talk.looked_back(self.began.clone());
            }
            Do::Forget { .. } | Do::Tell(_) | Do::Microphone { .. } => {}
        }
    }

    /// The models answer now.
    fn catch_up(&mut self) {
        self.slow = false;
        for one in std::mem::take(&mut self.waiting) {
            self.carry_out(one);
        }
        self.work();
    }

    fn pass(&mut self, seconds: f32, speech: f32) {
        self.work();
        for _ in 0..frames(seconds) {
            let mut out = [0.0; SPOKEN_FRAME];
            if self.microphone {
                self.talk.frame(&Frame { sound: &[speech; HEARD_FRAME], speech: Some(speech) });
            }
            self.talk.play(&mut out);
            // A sound that is cut off fades, so only whole numbers are words.
            for sample in out.iter().filter(|sample| sample.fract() == 0.0) {
                let word = *sample as usize;
                if word != self.last && word != 0 {
                    self.played.push(self.words[word].clone());
                }
                self.last = word;
            }
            self.work();
        }
    }

    fn user_talks(&mut self, seconds: f32) {
        self.pass(seconds, 0.95);
    }

    fn silence(&mut self, seconds: f32) {
        self.pass(seconds, 0.02);
    }

    fn answer(&mut self, id: &str, text: &str) {
        self.talk.answer(id, 0, text);
        self.work();
    }

    fn done(&mut self, id: &str) {
        self.talk.answer_done(id, 0);
        self.work();
    }

    fn turns(&self) -> Vec<(&str, Option<&str>)> {
        self.told
            .iter()
            .filter_map(|tell| match tell {
                Tell::Turn { text, heard, .. } => {
                    Some((text.as_str(), heard.as_ref().map(|heard| heard.text.as_str())))
                }
                _ => None,
            })
            .collect()
    }

    fn states(&self) -> Vec<State> {
        self.told.iter().filter_map(|tell| if let Tell::State { state } = tell { Some(*state) } else { None }).collect()
    }

    fn played(&self) -> String {
        self.played.iter().map(|(word, _)| word.as_str()).collect::<Vec<_>>().join(" ")
    }
}

#[test]
fn a_conversation_from_listening_to_listening() {
    let mut room = room();
    room.silence(1.0);
    room.user_talks(1.0);
    room.silence(1.0);
    assert_eq!(room.turns(), [("Run the tests.", None)]);
    room.answer("a", "They pass. All of");
    room.silence(0.5);
    assert_eq!(room.played(), "They pass.", "it begins before the answer is finished");
    room.answer("a", " them.");
    room.done("a");
    room.silence(1.0);
    assert_eq!(room.played(), "They pass. All of them.");
    use State::*;
    let states = [Listening, Hearing, Thinking, Speaking, Listening, Thinking, Speaking, Listening];
    assert_eq!(room.states(), states);
    room.answer("b", "One. Two. Three. ");
    room.silence(2.0);
    assert_eq!(room.states()[states.len()..], [Thinking, Speaking, Listening], "it doesn't flicker between sentences");
}

#[test]
fn a_pause_in_the_middle_of_a_sentence_does_not_end_the_turn() {
    let mut room = room();
    room.finished = 0.05;
    room.user_talks(1.0);
    room.silence(2.0);
    assert_eq!(room.turns(), []);
    room.finished = 0.9;
    room.user_talks(1.0);
    room.silence(0.5);
    assert_eq!(room.turns(), [], "a finished sentence still waits a moment");
    room.silence(0.2);
    assert_eq!(room.turns().len(), 1);
}

#[test]
fn a_long_silence_ends_the_turn_and_patience_says_how_long() {
    for (patience, seconds) in [(Patience::Quick, 1.8), (Patience::Normal, 3.0), (Patience::Patient, 6.0)] {
        let mut room = room();
        room.finished = 0.05;
        room.talk.choose(Choices { patience, ..Choices::default() });
        room.user_talks(1.0);
        room.silence(seconds - 0.1);
        assert_eq!(room.turns(), [], "{patience:?}");
        room.silence(0.2);
        assert_eq!(room.turns().len(), 1, "{patience:?}");
    }
}

#[test]
fn the_judgment_of_an_earlier_pause_does_not_count() {
    let mut room = room();
    room.slow = true;
    room.user_talks(1.0);
    room.silence(0.3);
    room.user_talks(0.5);
    // "Finished" arrives only now, about a pause that is long over.
    room.catch_up();
    room.finished = 0.05;
    room.silence(1.0);
    assert_eq!(room.turns(), []);
}

#[test]
fn who_goes_on_talking_while_it_is_written_down_says_one_thing() {
    let mut room = room();
    room.user_talks(1.0);
    room.silence(0.55);
    room.slow = true;
    room.silence(0.3);
    assert!(matches!(room.waiting[..], [Do::Write { .. }]));
    room.user_talks(0.5);
    room.catch_up();
    assert_eq!(room.turns(), [], "the beginning alone was thrown away");
    room.silence(0.7);
    assert_eq!(room.turns().len(), 1);
}

#[test]
fn the_text_of_an_older_recording_is_not_taken_for_the_newer_one() {
    let mut room = room();
    room.slow = true;
    room.user_talks(1.0);
    room.silence(3.2);
    room.user_talks(0.5);
    room.silence(3.2);
    let numbers: Vec<u64> = room
        .waiting
        .iter()
        .filter_map(|one| if let Do::Write { turn, .. } = one { Some(*turn) } else { None })
        .collect();
    let [older, newer] = numbers[..] else { panic!("{numbers:?}") };
    room.talk.written(older, Ok("Run the".into()));
    room.work();
    assert_eq!(room.turns(), []);
    room.talk.written(newer, Ok("Run the tests.".into()));
    room.work();
    assert_eq!(room.turns(), [("Run the tests.", None)]);
}

#[test]
fn who_stops_in_the_middle_of_a_sentence_gets_more_time_but_not_for_ever() {
    // The model takes the pause for the end, and the words say that it isn't one.
    for (pause, turns) in [(2.0, vec!["Run the tests and then stop."]), (4.0, vec!["Run the tests and.", "Then stop."])]
    {
        let mut room = room();
        room.says = Ok("Run the tests and.".into());
        room.user_talks(1.0);
        room.silence(1.0);
        assert_eq!((room.turns(), room.states().last()), (vec![], Some(&State::Hearing)), "it still listens");
        room.silence(pause - 1.0);
        room.says = Ok(turns[turns.len() - 1].into());
        room.user_talks(1.0);
        room.silence(1.0);
        let heard: Vec<&str> = room.turns().into_iter().map(|(text, _)| text).collect();
        assert_eq!(heard, turns, "{pause}");
    }
    // It isn't written down twice for that, and a sentence that really ends so goes out.
    let mut room = room();
    room.says = Ok("Turn it off, but.".into());
    room.user_talks(1.0);
    room.silence(2.8);
    assert_eq!(room.turns(), []);
    room.says = Err("it was asked again".into());
    room.silence(0.4);
    assert_eq!(room.turns(), [("Turn it off, but.", None)]);
}

#[test]
fn an_answer_is_over_though_it_does_not_sound_so_and_nothing_else_is() {
    // How sure the model is, what was said for how long, and when it is sent.
    for (finished, says, talks, after) in [
        (0.05, "Not yet.", 0.8, 0.6),
        // Who gives leave can add a condition.
        (0.05, "Go ahead.", 0.8, 3.0),
        (0.3, "Go ahead.", 0.8, 3.0),
        (0.3, "Yes, you can delete all of it.", 4.0, 3.0),
        (0.9, "Go ahead.", 0.8, 0.6),
        (0.05, "I lifted the table.", 0.8, 3.0),
        (0.3, "I lifted the table.", 0.8, 1.8),
        (0.3, "I lifted the table.", 4.0, 1.8),
        (0.3, "I lifted the table and.", 0.8, 3.0),
        (0.05, "I lifted the table.", 4.0, 3.0),
        (0.9, "I lifted the table.", 4.0, 0.6),
    ] {
        let mut room = room();
        (room.finished, room.says) = (finished, Ok(says.into()));
        room.user_talks(talks);
        room.silence(after - 0.05);
        assert_eq!(room.turns(), [], "{finished} {says}");
        // Until then it looks as if they still talk, although it was written down already.
        assert_eq!(room.states().last(), Some(&State::Hearing), "{finished} {says}");
        // Asking twice is of no use.
        if talks < 1.0 && after > 0.6 {
            room.says = Err("it was written down again".into());
        }
        room.silence(0.1);
        assert_eq!(room.turns(), [(says, None)], "{finished} {says}");
    }
    // Who goes on talking after that says one thing.
    let mut room = room();
    (room.finished, room.says) = (0.3, Ok("I lifted the table.".into()));
    room.user_talks(0.8);
    room.silence(1.5);
    room.says = Ok("I lifted the table and the chair.".into());
    room.user_talks(1.0);
    room.silence(2.0);
    assert_eq!(room.turns(), [("I lifted the table and the chair.", None)]);
}

#[test]
fn what_is_said_soon_after_a_turn_goes_on_with_it() {
    let follows = |room: &Room| -> Vec<bool> {
        room.told
            .iter()
            .filter_map(|tell| if let Tell::Turn { follows, .. } = tell { Some(*follows) } else { None })
            .collect()
    };
    for (pause, answer, expected) in [(2.0, false, true), (7.0, false, false), (2.0, true, false)] {
        let mut room = room();
        room.user_talks(1.0);
        room.silence(1.0);
        if answer {
            room.answer("a", "All right. ");
        }
        room.silence(pause);
        room.user_talks(1.0);
        room.silence(1.0);
        assert_eq!(follows(&room), [false, expected], "{pause} {answer}");
    }
    // Who holds a key says themselves where a message ends.
    let mut room = room();
    room.talk.choose(Choices { hold: true, ..Choices::default() });
    for _ in 0..2 {
        room.talk.hold(true);
        room.user_talks(1.0);
        room.talk.hold(false);
        room.silence(0.5);
    }
    assert_eq!(follows(&room), [false, false]);
}

#[test]
fn a_noise_begins_nothing() {
    let mut room = room();
    for _ in 0..5 {
        room.user_talks(0.05);
        room.silence(0.5);
    }
    assert_eq!(room.states(), [State::Listening]);
}

#[test]
fn talking_over_the_answer_stops_it_and_says_how_much_was_heard() {
    let mut room = room();
    room.answer("a", "One two three. Four five six seven eight nine ten. Eleven twelve.");
    room.silence(0.3 + 0.12 + 0.25);
    let before = room.played.len();
    room.user_talks(0.3);
    assert!(room.played.len() <= before + 2, "it takes less than a fifth of a second: {}", room.played());
    let Some(Tell::Interrupted { heard }) = room.told.iter().find(|tell| matches!(tell, Tell::Interrupted { .. }))
    else {
        panic!("nothing was told: {:?}", room.told)
    };
    let heard = heard.clone();
    assert_eq!(heard, Heard { answer: "a".into(), text: "One two three. Four five six".into() });

    let stopped = room.played();
    room.says = Ok("Stop, only the first.".into());
    room.user_talks(0.5);
    // The agent has already written more, and nobody wants it now.
    room.answer("a", " Thirteen fourteen.");
    room.silence(1.0);
    room.answer("a", " Fifteen.");
    room.done("a");
    room.silence(3.0);
    assert_eq!(room.turns(), [("Stop, only the first.", Some(heard.text.as_str()))]);
    assert_eq!(room.played(), stopped);
    room.answer("b", "All right.");
    room.done("b");
    room.silence(1.0);
    assert_eq!(room.played(), format!("{stopped} All right."));
}

#[test]
fn its_first_words_are_not_taken_for_the_user() {
    let mut room = room();
    room.talk.policy.learns_echo = 1.0;
    room.answer("a", "One two three four five six seven eight nine ten eleven twelve thirteen fourteen. ");
    room.user_talks(0.9);
    assert!(room.turns().is_empty() && !room.states().contains(&State::Hearing));
    // Who really talks still does so a moment later.
    room.user_talks(0.3);
    assert_eq!(room.states().last(), Some(&State::Hearing));
    // It is known from then on, until the microphone is opened anew.
    room.silence(1.0);
    room.answer("b", "One two three four five. ");
    room.silence(0.1);
    room.user_talks(0.2);
    assert_eq!(room.states().last(), Some(&State::Hearing));
}

#[test]
fn words_whose_beginning_may_be_missing_have_to_be_checked() {
    let earlier = || Some(vec![0.5; frames(5.0) * HEARD_FRAME]);
    // The voice is known after 1 s. When somebody is noticed, what the recording shows, whether it is asked, and the result.
    for (noticed, began, looked, check) in [
        (0.1, None, 1, true),
        (0.1, earlier(), 1, true),
        (0.9, None, 1, true),
        (1.1, None, 1, true),
        (1.6, None, 1, false),
        (1.6, earlier(), 1, true),
        (3.0, earlier(), 1, true),
        // They were noticed late, but began when the voice was known.
        (3.0, Some(vec![0.5; frames(1.0) * HEARD_FRAME]), 1, false),
        (4.8, earlier(), 0, false),
    ] {
        let mut room = room();
        room.talk.policy.learns_echo = 1.0;
        room.answer("a", &format!("{}. ", ["word"; 80].join(" ")));
        room.silence(noticed);
        let longer = check && looked == 1 && began.is_some();
        room.began = began;
        room.slow = true;
        room.user_talks(1.5);
        room.silence(3.2);
        let [(length, _)] = recordings(&mut room)[..] else { panic!("it is one turn") };
        assert_eq!(length > frames(8.0), longer, "{noticed}: they are heard from where they began");
        let played = room.played.len();
        room.catch_up();
        let checks: Vec<bool> = room
            .told
            .iter()
            .filter_map(|tell| if let Tell::Turn { check, .. } = tell { Some(*check) } else { None })
            .collect();
        assert_eq!((checks, room.looked), (vec![check], looked), "{noticed}");
        room.silence(5.0);
        // It says so too. Then it listens again, because nothing was sent that gets an answer.
        let said = room.played[played..].iter().map(|(word, _)| word.as_str()).collect::<Vec<_>>().join(" ");
        let (_, back, question) = phrases::check("en", "Run the tests.");
        assert_eq!(said, if check { format!("{back} {question}") } else { String::new() }, "{noticed}");
        assert_eq!(room.states().last(), Some(if check { &State::Listening } else { &State::Thinking }), "{noticed}");
    }
}

/// The user was heard badly, and is asked aloud whether to send it. The answer comes after so many seconds.
fn asked(after: f32) -> Room {
    let mut room = room();
    room.talk.open = 0;
    room.user_talks(1.0);
    room.silence(1.0);
    assert!(matches!(room.told[..], [.., Tell::Turn { check: true, .. }, Tell::State { .. }]), "{:?}", room.told);
    room.silence(after);
    room.told.clear();
    room
}

fn answers(room: &mut Room, text: &str) -> Vec<Tell> {
    room.says = Ok(text.into());
    room.user_talks(0.5);
    room.silence(1.0);
    room.told.drain(..).filter(|tell| matches!(tell, Tell::Checked { .. } | Tell::Turn { .. })).collect()
}

#[test]
fn a_yes_sends_the_words_that_were_read_back_and_a_no_does_not() {
    for (says, send) in [("Yes, send it.", true), ("Nie wysyłaj.", false)] {
        let mut room = asked(5.0);
        assert!(room.played().ends_with("I understood: Run the tests. Should I send it?"), "{}", room.played());
        assert_eq!(answers(&mut room, says), [Tell::Checked { send }]);
        // It was one question, so the same word is a message now.
        assert!(matches!(answers(&mut room, says)[..], [Tell::Turn { check: false, .. }]));
    }
}

#[test]
fn a_yes_counts_only_right_after_the_question_was_heard() {
    // Before they heard their words they are asked again.
    let mut room = asked(0.2);
    assert_eq!(answers(&mut room, "Yes."), []);
    room.silence(5.0);
    assert_eq!(answers(&mut room, "Yes."), [Tell::Checked { send: true }]);
    // Something else that is said is a message.
    let mut room = asked(5.0);
    assert!(matches!(&answers(&mut room, "Yes, but only the first.")[..], [Tell::Turn { check: false, .. }]));
    assert!(matches!(answers(&mut room, "Yes.")[..], [Tell::Turn { .. }]));
    // An approval came in between, or they decided on the screen, or the agent said something.
    for event in 0..3 {
        let mut room = asked(5.0);
        match event {
            0 => room.talk.read(&Reading::Approval { of: "publish".into(), cut: false }),
            1 => room.talk.settled(),
            _ => room.talk.answer("b", 0, "All done. "),
        }
        room.silence(4.0);
        assert!(matches!(answers(&mut room, "Yes.")[..], [Tell::Turn { check: false, .. }]), "{event}");
    }
}

/// The user is heard badly, and an approval arrives before that is written down: while they talk, or after it.
#[test]
fn a_yes_after_an_approval_that_was_waiting_sends_nothing() {
    for while_they_talk in [true, false] {
        let mut room = room();
        room.talk.open = 0;
        room.slow = !while_they_talk;
        room.user_talks(1.0);
        if !while_they_talk {
            room.silence(3.2);
        }
        room.talk.read(&Reading::Approval { of: "publish".into(), cut: false });
        room.catch_up();
        room.silence(9.0);
        let heard = room.played();
        assert!(heard.contains("I understood: Run the tests.") && heard.ends_with("screen: publish"), "{heard}");
        room.told.clear();
        let answers = answers(&mut room, "Yes.");
        assert!(matches!(answers[..], [Tell::Turn { check: false, .. }]), "{while_they_talk}: {answers:?}");
    }
}

#[test]
fn a_yes_to_words_that_made_no_sound_asks_again() {
    let mut room = room();
    room.mute = true;
    room.talk.open = 0;
    room.user_talks(1.0);
    room.silence(5.0);
    assert_eq!(room.played(), "");
    room.mute = false;
    room.told.clear();
    assert_eq!(answers(&mut room, "Yes."), []);
    room.silence(5.0);
    assert_eq!(answers(&mut room, "Yes."), [Tell::Checked { send: true }]);
}

#[test]
fn a_yes_that_does_not_sound_finished_has_time_for_a_but() {
    for (says, how_sure) in [("Yes.", 0.05), ("Yes.", 0.3), ("Yes, send it.", 0.05), ("Tak.", 0.3)] {
        let mut room = asked(5.0);
        room.finished = how_sure;
        room.says = Ok(says.into());
        room.user_talks(0.5);
        room.silence(2.8);
        assert_eq!(
            room.told.iter().filter(|tell| !matches!(tell, Tell::State { .. })).count(),
            0,
            "{says} {:?}",
            room.told
        );
        room.says = Ok(format!("{says} But not the last one."));
        room.finished = 0.9;
        room.user_talks(1.0);
        room.silence(1.0);
        assert_eq!(room.turns().len(), 1);
        assert!(!room.told.iter().any(|tell| matches!(tell, Tell::Checked { .. })), "{says}");
    }
    // If nothing follows it still counts, and a no counts at once.
    for (says, after, send) in [("Yes.", 3.1, true), ("No.", 0.7, false)] {
        let mut room = asked(5.0);
        room.finished = 0.05;
        room.says = Ok(says.into());
        room.user_talks(0.5);
        room.silence(after);
        assert!(room.told.contains(&Tell::Checked { send }), "{says}: {:?}", room.told);
    }
}

#[test]
fn after_a_cough_the_voice_goes_on_soon() {
    let mut room = room();
    (room.finished, room.says) = (0.05, Ok(String::new()));
    room.answer("a", "One two three four five six seven eight nine ten. ");
    room.silence(0.3);
    room.user_talks(0.3);
    room.silence(0.8);
    assert!(room.told.contains(&Tell::WentOn), "{:?}", room.told);
}

#[test]
fn a_yes_to_words_that_are_too_long_to_read_sends_nothing() {
    let mut room = room();
    room.talk.open = 0;
    room.says = Ok("Run the tests and then ".repeat(20));
    room.user_talks(1.0);
    room.silence(8.0);
    assert!(
        room.played().ends_with("it is too long to read.") && !room.played().contains("Run the"),
        "{}",
        room.played()
    );
    room.told.clear();
    assert!(matches!(answers(&mut room, "Yes.")[..], [Tell::Turn { check: false, .. }]));
}

#[test]
fn a_yes_that_comes_late_or_may_be_incomplete_sends_nothing() {
    for (after, check) in [(18.0, false), (30.0, false), (5.0, true)] {
        let mut room = asked(after);
        if check {
            // As if the voice had only just begun, so it could be the end of "No, don't say yes."
            room.talk.unclear = Some((0, 0));
        }
        let answers = answers(&mut room, "Yes.");
        if after == 18.0 {
            assert_eq!(answers, [Tell::Checked { send: true }]);
        } else {
            assert!(matches!(answers[..], [Tell::Turn { check: told, .. }] if told == check), "{after}: {answers:?}");
        }
    }
}

#[test]
fn an_approval_that_comes_during_the_question_is_all_that_is_heard() {
    let mut room = asked(0.2);
    let before = room.played.len();
    room.talk.read(&Reading::Approval { of: "publish".into(), cut: false });
    room.silence(8.0);
    let heard = room.played[before..].iter().map(|(word, _)| word.as_str()).collect::<Vec<_>>().join(" ");
    assert!(heard.ends_with("on the screen: publish") && !heard.contains("Should I send"), "{heard}");
}

#[test]
fn who_talks_while_the_microphone_opens_has_to_check_it_too() {
    for (silence, hold, check) in [(0.0, false, true), (0.5, false, false), (0.0, true, false)] {
        let mut room = room();
        room.talk.choose(Choices { hold, ..Choices::default() });
        room.talk.stop();
        room.talk.listen("here".into());
        room.silence(silence);
        room.talk.hold(true);
        room.user_talks(1.0);
        room.talk.hold(false);
        room.silence(1.0);
        let told = room.told.iter().any(|tell| matches!(tell, Tell::Turn { check: true, .. }));
        assert_eq!((told, room.turns().len()), (check, 1), "{silence} {hold}");
    }
}

#[test]
fn it_is_known_when_talking_interrupts() {
    let mut room = room();
    room.talk.policy.learns_echo = 0.5;
    room.answer("a", "One two three four five six seven eight nine ten. ");
    room.silence(0.45);
    assert_eq!(room.states().last(), Some(&State::OnlySpeaking));
    room.silence(0.1);
    assert_eq!(room.states().last(), Some(&State::Speaking));
    // With a key it never does.
    room.talk.choose(Choices { hold: true, ..Choices::default() });
    room.silence(0.1);
    assert_eq!(room.states().last(), Some(&State::OnlySpeaking));
}

#[test]
fn a_gap_between_two_short_words_does_not_matter() {
    let mut room = room();
    room.answer("a", "One two three four five six seven eight nine ten. ");
    room.silence(0.2);
    room.user_talks(0.1);
    room.silence(0.05);
    room.user_talks(0.1);
    assert_eq!(room.states().last(), Some(&State::Hearing));
}

#[test]
fn the_time_until_the_speaker_is_heard_counts() {
    let mut room = room();
    room.talk.delay = 20;
    room.answer("a", "One two three four five six.");
    room.done("a");
    room.silence(0.35);
    room.user_talks(0.22);
    let told = room.told.iter().find_map(|tell| match tell {
        Tell::Interrupted { heard } => Some(heard.text.clone()),
        _ => None,
    });
    assert_eq!(told.as_deref(), Some("One two"));
}

#[test]
fn a_cough_does_not_end_the_answer() {
    let mut room = room();
    room.says = Ok(String::new());
    room.answer("a", "One two three. Four five six seven eight.");
    room.done("a");
    room.silence(0.6);
    room.user_talks(0.4);
    room.silence(3.0);
    assert!(room.told.contains(&Tell::WentOn) && room.turns().is_empty());
    assert!(
        room.played().ends_with("Four five six seven eight."),
        "from the beginning of the sentence: {}",
        room.played()
    );
}

#[test]
fn a_new_voice_speaks_from_the_next_sentence_on_and_no_word_is_lost() {
    // At any moment of the answer.
    for moment in 0..25 {
        let mut room = room();
        room.answer("a", "One two three. Four five six. Seven eight nine. Ten eleven");
        room.pass(moment as f32 / 10.0, 0.0);
        let speaking = room.played.len();
        let mut choices = room.talk.choices().clone();
        choices.voices.insert("en".into(), "second".into());
        room.voice = "second";
        room.talk.choose(choices);
        room.work();
        room.answer("a", " twelve.");
        room.done("a");
        room.silence(5.0);
        assert_eq!(room.played(), "One two three. Four five six. Seven eight nine. Ten eleven twelve.", "at {moment}");
        let changes = room.played.windows(2).filter(|two| two[0].1 != two[1].1).count();
        assert!(changes <= 1);
        let first = room.played.iter().filter(|(_, voice)| *voice == "first").count();
        assert_eq!(first, speaking.div_ceil(3) * 3, "the sentence that has begun is finished, at {moment}");
    }
}

#[test]
fn what_the_agent_does_is_said_now_and_then() {
    let mut room = room();
    room.user_talks(0.5);
    room.silence(1.0);
    for step in [Doing::Reading, Doing::Changing, Doing::Running] {
        room.talk.doing(step);
        room.silence(5.0);
    }
    assert_eq!(room.played(), "");
    room.silence(15.0);
    assert_eq!(room.played(), "I'm running a command.");
    room.silence(60.0);
    assert_eq!(room.played(), "I'm running a command.", "the same thing isn't said twice");
}

#[test]
fn an_approval_is_read_first_and_the_answer_goes_on() {
    let mut room = room();
    room.answer("a", "One two. Three four. Five six.");
    room.done("a");
    room.silence(0.1);
    room.talk.read(&Reading::Approval { of: "publish".into(), cut: false });
    room.silence(3.0);
    assert_eq!(room.played(), "One two. I need your approval on the screen: publish Three four. Five six.");
}

#[test]
fn a_key_that_is_held_is_the_turn() {
    let mut room = room();
    room.talk.choose(Choices { hold: true, ..Choices::default() });
    room.user_talks(2.0);
    room.silence(5.0);
    assert_eq!(room.states(), [State::Listening], "talking alone does nothing");
    assert!(!room.microphone, "it is closed until the key is pressed");
    room.answer("a", "One two three four five. ");
    room.silence(0.2);
    room.talk.hold(true);
    room.work();
    assert!(room.microphone);
    room.silence(8.0);
    room.user_talks(1.0);
    assert_eq!((room.turns().len(), room.played().as_str()), (0, "One two"), "no silence ends it");
    room.talk.hold(false);
    room.work();
    assert_eq!(room.turns(), [("Run the tests.", Some("One two"))]);
}

/// What was written down, as the length in frames and the loudest sample.
fn recordings(room: &mut Room) -> Vec<(usize, f32)> {
    let sound = |one: &Do| match one {
        Do::Write { sound, .. } => Some((sound.len() / HEARD_FRAME, sound.iter().copied().fold(0.0, f32::max))),
        _ => None,
    };
    room.waiting.iter().filter_map(sound).collect()
}

#[test]
fn nothing_is_heard_after_the_key_was_let_go() {
    let mut room = room();
    room.talk.choose(Choices { hold: true, ..Choices::default() });
    room.slow = true;
    room.pass(1.0, 0.6);
    room.talk.hold(true);
    room.pass(1.0, 0.7);
    room.talk.hold(false);
    // Somebody else talks, and some of it may still be on its way from the microphone.
    for _ in 0..200 {
        room.talk.frame(&Frame { sound: &[0.9; HEARD_FRAME], speech: Some(0.9) });
    }
    room.user_talks(2.0);
    room.silence(4.0);
    assert!(!room.microphone);
    assert_eq!(recordings(&mut room), [(100, 0.7)], "neither what came before the key nor what came after it");
    room.catch_up();
    assert_eq!(room.turns().len(), 1);
}

#[test]
fn the_key_can_be_pressed_again_before_the_first_is_written_down() {
    let mut room = room();
    room.talk.choose(Choices { hold: true, ..Choices::default() });
    room.slow = true;
    room.answer("a", "One two three four. ");
    room.catch_up();
    room.silence(0.2);
    room.slow = true;
    for _ in 0..2 {
        room.talk.hold(true);
        room.pass(0.5, 0.7);
        room.talk.hold(false);
        room.work();
    }
    let numbers: Vec<u64> = room
        .waiting
        .iter()
        .filter_map(|one| if let Do::Write { turn, .. } = one { Some(*turn) } else { None })
        .collect();
    // The second is ready first, and each keeps its own words.
    room.talk.written(numbers[1], Ok("Second.".into()));
    room.talk.written(numbers[0], Ok("First.".into()));
    room.talk.written(numbers[0], Ok("Again.".into()));
    room.work();
    assert_eq!(room.turns(), [("Second.", None), ("First.", Some("One two"))]);
    assert_eq!(room.played(), "One two", "the answer doesn't go on");
}

#[test]
fn a_turn_that_never_ends_is_ended_once() {
    for hold in [false, true] {
        let mut room = room();
        room.talk.policy.longest_turn = 3.0;
        room.talk.choose(Choices { hold, ..Choices::default() });
        room.slow = true;
        room.work();
        room.talk.hold(true);
        room.user_talks(20.0);
        assert_eq!(recordings(&mut room).len(), 1, "hold: {hold}");
        assert!(!room.microphone);
        assert_eq!(room.told.iter().filter(|tell| **tell == Tell::TooLong).count(), 1);
        room.catch_up();
        room.talk.idle();
        room.work();
        assert_eq!(room.turns().len(), 1);
        if !hold {
            assert_eq!(room.states().last(), Some(&State::Paused));
            room.talk.listen("here".into());
            room.work();
            assert!(room.microphone);
        }
        room.talk.hold(false);
        assert_eq!(room.states().iter().filter(|state| **state == State::Hearing).count(), 1);
    }
}

#[test]
fn words_belong_to_the_thread_where_they_were_said() {
    // Hex is still writing, or the sentence isn't even finished, when the thread is left.
    for silence in [0.0, 1.0] {
        let mut room = room();
        room.slow = true;
        room.user_talks(1.0);
        room.silence(silence);
        for one in std::mem::take(&mut room.waiting) {
            if matches!(one, Do::Judge { .. }) { room.carry_out(one) } else { room.waiting.push(one) }
        }
        room.silence(silence);
        room.talk.stop();
        room.talk.listen("there".into());
        room.silence(0.5);
        room.answer("b", "One two three. ");
        room.catch_up();
        room.silence(1.0);
        let turns: Vec<&Tell> = room.told.iter().filter(|tell| matches!(tell, Tell::Turn { .. })).collect();
        assert_eq!(
            turns,
            [&Tell::Turn {
                to: "here".into(),
                text: "Run the tests.".into(),
                heard: None,
                check: false,
                follows: false
            }],
            "{silence}"
        );
        assert_eq!(room.played(), "One two three.", "the answer there isn't cut off by it");
    }
}

#[test]
fn an_interruption_drops_all_that_still_comes_of_the_answer() {
    let mut room = room();
    room.talk.answer("a", 0, "One two three four. ");
    room.silence(0.25);
    room.user_talks(0.5);
    room.silence(1.0);
    assert_eq!(room.turns().len(), 1);
    room.talk.answer_done("a", 0);
    // It went on working, and writes another part of the same answer.
    room.talk.answer("a", 2, "Five six. ");
    room.talk.answer_done("a", 2);
    room.silence(1.0);
    assert!(!room.played().contains("Five"), "{}", room.played());
    room.talk.answer("b", 0, "Seven. ");
    room.silence(1.0);
    assert!(room.played().ends_with("Seven."));
}

#[test]
fn what_was_heard_counts_over_all_parts_of_the_answer() {
    let mut room = room();
    room.talk.answer("a", 0, "One two. ");
    room.talk.answer_done("a", 0);
    room.silence(2.0);
    room.talk.answer("a", 2, "Three four five six. ");
    room.silence(0.25);
    room.user_talks(0.5);
    room.silence(1.0);
    assert_eq!(room.turns(), [("Run the tests.", Some("One two. Three four five"))]);
    // Between two parts nothing is being said, so nothing is interrupted.
    let mut room = super::tests::room();
    room.talk.answer("a", 0, "One two. ");
    room.talk.answer_done("a", 0);
    room.silence(2.0);
    room.user_talks(0.5);
    room.silence(1.0);
    assert_eq!(room.turns(), [("Run the tests.", None)]);
}

#[test]
fn what_fails_is_told_once() {
    let mut room = room();
    room.says = Err("Hex isn't running".into());
    room.user_talks(0.5);
    room.silence(1.0);
    room.slow = true;
    room.answer("a", "One. Two. Three.");
    let [Do::Speak { line, .. }] = room.waiting[..] else { panic!("{:?}", room.waiting) };
    room.talk.spoken(line, Err("The voice broke".into()));
    room.work();
    room.answer("a", "Four. Five.");
    room.catch_up();
    room.silence(1.0);
    let problems: Vec<&Tell> = room.told.iter().filter(|tell| matches!(tell, Tell::Problem { .. })).collect();
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert_eq!((room.turns().len(), room.played().as_str()), (0, ""));
    assert_eq!(room.states().last(), Some(&State::Listening));
}

#[test]
fn an_answer_without_words_leaves_nothing_waiting() {
    let mut room = room();
    room.user_talks(0.5);
    room.silence(1.0);
    assert_eq!(room.states().last(), Some(&State::Thinking));
    room.answer("a", "```\nls\n```\n");
    room.done("a");
    room.silence(3.0);
    assert_eq!(room.played(), "The answer is on the screen.");
    assert_eq!(room.states().last(), Some(&State::Listening));
}

#[test]
fn an_agent_that_ends_without_a_word_is_not_waited_for() {
    let mut room = room();
    room.user_talks(0.5);
    room.silence(1.0);
    room.talk.doing(Doing::Running);
    room.talk.idle();
    room.silence(30.0);
    assert_eq!((room.played().as_str(), room.states().last()), ("", Some(&State::Listening)));
}

#[test]
fn stopping_ends_everything_at_once() {
    let mut room = room();
    room.answer("a", "One two three four. Five six.");
    room.silence(0.2);
    assert!(room.microphone);
    room.talk.stop();
    room.work();
    assert!(!room.microphone);
    room.answer("a", " Seven.");
    room.user_talks(3.0);
    assert_eq!((room.played().as_str(), room.states().last()), ("One two", Some(&State::Off)));
}

#[test]
fn a_sound_that_is_cut_off_does_not_click() {
    let mut talk = Talk::new(Policy::read(), Choices::default(), 0);
    talk.listen("here".into());
    talk.answer("a", 0, "One. ");
    let Some(Do::Speak { line, .. }) = talk.take().into_iter().find(|one| matches!(one, Do::Speak { .. })) else {
        panic!()
    };
    talk.sound(line, &vec![0.5; SPEAKS]);
    let mut out = [0.0; SPOKEN_FRAME];
    talk.play(&mut out);
    talk.quiet();
    let mut after = [0.0; SPOKEN_FRAME];
    talk.play(&mut after);
    let steps = std::iter::once(out[SPOKEN_FRAME - 1]).chain(after);
    let biggest = steps.collect::<Vec<_>>().windows(2).map(|two| (two[1] - two[0]).abs()).fold(0.0, f32::max);
    assert!(biggest < 0.01, "{biggest}");
    assert!(after[SPOKEN_FRAME - 1].abs() < 0.001);
}
