use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{Checkout, Session};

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
    /// The checkouts that the harness told of, with its conversations.
    checkouts: HashSet<String>,
    /// More words for the projects that share their name with another one, so that nobody takes one for the other.
    told_apart: HashMap<String, String>,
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

    /// The folder of the project that `session` belongs to. A worktree belongs to its checkout, and each clone of a
    /// repository is a project of its own, as is every folder that the user opened as one.
    pub fn home<'a>(&'a self, session: &'a Session) -> &'a str {
        let project = session.project.as_ref().and_then(|id| self.known.iter().find(|p| p.id == *id));
        let told = match &session.checkout {
            Checkout::In(checkout) => Some(checkout.as_str()),
            Checkout::Own | Checkout::Unknown => project.map(|p| &*p.directory),
        };
        // What the user opened may also hold other repositories, and worktrees that agents made.
        let counts = |opened: &&str| *opened == session.directory || told.is_none_or(|told| is_in(told, opened));
        self.opened(&session.directory).filter(counts).or(told).unwrap_or(&session.directory)
    }

    /// Whether it is known that `session` works in the project that [`Projects::home`] names. Until then it stands under none:
    /// its agent may change another clone.
    pub fn is_placed(&self, session: &Session) -> bool {
        session.checkout != Checkout::Unknown || self.opened(&session.directory) == Some(&session.directory)
    }

    /// The nearest folder around `directory` that the user opened as a project.
    fn opened<'a>(&'a self, directory: &str) -> Option<&'a str> {
        let around = self.decided.added.iter().map(String::as_str);
        let around =
            around.filter(|folder| *folder == directory || is_in(folder, directory) && !self.holds_home(folder));
        around.max_by_key(|folder| folder.len())
    }

    fn holds_home(&self, folder: &str) -> bool {
        self.home.as_ref().is_some_and(|home| is_in(folder, home))
    }

    /// The folder of the project that `directory` is in, for a conversation the harness doesn't have yet.
    pub fn around<'a>(&'a self, directory: &'a str) -> &'a str {
        let inside = |folder: &&str| *folder == directory || is_in(folder, directory) && !self.holds_home(folder);
        let known =
            self.known.iter().map(|p| &*p.directory).chain(self.checkouts.iter().map(String::as_str)).filter(inside);
        let known = known.chain(self.opened(directory));
        known.max_by_key(|folder| folder.len()).unwrap_or(directory)
    }

    /// The folders that the harness has a project for, also those that aren't shown.
    pub fn known(&self) -> impl Iterator<Item = &str> {
        self.known.iter().map(|project| &*project.directory)
    }

    /// The project in the folder `home`, when the harness has one there.
    pub fn at(&self, home: &str) -> Option<&Project> {
        self.known.iter().find(|p| p.directory == home)
    }

    /// The name that the user gave it in the app, or its own. Where two have the same, it also says which folder it is.
    pub fn name<'a>(&'a self, home: &'a str) -> &'a str {
        self.told_apart.get(home).map_or_else(|| self.short_name(home), |name| name)
    }

    /// The same without the folder.
    pub fn short_name<'a>(&'a self, home: &'a str) -> &'a str {
        let of_app = || is_own(home).then_some("Projectile Committing");
        self.given_name(home).or_else(of_app).unwrap_or_else(|| self.own_name(home))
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
        conversations.retain(|info| self.is_placed(info));
        conversations.sort_by_key(|info| std::cmp::Reverse(info.active()));
        let checkouts = conversations.iter().filter_map(|info| match &info.checkout {
            Checkout::In(checkout) => Some(checkout.clone()),
            Checkout::Own | Checkout::Unknown => None,
        });
        self.checkouts = checkouts.collect();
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
        self.tell_apart();
    }

    fn tell_apart(&mut self) {
        let mut named: HashMap<String, Vec<&String>> = HashMap::new();
        for home in &self.order {
            named.entry(self.short_name(home).to_lowercase()).or_default().push(home);
        }
        let above = |home: &str| {
            let above = home.trim_end_matches('/').rsplit_once('/').map_or("", |(above, _)| above);
            folder(above).to_owned()
        };
        let mut told = HashMap::new();
        for homes in named.into_values().filter(|homes| homes.len() > 1) {
            // The folder above says it, unless that has the same name too.
            let several: HashSet<String> = homes.iter().map(|home| above(home)).collect();
            for home in &homes {
                let place = if several.len() == homes.len() { above(home) } else { (*home).clone() };
                told.insert((*home).clone(), format!("{} ({place})", self.short_name(home)));
            }
        }
        // The user may have called another one just that.
        let taken = |name: &String, home: &String| {
            self.order.iter().any(|other| other != home && self.short_name(other).to_lowercase() == name.to_lowercase())
        };
        let whole: Vec<String> =
            told.iter().filter(|(home, name)| taken(name, home)).map(|(home, _)| home.clone()).collect();
        for home in whole {
            let name = format!("{} ({home})", self.short_name(&home));
            told.insert(home, name);
        }
        self.told_apart = told;
    }
}

/// Whether `path` is `folder` or in it.
fn is_in(folder: &str, path: &str) -> bool {
    let rest = path.strip_prefix(folder.trim_end_matches('/'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
}

/// Whether `home` is the folder that this app has its own code in, to change it with its agents (`team/home.ts`). It is
/// called "project" there, which says nothing to anybody.
pub fn is_own(home: &str) -> bool {
    home.trim_end_matches('/').ends_with("/projectile-committing/project")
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
    fn the_folder_of_the_app_has_its_name_and_no_other_does() {
        let mut projects = Projects::default();
        let own = "/home/me/.local/share/projectile-committing/project";
        projects.listed(vec![project("project", own), project("project", "/work/project")]);
        assert_eq!(projects.name(own), "Projectile Committing");
        assert_eq!(projects.name("/work/project"), "project");
    }

    #[test]
    fn a_worktree_belongs_to_its_repository() {
        let mut projects = Projects::default();
        projects.listed(vec![project("p", "/work/app")]);
        let sessions = [session("a", Some("p"), "/work/app", 1), session("b", Some("p"), "/trees/app-2", 2)];
        assert_eq!(arranged(&mut projects, &sessions), ["/work/app"]);
    }

    #[test]
    fn each_clone_of_a_repository_is_a_project_with_its_own_worktrees() {
        let mut projects = Projects::default();
        // The harness has one folder for all of them.
        projects.listed(vec![project("p", "/work/plain")]);
        let at = |id: &str, directory: &str, checkout: Option<&str>| Session {
            checkout: checkout.map_or(Checkout::Own, |checkout| Checkout::In(checkout.to_owned())),
            ..session(id, Some("p"), directory, 1)
        };
        let sessions = [
            at("a", "/work/plain", None),
            at("b", "/work/clone", Some("/work/clone")),
            at("c", "/trees/one", Some("/work/clone")),
            at("d", "/trees/two", Some("/work/plain")),
            at("e", "/work/plain/copy/src", Some("/work/plain/copy")),
        ];
        let homes = sessions.each_ref().map(|session| projects.home(session));
        assert_eq!(homes, ["/work/plain", "/work/clone", "/work/clone", "/work/plain", "/work/plain/copy"]);
        // What isn't sent yet has only its folder.
        projects.arrange(sessions.iter(), &[]);
        assert_eq!(projects.around("/work/plain/copy"), "/work/plain/copy");
        assert_eq!(projects.around("/work/plain/src"), "/work/plain");
    }

    #[test]
    fn projects_with_the_same_name_say_where_they_are() {
        let mut projects = Projects::default();
        let open = |folders: &[&str]| folders.iter().map(|folder| (*folder).to_owned()).collect::<Vec<_>>();
        let names = |projects: &Projects| {
            let mut all: Vec<String> = projects.order().iter().map(|home| projects.name(home).to_owned()).collect();
            all.sort_unstable();
            all
        };
        projects.arrange([].into_iter(), &open(&["/work/app", "/old/app", "/work/lamp"]));
        assert_eq!(names(&projects), ["app (old)", "app (work)", "lamp"]);
        projects.arrange([].into_iter(), &open(&["/a/work/app", "/b/work/app"]));
        assert_eq!(names(&projects), ["app (/a/work/app)", "app (/b/work/app)"]);
        assert_eq!(projects.own_name("/a/work/app"), "app", "agents know it by its own");
        // The user calls another one like that.
        let given = HashMap::from([("/lamp".to_owned(), "app (work)".to_owned())]);
        projects.decide(Decided { names: given, ..Decided::default() });
        projects.arrange([].into_iter(), &open(&["/work/app", "/old/app", "/lamp"]));
        assert_eq!(names(&projects), ["app (/work/app)", "app (old)", "app (work)"]);
        projects.decide(Decided::default());
        projects.arrange([].into_iter(), &open(&["/a/work/app"]));
        assert_eq!(names(&projects), ["app"]);
    }

    #[test]
    fn a_folder_that_the_user_opened_is_a_project_before_the_harness_says_so() {
        let mut projects = Projects::default();
        projects.listed(vec![project("p", "/work/plain")]);
        projects.at_home_in(Some("/work".into()));
        let added = ["/work/clone", "/trees", "/work/plain/tree", "/notes", "/"].map(str::to_owned).to_vec();
        projects.decide(Decided { added, ..Decided::default() });
        let home =
            |project: Option<&str>, directory: &str| projects.home(&session("a", project, directory, 1)).to_owned();
        assert_eq!(home(Some("p"), "/work/clone"), "/work/clone");
        assert_eq!(home(Some("p"), "/work/plain/tree"), "/work/plain/tree", "a worktree in the project's own folder");
        assert_eq!(home(Some("p"), "/work/plain/src"), "/work/plain");
        assert_eq!(
            home(Some("p"), "/trees/one"),
            "/work/plain",
            "an agent made it, and it only is in an opened folder"
        );
        assert_eq!(home(None, "/notes/today"), "/notes");
        assert_eq!(home(None, "/elsewhere"), "/elsewhere", "what holds everything takes in nothing");
        assert_eq!(projects.around("/work/clone/src"), "/work/clone");
        assert_eq!(projects.around("/work/plain/tree/src"), "/work/plain/tree");
        assert_eq!(projects.around("/work/plain/src"), "/work/plain");
        assert_eq!(projects.around("/elsewhere"), "/elsewhere");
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
        projects.decide(Decided { added: vec!["/new".into(), "/work/app".into()], ..Decided::default() });
        assert_eq!(arranged(&mut projects, &[]), ["/new", "/work/app"]);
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
