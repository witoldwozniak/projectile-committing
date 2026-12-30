//! What stands in the place of the text box while a thread is switched to voice.

use host::Place;
use look::{Look, corner, motion, size, space, text};
use rune::{El, KeyEvent, ScrollSpec, Tx, col, el, row};
use rune_theme_opencode::icons;
use voice_wire::{Ask, State as Now};

use crate::{By, VoiceHost, change_checked, hold, is_space, let_go, listen_again, send_checked, settings, switch};

/// How tall the settings above the bar get before they scroll.
const PANEL: f32 = 420.0;
/// The same for words that have to be checked.
const WORDS: f32 = 160.0;

/// Switches `session` to voice. The text box has it beside its other buttons.
pub fn button<H: VoiceHost>(s: &H, session: &str) -> El {
    let to = session.to_owned();
    look::icon_button(s.look(), &format!("talk-{session}"), "Talk with the agent", &icons::OUTLINE_WAVE_AUDIO)
        .on_press(move |s: &mut H, tx: &mut Tx| switch(s, &to, tx))
}

/// The bar of `session`. `None`: it isn't switched to voice, so the text box is drawn.
pub fn view<H: VoiceHost>(s: &H, session: &str) -> Option<El> {
    let voice = s.voice();
    if voice.session.as_deref() != Some(session) {
        return None;
    }
    let look = s.look();
    let (says, more) = words(s, session);
    let title = rune::text(says).font(text::NAME).color(look.text);
    let more = rune::text(more).font(text::SMALL).color(look.muted).max_lines(2);
    let words =
        col().key(format!("voice-words-{session}")).role("status").grow(1.0).min_w(0.0).child(title).child(more);

    let mut buttons = Vec::new();
    let holds = voice.setup.as_ref().is_some_and(|setup| setup.choices.hold);
    if holds && voice.now != Now::Off {
        let button = look::button(look, &format!("voice-hold-{session}"), "Hold to talk")
            .on_pressing_change(|s: &mut H, down: bool, _: &mut Tx| {
                if down {
                    hold(s, By::Pointer);
                } else {
                    let_go(s, By::Pointer);
                }
            })
            // `key_up` hears when it is let go.
            .on_key(|s: &mut H, key: &KeyEvent, _: &mut Tx| {
                let holds = is_space(key);
                if holds {
                    hold(s, By::Space);
                }
                holds
            })
            .on_press(|_: &mut H, _: &mut Tx| {});
        buttons.push(button.fill(if voice.held.is_some() { look.accent } else { look.selected }));
    }
    let ready = voice.setup.as_ref().is_some_and(|setup| setup.is_ready());
    let take = voice.now == Now::Off && voice.elsewhere.as_ref().is_some_and(Option::is_some);
    if voice.now == Now::Paused || voice.now == Now::Off && (ready || voice.unsure) {
        let says = match (take, voice.is_unsure(), voice.now) {
            (true, ..) => "Move it here",
            (_, true, _) => "Listen",
            (.., Now::Off) => "Try again",
            _ => "Listen again",
        };
        let again = look::button(look, &format!("voice-again-{session}"), says).fill(look.selected);
        buttons.push(again.on_press(move |s: &mut H, _: &mut Tx| listen_again(s, take)));
    }
    if matches!(voice.now, Now::Speaking | Now::OnlySpeaking) {
        let quiet = look::icon_button(look, &format!("voice-quiet-{session}"), "Say no more of this", &icons::STOP);
        buttons.push(quiet.on_press(|s: &mut H, _: &mut Tx| s.ask_voice(Ask::Quiet)));
    }
    let set = look::icon_button(look, &format!("voice-settings-{session}"), "Voices", &icons::SETTINGS_GEAR);
    buttons.push(set.on_press(|s: &mut H, _: &mut Tx| {
        let voice = s.voice_mut();
        voice.open = !voice.open;
        voice.agreeing = None;
    }));
    let to = session.to_owned();
    let write = look::icon_button(look, &format!("voice-off-{session}"), "Switch to typing", &icons::PENCIL_LINE);
    buttons.push(write.on_press(move |s: &mut H, tx: &mut Tx| switch(s, &to, tx)));

    let bar = row()
        .w_full()
        .min_h(56.0)
        .items_center()
        .gap(space::M)
        .child(face(look, voice.now, holds, session))
        .child(words)
        .children(buttons);
    let bar = col()
        .key(format!("voice-{session}"))
        .w_full()
        .gap(space::S)
        .px(space::M)
        .py(space::S)
        .radius(corner::ROW)
        .border(size::LINE, if voice.now == Now::Hearing { look.done } else { look.line })
        .fill(look.raised)
        .child(bar)
        .children(voice.check.as_ref().map(|(_, text)| check::<H>(look, session, text)));
    let panel = voice.open.then(|| {
        // The bar below it stays in sight.
        let panel = col().key(format!("voice-panel-{session}")).w_full().max_h(PANEL).padding(space::L);
        let panel = panel.radius(corner::MENU).border(size::LINE, look.line).fill(look.sunken);
        panel.scroll(ScrollSpec::default()).child(settings(s)).transition(motion::arrive())
    });
    Some(col().w_full().padding(space::S).gap(space::S).fill(look.chat).children(panel).child(bar))
}

/// All of the words that would be sent, and what to do with them.
fn check<H: VoiceHost>(look: &Look, session: &str, text: &str) -> El {
    let words = rune::text(text.to_owned()).font(text::BODY).color(look.text);
    let words = col().key(format!("voice-check-{session}")).grow(1.0).min_w(0.0).max_h(WORDS).child(words);
    let send = look::button(look, &format!("voice-send-{session}"), "Send").fill(look.accent);
    let change = look::button(look, &format!("voice-change-{session}"), "Change").fill(look.selected);
    row()
        .w_full()
        .items_end()
        .gap(space::S)
        .child(words.scroll(ScrollSpec::default()))
        .child(change.on_press(|s: &mut H, tx: &mut Tx| change_checked(s, tx)))
        .child(send.on_press(|s: &mut H, tx: &mut Tx| {
            send_checked(s, tx);
            s.ask_voice(Ask::Settled);
        }))
}

/// Says that the microphone is on, for every place that isn't the bar: the window's frame, and each thread but the one that
/// is talked with. It leads there, and the button beside it closes the microphone. None: the microphone is closed.
pub fn sign<H: VoiceHost>(s: &H) -> Option<El> {
    let voice = s.voice();
    if !voice.microphone_is_on() {
        return None;
    }
    // None while it is being closed.
    let session = voice.session.clone();
    let look = s.look();
    let dot = el().shrink_by(0.0).size(8.0, 8.0).radius(4.0).fill(look.done);
    let says = match &session {
        Some(session) => format!("The microphone is on: {}", s.name(session)),
        None => "The microphone is on".to_owned(),
    };
    let words = rune::text(says.clone()).font(text::SMALL).color(look.text).max_lines(1);
    let there = session.clone();
    let go = row().key("voice-sign").role("button").focusable(true).label(says).min_w(0.0).h(look.row).items_center();
    let go = go.gap(space::S).px(space::S).child(dot).child(words);
    let go = go.on_press(move |s: &mut H, tx: &mut Tx| {
        if let Some(there) = there.clone() {
            s.go(Place::Session(there), tx);
        }
    });
    let off = look::icon_button(look, "voice-sign-off", "Close the microphone", &icons::STOP);
    let off = off.on_press(move |s: &mut H, tx: &mut Tx| match s.voice().session.clone() {
        Some(session) => switch(s, &session, tx),
        None => s.ask_voice(Ask::Stop),
    });
    Some(row().min_w(0.0).items_center().radius(corner::ROW).fill(look.raised).child(go).child(off))
}

/// What goes on, and below it what helps at this moment.
fn words<H: VoiceHost>(s: &H, session: &str) -> (String, String) {
    let voice = s.voice();
    let holds = voice.setup.as_ref().is_some_and(|setup| setup.choices.hold);
    let said = || if voice.said.is_empty() { String::new() } else { format!("You said: “{}”", voice.said) };
    let (says, more) = match voice.now {
        now if now != Now::Hearing && voice.check.is_some() => {
            ("Is this what you said?", "I was still speaking, so a word may be missing.".into())
        }
        Now::Off if voice.setup.as_ref().is_some_and(|setup| !setup.is_ready()) => {
            ("Not ready yet", "Voice needs speech recognition and one voice. Download them above.".into())
        }
        Now::Off if voice.elsewhere == Some(None) => (
            "You dictate in another window",
            "Voice would take that for words to this agent. Try again after it.".into(),
        ),
        Now::Off if voice.elsewhere.is_some() => {
            let name = voice.elsewhere.iter().flatten().next().filter(|name| !name.is_empty());
            let with = name.map_or("Only one can listen.".into(), |name| format!("It listens there for “{name}”."));
            ("Voice is on in another window", with)
        }
        Now::Off if voice.unsure => {
            ("The microphone is closed", "This desktop doesn't say whether the screen is locked. Are you there?".into())
        }
        Now::Off => ("The microphone is off", String::new()),
        Now::Starting => ("Getting ready", String::new()),
        Now::Listening if holds => {
            ("The microphone is closed", "It is open while you hold the button or F9, and talk.".into())
        }
        Now::Paused => ("The microphone is closed", "You talked for as long as one message can be.".into()),
        Now::Listening => ("Listening", "Just talk. A pause to think is fine.".into()),
        Now::Hearing => {
            let more = match &voice.heard {
                Some(heard) if heard.text.is_empty() => {
                    "The agent will know that you heard nothing of its answer.".into()
                }
                Some(heard) => format!("The agent will know that you heard: “{}”", heard.text),
                None => String::new(),
            };
            ("You're talking", more)
        }
        Now::Thinking => ("Thinking", said()),
        Now::Speaking => ("Speaking", "Talk to interrupt.".into()),
        Now::OnlySpeaking if holds => ("Speaking", "Hold the button or F9 to interrupt, and talk.".into()),
        Now::OnlySpeaking => ("Speaking", "The square button stops it. Talking doesn't right now.".into()),
    };
    // It isn't with the agent yet, whatever else goes on.
    let waits = voice.messages.get(session).and_then(|sent| sent.waits(s.clock()));
    let more = waits.map_or(more, |words| format!("Not sent yet, it waits for your last message: “{words}”"));
    (says.to_owned(), more)
}

/// Moves in a way of its own for each thing that goes on. While nobody talks it is still. Green says that the microphone
/// is open.
fn face(look: &Look, now: Now, holds: bool, session: &str) -> El {
    let dot = |color| el().shrink_by(0.0).fill(color);
    let inside = match now {
        Now::Off | Now::Starting | Now::Paused => vec![dot(look.muted).size(10.0, 10.0).radius(5.0)],
        Now::Listening => vec![dot(if holds { look.muted } else { look.done }).size(10.0, 10.0).radius(5.0)],
        Now::Hearing => vec![dot(look.done).size(20.0, 20.0).radius(10.0).looping(motion::THINKS)],
        Now::Thinking => (0..3).map(|at| dot(look.text).size(5.0, 5.0).radius(2.5).looping(motion::runs(at))).collect(),
        Now::Speaking | Now::OnlySpeaking => [10.0, 20.0, 14.0]
            .into_iter()
            .zip(0..)
            .map(|(height, at)| dot(look.link).size(4.0, height).radius(2.0).looping(motion::runs(at)))
            .collect(),
    };
    row()
        // It goes on moving when it begins to be possible to interrupt.
        .key(format!("voice-face-{session}-{:?}", if now == Now::OnlySpeaking { Now::Speaking } else { now }))
        .size(size::PICTURE, size::PICTURE)
        .shrink_by(0.0)
        .items_center()
        .justify_center()
        .gap(3.0)
        .radius(size::PICTURE / 2.0)
        .fill(look.selected)
        .children(inside)
}
