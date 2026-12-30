//! Dictation. [Hex](https://anoma.ly/hex/) listens and turns speech into words, on the user's computer. Only this file
//! knows it: the text box knows [`Ears`], and tests give it their own.

use std::any::Any;
use std::sync::Arc;

use rune::Waker;

use crate::{TextBoxHost, is_there, keyboard};

/// Whatever turns speech into words.
pub trait Ears {
    /// Starts to listen, once `first` is through. `wake` is called from any thread when [`Self::heard`] has something.
    fn listen(&mut self, first: Option<First>, wake: Waker);
    /// Stops listening. The rest of the words comes as [`Heard::All`].
    fn finish(&mut self);
    /// Stops listening and forgets what was said.
    fn discard(&mut self);
    /// What came since the last call, in order.
    fn heard(&mut self) -> Vec<Heard>;
}

/// What has to be done before the microphone is opened, and can take a while. So it runs beside the window. What it returns
/// is held until nobody listens any more, and an error is why nobody may.
pub type First = Arc<dyn Fn() -> Result<Box<dyn Any>, String> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// It listens now.
    Ready,
    /// All words so far. The last ones may still change.
    SoFar(String),
    /// All words, for good.
    All(String),
    /// It doesn't listen, or not any more, and why.
    Failed(String),
}

/// A dictation into one text box.
pub(crate) struct Listening {
    pub session: String,
    /// Where the words go, in bytes, and those that are there now.
    at: usize,
    words: String,
    pub ready: bool,
    /// The user stopped it, and the last words are on their way.
    pub ending: bool,
}

/// Starts to listen for the text box of `session`, or stops when it does already.
pub fn toggle<H: TextBoxHost>(s: &mut H, session: &str) {
    if !is_there(s, session) {
        return;
    }
    let state = s.text_box_mut();
    state.deaf = None;
    if let Some(listening) = &mut state.listening {
        if !std::mem::replace(&mut listening.ending, true) {
            state.ears.finish();
        }
        return;
    }
    if let Some(why) = s.no_dictation() {
        s.text_box_mut().deaf = Some((session.to_owned(), why));
        return;
    }
    let state = s.text_box_mut();
    let draft = state.draft_mut(session).expect("an open session has a text box");
    draft.listens = true;
    let at = draft.edit.range().1;
    let (session, words) = (session.to_owned(), String::new());
    state.listening = Some(Listening { session, at, words, ready: false, ending: false });
    let (first, wake) = (s.before_dictation(), s.waker());
    s.text_box_mut().ears.listen(first, wake);
}

/// Stops listening for the text box of `session`, which isn't drawn any more. What was said stays in it.
pub fn finish<H: TextBoxHost>(s: &mut H, session: &str) {
    if s.text_box().listening.as_ref().is_some_and(|listening| listening.session == session) {
        toggle(s, session);
    }
}

/// Stops listening, and takes the words back out.
pub fn discard<H: TextBoxHost>(s: &mut H) {
    let state = s.text_box_mut();
    write(state, "");
    end(state);
    state.ears.discard();
}

/// Stops listening at once, because something else needs the microphone. The words that came so far stay.
pub fn leave<H: TextBoxHost>(s: &mut H) {
    let state = s.text_box_mut();
    end(state);
    state.ears.discard();
}

/// Nothing has to say any more why nobody listens for the text box of `session`.
pub(crate) fn forget_failure<H: TextBoxHost>(s: &mut H, session: &str) {
    s.text_box_mut().deaf.take_if(|(deaf, _)| deaf == session);
}

/// Whether the user dictates, into whichever text box.
pub fn goes_on<H: TextBoxHost>(s: &H) -> bool {
    s.text_box().listening.is_some()
}

/// Writes down what was heard. Returns whether there was anything.
pub fn take_in<H: TextBoxHost>(s: &mut H) -> bool {
    let state = s.text_box_mut();
    let heard = state.ears.heard();
    let any = !heard.is_empty();
    for heard in heard {
        // What still comes after it was thrown away isn't wanted.
        let Some(listening) = &mut state.listening else { break };
        match heard {
            Heard::Ready => listening.ready = true,
            Heard::SoFar(words) => write(state, &words),
            Heard::All(words) => {
                write(state, &words);
                end(state);
            }
            Heard::Failed(why) => {
                // The words that came before stay.
                state.deaf = Some((listening.session.clone(), why));
                end(state);
            }
        }
    }
    any
}

fn end(state: &mut crate::State) {
    let Some(listening) = state.listening.take() else { return };
    state.drafts.get_mut(&listening.session).into_iter().for_each(|draft| draft.listens = false);
}

/// Puts `words` where the last ones are.
fn write(state: &mut crate::State, words: &str) {
    let Some(listening) = &mut state.listening else { return };
    // The conversation may be gone.
    let Some(draft) = state.drafts.get_mut(&listening.session) else { return };
    // Something may have come before them since, such as a message that wasn't sent.
    let text = &draft.edit.text;
    let there = |at: usize| text.get(at..).is_some_and(|rest| rest.starts_with(&listening.words));
    let at = if there(listening.at) { Some(listening.at) } else { text.rfind(&listening.words) };
    let (at, end) = at.map_or((text.len(), text.len()), |at| (at, at + listening.words.len()));
    let apart = !words.is_empty() && text[..at].ends_with(|c: char| !c.is_whitespace());
    let before_word = !words.is_empty() && text[end..].starts_with(char::is_alphanumeric);
    let space = |there: bool| if there { " " } else { "" };
    let words = format!("{}{}{}", space(apart), words.trim(), space(before_word));
    draft.edit.set_selection(at, end);
    draft.edit.insert(&words);
    draft.typed();
    (listening.at, listening.words) = (at, words);
}

/// The conversation `gone` was deleted, and `session` stands in for it. Without one, nobody listens any more.
pub(crate) fn move_to<H: TextBoxHost>(s: &mut H, gone: &str, session: Option<&str>) {
    let state = s.text_box_mut();
    let Some(listening) = state.listening.as_mut().filter(|listening| listening.session == gone) else { return };
    match session {
        Some(session) => {
            session.clone_into(&mut listening.session);
            state.drafts.get_mut(session).into_iter().for_each(|draft| draft.listens = true);
        }
        None => discard(s),
    }
}

/// What to say under the text box of `session` about the microphone, and whether it's a problem.
pub(crate) fn words<H: TextBoxHost>(s: &H, session: &str) -> Option<(String, bool)> {
    let state = s.text_box();
    if let Some(listening) = state.listening.as_ref().filter(|listening| listening.session == session) {
        let words = match (listening.ending, listening.ready) {
            (true, _) => "Writing down the last words…".to_owned(),
            (_, true) if crate::for_touch(s.look()) => "Listening. Discard throws it away.".to_owned(),
            (_, true) => format!("Listening. {} stops, Escape throws it away.", keyboard::DICTATE.shown()),
            _ => "Starting the microphone…".to_owned(),
        };
        return Some((words, false));
    }
    state.deaf.as_ref().filter(|(deaf, _)| deaf == session).map(|(_, why)| (why.clone(), true))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn ears() -> Box<dyn Ears> {
    Box::new(Nobody::default())
}

/// A browser can't reach Hex.
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
struct Nobody(bool);

#[cfg(target_arch = "wasm32")]
impl Ears for Nobody {
    fn listen(&mut self, _: Option<First>, wake: Waker) {
        self.0 = true;
        wake();
    }
    fn finish(&mut self) {}
    fn discard(&mut self) {
        self.0 = false;
    }
    fn heard(&mut self) -> Vec<Heard> {
        let why = "Dictation needs Hex, which only the app on the computer can reach.";
        if std::mem::take(&mut self.0) { vec![Heard::Failed(why.into())] } else { Vec::new() }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn ears() -> Box<dyn Ears> {
    Box::new(hex::Hex::default())
}

#[cfg(not(target_arch = "wasm32"))]
mod hex {
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{self, Receiver, Sender};

    use hex_client::Cmd;

    use super::{Ears, First, Heard, Waker};

    /// One dictation at a time, each on a thread of its own.
    #[derive(Default)]
    pub struct Hex {
        going: Option<(Sender<Cmd>, Receiver<Heard>)>,
    }

    /// Hex's own folder on Linux, unless `HEX_APPLICATION_SUPPORT_DIR` names another. It writes there how to reach it.
    fn folder() -> Option<PathBuf> {
        let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let data = set("XDG_DATA_HOME").or_else(|| set("HOME").map(|home| home.join(".local/share")));
        set("HEX_APPLICATION_SUPPORT_DIR").or_else(|| data.map(|data| data.join("hex")))
    }

    impl Ears for Hex {
        fn listen(&mut self, first: Option<First>, wake: Waker) {
            let (heard, hears) = mpsc::channel();
            let (tells, told) = mpsc::channel();
            self.going = Some((tells, hears));
            let Some(folder) = folder() else {
                heard.send(Heard::Failed("HOME isn't set, so Hex can't be found.".into())).expect("it is held above");
                return wake();
            };
            let file = hex_client::discovery(&folder);
            let work = move || dictate(first, &file, &folder, &told, &heard, &wake);
            std::thread::Builder::new().name("dictation".into()).spawn(work).expect("the system has a thread left");
        }

        fn finish(&mut self) {
            // It may have ended by itself, which `heard` says.
            self.going.iter().for_each(|(tells, _)| _ = tells.send(Cmd::Stop));
        }

        fn discard(&mut self) {
            // Without anybody who listens to it, it throws the recording away.
            self.going = None;
        }

        fn heard(&mut self) -> Vec<Heard> {
            self.going.iter().flat_map(|(_, hears)| hears.try_iter()).collect()
        }
    }

    pub(super) fn dictate(
        first: Option<First>,
        file: &Path,
        folder: &Path,
        told: &Receiver<Cmd>,
        heard: &Sender<Heard>,
        wake: &Waker,
    ) {
        // Held to the end of this function, when nothing is recorded any more.
        let _held = match first.map(|first| first()).transpose() {
            Ok(held) => held,
            Err(why) => {
                // Nobody hears it after `discard`.
                _ = heard.send(Heard::Failed(why));
                return wake();
            }
        };
        hex_client::dictate(file, folder, "Projectile Committing", told, &mut |said| {
            // Nobody hears it after `discard`.
            _ = heard.send(match said {
                hex_client::Heard::Ready => Heard::Ready,
                hex_client::Heard::Partial { stable, tentative } => Heard::SoFar(stable + &tentative),
                hex_client::Heard::Words(words) => Heard::All(words),
                hex_client::Heard::Failed(problem) => Heard::Failed(in_words(&problem.says)),
            });
            wake();
        });
    }

    /// What `says`, the words of Hex's client, means for the user. What isn't known here stays as it is.
    fn in_words(says: &str) -> String {
        match says {
            hex_client::NOT_RUNNING => "Hex isn't running. Start it to dictate.".into(),
            // Hex says the same when there is no microphone, when it can't open it, and when nothing comes from it.
            "Hex couldn't start: microphone-lost" => {
                "Hex got no sound from a microphone. Check that one is plugged in and that no \
                 other program is using it, then try again."
                    .into()
            }
            says => format!("{says}."),
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::sync::mpsc;

    use super::*;

    /// Answers one request as Hex does. It refuses to start with the code `refuses`.
    fn answer(mut stream: TcpStream, refuses: Option<&str>) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let line = line.trim().to_ascii_lowercase();
            if let Some(found) = line.strip_prefix("content-length:") {
                length = found.trim().parse().unwrap();
            }
            if line.is_empty() {
                break;
            }
        }
        reader.read_exact(&mut vec![0; length]).unwrap();
        let what = first.split(' ').nth(1).unwrap();
        let refused = refuses.filter(|_| what == "/dictations").map(|code| format!(r#"{{"code":"{code}"}}"#));
        let status = if refused.is_some() { "409 Conflict" } else { "200 OK" };
        let body = match what {
            "/dictations" => refused.as_deref().unwrap_or(r#"{"id":7,"ownerToken":"mine"}"#),
            "/dictations/7/partials" => "data: {\"stable\":\"Light the\",\"tentative\":\" lamb\"}\n\n",
            "/dictations/7/finish" => r#"{"transcript":"Light the lamp."}"#,
            _ => "{}",
        };
        let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        stream.write_all((head + body).as_bytes()).unwrap();
    }

    /// Starts something that answers as Hex does, and returns its folder and the file that says how to reach it.
    fn stand_in(name: &str, refuses: Option<&'static str>) -> (PathBuf, PathBuf) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let folder = std::env::temp_dir().join(format!("text-box-hex-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("local-api.json");
        let port = listener.local_addr().unwrap().port();
        std::fs::write(&file, format!(r#"{{"port":{port},"token":"secret"}}"#)).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                std::thread::spawn(move || answer(stream.unwrap(), refuses));
            }
        });
        (folder, file)
    }

    /// What is held while something is recorded. It says when it is let go of.
    struct Held(mpsc::Sender<()>);

    impl Drop for Held {
        fn drop(&mut self) {
            self.0.send(()).unwrap();
        }
    }

    #[test]
    fn hexs_words_arrive_as_they_are_spoken() {
        let (folder, file) = stand_in("speaks", None);
        let (tells, told) = mpsc::channel();
        let (heard, hears) = mpsc::channel();
        let at = folder.clone();
        let wake: Waker = std::sync::Arc::new(|| {});
        let (ends, ended) = mpsc::channel();
        let first: First = Arc::new(move || Ok(Box::new(Held(ends.clone()))));
        let work = std::thread::spawn(move || hex::dictate(Some(first), &file, &at, &told, &heard, &wake));
        let next = || hears.recv_timeout(std::time::Duration::from_secs(10)).expect("Hex says something");
        assert_eq!(next(), Heard::Ready);
        assert_eq!(next(), Heard::SoFar("Light the lamb".into()));
        assert!(ended.try_recv().is_err(), "it is held while something is recorded");
        tells.send(hex_client::Cmd::Stop).unwrap();
        assert_eq!(next(), Heard::All("Light the lamp.".into()));
        work.join().unwrap();
        ended.try_recv().expect("nothing is recorded any more");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_hex_refuses_with_is_said_in_plain_words_or_as_it_is() {
        let no_sound = "Hex got no sound from a microphone. Check that one is plugged in and that no other program is \
                        using it, then try again.";
        let codes = [("microphone-lost", no_sound), ("lamp-is-out", "Hex couldn't start: lamp-is-out.")];
        for (code, says) in codes {
            let (folder, file) = stand_in(code, Some(code));
            let (_tells, told) = mpsc::channel();
            let (heard, hears) = mpsc::channel();
            let wake: Waker = Arc::new(|| {});
            hex::dictate(None, &file, &folder, &told, &heard, &wake);
            assert_eq!(hears.try_iter().collect::<Vec<_>>(), [Heard::Failed(says.into())]);
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn without_hex_it_says_so() {
        let folder = std::env::temp_dir().join("there is no hex here");
        let (_tells, told) = mpsc::channel();
        let (heard, hears) = mpsc::channel();
        let wake: Waker = std::sync::Arc::new(|| {});
        hex::dictate(None, &folder.join("local-api.json"), &folder, &told, &heard, &wake);
        assert_eq!(hears.recv().unwrap(), Heard::Failed("Hex isn't running. Start it to dictate.".into()));
    }

    #[test]
    fn nothing_is_recorded_when_somebody_else_keeps_the_microphone() {
        let folder = std::env::temp_dir().join("there is no hex here");
        let (_tells, told) = mpsc::channel();
        let (heard, hears) = mpsc::channel();
        let wake: Waker = Arc::new(|| {});
        let first: First = Arc::new(|| Err("Voice is on elsewhere.".into()));
        hex::dictate(Some(first), &folder.join("local-api.json"), &folder, &told, &heard, &wake);
        // Hex wasn't even looked for.
        assert_eq!(hears.try_iter().collect::<Vec<_>>(), [Heard::Failed("Voice is on elsewhere.".into())]);
    }
}
