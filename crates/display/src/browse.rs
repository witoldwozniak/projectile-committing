//! The files of the project as a column beside the file that is open, and the field above it that finds one by its name. Whoever
//! opens a file from there goes on in the tree: it stays, and keeps the keyboard.

use std::collections::HashMap;

use host::Beside;
use look::{Look, size, space};
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row};
use rune_kit::{FileNode, FileTree, MinApplies, SplitAxis, SplitPane, TextInput, Tree, TreeItem, TreeModel};
use types::{Command, Item};

use crate::canvas::Tab;
use crate::folder::Id;
use crate::{Asked, DisplayHost, filing, folder, frame, request, shown};

/// How wide the column is before somebody drags it, and at least.
const WIDTH: f32 = 220.0;
const LEAST: f32 = 140.0;
/// The file beside it has at least this. In less room there is no column.
const FILE: f32 = 320.0;
/// The key of the tree with what was found.
const FOUND: &str = "found-files";

pub struct Browse {
    /// Whether the column stands beside files. It does once the user looked at the files, until they fold it.
    pub(crate) is_open: bool,
    width: f32,
    /// Which folder it shows, by session. Without one it's the project's.
    roots: HashMap<String, String>,
    /// What is looked for.
    pub(crate) words: TextEdit,
    /// What was asked last, and what was found for it.
    asked: Option<(String, String)>,
    found: Option<Found>,
}

struct Found {
    directory: String,
    tree: Result<TreeModel<FileNode<()>>, String>,
}

impl Default for Browse {
    fn default() -> Self {
        let (words, roots) = (TextEdit::default(), HashMap::new());
        Browse { is_open: false, width: WIDTH, roots, words, asked: None, found: None }
    }
}

impl Browse {
    fn words(&self) -> &str {
        self.words.text.trim()
    }

    /// The folder that stands beside a file in `session`.
    pub fn root(&self, session: &str) -> &str {
        self.roots.get(session).map_or("", String::as_str)
    }

    /// The user looks at the folder `root`.
    pub fn looks(&mut self, session: &str, root: &str) {
        self.is_open = true;
        self.roots.insert(session.to_owned(), root.to_owned());
    }

    pub fn found(&mut self, (directory, words): (String, String), paths: Result<&[String], &str>) {
        // Somebody typed more meanwhile.
        if self.words() != words {
            return;
        }
        let tree = paths.map_err(str::to_owned).map(|paths| {
            let paths = that_fit(&words, paths);
            let mut tree = FileTree::new().key(FOUND).build(paths.iter().map(|path| ((*path).clone(), ())));
            tree.expand_all();
            // Enter opens this one, and the arrow keys go on from it.
            if let Some(best) = paths.first() {
                tree.select(best);
            }
            tree
        });
        self.found = Some(Found { directory, tree });
    }

    pub fn gap(&mut self) {
        self.asked = None;
    }
}

/// Those of `paths` that somebody means who looks for `words`, the best first. The harness also finds files where the letters
/// only stand somewhere in this order, which helps when nothing else fits, and is in the way otherwise.
fn that_fit<'a>(words: &str, paths: &'a [String]) -> Vec<&'a String> {
    let words = words.to_lowercase();
    let name = |path: &str| path.to_lowercase().rsplit('/').next().unwrap_or_default().to_owned();
    let mut fit: Vec<&String> = paths.iter().filter(|path| path.to_lowercase().contains(&words)).collect();
    // Where they begin the name, then where they are in it, then where they are in a folder's.
    fit.sort_by_key(|path| (!name(path).starts_with(&words), !name(path).contains(&words)));
    if fit.is_empty() { paths.iter().collect() } else { fit }
}

/// The key of the column on the side `at`.
pub fn key(session: &str, at: usize) -> String {
    format!("files-{session}-{at}")
}

fn room_key(session: &str, at: usize) -> String {
    format!("beside-files-{session}-{at}")
}

/// Whether the tree stands on the side `at`, where `item` is in front: alone, or beside it when there is room.
fn is_shown<H: DisplayHost>(s: &H, session: &str, at: usize, item: &Item) -> bool {
    match item {
        Item::Folder { .. } => true,
        Item::File { .. } if s.display().browse.is_open => {
            let room = s.display().rooms.get(&room_key(session, at));
            room.is_some_and(|[width, _]| *width >= LEAST + size::LINE + FILE)
        }
        _ => false,
    }
}

/// The key of the tree on that side when it stands beside a file, for whoever goes through the window with the keyboard.
pub fn part<H: DisplayHost>(s: &H, session: &str, at: usize, item: &Item) -> Option<String> {
    is_shown(s, session, at, item).then(|| key(session, at))
}

/// The button that shows the column beside a file, or folds it.
pub fn button<H: DisplayHost>(s: &H, at: usize, item: &Item) -> Option<El> {
    let is_open = s.display().browse.is_open;
    let words = if is_open { "Hide the files" } else { "Show the files beside it" };
    let button = look::icon_button(s.look(), &format!("files-beside-{at}"), words, &rune_theme_opencode::icons::FOLDER);
    let button = button.expanded(is_open).on_press(|s: &mut H, _: &mut Tx| {
        let browse = &mut s.display_mut().browse;
        browse.is_open = !browse.is_open;
    });
    matches!(item, Item::File { .. }).then_some(button)
}

/// What stands on the side `at`: `content`, which `tab` shows, with the tree beside it. The tree of a folder's tab is the same
/// element, so that it keeps the keyboard and where it was scrolled to when a file comes in front.
pub fn with_tree<H: DisplayHost>(s: &H, session: &str, at: usize, tab: &Tab, content: impl FnOnce() -> El) -> El {
    let look: &Look = s.look();
    let whole = matches!(tab.item, Item::Folder { .. });
    let room = room_key(session, at);
    let frame = |inside: El| crate::measured::<H>(inside.w_full().h_full(), room.clone());
    if !is_shown(s, session, at, &tab.item) {
        return frame(row().child(col().key("beside").h_full().w(0.0).grow(1.0).min_w(0.0).child(content())));
    }
    let root = match &tab.item {
        Item::Folder { path } => path.clone(),
        _ => s.display().browse.root(session).to_owned(),
    };
    let id = (s.directory(session).unwrap_or_default(), root);
    let across = s.display().rooms.get(&room).map_or(WIDTH + FILE, |[width, _]| *width);
    let width = s.display().browse.width.clamp(LEAST, (across - size::LINE - FILE).max(LEAST));
    let tree = col().key(key(session, at)).h_full().child(column(s, session, at, &id));
    if whole {
        // Whoever looks where a tab is on the screen finds it here.
        return frame(row().child(shown::watched::<H>(tree.w_full(), shown::key(session, Some(&tab.id)))));
    }
    let divider = SplitPane::new(SplitAxis::Horizontal, width / across.max(1.0), col(), col())
        .key(format!("divider-{room}"))
        .min_sizes(LEAST, FILE)
        .min_applies(MinApplies::Changes)
        .divider_width(size::LINE)
        .tab_stop(true)
        .divider_color(look.line)
        .on_change_tx(move |s: &mut H, to, tx| {
            s.display_mut().browse.width = to * across;
            tx.instant();
        })
        .on_double_press_tx(|s: &mut H, _| s.display_mut().browse.width = WIDTH)
        .build(&look.kit());
    let beside = col().key("beside").h_full().w(0.0).grow(1.0).min_w(0.0).child(content());
    let line = col().w(size::LINE).h_full().shrink_by(0.0);
    frame(row().child(tree.w(width).shrink_by(0.0)).child(line).child(beside).child(divider.pin(
        Some(0.0),
        Some(0.0),
        Some(0.0),
        Some(0.0),
    )))
}

/// The field, and below it the tree or what was found.
fn column<H: DisplayHost>(s: &H, session: &str, at: usize, id: &Id) -> El {
    let look: &Look = s.look();
    let browse = &s.display().browse;
    let words = browse.words();
    let field = TextInput::new(&browse.words)
        .label("Find a file by its name")
        .placeholder("Find a file")
        .width(None)
        .on_edit(|s: &mut H| &mut s.display_mut().browse.words)
        .on_submit({
            let session = session.to_owned();
            move |s: &mut H, tx: &mut Tx| {
                let found = s.display().browse.found.as_ref().and_then(|found| found.tree.as_ref().ok());
                let first = found.and_then(|tree| tree.cursor()).map(str::to_owned);
                if let Some(path) = first.filter(|_| !s.display().browse.words().is_empty()) {
                    open(s, &session, &path, tx);
                }
            }
        })
        .build(&look.kit())
        .key(format!("find-file-{at}"));
    let below = match (&browse.found, words.is_empty()) {
        (_, true) => folder::view(s, session, id),
        (Some(Found { directory, tree, .. }), false) if *directory == id.0 => match tree {
            Ok(tree) if tree.is_empty() => frame::note(look, "No file is called that", ""),
            Ok(_) => found(s, session, words),
            Err(why) => frame::note(look, "Nobody could look for it", why),
        },
        _ => frame::note(look, "Looking…", ""),
    };
    let tree = if words.is_empty() { folder::tree_key(&id.1) } else { FOUND.to_owned() };
    let field = col().w_full().shrink_by(0.0).px(space::S).pt(space::S).child(field);
    let field = field.on_key_preview(move |_: &mut H, ev: &KeyEvent, tx: &mut Tx| {
        let is_down = ev.key == Key::Down;
        if is_down {
            tx.focus(tree.clone(), true);
        }
        is_down
    });
    // Without words Escape is for whoever stands around it, such as the row that opens things.
    let field = if words.is_empty() {
        field
    } else {
        field.on_escape(|s: &mut H, _: &mut Tx| s.display_mut().browse.words = TextEdit::default())
    };
    let column = col().w_full().h_full().child(field).children(filing::told(s, session, id));
    column.child(col().w_full().h(0.0).grow(1.0).min_h(0.0).child(below))
}

fn found<H: DisplayHost>(s: &H, session: &str, words: &str) -> El {
    // The last part is what somebody looks for in a name.
    let (words, session) = (words.rsplit('/').next().unwrap_or_default().to_owned(), session.to_owned());
    fn tree(browse: &Browse) -> &TreeModel<FileNode<()>> {
        let found = browse.found.as_ref().and_then(|found| found.tree.as_ref().ok());
        found.expect("it is only drawn when it is there")
    }
    let tree = Tree::new(
        |s: &H| tree(&s.display().browse),
        |s: &mut H| {
            let found = s.display_mut().browse.found.as_mut().and_then(|found| found.tree.as_mut().ok());
            found.expect("it is only drawn when it is there")
        },
        FileNode::label,
    )
    .name("Files that were found")
    .row(move |node, row| TreeItem::file(node, row).highlight(words.clone()))
    .open_on_click(true)
    .on_open({
        let session = session.clone();
        move |s: &mut H, path, tx: &mut Tx| open(s, &session, path, tx)
    })
    .on_menu(move |s: &mut H, path, at, _: &mut Tx| {
        let is_folder = tree(&s.display().browse).get(path).is_some_and(|node| node.dir);
        let (session, directory) = (session.clone(), s.directory(&session).unwrap_or_default());
        filing::open(s, filing::Of { session, directory, path: path.to_owned(), is_folder }, [at.x, at.y]);
    })
    .build(s, &s.look().kit());
    col().w_full().h_full().padding(space::S).child(tree.w_full().h_full())
}

/// Shows the file on a tab. The keyboard stays in the tree, for the next one.
pub fn open<H: DisplayHost>(s: &mut H, session: &str, path: &str, tx: &mut Tx) {
    crate::show_only(s, session, Item::File { path: path.to_owned(), lines: None }, Beside::Tab, tx);
}

/// Asks for what is needed on the sides with these `items` in front. Runs before each frame.
pub fn need<H: DisplayHost>(s: &mut H, session: &str, directory: &str, item: &Item) {
    let root = match item {
        Item::Folder { path } => path.clone(),
        Item::File { .. } if s.display().browse.is_open => s.display().browse.root(session).to_owned(),
        _ => return,
    };
    folder::need(s, &(directory.to_owned(), root));
    let browse = &mut s.display_mut().browse;
    let words = browse.words().to_owned();
    let about = (directory.to_owned(), words.clone());
    if words.is_empty() || browse.asked.as_ref() == Some(&about) {
        return;
    }
    browse.asked = Some(about.clone());
    request(s, Command::Find { directory: directory.to_owned(), words }, Asked::Find(about));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_called_like_the_words_comes_first_and_what_only_has_the_letters_last() {
        let paths = ["bell/.opencode/plugins/x.ts", "docs/lamps/a.md", "src/old-lamp.rs", "Lamp.txt"];
        let paths = paths.map(str::to_owned);
        let found = |words: &str| that_fit(words, &paths).into_iter().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(found("lamp"), ["Lamp.txt", "src/old-lamp.rs", "docs/lamps/a.md"]);
        assert_eq!(found("docs/la"), ["docs/lamps/a.md"]);
        assert_eq!(found("lpx").len(), 4, "nothing has it, so whatever has the letters");
    }
}
