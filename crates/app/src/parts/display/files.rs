//! The files on the canvas, until our own viewer shows them. OpenCode's viewer reads, draws and follows them, and this is what it asks of this app.

use std::collections::HashMap;
use std::time::Duration;

use opencode_feature_files::data::{OPEN_TAB_KEY, file_tab_id, file_tab_path};
use opencode_feature_files::host::MenuPick;
use opencode_feature_files::links::{Link, classify};
use opencode_feature_files::markdown::shows_rendered;
use opencode_feature_files::{
    FilesHost, FilesPane, open_workspace_file_source, open_workspace_file_viewer, toggle_rendered, watch,
};
use opencode_kernel::{AppEnv, AppFeedback};
use opencode_kit::client::Server;
use opencode_ui::popup::{self, Menu};
use rune::{PopupAnchor, Tx, Waker};

use display::{Ask, Canvas};

use crate::app::{App, Page, now_ms};

/// How many lines the viewer draws as one row of its list (`opencode_code_view::prepared::BAND_LINES`).
const BAND_LINES: u32 = 18;
/// How many names the row of a line may have.
const PLACES: usize = 2;

#[derive(Clone, Copy, PartialEq)]
struct Placed {
    /// When the agent last showed it ([`display::Pane`]).
    shown: u64,
    /// The agent named lines of it.
    lines: bool,
}

struct Aim {
    line: u32,
    /// How many of the [`places`] were tried. `None` until the viewer has the file.
    tried: Option<usize>,
}

#[derive(Default)]
pub struct Files {
    pub pane: FilesPane,
    /// What the viewer was told to show, by session and file.
    placed: HashMap<String, HashMap<String, Placed>>,
    /// The lines to look at that weren't scrolled to yet, by session and file.
    aims: HashMap<(String, String), Aim>,
}

/// Where the viewer may draw `line`: in a list of rows with [`BAND_LINES`] lines each, inside an element that is named
/// after the line's identity. A row is named after its first line's identity instead of its number once the file changed
/// all of it, and only the viewer knows which rows those are. Scrolling to a name that isn't there does nothing.
fn places(line: u32, identity: impl Fn(u32) -> u32) -> [String; PLACES] {
    let row = (line - 1) / BAND_LINES;
    let inside = format!("cr{}/cl{line}", identity(line));
    [format!("cb{row}/{inside}"), format!("cbn{}/{inside}", identity(row * BAND_LINES + 1))]
}

/// Whether `link` starts at the file it is in. A colon makes a scheme or a machine of what is before it, unless only the
/// numbers of lines follow: `../src/app.rs:12`.
fn is_relative(link: &str) -> bool {
    let path = link.trim_end_matches(|c: char| c.is_ascii_digit() || ":-,".contains(c));
    !path.starts_with(['/', '~']) && !path.contains(':')
}

impl Files {
    /// OpenCode's icons and rows ask for it to draw again.
    pub fn attach(&mut self, waker: &Waker) {
        self.pane.set_waker(waker.clone());
    }
}

impl App {
    /// Opens in the viewer what is new on the open canvas, at the lines the agent named.
    pub fn place_files(&mut self, tx: &mut Tx) -> bool {
        if self.page == Page::Start {
            return false;
        }
        let session = self.here().to_owned();
        let Some(canvas) = self.display.state.canvases.get(&session) else { return false };
        let panes: Vec<_> = canvas.panes().into_iter().cloned().collect();
        let placed = self.display.files.placed.entry(session.clone()).or_default();
        placed.retain(|file, _| panes.iter().any(|pane| pane.file == *file));
        self.display.files.aims.retain(|(aimed, file), _| *aimed != session || placed.contains_key(file));
        let mut new = Vec::new();
        for pane in panes {
            let now = Placed { shown: pane.shown, lines: pane.lines.is_some() };
            let before = placed.insert(pane.file.clone(), now);
            if before != Some(now) {
                new.push((pane, before.is_some_and(|before| before.lines)));
            }
        }
        // The viewer says of each that it opens, as if the person had followed a link to it.
        let canvas_first = self.projects.canvas_first;
        for (pane, had_lines) in &new {
            let file = (session.clone(), pane.file.clone());
            // Formatted text has no lines, so a file shows its source when the agent named some.
            if let Some((line, _)) = pane.lines {
                open_workspace_file_source(self, &session, &pane.file, false, pane.lines, false, tx);
                self.display.files.aims.insert(file, Aim { line, tried: None });
            } else {
                open_workspace_file_viewer(self, &session, &pane.file, false, None, false, tx);
                self.display.files.aims.remove(&file);
                if *had_lines && !shows_rendered(self.display.files.pane.session_or_empty(&session), &pane.file) {
                    toggle_rendered(self, &session, &pane.file, tx);
                }
            }
        }
        self.projects.canvas_first = canvas_first;
        !new.is_empty()
    }

    /// Scrolls to the lines the agent named. The viewer does it as if no line above them wrapped, so it lands far from
    /// them in a narrow pane. This names the line itself.
    pub fn aim_files(&mut self, tx: &mut Tx) {
        let Files { pane, aims, .. } = &mut self.display.files;
        aims.retain(|(session, file), aim| {
            let Some(doc) = pane.sessions.get(session).and_then(|files| files.docs.get(file)) else { return true };
            if doc.content().is_loading() {
                return true;
            }
            // One in each frame, because the last one that is asked for in a frame wins, there or not. The viewer's own
            // scrolling is in the frame before.
            let next = aim.tried.map_or(0, |tried| tried + 1);
            if let Some(tried) = aim.tried
                && doc.content().is_text()
            {
                let last = u32::try_from(doc.line_count()).unwrap_or(u32::MAX).max(1);
                let line = aim.line.clamp(1, last);
                let place = places(line, |line| doc.line_id(line))[tried].clone();
                tx.scroll_center_in_instant(format!("file-code-{session}-{file}-scroll"), place);
            }
            aim.tried = Some(next);
            let more = next < PLACES;
            if more {
                tx.wake_after(Duration::ZERO);
            }
            more
        });
    }

    /// The server's events come in again: changes to files may have been missed.
    pub fn follow_files_again(&mut self) {
        watch::connected(self);
        watch::reread(self);
    }

    pub fn forget_files(&mut self, session: &str) {
        self.display.files.placed.remove(session);
        self.display.files.aims.retain(|(aimed, _), _| aimed != session);
        self.display.files.pane.sessions.remove(session);
        watch::forget_session(self, session);
    }

    fn files_of(&self, session: &str) -> Vec<&str> {
        let panes = self.display.state.canvases.get(session).map(Canvas::panes).unwrap_or_default();
        panes.into_iter().map(|pane| &*pane.file).collect()
    }
}

impl AppEnv for App {
    fn clock(&self) -> f64 {
        self.clock
    }
    fn now_ms(&self) -> i64 {
        now_ms()
    }
    fn is_live(&self) -> bool {
        true
    }
    fn waker(&self) -> Option<Waker> {
        Some(self.waker())
    }
    fn active_session_id(&self) -> Option<&str> {
        (self.page == Page::Talk).then(|| self.here())
    }
}

impl AppFeedback for App {
    fn toast_say(&mut self, title: String, description: String) {
        let words = [title, description].into_iter().filter(|part| !part.is_empty());
        self.problem = Some(words.collect::<Vec<_>>().join(": "));
    }
    fn toast_succeed(&mut self, title: String, description: String) {
        self.toast_say(title, description);
    }
    fn toast_fail(&mut self, title: String, description: String) {
        self.toast_say(title, description);
    }
}

impl FilesHost for App {
    fn files(&self) -> &FilesPane {
        &self.display.files.pane
    }
    fn files_mut(&mut self) -> &mut FilesPane {
        &mut self.display.files.pane
    }
    fn session_directory(&self, session: &str) -> Option<&str> {
        self.directory_of(session)
    }
    fn live_server(&self) -> Option<&Server> {
        Some(self.agents.raw_server())
    }

    // Which files are on screen, and which are open at all. OpenCode has tabs where this app has panes.

    fn side_open(&self) -> bool {
        self.page == Page::Talk
    }
    fn active_file_tab(&self) -> Option<(String, Option<String>)> {
        let (session, file) = self.visible_file_tabs().into_iter().next()?;
        Some((session, Some(file)))
    }
    fn visible_file_tabs(&self) -> Vec<(String, String)> {
        if self.page == Page::Start {
            return Vec::new();
        }
        let session = self.here().to_owned();
        self.files_of(&session).into_iter().map(|file| (session.clone(), file.to_owned())).collect()
    }
    fn session_open_file_tabs(&self, session: &str) -> (Vec<String>, Option<String>) {
        (self.files_of(session).into_iter().map(file_tab_id).collect(), None)
    }
    fn all_open_file_tabs(&self) -> Vec<(String, String)> {
        // Only those that the viewer has. A canvas nobody looked at yet costs nothing.
        let placed = self.display.files.placed.iter();
        placed.flat_map(|(session, files)| files.keys().map(|file| (session.clone(), file.clone()))).collect()
    }
    /// A link leads to a file or a folder, from the chat or from a file on the canvas.
    fn open_side_tab(&mut self, session: &str, tab: &str, _: bool, _: bool, _: bool, _: &mut Tx) {
        if tab == OPEN_TAB_KEY {
            // OpenCode shows its tree of files here.
            self.problem = Some("This link leads to a folder, and the canvas shows only files.".into());
            return;
        }
        let file = tab.strip_prefix("file:").and_then(file_tab_path).expect("the viewer opens files and folders only");
        // Otherwise the file would open unseen in a window with room for the chat only.
        self.projects.canvas_first = true;
        if !self.files_of(session).contains(&&*file) {
            super::ask(self, session, Ask::Show { file });
        }
    }

    // Links. An agent wrote them, so they lead to the web, to mail or to a file of the project, and nowhere else.

    fn open_external(&mut self, url: &str, tx: &mut Tx) {
        self.open_web(url, tx);
    }
    /// The first to hear of a link. Keeps those for itself that lead to other files on this computer.
    fn plugin_open_link(&mut self, link: &str, _tx: &mut Tx) -> bool {
        // A relative one starts at the file it is in, which isn't known here. See `try_open_outside_html`.
        let outside = !is_relative(link)
            && match classify(link, "", &self.writing().directory, "") {
                Link::Outside { .. } | Link::Skill { .. } | Link::Machine { .. } => true,
                Link::Web(_) | Link::Heading(_) | Link::Inside { .. } => false,
            };
        if outside {
            self.leave_alone(link);
        }
        outside
    }
    /// Asked about links that lead out of the project, not only about HTML, unless they name lines. The plugin refuses
    /// to show the files of those.
    fn try_open_outside_html(&mut self, _session: &str, path: &str, _tx: &mut Tx) -> bool {
        self.leave_alone(path);
        true
    }
    fn open_context_menu(&mut self, menu: Menu, anchor: PopupAnchor, tx: &mut Tx, pick: MenuPick) {
        popup::open_drawn(self, menu, anchor, tx, move |s, picked, tx| pick(s, picked, tx));
    }
}

impl App {
    /// Follows `link` when it leads to the web or to mail. Any other scheme could start a program on this computer.
    pub fn open_web(&mut self, link: &str, tx: &mut Tx) {
        if !["https://", "http://", "mailto:"].iter().any(|scheme| link.starts_with(scheme)) {
            self.leave_alone(link);
        } else if let Err(e) = tx.open_url(link) {
            self.problem = Some(format!("The link didn't open: {e:?}"));
        }
    }

    fn leave_alone(&mut self, link: &str) {
        self.problem =
            Some(format!("This link was left alone, because it leads outside the web and the project: {link}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_looked_for_in_its_row_and_in_one_the_viewer_renamed() {
        // Two lines were put in at the top, so the others keep the identities they had.
        let identity = |line| if line <= 2 { 900 + line } else { line - 2 };
        assert_eq!(places(1, identity), ["cb0/cr901/cl1", "cbn901/cr901/cl1"]);
        assert_eq!(places(18, identity), ["cb0/cr16/cl18", "cbn901/cr16/cl18"]);
        assert_eq!(places(19, identity), ["cb1/cr17/cl19", "cbn17/cr17/cl19"]);
    }
}
