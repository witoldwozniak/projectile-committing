//! What the right mouse button offers in the files of the project: another name, a new file or folder, and the trash, from where
//! "Undo" brings a file back. The display's plugin does it (`team/config/canvas/trash.ts`), and nothing ever takes the place of
//! something that is there.

use look::{Look, corner, motion, size, space, text};
use rune::{Align, El, PointerPress, PopupItem, PopupMenu, Side, TextEdit, Tx, col};
use rune_kit::TextInput;
use serde_json::{Value, json};
use types::agents::Refusal;
use types::{Command, Item};

use crate::folder::{self, Id};
use crate::{Asked, DisplayHost, browse, discard, request};

/// The key of the field for a name.
const NAME: &str = "file-name";

/// What the menu is about: something in the folder `directory`.
#[derive(Clone, Debug, PartialEq)]
pub struct Of {
    pub session: String,
    pub directory: String,
    /// Empty for the project's folder itself.
    pub path: String,
    pub is_folder: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Names {
    Rename,
    File,
    Folder,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Delete,
    Undo,
    Rename,
    Folder,
    File,
}

/// The user is asked for a name, where the menu was.
pub struct Naming {
    of: Of,
    at: [f32; 2],
    names: Names,
    /// What is typed.
    name: TextEdit,
}

#[derive(Default)]
pub struct Filing {
    pub(crate) naming: Option<Naming>,
    told: Option<(String, Told)>,
}

enum Told {
    /// What went to the trash, and its name there.
    Gone {
        path: String,
        id: String,
    },
    Failed(String),
}

impl Of {
    /// The folder where something new goes: this one, or the one that the file is in.
    fn folder(&self) -> &str {
        if self.is_folder { &self.path } else { self.path.rsplit_once('/').map_or("", |(folder, _)| folder) }
    }

    fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// What can be done with it.
pub fn menu<H: DisplayHost>(of: Of, at: PointerPress, tx: &mut Tx) {
    let (is_folder, is_root) = (of.is_folder, of.path.is_empty());
    let mut menu = PopupMenu::new();
    if !is_root {
        menu = menu
            .item(PopupItem::new("open", if is_folder { "Open as a tab" } else { "Open" }))
            .item(PopupItem::new("beside", "Open on the other side"))
            .separator()
            .item(PopupItem::new("rename", "Rename"))
            .item(PopupItem::new("trash", "Move to trash"))
            .separator();
    }
    menu = menu.item(PopupItem::new("file", "New file")).item(PopupItem::new("folder", "New folder"));
    if !is_root {
        menu = menu
            .separator()
            .item(PopupItem::new("message", "Add to the message").enabled(!is_folder))
            .item(PopupItem::new("copy", "Copy the path"));
    }
    let here = [at.x, at.y];
    tx.popup_menu(menu, at, move |s: &mut H, picked, tx: &mut Tx| {
        let how = match picked {
            Some("open") => host::Beside::Tab,
            Some("beside") => host::Beside::Side,
            Some("rename") => return asks_for(s, of, Names::Rename, here, tx),
            Some("trash") => return ask(s, &of, "delete", json!({ "path": of.path }), Ask::Delete),
            Some("file") => return asks_for(s, of, Names::File, here, tx),
            Some("folder") => return asks_for(s, of, Names::Folder, here, tx),
            Some("message") => return s.insert(&of.session, host::Insert::File(of.path), tx),
            Some("copy") => return tx.copy(of.path),
            _ => return,
        };
        let path = of.path;
        let item = if is_folder { Item::Folder { path } } else { Item::File { path, lines: None } };
        crate::show(s, &of.session, item, how, tx);
    });
}

fn close<H: DisplayHost>(s: &mut H) {
    s.display_mut().filing.naming = None;
}

pub fn asks_for<H: DisplayHost>(s: &mut H, of: Of, names: Names, at: [f32; 2], tx: &mut Tx) {
    let mut name = TextEdit::default();
    if names == Names::Rename {
        name = TextEdit::new(of.name());
        // What stands before the ending is replaced by what is typed.
        let stem = of.name().rfind('.').filter(|at| *at > 0 && !of.is_folder);
        (name.anchor, name.focus) = (0, stem.unwrap_or(of.name().len()));
    }
    s.display_mut().filing.naming = Some(Naming { of, at, names, name });
    tx.focus_when_shown(NAME, true);
}

fn named<H: DisplayHost>(s: &mut H, _: &mut Tx) {
    let Some(Naming { of, names, name, .. }) = s.display_mut().filing.naming.take() else { return };
    let name = name.text.trim().to_owned();
    if name.is_empty() || names == Names::Rename && name == of.name() {
        return;
    }
    let folder = of.folder().to_owned();
    match names {
        Names::Rename if is_unsaved(s, &of.directory, &of.path) => {
            let why = format!("{} isn't saved yet, and what you typed could get lost. Rename it once it is.", of.path);
            s.display_mut().filing.told = Some((of.directory, Told::Failed(why)));
        }
        Names::Rename => {
            let input = json!({ "session": of.session, "path": of.path, "name": name });
            ask(s, &of, "rename", input, Ask::Rename);
        }
        Names::Folder => ask(s, &of, "folder", json!({ "path": folder, "name": name }), Ask::Folder),
        Names::File => {
            // The same rules as for the other names. A path in it would make folders.
            if name.contains(['/', '\\']) || name == "." || name == ".." {
                let why = format!("\u{201c}{name}\u{201d} can't be a name: it has a slash.");
                s.display_mut().filing.told = Some((of.directory, Told::Failed(why)));
                return;
            }
            let path = if folder.is_empty() { name } else { format!("{folder}/{name}") };
            let of = Of { path: path.clone(), is_folder: false, ..of };
            let command = Command::Write { directory: of.directory.clone(), path, text: String::new(), from: None };
            request(s, command, Asked::Filing(of, Ask::File));
        }
    }
}

/// Whether something of the user's in `path`, or in a file below it, isn't saved.
pub fn is_unsaved<H: DisplayHost>(s: &H, directory: &str, path: &str) -> bool {
    let below = format!("{path}/");
    let is_in = |one: &str| one == path || one.starts_with(&below);
    let here = s.display().files.unsaved().any(|((of, one), _)| of == directory && is_in(one));
    here || s.is_unsaved(directory, path)
}

fn ask<H: DisplayHost>(s: &mut H, of: &Of, method: &str, input: Value, about: Ask) {
    s.display_mut().filing.told = None;
    let (session, directory, method) = (of.session.clone(), of.directory.clone(), method.to_owned());
    request(s, Command::Display { session, directory, method, input }, Asked::Filing(of.clone(), about));
}

/// The plugin answered, or the harness for a new file.
pub fn answered<H: DisplayHost>(s: &mut H, of: &Of, about: &Ask, answer: Result<&Value, String>, tx: &mut Tx) {
    let told = match (answer, about) {
        (Ok(answer), Ask::Delete) => {
            let id = answer["id"].as_str().unwrap_or_default().to_owned();
            Some(Told::Gone { path: of.path.clone(), id })
        }
        (Ok(_), Ask::File) => {
            browse::open(s, &of.session, &of.path, tx);
            None
        }
        (Ok(_), Ask::Undo | Ask::Rename | Ask::Folder) => None,
        (Err(why), _) => Some(Told::Failed(why)),
    };
    let state = s.display_mut();
    state.filing.told = told.map(|told| (of.directory.clone(), told));
    state.folders.gap();
    state.recent.gap();
    state.changes.stale(&of.directory);
}

/// Why there is no new file.
pub fn why(of: &Of, why: &Refusal) -> String {
    match why {
        Refusal::Changed(_) => format!("There is a \u{201c}{}\u{201d} already. Choose another name.", of.name()),
        why => why.words().to_owned(),
    }
}

/// What was done last, above the tree.
pub fn told<H: DisplayHost>(s: &H, session: &str, id: &Id) -> Option<El> {
    let look: &Look = s.look();
    let (_, told) = s.display().filing.told.as_ref().filter(|(directory, _)| *directory == id.0)?;
    let (words, color, undo) = match told {
        Told::Gone { path, id: name } => {
            let of = Of { session: session.to_owned(), directory: id.0.clone(), path: path.clone(), is_folder: false };
            let input = json!({ "session": session, "id": name });
            let undo = look::button(look, "delete-undo", "Undo")
                .h(look.icon)
                .on_press(move |s: &mut H, _: &mut Tx| ask(s, &of, "back", input.clone(), Ask::Undo));
            (format!("{} went to the trash.", look::unseen::spelled(path)), look.text, Some(undo))
        }
        Told::Failed(why) => (why.clone(), look.failed, None),
    };
    let known = |s: &mut H, _: &mut Tx| s.display_mut().filing.told = None;
    Some(discard::said(look, "filed", words, color, undo, known))
}

/// The field for a name.
pub fn view<H: DisplayHost>(s: &H) -> Option<El> {
    let look: &Look = s.look();
    let Naming { of, at: [x, y], names, name } = s.display().filing.naming.as_ref()?;
    let view = col().key("naming").anchored_rect([*x, *y, 0.0, 0.0], Side::Bottom, Align::Start, 0.0);
    let view = view
        .padding(space::S)
        .gap(space::XS)
        .w(270.0)
        .radius(corner::MENU)
        .fill(look.raised)
        .border(size::LINE, look.line)
        .transition(motion::arrive())
        .focus_return(folder::tree_key(s.display().browse.root(&of.session)))
        .modal(true, close::<H>);
    let [words, field] = field::<H>(look, of, *names, name);
    Some(view.child(words).child(field))
}

fn field<H: DisplayHost>(look: &Look, of: &Of, names: Names, name: &TextEdit) -> [El; 2] {
    let words = match (names, of.folder()) {
        (Names::Rename, _) => format!("New name for {}", of.name()),
        (Names::File, "") => "Name of the new file".to_owned(),
        (Names::File, folder) => format!("Name of the new file in {folder}"),
        (Names::Folder, "") => "Name of the new folder".to_owned(),
        (Names::Folder, folder) => format!("Name of the new folder in {folder}"),
    };
    let field = TextInput::new(name)
        .label(words.clone())
        .width(None)
        .on_edit_opt(|s: &mut H| {
            // A letter can be on its way while it closes.
            s.display_mut().filing.naming.as_mut().map(|naming| &mut naming.name)
        })
        .on_submit(named::<H>)
        .build(&look.kit())
        .key(NAME);
    let words = rune::text(words).font(text::SMALL).color(look.muted).truncate().min_w(0.0);
    [words, field]
}
