//! Files that came with a message, such as pictures: attached by the user, or made by a tool. Their content is in the
//! message, so it needs no file and no plugin. Those that the user attached to a message and hasn't sent yet are here too,
//! only in the dialog.

use std::collections::{HashMap, HashSet};

use look::{Look, unseen};
use std::sync::Arc;

use rune::{El, Image, ImageCache, SurfaceFit, TextEdit, Tx, col, el, row};
use rune_kit::CodeEditor;
use rune_kit::syntax::lang_for_path;
use rune_theme_opencode::icons;
use types::{Attachment, Command, Item, Message, Shows};

use crate::{DisplayHost, Drawn, Raw, frame, kind};

/// A picture that is read in the background. The view has no room for it before its size is known, so it has to be made
/// again then.
pub struct Picture {
    image: Image,
    /// The view was told that it is here, or can't be read.
    told: bool,
}

impl Picture {
    pub fn new(image: Image) -> Picture {
        Picture { image, told: false }
    }

    /// Whether it was read, or failed, since this was asked before.
    pub fn arrived(&mut self) -> bool {
        let here = self.image.intrinsic_size().is_some() || self.image.error().is_some();
        here && !std::mem::replace(&mut self.told, here)
    }
}

impl std::ops::Deref for Picture {
    type Target = Image;
    fn deref(&self) -> &Image {
        &self.image
    }
}

enum Content {
    Picture(Picture),
    Pdf(Arc<[u8]>),
    /// With the lines that have characters that nobody sees.
    Text(Box<TextEdit>, Vec<u32>),
    /// What came isn't what it is said to be.
    Broken(&'static str),
}

/// What is on screen, read once.
#[derive(Default)]
pub struct Attached {
    /// Reads them in the background.
    cache: Option<ImageCache>,
    known: HashMap<Item, Result<Content, String>>,
    /// The sessions whose messages were asked for, and whether the harness had named them by then.
    asked: HashSet<(String, bool)>,
}

const LOADING: &str = "Its message is still loading.";
const GONE: &str = "Its message isn't loaded here. Scroll up in the conversation until it shows, and open it there.";
const TAKEN_OFF: &str = "It isn't in the text box any more.";
const DELETED: &str = "Its conversation or thread was deleted.";
const BROKEN: &str = "What is in it didn't come along whole.";

/// Stands for the message in the text box, which has no id before it goes out. No message has an empty one.
const DRAFT: &str = "";

/// The file `at` of the message in the text box of `session`. Only the dialog of this window shows it: another window, the
/// plugin and the agents don't know what isn't sent.
pub fn drafted(session: &str, at: usize) -> Item {
    Item::Attached { session: session.to_owned(), message: DRAFT.to_owned(), step: None, at }
}

pub fn is_drafted(item: &Item) -> bool {
    matches!(item, Item::Attached { message, .. } if message == DRAFT)
}

/// The files that came with what `item` is out of, or why they aren't here.
fn files<'a, H: DisplayHost>(s: &'a H, item: &Item) -> Result<Vec<&'a Attachment>, String> {
    let Item::Attached { session, message, step, .. } = item else {
        unreachable!("only an attached file is asked for")
    };
    if is_drafted(item) {
        return Ok(s.drafted(session));
    }
    let store = s.store();
    if store.is_gone(session) {
        return Err(DELETED.into());
    }
    let talk = store.talk(session).ok_or(LOADING)?;
    let Some(found) = talk.messages.iter().find(|known| known.id() == message) else {
        return Err(match &talk.problem {
            _ if talk.loaded => GONE.into(),
            Some(why) => format!("The messages of its conversation didn't load: {why}"),
            None => LOADING.into(),
        });
    };
    let files = match (found, step) {
        (Message::User(message), None) => Some(&message.files),
        (Message::Reply(reply), Some(step)) => reply.steps().find(|known| known.id == *step).map(|step| &step.files),
        _ => None,
    };
    files.map(|files| files.iter().collect()).ok_or(GONE.into())
}

/// The file that `item` names, or why it isn't here.
fn file<'a, H: DisplayHost>(s: &'a H, item: &Item) -> Result<&'a Attachment, String> {
    let Item::Attached { at, .. } = item else { unreachable!("only an attached file is asked for") };
    let gone = if is_drafted(item) { TAKEN_OFF } else { GONE };
    files(s, item)?.get(*at).copied().ok_or(gone.into())
}

/// The pictures of the same message or step, and which of them `item` is.
fn all<H: DisplayHost>(s: &H, item: &Item) -> (Vec<Item>, usize) {
    let Item::Attached { session, message, step, at } = item else { return (Vec::new(), 0) };
    if !file(s, item).is_ok_and(Attachment::is_picture) {
        return (Vec::new(), 0);
    }
    let files = files(s, item).unwrap_or_default().into_iter().enumerate();
    let pictures: Vec<usize> = files.filter(|(_, file)| file.is_picture()).map(|(at, _)| at).collect();
    let here = pictures.iter().position(|picture| picture == at).unwrap_or(0);
    let item = |at| Item::Attached { session: session.clone(), message: message.clone(), step: step.clone(), at };
    (pictures.into_iter().map(item).collect(), here)
}

/// Goes to the next picture in the dialog, or back. Returns whether there was one.
pub fn turn<H: DisplayHost>(s: &mut H, back: bool) -> bool {
    let Some((session, item)) = s.display().over.clone() else { return false };
    let (mut all, at) = all(s, &item);
    let to = if back { at.checked_sub(1) } else { Some(at + 1) };
    let Some(to) = to.filter(|to| *to < all.len()) else { return false };
    s.display_mut().over = Some((session, all.swap_remove(to)));
    true
}

/// Which of several pictures the dialog shows, and the way to the others.
pub fn others<H: DisplayHost>(s: &H, item: &Item) -> Option<El> {
    let look: &Look = s.look();
    let (all, at) = all(s, item);
    if all.len() < 2 {
        return None;
    }
    let button = |key: &str, says: &str, glyph, back: bool| {
        let there = if back { at > 0 } else { at + 1 < all.len() };
        let button = look::icon_button(look, key, says, glyph);
        if there {
            button.on_press(move |s: &mut H, _: &mut Tx| _ = turn(s, back))
        } else {
            button.opacity(0.4).disabled(true).focusable(false)
        }
    };
    let count = rune::text(format!("{} of {}", at + 1, all.len())).font(look::text::SMALL).color(look.muted).nowrap();
    let row = row().shrink_by(0.0).items_center().gap(look::space::XS);
    let row = row.child(button("picture-back", "The picture before", &icons::CHEVRON_LEFT, true)).child(count);
    Some(row.child(button("picture-next", "The next picture", &icons::CHEVRON_RIGHT, false)))
}

impl Attached {
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.known.is_empty()
    }

    #[cfg(test)]
    pub fn edit(&self) -> Option<&TextEdit> {
        self.known
            .values()
            .flatten()
            .find_map(|content| if let Content::Text(edit, _) = content { Some(&**edit) } else { None })
    }

    /// The connection was lost, and what was asked for may never come.
    pub fn gap(&mut self) {
        self.asked.clear();
    }

    /// Waits until the pictures were read, for scenes. A phone has no other thread to wait for.
    pub fn wait(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.known.values().flatten().for_each(|content| {
            if let Content::Picture(picture) = content {
                let _ = picture.wait();
            }
        });
    }
}

/// What stands above it.
pub fn title<H: DisplayHost>(s: &H, item: &Item) -> String {
    // A tool names it by its whole path.
    let name = file(s, item).ok().and_then(|file| file.name.trim().rsplit(['/', '\\']).next());
    name.filter(|name| !name.is_empty()).unwrap_or("Attached file").to_owned()
}

/// Asks for the messages of the conversation that `item` is out of, once. A tab outlives the chat that it came from, and
/// then nobody else reads them.
fn ask<H: DisplayHost>(s: &mut H, item: &Item) {
    let Item::Attached { session, .. } = item else { unreachable!("only an attached file is asked for") };
    if is_drafted(item) || s.store().is_gone(session) || s.store().talk(session).is_some_and(|talk| talk.loaded) {
        return;
    }
    let directory = s.directory(session);
    if !s.display_mut().attached.asked.insert((session.clone(), directory.is_some())) {
        return;
    }
    let session = session.clone();
    // One that is archived or old isn't on the harness's list. It is opened when it is found.
    s.send(match directory {
        Some(directory) => Command::Open { session, directory },
        None => Command::LookUp { session },
    });
}

/// What `file` has to show.
fn read(file: &Attachment, cache: &mut ImageCache) -> Result<Content, String> {
    let shows = file.shows()?;
    let Some(bytes) = kind::bytes(file) else { return Ok(Content::Broken(BROKEN)) };
    Ok(match shows {
        Shows::Picture => Content::Picture(Picture::new(cache.load(bytes))),
        Shows::Pdf => Content::Pdf(bytes.into()),
        Shows::Text => {
            let Some(text) = String::from_utf8(bytes).ok().filter(|text| !text.contains('\0')) else {
                return Ok(Content::Broken("It says that it is text, and isn't."));
            };
            let hidden = unseen::hidden(&text);
            let mut edit = TextEdit::new(text);
            edit.set_caret(0);
            Content::Text(Box::new(edit), hidden)
        }
    })
}

/// Reads the files `on` the screen that weren't read yet, and forgets the others. Returns whether something changed.
pub fn need<H: DisplayHost>(s: &mut H, on: &[&Item]) -> bool {
    s.display_mut().attached.known.retain(|item, _| on.contains(&item));
    let mut changed = false;
    for item in on {
        ask(s, item);
        if let Some(Ok(content)) = s.display_mut().attached.known.get_mut(*item) {
            if let Content::Picture(picture) = content {
                changed |= picture.arrived();
            }
            continue;
        }
        let waker = s.waker();
        let mut cache = s.display_mut().attached.cache.take().unwrap_or_else(|| ImageCache::new(waker));
        let content = file(s, item).and_then(|file| read(file, &mut cache));
        let attached = &mut s.display_mut().attached;
        attached.cache = Some(cache);
        let before = attached.known.get(*item);
        if !matches!((before, &content), (Some(Err(before)), Err(now)) if before == now) {
            attached.known.insert((*item).clone(), content);
            changed = true;
        }
    }
    changed
}

pub fn view<H: DisplayHost>(s: &H, item: &Item) -> El {
    let look: &Look = s.look();
    let picture = match s.display().attached.known.get(item) {
        None => return col(),
        Some(Err(why)) => return failed(s, item, why),
        Some(Ok(Content::Broken(why))) => return frame::note(look, "The file can't be shown", why),
        Some(Ok(Content::Pdf(bytes))) => return pdf(s, item, bytes),
        Some(Ok(Content::Text(edit, hidden))) => {
            return words::<H>(look, &title(s, item), item, edit, hidden);
        }
        Some(Ok(Content::Picture(picture))) => picture,
    };
    if let Some(why) = picture.error() {
        return frame::note(look, "The picture can't be read", &why.to_string());
    }
    shown(picture, |shown| shown)
}

/// Says why it isn't here, and asks again for messages that didn't load.
fn failed<H: DisplayHost>(s: &H, item: &Item, why: &str) -> El {
    let look: &Look = s.look();
    let Item::Attached { session, .. } = item else { unreachable!("only an attached file is drawn") };
    let note = frame::note(look, "The file can't be shown", why);
    let lost = !is_drafted(item) && s.store().talk(session).is_some_and(|talk| !talk.loaded && talk.problem.is_some());
    let session = session.clone();
    note.children(lost.then(|| {
        look::button(look, "attached-again", "Try again").on_press(move |s: &mut H, _: &mut Tx| {
            s.send(Command::Reload { session: session.clone() });
        })
    }))
}

/// Another part draws it, as it does with a file of the project.
fn pdf<H: DisplayHost>(s: &H, item: &Item, bytes: &Arc<[u8]>) -> El {
    let Item::Attached { session, .. } = item else { unreachable!("only an attached file is drawn") };
    // Its kind says that it is one, whatever its name is.
    let mut name = title(s, item);
    if !name.to_ascii_lowercase().ends_with(".pdf") {
        name.push_str(".pdf");
    }
    if !s.draws(&name) {
        return frame::note(s.look(), "This window can't show PDFs", "");
    }
    // Two messages can have files with the same name.
    s.draw(Drawn {
        key: frame::name_of(item),
        session,
        file: &(String::new(), name),
        content: Raw::Bytes(bytes),
        version: 0,
        from: "",
    })
}

/// Text to read and to copy. It is in the message, so nobody changes it.
fn words<H: DisplayHost>(look: &Look, name: &str, item: &Item, edit: &TextEdit, hidden: &[u32]) -> El {
    let (key, there) = (frame::name_of(item), item.clone());
    let editor = CodeEditor::new(edit)
        .key(key.clone())
        .label(name)
        .read_only(true)
        .language_opt(lang_for_path(name).map(str::to_owned))
        .style(look::text::CODE)
        .on_edit_opt(move |s: &mut H| match s.display_mut().attached.known.get_mut(&there) {
            Some(Ok(Content::Text(edit, _))) => Some(edit),
            _ => None,
        });
    // The editor itself scrolls only when it is told how high it is.
    let room = col().key(format!("{key}/scroll")).w_full().grow(1.0).min_h(0.0);
    let room = room.scroll(rune::ScrollSpec { stick_bottom: false });
    let room = room.child(editor.build(&look.kit()).w_full().grow(1.0).shrink_by(0.0));
    col().w_full().h_full().children(frame::unseen(look, hidden)).child(room)
}

/// `picture` in the middle, no larger than it is. `on` gets what holds its pixels.
pub fn shown(picture: &Image, on: impl FnOnce(El) -> El) -> El {
    let side = |side: f32| if side > 0.0 { side } else { 1.0 };
    let [width, height] = picture.intrinsic_size().unwrap_or([1.0, 1.0]);
    let shown = el().key("picture").w_full().h_full().max_w(side(width)).max_h(side(height));
    let shown = on(shown.pixels_fit(picture.pixels(), SurfaceFit::Fit));
    col().w_full().h_full().center().padding(look::space::L).child(shown)
}
