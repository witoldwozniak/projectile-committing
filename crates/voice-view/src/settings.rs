//! Which voice speaks which language, how patient the app listens, and what has to be downloaded for it.

use look::{Look, Mark, corner, size, space, text};
use rune::{ClipboardContent, El, Tx, col, el, row};
use rune_theme_opencode::icons;
use voice_wire::{Ask, Choices, Files, LISTENING, Patience, Voice};

use crate::{Setup, VoiceHost, missing};

/// What the settings say, for a search from elsewhere.
pub fn words<H: VoiceHost>(s: &H) -> String {
    let voices = s.voice().setup.iter().flat_map(|setup| &setup.voices);
    let voices = voices.map(|voice| format!("{} {}", voice.name, name(&voice.language))).collect::<Vec<_>>().join(" ");
    format!("voices speech speak talk listen listening microphone dictate patience pause push to talk key {voices}")
}

/// The settings, for the settings page and above the bar.
pub fn settings<H: VoiceHost>(s: &H) -> El {
    let look = s.look();
    if let Some(missing) = &s.voice().missing {
        return missing::settings(s, missing);
    }
    let Some(setup) = &s.voice().setup else {
        let load = look::button(look, "voice-load", "Show the voices");
        return row().child(load.on_press(|s: &mut H, _: &mut Tx| {
            // Any question starts the program, and it says first of all what there is.
            if missing::is_there(s, None) {
                s.ask_voice(Ask::Quiet);
            }
        }));
    };
    let mut parts = Vec::new();
    if !setup.listening.installed {
        let about = "Hears when you talk and when you have finished. Everything stays on this computer.";
        let about = format!("{}. {about}", size_of(setup.listening.missing));
        let row = line(look, "Speech recognition", &about, download::<H>(s, LISTENING, &setup.listening));
        parts.push(section(look, "Needed first", vec![with_licenses(s, LISTENING, &setup.listening, row)]));
    }
    let mut languages: Vec<&str> = setup.voices.iter().map(|voice| voice.language.as_str()).collect();
    languages.sort_unstable();
    languages.dedup();
    for language in languages {
        let voices = setup.voices.iter().filter(|voice| voice.language == language);
        let rows = voices.map(|voice| with_licenses(s, &voice.id, &voice.files, entry(s, voice))).collect();
        parts.push(section(look, &format!("Voices for {}", name(language)), rows));
    }
    let paste = look::button(look, "voice-add", "Add a voice from the clipboard").on_press(|_: &mut H, tx: &mut Tx| {
        tx.read_clipboard(|s: &mut H, clipboard: &ClipboardContent, _: &mut Tx| add(s, clipboard));
    });
    parts.push(row().child(paste));
    parts.push(section(look, "Listening", listening(s, setup)));
    col().w_full().gap(space::L).children(parts)
}

fn section(look: &Look, title: &str, rows: Vec<El>) -> El {
    let title = rune::text(title.to_owned()).font(text::NAME).color(look.text);
    col().w_full().gap(space::XS).child(title).children(rows)
}

/// A name with something about it, and buttons at the end.
fn line(look: &Look, name: &str, about: &str, buttons: Vec<El>) -> El {
    let name = rune::text(name.to_owned()).font(text::BODY).color(look.text);
    let about = rune::text(about.to_owned()).font(text::SMALL).color(look.muted).wrap();
    let words = col().grow(1.0).min_w(0.0).child(name).child(about);
    row().w_full().min_h(size::TOUCH).items_center().gap(space::S).child(words).children(buttons)
}

/// The same with a few choices, of which one holds.
fn picks(look: &Look, name: &str, about: &str, choices: Vec<El>) -> El {
    line(look, name, about, vec![look::choices(look, &format!("voice {name}"), name).children(choices)])
}

fn entry<H: VoiceHost>(s: &H, voice: &Voice) -> El {
    let look = s.look();
    let mut buttons = Vec::new();
    if voice.keeps_up == Some(false) {
        buttons.push(look::mark(look, Mark::Failed, "Too slow on this computer"));
    }
    if voice.chosen {
        let (mark, says) =
            if voice.files.installed { (Mark::Done, "In use") } else { (Mark::Waits, "Start with this one") };
        buttons.push(look::mark(look, mark, says));
    }
    if voice.files.installed {
        let id = voice.id.clone();
        let sample = look::button(look, &format!("voice-sample-{id}"), "Hear it");
        buttons.push(sample.on_press(move |s: &mut H, _: &mut Tx| s.ask_voice(Ask::Sample { voice: id.clone() })));
        if !voice.chosen {
            let (id, language) = (voice.id.clone(), voice.language.clone());
            let take = look::button(look, &format!("voice-use-{id}"), "Use");
            buttons.push(take.on_press(move |s: &mut H, _: &mut Tx| {
                choose(s, |choices| {
                    choices.voices.insert(language.clone(), id.clone());
                });
            }));
        }
    } else {
        buttons.extend(download::<H>(s, &voice.id, &voice.files));
    }
    if voice.files.installed || voice.added {
        let id = voice.id.clone();
        let remove = look::icon_button(look, &format!("voice-remove-{id}"), "Delete its files", &icons::TRASH);
        buttons.push(remove.on_press(move |s: &mut H, _: &mut Tx| s.ask_voice(Ask::Remove { voice: id.clone() })));
    }
    let mut about = match (voice.measured, voice.files.installed) {
        // One that is too slow says so beside its name.
        (Some(_), _) if voice.keeps_up == Some(false) => "It can't speak without gaps here".to_owned(),
        (Some(_), _) => "Fast on this computer".to_owned(),
        (None, true) => "Hear it once to see how fast it is here".to_owned(),
        (None, false) => size_of(voice.files.missing),
    };
    if voice.graphics {
        about += ". Needs a graphics card";
    }
    line(look, &voice.name, &about, buttons)
}

/// The button that shows the licenses, or how far the download is.
fn download<H: VoiceHost>(s: &H, what: &str, files: &Files) -> Vec<El> {
    let (look, voice) = (s.look(), s.voice());
    if let Some((installing, done, total)) = &voice.installing
        && installing == what
    {
        let percent = done * 100 / (*total).max(1);
        let id = what.to_owned();
        let cancel = look::button(look, &format!("voice-cancel-{what}"), "Cancel");
        let cancel = cancel.on_press(move |s: &mut H, _: &mut Tx| s.ask_voice(Ask::Cancel { what: id.clone() }));
        return vec![look::mark(look, Mark::Works, &format!("Downloading, {percent} %")), cancel];
    }
    if files.installed || voice.agreeing.as_deref() == Some(what) {
        return Vec::new();
    }
    let id = what.to_owned();
    let get = look::button(look, &format!("voice-get-{what}"), "Download");
    vec![get.on_press(move |s: &mut H, _: &mut Tx| s.voice_mut().agreeing = Some(id.clone()))]
}

/// Below it the licenses, when its download was asked for. Nothing is downloaded before they were shown.
fn with_licenses<H: VoiceHost>(s: &H, what: &str, files: &Files, row_of_it: El) -> El {
    let look = s.look();
    if s.voice().agreeing.as_deref() != Some(what) {
        return row_of_it;
    }
    let licenses = files.licenses.iter().map(|license| {
        let link = license.url.clone();
        let words = rune::text(license.name.clone()).font(text::SMALL).color(look.link);
        let read = el().key(format!("voice-license-{what}-{}", license.of)).role("link").focusable(true);
        let read = read.label(format!("Read {}", license.name)).child(words).on_press(move |s: &mut H, tx: &mut Tx| {
            let session = s.voice().session.clone().unwrap_or_default();
            s.follow(&session, &link, None, false, tx);
        });
        let of = rune::text(license.of.clone()).font(text::SMALL).color(look.text);
        row().gap(space::S).child(of).child(read)
    });
    let names: Vec<String> = files.licenses.iter().map(|license| license.name.clone()).collect();
    let id = what.to_owned();
    let yes = look::button(look, &format!("voice-agree-{what}"), "Agree and download");
    let yes = look::main(look, yes).on_press(move |s: &mut H, _: &mut Tx| {
        s.voice_mut().agreeing = None;
        s.ask_voice(Ask::Install { what: id.clone(), licenses: names.clone() });
    });
    let no = look::button(look, &format!("voice-refuse-{what}"), "Not now").fill(look.selected);
    let no = no.on_press(|s: &mut H, _: &mut Tx| s.voice_mut().agreeing = None);
    let about = format!("{}, under these licenses:", size_of(files.missing));
    let mut card = col().w_full().padding(space::M).gap(space::S).radius(corner::ROW).fill(look.raised);
    card = card.child(rune::text(about).font(text::SMALL).color(look.muted)).children(licenses);
    if files.licenses.iter().any(|license| license.name.contains("-NC-")) {
        let warning = "It may not be used for work that earns money.";
        card = card.child(rune::text(warning).font(text::SMALL).color(look.waits));
    }
    col().w_full().child(row_of_it).child(card.child(row().gap(space::S).child(yes).child(no)))
}

fn listening<H: VoiceHost>(s: &H, setup: &Setup) -> Vec<El> {
    let look = s.look();
    let choices = &setup.choices;
    let pick = |key: &str, says: &str, chosen: bool, change: fn(&mut Choices)| {
        look::choice(look, key, says, chosen).on_press(move |s: &mut H, _: &mut Tx| choose(s, change))
    };
    let patience = [
        ("voice-quick", "Quick", Patience::Quick, (|choices| choices.patience = Patience::Quick) as fn(&mut Choices)),
        ("voice-normal", "Normal", Patience::Normal, |choices| choices.patience = Patience::Normal),
        ("voice-patient", "Patient", Patience::Patient, |choices| choices.patience = Patience::Patient),
    ];
    let patience =
        patience.map(|(key, says, one, change)| pick(key, says, choices.patience == one && !choices.hold, change));
    let language = choices.language.as_deref();
    vec![
        picks(look, "Patience", "How long you can pause before your message is sent", patience.into()),
        picks(
            look,
            "When you talk",
            "With a key, the microphone is open only while you hold it",
            vec![
                pick("voice-free", "Just talk", !choices.hold, |choices| choices.hold = false),
                pick("voice-hold", "Hold F9", choices.hold, |choices| choices.hold = true),
            ],
        ),
        picks(
            look,
            "You speak",
            "Naming the language helps with short sentences",
            vec![
                pick("voice-any", "Any", language.is_none(), |choices| choices.language = None),
                pick("voice-en", "English", language == Some("en"), |choices| choices.language = Some("en".into())),
                pick("voice-pl", "Polish", language == Some("pl"), |choices| choices.language = Some("pl".into())),
            ],
        ),
    ]
}

fn choose<H: VoiceHost>(s: &mut H, change: impl Fn(&mut Choices)) {
    let Some(mut choices) = s.voice().setup.as_ref().map(|setup| setup.choices.clone()) else { return };
    change(&mut choices);
    s.ask_voice(Ask::Choose { choices });
}

fn add<H: VoiceHost>(s: &mut H, clipboard: &ClipboardContent) {
    let text = clipboard.text();
    match serde_json::from_str(text) {
        Ok(voice) => s.ask_voice(Ask::Add { voice }),
        Err(why) => s.say(format!(
            "The clipboard has no description of a voice ({why}). crates/voice/README.md says how one looks."
        )),
    }
}

fn size_of(bytes: u64) -> String {
    match bytes {
        0..1_000_000_000 => format!("{} MB to download", bytes.div_ceil(1_000_000)),
        _ => format!("{:.1} GB to download", bytes as f64 / 1e9),
    }
}

fn name(language: &str) -> &str {
    match language {
        "en" => "English",
        "pl" => "Polish",
        other => other,
    }
}
