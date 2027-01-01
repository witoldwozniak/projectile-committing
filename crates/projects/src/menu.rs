//! Small menus that come out of a button or an icon.

use host::Place;
use look::{corner, motion, size, space, text};
use rune::{Align, El, HasPopup, Key, ScrollSpec, Side, TextEdit, Tx, col};

use crate::doing::{is_away, rests};
use crate::kept::{Dragged, Item, Target};
use crate::rename::{self, At};
use crate::{OnDisk, ProjectsHost, bits, channels, finder, general, keep, list, moves, settings, strip, task};

/// What a menu is about.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    /// By its folder on the computer.
    Project(String),
    /// What the user calls the project in this folder.
    Name(String),
    /// A folder of the strip.
    Folder(u64),
    /// A conversation or a thread.
    Channel(String),
    /// What new threads start with, in the project in this folder or in all.
    Model(Option<String>),
    /// How large everything is.
    Size,
    /// A task, by its id.
    Task(String),
    /// Whether to delete that task.
    Remove(String),
}

pub struct Menu {
    pub(crate) of: Of,
    /// The key of what it came out of.
    from: String,
    side: Side,
    /// Where it was opened with the other mouse button. The others stand beside what they came out of.
    at: Option<[f32; 2]>,
    /// The name of a folder or a project, while it is changed.
    pub(crate) name: TextEdit,
}

/// Opens the menu of `of` with the other mouse button, or with the menu key.
pub fn opens<H: ProjectsHost>(on: El, of: Of, from: String, side: Side) -> El {
    on.on_secondary_press(move |s: &mut H, at, tx: &mut Tx| {
        open(s, of.clone(), from.clone(), side, tx);
        if let Some(menu) = &mut s.projects_mut().menu {
            menu.at = Some([at.x, at.y]);
        }
    })
}

pub fn open<H: ProjectsHost>(s: &mut H, of: Of, from: String, side: Side, tx: &mut Tx) {
    // One that the server doesn't have yet has no name that could be changed, and nothing to archive.
    if matches!(&of, Of::Channel(session) if s.store().session(session).is_none()) {
        return;
    }
    if let Of::Task(id) = &of {
        task::sees(s, id);
    }
    let name = match &of {
        Of::Folder(id) => folder_name(s, *id),
        Of::Name(home) => s.store().projects.short_name(home).to_owned(),
        _ => String::new(),
    };
    let mut name = TextEdit::new(&name);
    if matches!(of, Of::Name(_)) {
        // What is typed takes the place of the old one.
        name.anchor = 0;
        tx.focus_when_shown("menu-name", true);
    }
    s.projects_mut().menu = Some(Menu { of, from, side, at: None, name });
}

fn folder_name<H: ProjectsHost>(s: &H, id: u64) -> String {
    s.projects().kept().folders.get(&id).map(|folder| folder.name.clone()).unwrap_or_default()
}

/// The button that opens the menu of `of` below itself.
pub fn button<H: ProjectsHost>(button: El, of: Of, key: &str) -> El {
    let from = key.to_owned();
    button.has_popup(HasPopup::Menu).on_press(move |s: &mut H, tx: &mut Tx| {
        open(s, of.clone(), from.clone(), Side::Bottom, tx);
    })
}

pub fn view<H: ProjectsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let menu = s.projects().menu.as_ref()?;
    let mut rows: Vec<El> = Vec::new();
    let mut item = |key: &str, words: &str, act: Act<H>| {
        let row = bits::pressable(look, format!("menu-{key}"), words)
            .role("menuitem")
            .w_full()
            .h(look.row)
            .px(space::S)
            .hover(look.selected)
            .child(bits::body(look, words).nowrap())
            .on_press(move |s: &mut H, tx: &mut Tx| {
                s.projects_mut().menu = None;
                act(s, tx);
            });
        rows.push(row);
    };
    match &menu.of {
        Of::Project(home) => {
            let folder = home.clone();
            item("new", "New channel", Box::new(move |s, tx| s.go(Place::New(folder.clone()), tx)));
            if let Some(words) = general::afresh(s, home) {
                let folder = home.clone();
                item("afresh", &words, Box::new(move |s, tx| s.go(Place::Afresh(folder.clone()), tx)));
            }
            let folder = home.clone();
            let act = move |s: &mut H, tx: &mut Tx| s.go(Place::Setup(Some(folder.clone())), tx);
            item("setup", "Environment", Box::new(act));
            let muted = s.settings().muted.contains(home);
            let folder = home.clone();
            let words = if muted { "Speak up again" } else { "Mute" };
            item("mute", words, Box::new(move |s, _| mute(s, &folder, !muted)));
            let spots = s.projects().kept().shown(s.store().projects.order());
            let place = |spot: &Item| match spot {
                Item::Project(project) => project == home,
                Item::Folder(folder) => folder.projects.contains(home),
            };
            let what = Dragged::Project(home.clone());
            if let Some(at) = spots.iter().position(place) {
                if let Item::Folder(folder) = &spots[at] {
                    let what = what.clone();
                    let out = Target::between(&spots, at + 1);
                    item("take-out", "Take out of the folder", Box::new(move |s, _| strip::land(s, &what, &out)));
                    // A finger has no other mouse button for the folder's own menu.
                    let (id, from, side) = (folder.id, menu.from.clone(), menu.side);
                    let act = move |s: &mut H, tx: &mut Tx| open(s, Of::Folder(id), from.clone(), side, tx);
                    item("folder", "The folder: name, place, take apart", Box::new(act));
                } else {
                    moves(&mut item, &what, at, &spots);
                    if at > 0 {
                        let onto = match &spots[at - 1] {
                            Item::Project(above) => Target::With(above.clone()),
                            Item::Folder(folder) => Target::within(folder, folder.projects.len()),
                        };
                        let what = what.clone();
                        let words = "Put into a folder with the one above";
                        item("group", words, Box::new(move |s, _| strip::land(s, &what, &onto)));
                    }
                }
            }
            let (folder, from, side) = (home.clone(), menu.from.clone(), menu.side);
            let act = move |s: &mut H, tx: &mut Tx| open(s, Of::Name(folder.clone()), from.clone(), side, tx);
            item("rename", "Rename\u{2026}", Box::new(act));
            // The folder and the pictures are on the computer of the harness.
            if s.same_folders() {
                match s.folder_is(home) {
                    OnDisk::Gone => {
                        let folder = home.clone();
                        let act = move |s: &mut H, tx: &mut Tx| finder::find_again(s, moves::of(s, &folder), tx);
                        item("find-again", "Show where it is now\u{2026}", Box::new(act));
                    }
                    OnDisk::There { git: false } => {
                        let folder = home.clone();
                        item(
                            "start-git",
                            "Start Git",
                            Box::new(move |s: &mut H, _: &mut Tx| list::start_git(s, &folder)),
                        );
                    }
                    OnDisk::There { git: true } | OnDisk::Unknown => {}
                }
                let folder = home.clone();
                let act = move |s: &mut H, tx: &mut Tx| list::pick_picture(s, folder.clone(), tx);
                item("picture", "Choose a picture\u{2026}", Box::new(act));
                if s.projects().kept().pictures.contains_key(home) {
                    let folder = home.clone();
                    let act = move |s: &mut H, _: &mut Tx| s.take_picture(&folder, None);
                    item("own-picture", "Use its own picture again", Box::new(act));
                }
                let folder = home.clone();
                let act = move |s: &mut H, tx: &mut Tx| list::open_folder(s, &folder, tx);
                item("open-folder", "Open the folder", Box::new(act));
            }
            let folder = home.clone();
            let act = move |s: &mut H, tx: &mut Tx| list::remove(s, &folder, tx);
            item("remove", "Remove from the list", Box::new(act));
        }
        Of::Name(home) => {
            let own = s.store().projects.own_name(home);
            if s.store().projects.short_name(home) != own {
                let folder = home.clone();
                let words = format!("Call it \u{201c}{own}\u{201d} again");
                item("own-name", &words, Box::new(move |s, _| list::rename(s, &folder, "")));
            }
        }
        Of::Folder(id) => {
            let id = *id;
            let spots = s.projects().kept().shown(s.store().projects.order());
            let at = spots.iter().position(|spot| matches!(spot, Item::Folder(folder) if folder.id == id));
            if let Some(at) = at {
                moves(&mut item, &Dragged::Folder(id), at, &spots);
            }
            item(
                "apart",
                "Take the folder apart",
                Box::new(move |s, _| {
                    let known = s.store().projects.order().to_vec();
                    keep(s, |kept| kept.ungroup(&known, id));
                }),
            );
        }
        Of::Channel(session) => {
            let (id, from) = (session.clone(), menu.from.clone());
            let act = move |s: &mut H, tx: &mut Tx| rename::begin(s, &id, At::Channels, Some(from.clone()), tx);
            item("rename", "Rename…", Box::new(act));
            // The setting shows it everywhere.
            if !s.settings().show_work {
                let (id, shown) = (session.clone(), s.shows_work(session));
                let words = if shown { "Show only the messages" } else { "Show all work" };
                item("work", words, Box::new(move |s, _| s.show_work(&id, !shown)));
            }
            let info = s.store().session(session);
            // The main channel is always there. It can only begin afresh.
            let leads = s.leads(session) == Some(true);
            let home = info.filter(|_| leads).map(|info| s.store().projects.home(info).to_owned());
            if let Some((home, words)) =
                home.and_then(|home| Some((general::afresh(s, &home)?, home)).map(|(w, h)| (h, w)))
            {
                item("afresh", &words, Box::new(move |s, tx| s.go(Place::Afresh(home.clone()), tx)));
            }
            // One that is working or needs the user can't go out of sight.
            if let Some(info) = info.filter(|_| !leads && rests(s, session)) {
                let (id, away) = (session.clone(), is_away(s, info));
                let act: Act<H> = if away {
                    Box::new(move |s, tx| channels::put(s, &id, false, tx))
                } else {
                    Box::new(move |s, tx| channels::archive(s, &id, tx))
                };
                item("put", if away { "Restore" } else { "Archive" }, act);
            }
        }
        Of::Task(id) => task::offers(s, id, &mut item),
        Of::Remove(id) => task::asks_to_remove(s, id, &mut item),
        Of::Size => {
            for (at, (_, words)) in settings::SIZES.iter().enumerate() {
                item(&format!("size-{at}"), words, Box::new(move |s, _| settings::pick_size(s, at)));
            }
        }
        Of::Model(home) => {
            for (at, (words, choice)) in settings::offers(s, home.as_ref()).into_iter().enumerate() {
                let home = home.clone();
                let act = move |s: &mut H, _: &mut Tx| settings::pick(s, home.clone(), choice.clone());
                item(&format!("model-{at}"), &words, Box::new(act));
            }
        }
    }
    let of = menu.of.clone();
    let says = match menu.of {
        Of::Folder(_) => Some("The folder's name"),
        Of::Name(_) => Some("The project's name in this app"),
        _ => None,
    };
    let name = says.map(|says| {
        rune::text_input(&menu.name, text::BODY)
            .key("menu-name")
            .label(says)
            .placeholder("Name", look.muted)
            .color(look.text)
            .caret(look.text, look.accent)
            .w_full()
            .h(look.row)
            .align_y(Align::Center)
            .px(space::S)
            .mb(space::XS)
            .radius(corner::ROW)
            .fill(look.sunken)
            // A letter can be on its way while the menu closes, or another one opens.
            .on_edit_opt(move |s: &mut H| {
                s.projects_mut().menu.as_mut().filter(|menu| menu.of == of).map(|menu| &mut menu.name)
            })
            .on_input_key(|s: &mut H, ev, _: &mut Tx| {
                let renames = matches!(&s.projects().menu, Some(Menu { of: Of::Name(_), .. }));
                let leaves = renames && ev.key == Key::Escape;
                if leaves {
                    s.projects_mut().menu = None;
                }
                leaves
            })
            .on_submit(|s: &mut H, _: &mut Tx| close(s))
    });
    let place = col().key("menu");
    let place = match menu.at {
        Some([x, y]) => place.anchored_rect([x, y, 0.0, 0.0], Side::Bottom, Align::Start, 0.0),
        None => place.anchored(menu.from.clone(), menu.side, Align::Start, space::XS),
    };
    let view = place
        .role("menu")
        .label("Menu")
        .focus_group()
        .min_w(200.0)
        .max_h(420.0)
        .scroll(ScrollSpec::default())
        .padding(space::XS)
        .radius(corner::MENU)
        .fill(look.raised)
        .border(size::LINE, look.line)
        .transition(motion::arrive())
        .focus_return(menu.from.clone())
        .modal(true, close::<H>)
        .children(name)
        .children(rows);
    Some(view)
}

/// What a row of the menu does.
pub(crate) type Act<H> = Box<dyn Fn(&mut H, &mut Tx)>;
pub(crate) type Add<'a, H> = dyn FnMut(&str, &str, Act<H>) + 'a;

fn moves<H: ProjectsHost>(item: &mut Add<H>, what: &Dragged, at: usize, spots: &[Item]) {
    if at > 0 {
        let (what, to) = (what.clone(), Target::between(spots, at - 1));
        item("up", "Move up", Box::new(move |s, _| strip::land(s, &what, &to)));
    }
    if at + 1 < spots.len() {
        let (what, to) = (what.clone(), Target::between(spots, at + 2));
        item("down", "Move down", Box::new(move |s, _| strip::land(s, &what, &to)));
    }
}

/// Closes it. A folder or a project that was given a name keeps it.
fn close<H: ProjectsHost>(s: &mut H) {
    let Some(Menu { of, name, .. }) = s.projects_mut().menu.take() else { return };
    let name = name.text.trim().to_owned();
    match of {
        Of::Folder(id) if name != folder_name(s, id) => {
            keep(s, |kept| kept.folder(id, |folder| folder.name = name));
        }
        Of::Name(home) if !name.is_empty() && name != s.store().projects.short_name(&home) => {
            list::rename(s, &home, &name)
        }
        _ => {}
    }
}

/// A muted project makes no notes and no sounds, and its icon only says that it waits.
pub fn mute<H: ProjectsHost>(s: &mut H, home: &str, muted: bool) {
    let mut settings = s.settings().clone();
    if muted {
        settings.muted.insert(home.to_owned());
    } else {
        settings.muted.remove(home);
    }
    s.change_settings(settings);
}
