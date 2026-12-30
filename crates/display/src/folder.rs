//! The files of a folder, as a tree. A folder in it is read when it is opened.

use std::collections::HashMap;

use rune::{El, PointerPress, PopupItem, PopupMenu, Tx, col};
use rune_kit::{FileNode, Tree, TreeItem, TreeModel};
use types::agents::Entry;
use types::{Command, Item};

use crate::{Asked, DisplayHost, browse, frame, request};

/// The session's folder, and the path of one in it, empty for itself.
pub type Id = (String, String);

#[derive(Default)]
pub struct Folders(HashMap<Id, Folder>);

struct Folder {
    tree: TreeModel<FileNode<()>>,
    /// The folders that were listed, by their paths.
    listed: HashMap<String, Listed>,
    problem: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Listed {
    Asked,
    Here,
    /// Something may have changed since.
    Old,
}

impl Folders {
    /// `id` is the folder that was listed. Every tree that has it takes the entries in.
    pub fn listed(&mut self, id: &Id, entries: &[Entry]) {
        let (directory, path) = id;
        for ((_, root), folder) in self.0.iter_mut().filter(|((of, _), _)| of == directory) {
            if folder.listed.get(path) != Some(&Listed::Asked) {
                continue;
            }
            folder.listed.insert(path.clone(), Listed::Here);
            if path == root {
                folder.problem = None;
            }
            folder.fill(root, path, entries);
        }
    }

    pub fn failed(&mut self, id: &Id, why: &str) {
        let folders = self.0.iter_mut().filter(|((of, _), folder)| *of == id.0 && folder.listed.contains_key(&id.1));
        for ((_, root), folder) in folders {
            folder.listed.remove(&id.1);
            if id.1 == *root {
                folder.listed.insert(id.1.clone(), Listed::Here);
                folder.problem = Some(why.to_owned());
                continue;
            }
            // One inside the tree, which somebody deleted most likely. The folder that it was in says so.
            folder.tree.set_expanded(&id.1, false);
            let above = id.1.rsplit_once('/').map_or("", |(above, _)| above);
            let above = if folder.listed.contains_key(above) { above } else { root };
            folder.listed.insert(above.to_owned(), Listed::Old);
        }
    }

    /// Opens the folder `path` in the tree of `id`.
    pub fn open(&mut self, id: &Id, path: &str) {
        let Some(folder) = self.0.get_mut(id) else { return };
        folder.tree.set_expanded(path, true);
        folder.listed.entry(path.to_owned()).or_insert(Listed::Old);
    }

    pub fn gap(&mut self) {
        self.0.values_mut().flat_map(|folder| folder.listed.values_mut()).for_each(|listed| *listed = Listed::Old);
    }
}

impl Folder {
    /// Puts the entries of `path` into the tree, in place of what was there. What was open stays open.
    fn fill(&mut self, root: &str, path: &str, entries: &[Entry]) {
        let known: Vec<(String, bool)> = self.nodes();
        let inside = |other: &str| if path.is_empty() { true } else { other.starts_with(&format!("{path}/")) };
        let directly = |other: &str| inside(other) && !other[path.len()..].trim_start_matches('/').contains('/');
        let still = |other: &str| {
            entries.iter().any(|entry| other == entry.path || other.starts_with(&format!("{}/", entry.path)))
        };
        // Below a folder that was opened before, everything stays until it is listed anew.
        let mut all: Vec<(String, bool)> =
            known.into_iter().filter(|(other, _)| !inside(other) || (!directly(other) && still(other))).collect();
        all.extend(entries.iter().map(|entry| (entry.path.clone(), entry.folder)));
        let open: Vec<String> =
            all.iter().filter(|(id, _)| self.tree.is_expanded(id)).map(|(id, _)| id.clone()).collect();
        all.sort_by_key(|(path, folder)| {
            let names = path.to_lowercase();
            let (above, name) =
                names.rsplit_once('/').map_or((String::new(), names.clone()), |(a, n)| (a.into(), n.into()));
            // Hidden ones come last: hardly anybody looks for `.git`.
            (path.matches('/').count(), above, name.starts_with('.'), !folder, name)
        });
        let mut tree = TreeModel::new().key(tree_key(root));
        for (id, folder) in all {
            let (above, name) = id.rsplit_once('/').map_or(("", &*id), |(above, name)| (above, name));
            let node = FileNode { name: name.to_owned(), path: id.clone(), dir: folder, data: (!folder).then_some(()) };
            let parent = Some(above).filter(|above| *above != root && !above.is_empty());
            if folder {
                tree.insert_branch(parent, id.clone(), node)
            } else {
                tree.insert(parent, id.clone(), node)
            };
        }
        open.iter().for_each(|id| tree.set_expanded(id, true));
        // The arrow keys go on from there.
        if let Some(cursor) = self.tree.cursor().filter(|id| tree.get(id).is_some()) {
            tree.select(cursor);
        }
        self.tree = tree;
    }

    fn nodes(&self) -> Vec<(String, bool)> {
        let roots: Vec<&str> = self.tree.children(None).collect();
        let nodes = roots.into_iter().flat_map(|root| self.tree.subtree(root));
        nodes.map(|node| (node.path.clone(), node.dir)).collect()
    }
}

/// Asks for the entries of the folder and of those that are open in it, where they aren't here.
pub fn need<H: DisplayHost>(s: &mut H, id: &Id) {
    let empty =
        || Folder { tree: TreeModel::new(), listed: HashMap::from([(id.1.clone(), Listed::Old)]), problem: None };
    let folder = s.display_mut().folders.0.entry(id.clone()).or_insert_with(empty);
    let old = folder.listed.iter_mut().filter(|(_, listed)| **listed == Listed::Old);
    let old: Vec<String> = old
        .map(|(path, listed)| {
            *listed = Listed::Asked;
            path.clone()
        })
        .collect();
    for path in old {
        let about = Asked::List((id.0.clone(), path.clone()));
        request(s, Command::List { directory: id.0.clone(), path }, about);
    }
}

/// The key of the element that has the keyboard while somebody goes through the tree.
pub fn tree_key(root: &str) -> String {
    format!("tree-{root}")
}

pub fn view<H: DisplayHost>(s: &H, session: &str, id: &Id) -> El {
    let look = s.look();
    let Some(folder) = s.display().folders.0.get(id) else { return col() };
    if let Some(why) = &folder.problem {
        return frame::note(look, "The folder didn't load", why);
    }
    if folder.tree.is_empty() {
        let here = folder.listed.get(&id.1) == Some(&Listed::Here);
        return frame::note(look, if here { "This folder is empty" } else { "Reading the folder…" }, "");
    }
    let (get, get_mut, toggled, shown, asked) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
    let (session, of) = (session.to_owned(), session.to_owned());
    let tree = Tree::new(
        move |s: &H| &s.display().folders.0[&get].tree,
        move |s: &mut H| &mut s.display_mut().folders.0.get_mut(&get_mut).expect("no folder is ever let go of").tree,
        FileNode::label,
    )
    .name("Files")
    .row(TreeItem::file)
    .open_on_click(true)
    .on_open(move |s: &mut H, path, tx: &mut Tx| {
        // An agent may have shown this folder.
        s.display_mut().browse.looks(&session, &shown.1);
        browse::open(s, &session, path, tx);
    })
    .on_menu(move |s: &mut H, path, at: PointerPress, tx: &mut Tx| {
        let is_folder = s.display().folders.0[&asked].tree.is_branch(path);
        menu::<H>(&of, path, is_folder, at, tx);
    })
    .on_toggle(move |s: &mut H, path, open, _: &mut Tx| {
        if open && let Some(folder) = s.display_mut().folders.0.get_mut(&toggled) {
            folder.listed.entry(path.to_owned()).or_insert(Listed::Old);
        }
    })
    .build(s, &look.kit());
    col().w_full().h_full().padding(look::space::S).child(tree.w_full().h_full())
}

/// The menu of the other mouse button on a file or a folder.
fn menu<H: DisplayHost>(session: &str, path: &str, is_folder: bool, at: PointerPress, tx: &mut Tx) {
    let menu = PopupMenu::new()
        .item(PopupItem::new("open", if is_folder { "Open as a tab" } else { "Open" }))
        .item(PopupItem::new("beside", "Open on the other side"))
        .separator()
        .item(PopupItem::new("message", "Add to the message").enabled(!is_folder))
        .item(PopupItem::new("copy", "Copy the path"));
    let (session, path) = (session.to_owned(), path.to_owned());
    tx.popup_menu(menu, at, move |s: &mut H, picked, tx: &mut Tx| {
        let how = match picked {
            Some("open") => host::Beside::Tab,
            Some("beside") => host::Beside::Side,
            Some("message") => return s.insert(&session, host::Insert::File(path), tx),
            Some("copy") => return tx.copy(path),
            _ => return,
        };
        let item = if is_folder { Item::Folder { path } } else { Item::File { path, lines: None } };
        crate::show(s, &session, item, how, tx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str) -> Entry {
        Entry { path: path.trim_end_matches('/').into(), folder: path.ends_with('/') }
    }

    #[test]
    fn a_folder_that_is_listed_again_keeps_what_is_open_below_it() {
        let id = ("/work".to_owned(), String::new());
        let mut folders = Folders::default();
        let listed = HashMap::from([(String::new(), Listed::Asked), ("src".into(), Listed::Asked)]);
        folders.0.insert(id.clone(), Folder { tree: TreeModel::new(), listed, problem: None });
        folders.listed(&id, &[entry(".git/"), entry("b.md"), entry("src/"), entry(".env"), entry("a.md")]);
        folders.listed(&("/work".into(), "src".into()), &[entry("src/lamp.rs")]);
        folders.0.get_mut(&id).unwrap().tree.set_expanded("src", true);
        let paths = |folders: &Folders| folders.0[&id].nodes().into_iter().map(|(path, _)| path).collect::<Vec<_>>();
        assert_eq!(paths(&folders), ["src", "src/lamp.rs", "a.md", "b.md", ".git", ".env"]);

        folders.0.get_mut(&id).unwrap().listed.insert(String::new(), Listed::Asked);
        folders.listed(&id, &[entry("src/"), entry("c.md")]);
        assert_eq!(paths(&folders), ["src", "src/lamp.rs", "c.md"]);
        assert!(folders.0[&id].tree.is_expanded("src"));
        // An answer that nobody waits for changes nothing.
        folders.listed(&id, &[]);
        assert_eq!(paths(&folders).len(), 3);
    }

    /// One that was open is gone. It can't be listed, and the one above is read again.
    #[test]
    fn a_folder_that_was_deleted_goes_and_the_tree_stays() {
        let id = |path: &str| ("/work".to_owned(), path.to_owned());
        let entry = |path: &str, folder| Entry { path: path.into(), folder };
        let tree = TreeModel::new();
        let listed = HashMap::from([(String::new(), Listed::Asked)]);
        let mut folders = Folders(HashMap::from([(id(""), Folder { tree, listed, problem: None })]));
        folders.listed(&id(""), &[entry("docs", true), entry("src", true)]);
        folders.open(&id(""), "docs");
        folders.0.get_mut(&id("")).unwrap().listed.insert("docs".into(), Listed::Asked);
        folders.listed(&id("docs"), &[entry("docs/a.md", false)]);

        folders.gap();
        folders.failed(&id("docs"), "There is no folder docs.");
        let folder = &folders.0[&id("")];
        assert_eq!((folder.problem.as_deref(), folder.listed.get("")), (None, Some(&Listed::Old)));
        assert_eq!(folder.listed.get("docs"), None, "it isn't asked for again");
        folders.0.get_mut(&id("")).unwrap().listed.insert(String::new(), Listed::Asked);
        folders.listed(&id(""), &[entry("src", true)]);
        assert_eq!(folders.0[&id("")].nodes(), [("src".to_owned(), true)]);
    }
}
