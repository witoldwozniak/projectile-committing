use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::Session;

/// A repository that the harness knows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub id: String,
    pub name: String,
    /// The root of its main checkout.
    pub directory: String,
    /// The color someone chose for it: orange, yellow, cyan, green, red, pink, blue, purple or gray.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Its picture, as the address of an image. Most are `data:` addresses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

/// What the user decided about the list of projects itself, by the folders of the projects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decided {
    /// They are shown from when they were added, also without a conversation.
    pub added: Vec<String>,
    /// They aren't shown, whatever is in them. This counts more than `added`.
    pub removed: HashSet<String>,
    pub names: HashMap<String, String>,
}

/// The projects to show. A project is a folder that has conversations: a repository, or any other folder. The harness's
/// own list also holds folders that were only opened once, and none that isn't a repository.
#[derive(Clone, Debug, Default)]
pub struct Projects {
    known: Vec<Project>,
    /// The folders of the projects to show. Each keeps its place while the window is open, so an icon doesn't move
    /// away from under the pointer.
    order: Vec<String>,
    /// The person's home folder, when the harness runs beside it.
    home: Option<String>,
    decided: Decided,
}

impl Projects {
    pub fn listed(&mut self, known: Vec<Project>) {
        self.known = known;
    }

    /// `home` is the person's home folder. The harness keeps every folder that was opened once, and that one would take in
    /// all the others.
    pub fn at_home_in(&mut self, home: Option<String>) {
        self.home = home;
    }

    /// It shows with the next [`Projects::arrange`].
    pub fn decide(&mut self, decided: Decided) {
        self.decided = decided;
    }

    pub fn is_removed(&self, home: &str) -> bool {
        self.decided.removed.contains(home)
    }

    pub fn order(&self) -> &[String] {
        &self.order
    }

    /// The folder of the project that `session` belongs to. A worktree belongs to its repository.
    pub fn home<'a>(&'a self, session: &'a Session) -> &'a str {
        let project = session.project.as_ref().and_then(|id| self.known.iter().find(|p| p.id == *id));
        project.map_or(&session.directory, |p| &p.directory)
    }

    /// The folder of the project that `directory` is in, for a conversation the harness doesn't have yet.
    pub fn around<'a>(&'a self, directory: &'a str) -> &'a str {
        let in_it = |folder: &str, directory: &str| {
            let rest = directory.strip_prefix(folder.trim_end_matches('/'));
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
        };
        let holds_home = |p: &&Project| self.home.as_ref().is_some_and(|home| in_it(&p.directory, home));
        let inside = |p: &&Project| p.directory == directory || in_it(&p.directory, directory) && !holds_home(p);
        let nearest = self.known.iter().filter(inside).max_by_key(|p| p.directory.len());
        nearest.map_or(directory, |p| &p.directory)
    }

    /// The project in the folder `home`, when the harness has one there.
    pub fn at(&self, home: &str) -> Option<&Project> {
        self.known.iter().find(|p| p.directory == home)
    }

    /// The name that the user gave it in the app, or its own.
    pub fn name<'a>(&'a self, home: &'a str) -> &'a str {
        self.decided.names.get(home).map_or_else(|| self.own_name(home), |name| name)
    }

    /// The name that the user gave the project in the folder `home`, if they did.
    pub fn given_name(&self, home: &str) -> Option<&str> {
        self.decided.names.get(home).map(String::as_str)
    }

    /// What the harness calls it. Agents know it by this name.
    pub fn own_name<'a>(&'a self, home: &'a str) -> &'a str {
        self.at(home).map_or_else(|| folder(home), |p| &p.name)
    }

    /// Shows the projects of `conversations`, the folders in `open` and those that were added, without the removed ones. A new one goes to the end, the latest used first.
    pub fn arrange<'a>(&mut self, conversations: impl Iterator<Item = &'a Session>, open: &[String]) {
        let mut conversations: Vec<&Session> = conversations.collect();
        conversations.sort_by_key(|info| std::cmp::Reverse(info.active()));
        let added = self.decided.added.iter().map(|folder| self.around(folder).to_owned());
        let homes =
            conversations.iter().map(|info| self.home(info).to_owned()).chain(open.iter().cloned()).chain(added);
        let homes: Vec<String> = homes.filter(|home| !self.is_removed(home)).collect();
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

    fn session(id: &str, project: Option<&str>, directory: &str, created: i64) -> Session {
        let (id, project) = (id.to_owned(), project.map(str::to_owned));
        Session { title: id.clone(), id, project, directory: directory.into(), created, ..Session::default() }
    }

    fn project(id: &str, directory: &str) -> Project {
        Project { id: id.into(), name: id.into(), directory: directory.into(), ..Project::default() }
    }

    fn arranged(projects: &mut Projects, sessions: &[Session]) -> Vec<String> {
        projects.arrange(sessions.iter(), &[]);
        projects.order().to_vec()
    }

    #[test]
    fn a_home_folder_that_was_opened_once_takes_in_nothing() {
        let mut projects = Projects::default();
        projects.listed(vec![project("me", "/home/me"), project("lamp", "/home/me/lamp")]);
        assert_eq!(projects.around("/home/me/notes"), "/home/me");
        projects.at_home_in(Some("/home/me".into()));
        assert_eq!(projects.around("/home/me/notes"), "/home/me/notes");
        assert_eq!(projects.around("/home/me/lamp/src"), "/home/me/lamp");
        assert_eq!(projects.around("/home/me"), "/home/me", "whoever means it gets it");
    }

    #[test]
    fn a_worktree_belongs_to_its_repository() {
        let mut projects = Projects::default();
        projects.listed(vec![project("p", "/work/app")]);
        let sessions = [session("a", Some("p"), "/work/app", 1), session("b", Some("p"), "/trees/app-2", 2)];
        assert_eq!(arranged(&mut projects, &sessions), ["/work/app"]);
    }

    #[test]
    fn folders_outside_a_repository_stay_apart() {
        let mut projects = Projects::default();
        let sessions = [session("a", None, "/notes", 2), session("b", None, "/letters", 1)];
        assert_eq!(arranged(&mut projects, &sessions), ["/notes", "/letters"]);
        assert_eq!(projects.name("/notes"), "notes");
    }

    #[test]
    fn a_folder_in_a_repository_belongs_to_it() {
        let mut projects = Projects::default();
        projects.listed(vec![project("p", "/work/app"), project("q", "/work/app/inner")]);
        assert_eq!(projects.around("/work/app/src"), "/work/app");
        assert_eq!(projects.around("/work/app/inner"), "/work/app/inner");
        assert_eq!(projects.around("/work/app-2"), "/work/app-2");
    }

    #[test]
    fn a_project_keeps_its_place() {
        let mut projects = Projects::default();
        assert_eq!(
            arranged(&mut projects, &[session("a", Some("a"), "/a", 1), session("b", Some("b"), "/b", 2)]),
            ["/b", "/a"]
        );
        let later =
            [session("a", Some("a"), "/a", 9), session("b", Some("b"), "/b", 2), session("c", Some("c"), "/c", 10)];
        assert_eq!(arranged(&mut projects, &later), ["/b", "/a", "/c"]);
        assert_eq!(arranged(&mut projects, &later[1..]), ["/b", "/c"]);
    }

    #[test]
    fn an_open_folder_without_conversations_is_shown() {
        let mut projects = Projects::default();
        projects.arrange([].into_iter(), &["/new".into()]);
        assert_eq!(projects.order(), ["/new"]);
    }

    #[test]
    fn what_was_added_stays_and_what_was_removed_goes_whatever_is_in_it() {
        let mut projects = Projects::default();
        projects.listed(vec![project("p", "/work/app")]);
        let of = |folder: &str| vec![folder.to_owned()];
        projects.decide(Decided { added: vec!["/new".into(), "/work/app/src".into()], ..Decided::default() });
        assert_eq!(arranged(&mut projects, &[]), ["/new", "/work/app"], "a folder in a repository stands for it");
        let removed = |folder: &str| Decided {
            added: of("/new"),
            removed: of(folder).into_iter().collect(),
            ..Decided::default()
        };
        let sessions = [session("a", Some("p"), "/work/app", 1)];
        projects.decide(removed("/work/app"));
        assert_eq!(arranged(&mut projects, &sessions), ["/new"]);
        projects.arrange(sessions.iter(), &of("/work/app"));
        assert_eq!(projects.order(), ["/new"], "also while it is open");
        projects.decide(removed("/new"));
        assert_eq!(arranged(&mut projects, &sessions), ["/work/app"]);
    }

    #[test]
    fn the_name_that_the_user_gave_is_only_for_the_user() {
        let mut projects = Projects::default();
        projects.listed(vec![project("p", "/work/app")]);
        let names = HashMap::from([("/work/app".to_owned(), "Lighthouse".to_owned())]);
        projects.decide(Decided { names, ..Decided::default() });
        assert_eq!((projects.name("/work/app"), projects.own_name("/work/app")), ("Lighthouse", "p"));
        assert_eq!(projects.name("/work/other"), "other");
    }
}
