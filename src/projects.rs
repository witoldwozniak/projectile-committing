//! The projects on the server, for the taskbar and the start screen. A project is a folder that has conversations.
//! OpenCode's own list also holds folders that were only opened once, and none that isn't a repository.

use std::collections::HashSet;

use opencode_kit::model::{Project, SessionInfo};

/// The id under which OpenCode puts everything outside a repository.
const NO_REPOSITORY: &str = "global";

#[derive(Default)]
pub struct Projects {
    known: Vec<Project>,
    /// The folders of the projects to show. Each keeps its place while the window is open, so an icon doesn't move
    /// away from under the pointer.
    order: Vec<String>,
}

impl Projects {
    pub fn listed(&mut self, known: Vec<Project>) {
        self.known = known;
    }

    pub fn order(&self) -> &[String] {
        &self.order
    }

    /// The folder of the project that `session` belongs to. A worktree belongs to its repository.
    pub fn home<'a>(&'a self, session: &'a SessionInfo) -> &'a str {
        let id = session.project.as_str();
        let project = self.known.iter().find(|p| p.id == id && id != NO_REPOSITORY);
        project.map_or(&*session.directory, |p| &p.directory)
    }

    /// The folder of the project that `directory` is in, for a conversation the server doesn't have yet.
    pub fn around<'a>(&'a self, directory: &'a str) -> &'a str {
        let inside = |p: &&Project| {
            let rest = directory.strip_prefix(p.directory.trim_end_matches('/'));
            p.id != NO_REPOSITORY && rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
        };
        let nearest = self.known.iter().filter(inside).max_by_key(|p| p.directory.len());
        nearest.map_or(directory, |p| &p.directory)
    }

    /// The project in the folder `home`, when OpenCode has one there.
    pub fn at(&self, home: &str) -> Option<&Project> {
        self.known.iter().find(|p| p.directory == home && p.id != NO_REPOSITORY)
    }

    pub fn name<'a>(&'a self, home: &'a str) -> &'a str {
        self.at(home).map_or_else(|| folder(home), |p| &p.name)
    }

    /// Shows the projects of `conversations` and the folders in `open`. A new one goes to the end, the latest used first.
    pub fn arrange<'a>(&mut self, conversations: impl Iterator<Item = &'a SessionInfo>, open: &[String]) {
        let mut conversations: Vec<&SessionInfo> = conversations.collect();
        conversations.sort_by_key(|info| std::cmp::Reverse(info.active_ms()));
        let homes: Vec<String> =
            conversations.iter().map(|info| self.home(info).to_owned()).chain(open.iter().cloned()).collect();
        let present: HashSet<&String> = homes.iter().collect();
        self.order.retain(|home| present.contains(home));
        for home in homes {
            if !self.order.contains(&home) {
                self.order.push(home);
            }
        }
    }
}

/// The last part of a path.
fn folder(path: &str) -> &str {
    path.rsplit(['/', '\\']).find(|name| !name.is_empty()).unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use opencode_kit::model::{parse_project, parse_session};
    use serde_json::json;

    fn session(id: &str, project: &str, directory: &str, created: i64) -> SessionInfo {
        parse_session(&json!({
            "id": id, "title": id, "projectID": project, "location": {"directory": directory},
            "directory": directory, "time": {"created": created, "updated": created},
        }))
    }

    fn project(id: &str, directory: &str) -> Project {
        parse_project(&json!({"id": id, "canonical": directory, "vcs": "git", "time": {}})).expect("a project")
    }

    fn arranged(projects: &mut Projects, sessions: &[SessionInfo]) -> Vec<String> {
        projects.arrange(sessions.iter(), &[]);
        projects.order().to_vec()
    }

    #[test]
    fn a_worktree_belongs_to_its_repository() {
        let mut projects = Projects::default();
        projects.listed(vec![project("p", "/work/app")]);
        let sessions = [session("a", "p", "/work/app", 1), session("b", "p", "/trees/app-2", 2)];
        assert_eq!(arranged(&mut projects, &sessions), ["/work/app"]);
    }

    #[test]
    fn folders_outside_a_repository_stay_apart() {
        let mut projects = Projects::default();
        projects.listed(vec![project(NO_REPOSITORY, "/")]);
        let sessions = [session("a", NO_REPOSITORY, "/notes", 2), session("b", NO_REPOSITORY, "/letters", 1)];
        assert_eq!(arranged(&mut projects, &sessions), ["/notes", "/letters"]);
        assert_eq!(projects.name("/notes"), "notes");
    }

    #[test]
    fn a_folder_in_a_repository_belongs_to_it() {
        let mut projects = Projects::default();
        projects.listed(vec![project(NO_REPOSITORY, "/"), project("p", "/work/app"), project("q", "/work/app/inner")]);
        assert_eq!(projects.around("/work/app/src"), "/work/app");
        assert_eq!(projects.around("/work/app/inner"), "/work/app/inner");
        assert_eq!(projects.around("/work/app-2"), "/work/app-2");
    }

    #[test]
    fn a_project_keeps_its_place() {
        let mut projects = Projects::default();
        assert_eq!(arranged(&mut projects, &[session("a", "a", "/a", 1), session("b", "b", "/b", 2)]), ["/b", "/a"]);
        let later = [session("a", "a", "/a", 9), session("b", "b", "/b", 2), session("c", "c", "/c", 10)];
        assert_eq!(arranged(&mut projects, &later), ["/b", "/a", "/c"]);
        assert_eq!(arranged(&mut projects, &later[1..]), ["/b", "/c"]);
    }

    #[test]
    fn an_open_folder_without_conversations_is_shown() {
        let mut projects = Projects::default();
        projects.arrange([].into_iter(), &["/new".into()]);
        assert_eq!(projects.order(), ["/new"]);
    }
}
