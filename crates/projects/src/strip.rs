//! The strip of projects on the far left: home, one icon for each project, and folders of them. Icons are dragged between
//! others to move them, and onto another to put both into a folder.

use std::collections::HashMap;

use host::Place;
use look::{Look, Ringed, corner, motion, size, space};
use rune::{El, PayloadHoverPhase, ScrollSpec, Side, Tx, col, el, row};

use crate::bits::{self, Scrolled, count};
use crate::doing::{Sum, goings, sums};
use crate::finder;
use crate::kept::{Dragged, Folder, Item, Target};
use crate::menu::{self, Of};
use crate::{OnDisk, ProjectsHost, icons, keep, open, travel};

/// The height that each icon has for itself.
const SLOT: f32 = size::PROJECT + space::S;
/// How close to the edge of a slot still means "beside it".
const EDGE: f32 = SLOT / 4.0;
/// The room that opens where a dragged icon will land.
const GAP: f32 = 14.0;

/// What is dragged right now, and where it would land.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub what: Dragged,
    pub over: Option<Target>,
}

pub fn view<H: ProjectsHost>(s: &H) -> El {
    let look = s.look();
    let spots = shown(s);
    let sums = sums(s, &goings(s));
    let here = open(s);
    let strip = Strip { s, look, sums: &sums, here: here.as_deref(), drag: s.projects().drag.as_ref() };
    let mut icons: Vec<El> = Vec::new();
    // What waits, with the middle of its icon, to point to it when it is out of sight.
    let mut waits: Vec<(String, f32)> = Vec::new();
    let mut top = 0.0;
    for (at, spot) in spots.iter().enumerate() {
        let rows: Vec<(String, usize)> = match spot {
            Item::Project(home) => vec![(format!("project-{home}"), strip.waits(home))],
            Item::Folder(folder) => {
                let inside = folder.projects.iter();
                let all = inside.clone().map(|home| strip.waits(home)).sum();
                let head = (format!("folder-{}", folder.id), if folder.open { 0 } else { all });
                let inside = inside.filter(|_| folder.open).map(|home| (format!("project-{home}"), strip.waits(home)));
                std::iter::once(head).chain(inside).collect()
            }
        };
        for (nth, (key, count)) in rows.into_iter().enumerate() {
            if count > 0 {
                waits.push((key, top + SLOT * (nth as f32 + 0.5)));
            }
        }
        top += height(spot);
        icons.extend(strip.gap(&Target::between(&spots, at)));
        icons.push(match spot {
            Item::Project(home) => strip.project(home),
            Item::Folder(folder) => strip.folder(folder),
        });
    }
    icons.extend(strip.gap(&Target::between(&spots, spots.len())));
    let list = col().key("strip-list").w_full().motion(motion::ASIDE).children(icons);
    let list = takes(list, aimed::<H>);
    let add = bits::pressable(look, "add-project", "Open a folder as a project")
        .size(size::PROJECT, size::PROJECT)
        .center()
        .radius(corner::PROJECT)
        .fill(look.raised)
        .hover(look.selected)
        .help("Open a folder as a project")
        .help_side(Side::Right)
        .child(bits::glyph(look, &bits::PLUS, 22.0))
        .on_press(|s: &mut H, tx: &mut Tx| finder::add(s, tx));
    let at_home = s.place() == Place::Home;
    let start = el()
        .size(size::PROJECT, size::PROJECT)
        .center()
        .radius(corner::PROJECT)
        .fill(if at_home { look.accent } else { look.raised })
        .child(bits::glyph(look, &bits::HOME, 22.0).color(look.text));
    let (all, unsure) = (crate::waiting(s), crate::waiting_unsure(s));
    let says = crate::waiting_words(s).map_or_else(|| "Home".to_owned(), |words| format!("Home: {words}"));
    let start = strip
        .slot("to-home", &says, at_home, Mark { waits: all, unsure, news: false }, start)
        .on_press(|s: &mut H, tx: &mut Tx| s.go(Place::Home, tx));
    let line = || el().w(34.0).h(size::LINE).my(space::XS).shrink_by(0.0).fill(look.line);
    // What is dropped up here comes first.
    let top = col().key("strip-top").w_full().shrink_by(0.0).items_center().pt(space::XS).child(start).child(line());
    let scrolls = col()
        .key("strip-scroll")
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .on_scroll_offset_state(|s: &mut H, at, _| s.projects_mut().strip_at = Some(Scrolled::of(at)))
        .child(list)
        .child(row().w_full().h(SLOT).center().child(add));
    col()
        .key("strip")
        .role("navigation")
        .label("Projects")
        .focus_group()
        .w(size::STRIP)
        .h_full()
        .shrink_by(0.0)
        .items_center()
        .fill(look.side)
        .child(takes(top, |s: &H, _| Some(Target::between(&shown(s), 0))))
        .child(bits::with_edges::<H>(look, "strip", scrolls, s.projects().strip_at, &waits))
        .child(line())
        .child(page(s, "to-usage", "Usage", &bits::USAGE, Place::Usage))
        .child(page(s, "to-settings", "Settings", &bits::SETTINGS, Place::Settings))
}

/// A button for one of the pages, at the bottom, where it is on every page.
fn page<H: ProjectsHost>(s: &H, key: &str, says: &str, glyph: &'static rune::Icon, to: Place) -> El {
    let look = s.look();
    let here = s.place() == to;
    let button = bits::pressable(look, key, says)
        .a11y_selected(here)
        .size(size::PROJECT, look.row)
        .shrink_by(0.0)
        .mb(space::XS)
        .center()
        .help(says.to_owned())
        .help_side(Side::Right)
        .child(bits::glyph(look, glyph, 22.0).color(if here { look.text } else { look.muted }))
        .on_press(move |s: &mut H, tx: &mut Tx| s.go(to.clone(), tx));
    if here { button.fill(look.selected) } else { button }
}

/// What an icon says without words.
#[derive(Clone, Copy, Default)]
struct Mark {
    /// So many things wait for the user. The number stands on the icon, whatever else it shows.
    waits: usize,
    /// There may be more of them.
    unsure: bool,
    news: bool,
}

struct Strip<'a, H> {
    s: &'a H,
    look: &'a Look,
    sums: &'a HashMap<String, Sum>,
    here: Option<&'a str>,
    drag: Option<&'a Drag>,
}

impl<H: ProjectsHost> Strip<'_, H> {
    fn waits(&self, home: &str) -> usize {
        self.sums.get(home).map_or(0, |sum| sum.waits)
    }

    /// What a project says. A muted one says only that it waits.
    fn sum(&self, home: &str) -> Sum {
        let sum = self.sums.get(home).copied().unwrap_or_default();
        if self.s.settings().muted.contains(home) { Sum { waits: sum.waits, ..Sum::default() } } else { sum }
    }

    fn slot(&self, key: &str, says: &str, here: bool, says_too: Mark, icon: El) -> El {
        let look = self.look;
        let corner = |mark: El| el().pin(None, None, Some(6.0), Some(0.0)).child(mark);
        let badge = match says_too {
            Mark { waits, unsure, .. } if waits > 0 || unsure => {
                Some(corner(bits::badge(look, waits, unsure).key(format!("{key}-waits"))))
            }
            // The bar on the left says already that it is open.
            Mark { news: true, .. } if here => {
                let dot =
                    el().size(14.0, 14.0).radius(7.0).fill(look.text).border(2.0, look.side).key(format!("{key}-dot"));
                Some(corner(dot))
            }
            _ => None,
        };
        let mark = if here {
            size::PROJECT
        } else if says_too.news {
            space::S
        } else {
            0.0
        };
        let name = match (here, says_too.news) {
            (true, _) => "here",
            (false, true) => "news",
            (false, false) => "bar",
        };
        let mark = el()
            .key(format!("{key}-{name}"))
            .w(4.0)
            .h(mark)
            .corners([0.0, 3.0, 3.0, 0.0])
            .fill(look.text)
            .motion(motion::TOUCH);
        // It glides here from the button before.
        let mark = match travel::now(self.s).filter(|_| here).and_then(|travel| travel.bar) {
            Some(far) => motion::moves(mark, -far),
            None => mark,
        };
        let mark = col().absolute(0.0, 0.0).h(SLOT).justify_center().child(mark);
        let slot = row()
            .key(key.to_owned())
            .role("button")
            .label(says.to_owned())
            .focusable(true)
            .a11y_selected(here)
            .help(says.to_owned())
            .help_side(Side::Right)
            .w(size::STRIP)
            .h(SLOT)
            .shrink_by(0.0)
            .center()
            .ring_inside(look)
            .press_scale(motion::PRESSED)
            .child(icon)
            .child(mark)
            .children(badge);
        if here { slot.landmark_entry() } else { slot }
    }

    fn project(&self, home: &str) -> El {
        let look = self.look;
        let name = self.s.store().projects.name(home);
        let sum = self.sum(home);
        let muted = self.s.settings().muted.contains(home);
        let news = sum.news();
        let gone = self.s.folder_is(home) == OnDisk::Gone;
        let says = match (news, muted) {
            _ if gone => format!("{name}: its folder can't be found"),
            (true, _) => format!("{name}: {}", sum.words()),
            (false, true) => format!("{name}, muted"),
            (false, false) => name.to_owned(),
        };
        let dragged = Dragged::Project(home.to_owned());
        let icon = icons::icon(self.s, home, size::PROJECT);
        let icon = if muted || gone { icon.opacity(0.5) } else { icon };
        let icon = if self.aims(&Target::With(home.to_owned())) { icon.border(2.0, look.text) } else { icon };
        let (key, folder) = (format!("project-{home}"), home.to_owned());
        // What is new in the open project stands in its channels, beside it.
        let here = self.here == Some(home);
        let slot =
            self.slot(&key, &says, here, Mark { waits: sum.waits, news: news && !here, ..Mark::default() }, icon);
        // Two projects can have the same name, and the folder tells them apart.
        let slot = slot.help(format!("{says} ({home})"));
        let slot = self.dragging(slot, dragged);
        menu::opens::<H>(slot, Of::Project(home.to_owned()), key, Side::Right)
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(Place::Project(folder.clone()), tx))
    }

    fn folder(&self, folder: &Folder) -> El {
        let look = self.look;
        let mut sum = Sum::default();
        folder.projects.iter().for_each(|home| sum.add(self.sum(home)));
        let key = format!("folder-{}", folder.id);
        let name = name(folder);
        let says = if folder.open { format!("{name}, open") } else { format!("{name}: {}", sum.words()) };
        let here = !folder.open && folder.projects.iter().any(|home| self.here == Some(home));
        let aimed =
            matches!(self.drag, Some(Drag { over: Some(Target::Within { folder: id, .. }), .. }) if *id == folder.id);
        let ground = look.link.alpha(if aimed { 0.22 } else { 0.1 });
        let icon = el().size(size::PROJECT, size::PROJECT).radius(corner::PROJECT).center();
        let icon = if folder.open {
            icon.child(bits::glyph(look, &bits::FOLDER, 22.0).color(look.link))
        } else {
            let small = folder.projects.iter().take(4).map(|home| icons::icon(self.s, home, 17.0));
            icon.fill(ground).child(row().flex_wrap().w(37.0).gap(3.0).children(small))
        };
        let id = folder.id;
        // The open project's own news stand in its channels.
        let others = folder.projects.iter().filter(|home| self.here != Some(home)).any(|home| self.sum(home).news());
        let mark =
            if folder.open { Mark::default() } else { Mark { waits: sum.waits, news: others, ..Mark::default() } };
        let head = self.slot(&key, &says, here, mark, icon).expanded(folder.open);
        let head = self.dragging(head, Dragged::Folder(id));
        let head = menu::opens::<H>(head, Of::Folder(id), key, Side::Right).on_press(move |s: &mut H, _: &mut Tx| {
            keep(s, |kept| kept.folder(id, |folder| folder.open = !folder.open))
        });
        if !folder.open {
            return head;
        }
        let mut inside = Vec::new();
        for (at, home) in folder.projects.iter().enumerate() {
            inside.extend(self.gap(&Target::within(folder, at)));
            inside.push(self.project(home));
        }
        inside.extend(self.gap(&Target::within(folder, folder.projects.len())));
        let ground = el().pin(Some(8.0), Some(2.0), Some(8.0), Some(2.0)).radius(corner::PROJECT).fill(ground);
        col().key(format!("folder-{id}-open")).w_full().child(ground).child(head).children(inside)
    }

    fn dragging(&self, slot: El, what: Dragged) -> El {
        let slot = if self.drag.is_some_and(|drag| drag.what == what) { slot.opacity(0.35) } else { slot };
        let starts = what.clone();
        slot.drag_payload(what)
            .on_payload_drag_start(move |s: &mut H, _, _| {
                let what = starts.clone();
                s.projects_mut().drag = Some(Drag { what, over: None });
            })
            .on_payload_drag_end(|s: &mut H, _, _| s.projects_mut().drag = None)
    }

    fn aims(&self, target: &Target) -> bool {
        self.drag.and_then(|drag| drag.over.as_ref()) == Some(target)
    }

    /// The room for what is dragged, at `target`.
    fn gap(&self, target: &Target) -> Option<El> {
        let line = || el().w(size::PROJECT).h(2.0).radius(1.0).fill(self.look.text);
        self.aims(target).then(|| row().key("lands-here").w_full().h(GAP).center().child(line()))
    }
}

/// What the folder is called: the name that the user gave it, or the number of projects.
pub fn name(folder: &Folder) -> String {
    let given = folder.name.trim();
    if given.is_empty() { count(folder.projects.len(), "project", "projects") } else { given.to_owned() }
}

fn shown<H: ProjectsHost>(s: &H) -> Vec<Item> {
    s.projects().kept().shown(s.store().projects.order())
}

/// Lets icons be dropped on `on`. `aim` says where they land, for a `y` in it.
fn takes<H: ProjectsHost>(on: El, aim: fn(&H, f32) -> Option<Target>) -> El {
    on.accepts_payload(|_: &H, payload| payload.is::<Dragged>())
        .on_payload_hover(move |s: &mut H, hover, _| {
            let over = match (hover.phase(), hover.point()) {
                (PayloadHoverPhase::Leave, _) | (_, None) => None,
                (_, Some(point)) => aim(s, point.y),
            };
            if let Some(drag) = &mut s.projects_mut().drag {
                drag.over = over;
            }
        })
        .on_payload_drop_as(move |s: &mut H, what: &Dragged, point, _| {
            if let Some(target) = aim(s, point.y) {
                land(s, what, &target);
            }
        })
}

/// Where the pointer aims at `y` in the list, with the room that is open there right now left out.
fn aimed<H: ProjectsHost>(s: &H, mut y: f32) -> Option<Target> {
    let drag = s.projects().drag.as_ref()?;
    let spots = shown(s);
    if let Some(over) = &drag.over
        && let Some(gap) = gap_at(&spots, over)
        && y > gap
    {
        if y < gap + GAP {
            return drag.over.clone();
        }
        y -= GAP;
    }
    Some(target_at(&spots, y, &drag.what))
}

pub(crate) fn land<H: ProjectsHost>(s: &mut H, what: &Dragged, target: &Target) {
    let (known, id) = (s.store().projects.order().to_vec(), s.now() as u64);
    keep(s, |kept| kept.put(&known, what, target, id));
}

/// How far down the icon of the project `home` stands in the list, or that of its folder when that is closed.
pub fn lies<H: ProjectsHost>(s: &H, home: &str) -> Option<f32> {
    let mut top = 0.0;
    for spot in shown(s) {
        match &spot {
            Item::Project(one) if one == home => return Some(top),
            Item::Folder(folder) => {
                if let Some(at) = folder.projects.iter().position(|one| one == home) {
                    return Some(if folder.open { top + SLOT * (at + 1) as f32 } else { top });
                }
            }
            Item::Project(_) => {}
        }
        top += height(&spot);
    }
    None
}

/// The same for the icon of Home, which stands above the list and doesn't scroll with it.
pub fn home_lies<H: ProjectsHost>(s: &H) -> f32 {
    s.projects().strip_at.map_or(0.0, |at| at.top) - SLOT - size::LINE - 2.0 * space::XS
}

fn height(spot: &Item) -> f32 {
    match spot {
        Item::Folder(folder) if folder.open => SLOT * (1 + folder.projects.len()) as f32,
        _ => SLOT,
    }
}

fn gap_at(spots: &[Item], target: &Target) -> Option<f32> {
    let above = |at: usize| spots[..at].iter().map(height).sum::<f32>();
    match target {
        Target::Between { .. } => (0..=spots.len()).find(|at| Target::between(spots, *at) == *target).map(above),
        Target::Within { folder: id, .. } => spots.iter().enumerate().find_map(|(at, spot)| match spot {
            Item::Folder(folder) if folder.id == *id && folder.open => {
                let place = (0..=folder.projects.len()).find(|place| Target::within(folder, *place) == *target)?;
                Some(above(at) + SLOT * (1 + place) as f32)
            }
            _ => None,
        }),
        Target::With(_) => None,
    }
}

fn target_at(spots: &[Item], y: f32, what: &Dragged) -> Target {
    let mut top = 0.0;
    for (at, spot) in spots.iter().enumerate() {
        let (inside, tall) = (y - top, height(spot));
        top += tall;
        if inside >= tall {
            continue;
        }
        let half = Target::between(spots, if inside < tall / 2.0 { at } else { at + 1 });
        let Dragged::Project(dragged) = what else { return half };
        return match spot {
            // Nothing is above the first one to aim at, so half of it means "before it".
            _ if inside < if at == 0 { SLOT / 2.0 } else { EDGE } => Target::between(spots, at),
            Item::Project(home) if home == dragged => half,
            // Half of the first one is taken, so the edge of the next one has to do for "after it".
            Item::Project(_) if at > 0 && inside > SLOT - EDGE => Target::between(spots, at + 1),
            Item::Project(home) => Target::With(home.clone()),
            Item::Folder(folder) if at > 0 && !folder.open && inside > SLOT - EDGE => Target::between(spots, at + 1),
            Item::Folder(folder) if inside < SLOT => Target::within(folder, folder.projects.len()),
            Item::Folder(folder) => Target::within(folder, ((inside - SLOT) / SLOT).round() as usize),
        };
    }
    Target::between(spots, spots.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_of_an_icon_groups_and_its_edges_move() {
        let folder = |id, open| Folder { id, name: String::new(), open, projects: vec!["b".into(), "c".into()] };
        let spots = [Item::Project("a".into()), Item::Folder(folder(1, true)), Item::Folder(folder(2, false))];
        let inside = |id, at| {
            let Item::Folder(folder) = &spots[id] else { panic!("no folder is there") };
            Target::within(folder, at)
        };
        let at = |y: f32| target_at(&spots, y * SLOT, &Dragged::Project("d".into()));
        assert_eq!(at(0.1), Target::between(&spots, 0));
        assert_eq!(at(0.45), Target::between(&spots, 0), "the first one can be aimed at from afar");
        assert_eq!(at(0.55), Target::With("a".into()));
        assert_eq!(at(0.95), Target::With("a".into()), "all of its lower half groups");
        assert_eq!(at(1.1), Target::between(&spots, 1));
        assert_eq!(at(1.5), inside(1, 2), "on the open folder itself");
        assert_eq!(at(2.2), inside(1, 0));
        assert_eq!(at(3.1), inside(1, 1));
        assert_eq!(at(3.9), inside(1, 2));
        assert_eq!(at(4.5), inside(2, 2));
        assert_eq!(at(4.9), Target::between(&spots, 3));
        assert_eq!(at(9.0), Target::between(&spots, 3));
        let folder = |y: f32| target_at(&spots, y * SLOT, &Dragged::Folder(2));
        assert_eq!((folder(0.4), folder(3.0)), (Target::between(&spots, 0), Target::between(&spots, 2)));
    }
}
