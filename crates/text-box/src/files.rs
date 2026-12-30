//! Files that go out with a message: picked, dropped or pasted. They are read beside the window and arrive in
//! [`take_in`].

use std::sync::{Arc, Mutex, PoisonError};

use rune::{ClipboardContent, FileHandle, Waker};
use types::Attachment;

use crate::draft::CHANGES;
use crate::written::Attached;
use crate::{TextBoxHost, is_there};

/// What the server takes in one file.
const MOST: u64 = 20 << 20;

type Read = (String, Result<Attached, String>);

/// The files that are being read.
#[derive(Default)]
pub struct Reading {
    read: Arc<Mutex<Vec<Read>>>,
    /// The sessions they are for, one entry for each.
    going: Vec<String>,
    /// Conversations that were deleted, and those that stand in for them.
    moved: Vec<(String, String)>,
}

impl Reading {
    /// How many are still being read for `session`.
    pub fn of(&self, session: &str) -> usize {
        self.going.iter().filter(|going| *going == session).count()
    }
}

impl Reading {
    /// A file that is read for `session` and never arrives.
    #[cfg(test)]
    pub(crate) fn stuck(session: &str) -> Reading {
        Reading { going: vec![session.to_owned()], ..Reading::default() }
    }

    /// A file that was read for `session`, and is taken in with the next frame.
    #[cfg(test)]
    pub(crate) fn arrives(&mut self, session: &str, file: Attached) {
        self.going.push(session.to_owned());
        self.ends(session, file);
    }

    /// The same for one that began before.
    #[cfg(test)]
    pub(crate) fn ends(&self, session: &str, file: Attached) {
        self.read.lock().unwrap().push((session.to_owned(), Ok(file)));
    }

    #[cfg(test)]
    pub(crate) fn arriving(&self) -> Vec<String> {
        self.read.lock().unwrap().iter().filter_map(|(_, file)| Some(file.as_ref().ok()?.name.clone())).collect()
    }

    /// What is read for `gone` goes to `session`.
    pub(crate) fn move_to(&mut self, gone: &str, session: &str) {
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let read = read.iter_mut().map(|(session, _)| session);
        // Those that are still being read say the old name, and `take_in` looks it up.
        read.chain(&mut self.going).filter(|going| *going == gone).for_each(|going| session.clone_into(going));
        self.moved.push((gone.to_owned(), session.to_owned()));
    }
}

/// Reads `files` for the text box of `session`.
/// The dialog to pick them can be open for long: when `session` is deleted meanwhile, they go to the conversation in its
/// place, or `take_in` says that they went nowhere.
pub fn attach<H: TextBoxHost>(s: &mut H, session: &str, files: Vec<FileHandle>) {
    for file in files {
        if let Some(why) = refuses(s, session, file.name(), file.size()) {
            s.say(why);
            continue;
        }
        let (read, wake) = (s.text_box().reading.read.clone(), s.waker());
        s.text_box_mut().reading.going.push(session.to_owned());
        start(file, session.to_owned(), read, wake);
    }
}

fn refuses<H: TextBoxHost>(s: &H, session: &str, name: &str, size: Option<u64>) -> Option<String> {
    if s.text_box().draft(session).is_some_and(|draft| draft.changing().is_some()) {
        return Some(format!("{name} can't be added to a queued message. {CHANGES}"));
    }
    size.filter(|size| *size > MOST)
        .map(|_| format!("{name} is larger than 20 MB, which is the most a message can hold."))
}

#[cfg(not(target_arch = "wasm32"))]
fn start(file: FileHandle, session: String, read: Arc<Mutex<Vec<Read>>>, wake: Waker) {
    let work = move || finish(&file, file.read_bytes(), session, &read, &wake);
    rune_core::task::spawn("attachment", work).expect("the system has a thread left");
}

#[cfg(target_arch = "wasm32")]
fn start(file: FileHandle, session: String, read: Arc<Mutex<Vec<Read>>>, wake: Waker) {
    let work = async move { finish(&file, file.read().await, session, &read, &wake) };
    rune_core::web_promise::spawn_boxed(Box::pin(work));
}

fn finish(file: &FileHandle, bytes: std::io::Result<Vec<u8>>, session: String, read: &Mutex<Vec<Read>>, wake: &Waker) {
    let name = file.name().to_owned();
    let done = match bytes {
        Ok(bytes) if bytes.len() as u64 > MOST => Err(format!("{name} is larger than 20 MB.")),
        Ok(bytes) => {
            let mime = file.mime().map_or_else(|| mime(&name, &bytes).to_owned(), str::to_owned);
            let path = file.path().and_then(|path| path.to_str()).map(str::to_owned);
            Ok(Attached { file: attachment(name, mime, &bytes), path })
        }
        Err(problem) => Err(format!("{name} can't be read: {problem}")),
    };
    read.lock().unwrap_or_else(PoisonError::into_inner).push((session, done));
    wake();
}

/// Puts what was read into the text boxes. Returns whether there was anything.
pub fn take_in<H: TextBoxHost>(s: &mut H) -> bool {
    let reading = &mut s.text_box_mut().reading;
    let read = std::mem::take(&mut *reading.read.lock().unwrap_or_else(PoisonError::into_inner));
    let any = !read.is_empty();
    for (mut session, file) in read {
        while let Some((_, to)) = s.text_box().reading.moved.iter().find(|(gone, _)| *gone == session) {
            session.clone_from(to);
        }
        let going = &mut s.text_box_mut().reading.going;
        let at = going.iter().position(|going| *going == session).expect("it was noted when it started");
        going.remove(at);
        match file {
            Ok(file) => match s.text_box_mut().draft_mut(&session) {
                Some(draft) => draft.attach(file),
                None => s.say(format!("{} wasn't added, because its conversation was deleted.", file.name)),
            },
            Err(why) => s.say(why),
        }
    }
    any
}

/// Takes the files or the picture out of what was pasted. Returns whether there were any: otherwise it's text.
pub fn paste<H: TextBoxHost>(s: &mut H, session: &str, pasted: &ClipboardContent) -> bool {
    if !is_there(s, session) {
        return false;
    }
    if !pasted.files().is_empty() {
        attach(s, session, pasted.files().iter().map(FileHandle::from_path).collect());
        return true;
    }
    // A word processor puts a picture of the text beside it.
    let Some(picture) = pasted.image().filter(|_| pasted.text().is_empty()) else { return false };
    if let Some(why) = refuses(s, session, "The picture", Some(picture.png().len() as u64)) {
        s.say(why);
        return true;
    }
    let draft = s.text_box_mut().draft_mut(session).expect("the text box it was pasted into");
    let taken = |name: &String| draft.files.iter().any(|file| file.name == *name);
    let name = (1..).map(|n| format!("pasted-{n}.png")).find(|name| !taken(name)).expect("numbers don't run out");
    draft.attach(attachment(name, "image/png".into(), picture.png()).into());
    true
}

/// Names a picture among those that are read small: another one can have the same name later.
pub(crate) fn picture_name(file: &Attachment) -> String {
    let data = file.data.as_deref().unwrap_or_default();
    // A picture ends with a sum of its content, or close to it.
    let end = data.get(data.len().saturating_sub(64)..).unwrap_or_default();
    format!("{} {} {end}", file.name, data.len())
}

/// Reads the pictures among the files, small. Returns whether one is here that wasn't.
pub(crate) fn need_pictures<H: TextBoxHost>(s: &mut H) -> bool {
    let mut small = std::mem::take(&mut s.text_box_mut().small);
    let files = s.text_box().drafts.values().flat_map(|draft| &draft.files).filter(|file| file.is_picture());
    let files: Vec<(String, &Attachment)> = files.map(|file| (picture_name(file), &file.file)).collect();
    let names: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    let content = |name: &str| files.iter().find(|(other, _)| other == name)?.1.bytes();
    let arrived = small.need(&names, || s.waker(), content);
    s.text_box_mut().small = small;
    arrived
}

fn attachment(name: String, mime: String, bytes: &[u8]) -> Attachment {
    Attachment { name, mime, data: Some(base64(bytes)) }
}

fn mime(name: &str, bytes: &[u8]) -> &'static str {
    let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase()).unwrap_or_default();
    match ending.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        _ if std::str::from_utf8(bytes).is_ok() && !bytes.contains(&0) => "text/plain",
        _ => "application/octet-stream",
    }
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let whole = three.iter().fold(0_u32, |whole, byte| whole << 8 | u32::from(*byte)) << (8 * (3 - three.len()));
        for at in 0..4 {
            let letter = LETTERS[(whole >> (18 - 6 * at)) as usize & 63];
            text.push(if at <= three.len() { char::from(letter) } else { '=' });
        }
    }
    text
}

/// How large a file is, from its base64.
pub fn size(file: &Attachment) -> String {
    let data = file.data.as_deref().unwrap_or_default();
    let bytes = data.trim_end_matches('=').len() * 3 / 4;
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The examples of RFC 4648.
    #[test]
    fn base64_is_the_usual_one() {
        let all =
            [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("foobar", "Zm9vYmFy")];
        for (bytes, wanted) in all {
            assert_eq!(base64(bytes.as_bytes()), wanted);
        }
        assert_eq!(base64(&[0xff, 0xfe, 0xfd]), "//79");
    }

    #[test]
    fn the_size_of_a_file_is_that_of_its_content() {
        for (bytes, wanted) in [(0, "0 B"), (1, "1 B"), (1023, "1023 B"), (2048, "2 KB"), (3 << 20, "3.0 MB")] {
            assert_eq!(size(&attachment("a".into(), String::new(), &vec![1; bytes])), wanted);
        }
    }

    #[test]
    fn the_kind_of_a_file_comes_from_its_name_or_its_content() {
        assert_eq!(mime("Lamp.PNG", &[0]), "image/png");
        assert_eq!(mime("notes.md", "światło".as_bytes()), "text/plain");
        assert_eq!(mime("lamp", &[0, 159]), "application/octet-stream");
    }
}
