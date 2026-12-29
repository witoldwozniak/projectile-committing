//! Pictures that came with a message: attached by the user, or made by a tool. Their content is in the message, so it needs
//! no file and no plugin.

use std::collections::{HashMap, HashSet};

use look::Look;
use rune::{El, Image, ImageCache, SurfaceFit, Tx, col, el, row};
use rune_theme_opencode::icons;
use types::{Attachment, Command, Item, Message, Store};

use crate::{DisplayHost, frame, kind};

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

/// The pictures that are on screen, read once.
#[derive(Default)]
pub struct Attached {
    /// Reads them in the background.
    cache: Option<ImageCache>,
    known: HashMap<Item, Result<Picture, String>>,
    /// The sessions whose messages were asked for, and whether the harness had named them by then.
    asked: HashSet<(String, bool)>,
}

const LOADING: &str = "Its message is still loading.";
const GONE: &str =
    "Its message isn't loaded here. Scroll up in the conversation until it shows, and open the picture there.";
const DELETED: &str = "Its conversation or thread was deleted.";
const EMPTY: &str = "OpenCode told only its name, and not what is in it.";

/// The files that came with what `item` is out of, or why they aren't here.
fn files<'a>(store: &'a Store, item: &Item) -> Result<&'a [Attachment], String> {
    let Item::Picture { session, message, step, .. } = item else { unreachable!("only a picture is asked for") };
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
    files.map(Vec::as_slice).ok_or(GONE.into())
}

/// The file that `item` names, or why it isn't here.
fn file<'a>(store: &'a Store, item: &Item) -> Result<&'a Attachment, String> {
    let Item::Picture { at, .. } = item else { unreachable!("only a picture is asked for") };
    files(store, item)?.get(*at).ok_or(GONE.into())
}

/// The pictures of the same message or step, and which of them `item` is.
fn all(store: &Store, item: &Item) -> (Vec<Item>, usize) {
    let Item::Picture { session, message, step, at } = item else { return (Vec::new(), 0) };
    let files = files(store, item).unwrap_or_default().iter().enumerate();
    let pictures: Vec<usize> = files.filter(|(_, file)| file.is_picture()).map(|(at, _)| at).collect();
    let here = pictures.iter().position(|picture| picture == at).unwrap_or(0);
    let item = |at| Item::Picture { session: session.clone(), message: message.clone(), step: step.clone(), at };
    (pictures.into_iter().map(item).collect(), here)
}

/// Goes to the next picture in the dialog, or back. Returns whether there was one.
pub fn turn<H: DisplayHost>(s: &mut H, back: bool) -> bool {
    let Some((session, item)) = s.display().over.clone() else { return false };
    let (mut all, at) = all(s.store(), &item);
    let to = if back { at.checked_sub(1) } else { Some(at + 1) };
    let Some(to) = to.filter(|to| *to < all.len()) else { return false };
    s.display_mut().over = Some((session, all.swap_remove(to)));
    true
}

/// Which of several pictures the dialog shows, and the way to the others.
pub fn others<H: DisplayHost>(s: &H, item: &Item) -> Option<El> {
    let look: &Look = s.look();
    let (all, at) = all(s.store(), item);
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

    /// The connection was lost, and what was asked for may never come.
    pub fn gap(&mut self) {
        self.asked.clear();
    }

    /// Waits until the pictures were read, for scenes. A phone has no other thread to wait for.
    pub fn wait(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.known.values().flatten().for_each(|picture| {
            let _ = picture.wait();
        });
    }
}

/// What stands above it.
pub fn title(store: &Store, item: &Item) -> String {
    // A tool names it by its whole path.
    let name = file(store, item).ok().and_then(|file| file.name.trim().rsplit(['/', '\\']).next());
    name.filter(|name| !name.is_empty()).unwrap_or("Picture").to_owned()
}

/// Asks for the messages of the conversation that `item` is out of, once. A tab outlives the chat that it came from, and
/// then nobody else reads them.
fn ask<H: DisplayHost>(s: &mut H, item: &Item) {
    let Item::Picture { session, .. } = item else { unreachable!("only a picture is asked for") };
    if s.store().is_gone(session) || s.store().talk(session).is_some_and(|talk| talk.loaded) {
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

/// Reads the pictures `on` the screen that weren't read yet, and forgets the others. Returns whether something changed.
pub fn need<H: DisplayHost>(s: &mut H, on: &[&Item]) -> bool {
    s.display_mut().attached.known.retain(|item, _| on.contains(&item));
    let mut changed = false;
    for item in on {
        ask(s, item);
        if let Some(Ok(picture)) = s.display_mut().attached.known.get_mut(*item) {
            changed |= picture.arrived();
            continue;
        }
        let known = s.display().attached.known.get(*item);
        let bytes = file(s.store(), item).and_then(|file| kind::bytes(file).ok_or(EMPTY.into()));
        if let (Some(Err(before)), Err(now)) = (known, &bytes)
            && before == now
        {
            continue;
        }
        let waker = s.waker();
        let attached = &mut s.display_mut().attached;
        let cache = attached.cache.get_or_insert_with(|| ImageCache::new(waker));
        attached.known.insert((*item).clone(), bytes.map(|bytes| Picture::new(cache.load(bytes))));
        changed = true;
    }
    changed
}

pub fn view<H: DisplayHost>(s: &H, item: &Item) -> El {
    let look: &Look = s.look();
    let picture = match s.display().attached.known.get(item) {
        None => return col(),
        Some(Err(why)) => return frame::note(look, "The picture can't be shown", why),
        Some(Ok(picture)) => picture,
    };
    if let Some(why) = picture.error() {
        return frame::note(look, "The picture can't be read", &why.to_string());
    }
    shown(picture, |shown| shown)
}

/// `picture` in the middle, no larger than it is. `on` gets what holds its pixels.
pub fn shown(picture: &Image, on: impl FnOnce(El) -> El) -> El {
    let side = |side: f32| if side > 0.0 { side } else { 1.0 };
    let [width, height] = picture.intrinsic_size().unwrap_or([1.0, 1.0]);
    let shown = el().key("picture").w_full().h_full().max_w(side(width)).max_h(side(height));
    let shown = on(shown.pixels_fit(picture.pixels(), SurfaceFit::Fit));
    col().w_full().h_full().center().padding(look::space::L).child(shown)
}
