//! Files that go out with a message: picked, dropped or pasted. They are read beside the window and arrive in
//! [`take_in`].

use std::sync::{Arc, Mutex, PoisonError};

use rune::{ClipboardContent, FileHandle, Tx, Waker};
use types::Attachment;

use crate::draft::CHANGES;
use crate::written::Attached;
use crate::{TextBoxHost, is_there};

/// What the server takes in one file.
const MOST: u64 = 20 << 20;

/// How long a file is waited for, in seconds. One on a drive that went away would be waited for forever.
const LONGEST: f64 = 30.0;
/// How many of the files that weren't added are named with their reasons.
const NAMED: usize = 5;

/// A file that was read: which of the ones that were added together, and which of those.
type Read = (u64, usize, Result<Attached, String>);

/// The files that are being read.
#[derive(Default)]
pub struct Reading {
    read: Arc<Mutex<Vec<Read>>>,
    together: Vec<Together>,
    /// The number of the next ones that are added together.
    next: u64,
}

/// Files that were added together. They get into the message in the order in which they were given.
struct Together {
    number: u64,
    session: String,
    /// When reading began. `None`: nobody has looked at the clock yet.
    since: Option<f64>,
    names: Vec<String>,
    read: Vec<Option<Result<Attached, String>>>,
}

impl Together {
    /// How many are still being read.
    fn left(&self) -> usize {
        self.read.iter().filter(|file| file.is_none()).count()
    }
}

impl Reading {
    /// How many are still being read for `session`.
    pub fn of(&self, session: &str) -> usize {
        self.together.iter().filter(|together| together.session == session).map(|together| together.names.len()).sum()
    }

    /// Notes files with these names for `session`. Returns their number.
    fn begins(&mut self, session: &str, names: Vec<String>) -> u64 {
        let number = self.next;
        self.next += 1;
        let read = names.iter().map(|_| None).collect();
        self.together.push(Together { number, session: session.to_owned(), since: None, names, read });
        number
    }
}

#[cfg(test)]
impl Reading {
    /// A file that is read for `session` and never arrives.
    pub(crate) fn stuck(session: &str) -> Reading {
        let mut reading = Reading::default();
        reading.begins(session, vec!["stuck".into()]);
        reading
    }

    /// A file that was read for `session`, and is taken in with the next frame.
    pub(crate) fn arrives(&mut self, session: &str, file: Attached) {
        self.begins(session, vec![file.name.clone()]);
        self.ends(file);
    }

    /// The same for the last one that began before.
    pub(crate) fn ends(&self, file: Attached) {
        self.read.lock().unwrap().push((self.next - 1, 0, Ok(file)));
    }

    pub(crate) fn arriving(&self) -> Vec<String> {
        self.read.lock().unwrap().iter().filter_map(|(_, _, file)| Some(file.as_ref().ok()?.name.clone())).collect()
    }
}

impl Reading {
    /// What is read for `gone` goes to `session`.
    pub(crate) fn move_to(&mut self, gone: &str, session: &str) {
        let together = self.together.iter_mut().filter(|together| together.session == gone);
        together.for_each(|together| session.clone_into(&mut together.session));
    }
}

/// Reads `files` for the text box of `session`.
/// The dialog to pick them can be open for long: when `session` is deleted meanwhile, they go to the conversation in its
/// place, or `take_in` says that they went nowhere.
pub fn attach<H: TextBoxHost>(s: &mut H, session: &str, files: Vec<FileHandle>) {
    if files.is_empty() {
        return;
    }
    let names: Vec<String> = files.iter().map(|file| file.name().to_owned()).collect();
    if is_changing(s, session) {
        return s.say(not_to_a_change(&names.join(", ")));
    }
    let number = s.text_box_mut().reading.begins(session, names);
    for (at, file) in files.into_iter().enumerate() {
        let (read, wake) = (s.text_box().reading.read.clone(), s.waker());
        start(file, (number, at), read, wake);
    }
}

/// Gives up all that is being read for `session`. What still comes of it is dropped.
pub(crate) fn stop_reading<H: TextBoxHost>(s: &mut H, session: &str) {
    s.text_box_mut().reading.together.retain(|together| together.session != session);
}

fn is_changing<H: TextBoxHost>(s: &H, session: &str) -> bool {
    s.text_box().draft(session).is_some_and(|draft| draft.changing().is_some())
}

fn not_to_a_change(names: &str) -> String {
    format!("{names} can't be added to a queued message. {CHANGES}")
}

fn too_large(name: &str) -> String {
    format!("{name} is larger than 20 MB, which is the most a message can hold.")
}

#[cfg(not(target_arch = "wasm32"))]
fn start(file: FileHandle, place: (u64, usize), read: Arc<Mutex<Vec<Read>>>, wake: Waker) {
    let work = move || {
        let bytes = whole(&file);
        finish(&file, bytes, place, &read, &wake);
    };
    rune_core::task::spawn("attachment", work).expect("the system has a thread left");
}

/// All of an ordinary file. A pipe or a device would never end, or never begin.
#[cfg(not(target_arch = "wasm32"))]
fn whole(file: &FileHandle) -> Result<Vec<u8>, String> {
    use std::io::Read;

    let name = file.name();
    let problem = |problem: std::io::Error| format!("{name} can't be read: {problem}.");
    if let Some(path) = file.path() {
        let about = std::fs::metadata(path).map_err(problem)?;
        if about.is_dir() {
            return Err(format!("{name} is a folder, and only files can be added."));
        }
        if !about.is_file() {
            return Err(format!("{name} is not an ordinary file, so it can't be added."));
        }
    }
    if file.size().is_some_and(|size| size > MOST) {
        return Err(too_large(name));
    }
    let mut bytes = Vec::new();
    // It can grow while it is read.
    file.reader().and_then(|file| file.take(MOST + 1).read_to_end(&mut bytes)).map_err(problem)?;
    if bytes.len() as u64 > MOST { Err(too_large(name)) } else { Ok(bytes) }
}

#[cfg(target_arch = "wasm32")]
fn start(file: FileHandle, place: (u64, usize), read: Arc<Mutex<Vec<Read>>>, wake: Waker) {
    let work = async move {
        let bytes = if file.size().is_some_and(|size| size > MOST) {
            Err(too_large(file.name()))
        } else {
            file.read().await.map_err(|problem| format!("{} can't be read: {problem}.", file.name()))
        };
        finish(&file, bytes, place, &read, &wake);
    };
    rune_core::web_promise::spawn_boxed(Box::pin(work));
}

fn finish(
    file: &FileHandle,
    bytes: Result<Vec<u8>, String>,
    (number, at): (u64, usize),
    read: &Mutex<Vec<Read>>,
    wake: &Waker,
) {
    let name = file.name().to_owned();
    let done = bytes.map(|bytes| {
        let mime = file.mime().map_or_else(|| mime(&name, &bytes).to_owned(), str::to_owned);
        let path = file.path().and_then(|path| path.to_str()).map(str::to_owned);
        Attached { path, ..attachment(name, mime, &bytes).into() }
    });
    read.lock().unwrap_or_else(PoisonError::into_inner).push((number, at, done));
    wake();
}

/// Puts what was read into the text boxes. Returns whether there was anything.
pub fn take_in<H: TextBoxHost>(s: &mut H, tx: &mut Tx) -> bool {
    let now = s.clock();
    let reading = &mut s.text_box_mut().reading;
    let read = std::mem::take(&mut *reading.read.lock().unwrap_or_else(PoisonError::into_inner));
    let mut any = !read.is_empty();
    for (number, at, file) in read {
        // Those that were given up aren't there any more.
        if let Some(together) = reading.together.iter_mut().find(|together| together.number == number) {
            together.read[at] = Some(file);
        }
    }
    for together in &mut reading.together {
        let until = *together.since.get_or_insert(now) + LONGEST;
        if together.left() == 0 {
            continue;
        }
        if now < until {
            tx.wake_after(std::time::Duration::from_secs_f64(until - now));
            continue;
        }
        any = true;
        let Together { names, read, .. } = together;
        for (name, file) in names.iter().zip(read).filter(|(_, file)| file.is_none()) {
            *file = Some(Err(format!("{name} took too long to read, so it was left out.")));
        }
    }
    let done: Vec<Together> = reading.together.extract_if(.., |together| together.left() == 0).collect();
    let mut problems = Vec::new();
    for Together { session, names, read, .. } in done {
        let read = read.into_iter().map(|file| file.expect("none is left"));
        match s.text_box_mut().draft_mut(&session) {
            Some(draft) => read.for_each(|file| match file {
                Ok(file) => draft.attach(file),
                Err(why) => problems.push(why),
            }),
            None => {
                let was = if names.len() == 1 { "wasn't" } else { "weren't" };
                problems.push(format!("{} {was} added, because the conversation was deleted.", names.join(", ")));
            }
        }
    }
    if !problems.is_empty() {
        let more = problems.len().saturating_sub(NAMED);
        problems.truncate(NAMED);
        let were = if more == 1 { "wasn't" } else { "weren't" };
        problems.extend((more > 0).then(|| format!("And {more} more {were} added.")));
        s.say(problems.join(" "));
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
    if !pasted.text().is_empty() {
        return false;
    }
    let Some(picture) = pasted.image() else {
        // Rune leaves out one with more than 64 megapixels or 32 MB, and only says what the clipboard offers.
        let offers = |kind: &str| pasted.offered_types().iter().any(|offered| offered.starts_with(kind));
        if offers("image/png") {
            s.say("This picture is too large to paste. Save it as a file and add that.".into());
        } else if offers("image/") {
            s.say("This kind of picture can't be pasted. Save it as a file and add that.".into());
        }
        return offers("image/");
    };
    if is_changing(s, session) {
        s.say(not_to_a_change("The picture"));
        return true;
    }
    if picture.png().len() as u64 > MOST {
        s.say(too_large("The picture"));
        return true;
    }
    let draft = s.text_box_mut().draft_mut(session).expect("the text box it was pasted into");
    let taken = |name: &String| draft.files.iter().any(|file| file.name == *name);
    let name = (1..).map(|n| format!("pasted-{n}.png")).find(|name| !taken(name)).expect("numbers don't run out");
    draft.attach(attachment(name, "image/png".into(), picture.png()).into());
    true
}

/// The files that go out with the message in the text box of `session`, as [`TextBoxHost::show_large`] counts them.
pub fn drafted<'a, H: TextBoxHost>(s: &'a H, session: &str) -> Vec<&'a Attachment> {
    s.text_box().draft(session).into_iter().flat_map(|draft| &draft.files).map(|file| &file.file).collect()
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

/// How large a file is, or that nobody knows.
pub(crate) fn about(file: &Attached) -> String {
    if file.is_unread() { "can't be read now".to_owned() } else { size(file) }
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
