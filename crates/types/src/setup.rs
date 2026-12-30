//! What agents have to work with: the setup for all projects, and what each project changes in it. The window keeps both
//! in `~/.config/projectile-committing/setups.json` (`format/setups.json`), so nothing private gets into a repository.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where the agents' own token for Proton Pass is when nobody says otherwise. `team/config/setups/setup.ts` has the same.
pub const AGENTS_TOKEN: &str = "pass://Agents/projectile-committing-agents/token";

/// The general setup, and each project's own lines by the project's folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setups {
    /// Where the agents' own token for Proton Pass is, with which their secrets are read. `None`: [`AGENTS_TOKEN`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents_token: Option<Secret>,
    pub general: Setup,
    pub projects: BTreeMap<String, Setup>,
}

/// Each entry of a map is a line, and so is each list. In a project's setup only its own lines stand: they win over the
/// general ones, and taking one out puts the general one back. A general variable, secret or command that a project
/// does without is in `without_variables` or `without_commands`. For a tool, a server or a skill its own line says it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    /// How far agents may go with a tool, by its command.
    pub tools: BTreeMap<String, Reach>,
    /// By name. Not for secrets: these are shown and stored as they are.
    pub variables: BTreeMap<String, String>,
    /// By the name of the variable that gets the value when a thread starts.
    pub secrets: BTreeMap<String, Secret>,
    /// Only in a project's setup: the general variables and secrets that it doesn't take over.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub without_variables: BTreeSet<String>,
    /// The commands that are set here, by the name after the slash. Those of a `justfile` are read from it instead.
    pub commands: BTreeMap<String, ProjectCommand>,
    /// Only in a project's setup: the general commands that it doesn't take over.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub without_commands: BTreeSet<String>,
    /// What runs in a new worktree before its agent starts, one command after the other. `None` in a project's setup:
    /// the general ones. An empty list: nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_made: Option<Vec<String>>,
    /// What runs before a worktree is removed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_removed: Option<Vec<String>>,
    /// Whether an MCP server is on. One that isn't here is as the harness has it.
    pub servers: BTreeMap<String, bool>,
    /// The same for skills.
    pub skills: BTreeMap<String, bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    Freely,
    /// Looks, and asks for the rest. What counts as looking comes with each known tool.
    LookOnly,
    AlwaysAsk,
    Never,
}

/// Where a secret is, such as `pass://vault/item/field`. Anything else is refused, so that a secret itself can't be stored
/// by mistake.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Value", into = "String")]
pub struct Secret(String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCommand {
    /// What the list of commands says about it.
    pub about: String,
    pub run: String,
}

/// What was found out about a tool on this computer. It isn't stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    /// Its command, such as `gh`.
    pub name: String,
    /// `None`: it isn't installed.
    pub installed: Option<Installed>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// `None`: it doesn't tell.
    pub version: Option<String>,
    /// `None`: it has no sign-in, or this app doesn't know how to ask.
    pub signed_in: Option<bool>,
}

impl TryFrom<String> for Secret {
    type Error = String;

    /// The error doesn't repeat what was given, because that may be the secret.
    fn try_from(reference: String) -> Result<Secret, String> {
        let path = reference.strip_prefix("pass://");
        let whole =
            path.is_some_and(|path| path.split('/').count() == 3 && path.split('/').all(|part| !part.is_empty()));
        if whole {
            Ok(Secret(reference))
        } else {
            Err("a secret has to be a reference: pass://vault/item/field".into())
        }
    }
}

/// Takes whatever stands there, because serde's own error for a number or a list repeats it.
impl TryFrom<Value> for Secret {
    type Error = String;

    fn try_from(value: Value) -> Result<Secret, String> {
        let words = if let Value::String(words) = value { words } else { String::new() };
        Secret::try_from(words)
    }
}

impl From<Secret> for String {
    fn from(secret: Secret) -> String {
        secret.0
    }
}

impl Secret {
    pub fn reference(&self) -> &str {
        &self.0
    }
}

impl Setups {
    /// What holds in the project in the folder `home`.
    pub fn of(&self, home: &str) -> Setup {
        let Some(own) = self.projects.get(home) else { return self.general.clone() };
        fn over<T: Clone>(general: &BTreeMap<String, T>, own: &BTreeMap<String, T>) -> BTreeMap<String, T> {
            general.iter().chain(own).map(|(name, line)| (name.clone(), line.clone())).collect()
        }
        let mut general = self.general.clone();
        general.variables.retain(|name, _| !own.without_variables.contains(name));
        general.secrets.retain(|name, _| !own.without_variables.contains(name));
        general.commands.retain(|name, _| !own.without_commands.contains(name));
        let mut setup = Setup {
            tools: over(&general.tools, &own.tools),
            variables: over(&general.variables, &own.variables),
            secrets: over(&general.secrets, &own.secrets),
            commands: over(&general.commands, &own.commands),
            without_variables: BTreeSet::new(),
            without_commands: BTreeSet::new(),
            worktree_made: own.worktree_made.clone().or_else(|| general.worktree_made.clone()),
            worktree_removed: own.worktree_removed.clone().or_else(|| general.worktree_removed.clone()),
            servers: over(&general.servers, &own.servers),
            skills: over(&general.skills, &own.skills),
        };
        // One variable has one source: the project's own, whichever kind it is.
        setup.variables.retain(|name, _| !own.secrets.contains_key(name));
        setup.secrets.retain(|name, _| !own.variables.contains_key(name));
        setup
    }

    /// The setups once the project in the folder `old` is in `new`. `None`: nothing changes. When it `joins` a project that is
    /// there already, that one keeps its own and gets no secret or variable. Only what is stricter comes along, so that
    /// no agent may do more after the move than before. `start`: how far agents may go with a tool that nobody set.
    pub fn moved(&self, old: &str, new: &str, joins: bool, start: impl Fn(&str) -> Reach) -> Option<Setups> {
        let own = self.projects.get(old)?;
        let mut all = self.clone();
        if !joins && !self.projects.contains_key(new) {
            all.projects.remove(old);
            all.projects.insert(new.to_owned(), own.clone());
            return Some(all);
        }
        let now = self.of(new);
        let there = all.projects.entry(new.to_owned()).or_default();
        for (tool, reach) in &own.tools {
            let now = now.tools.get(tool).copied().unwrap_or_else(|| start(tool));
            if reach.strictness() > now.strictness() {
                there.tools.insert(tool.clone(), *reach);
            }
        }
        for (from, to) in [(&own.servers, &mut there.servers), (&own.skills, &mut there.skills)] {
            to.extend(from.iter().filter(|(_, on)| !**on).map(|(name, on)| (name.clone(), *on)));
        }
        // What it did without, its agents don't get there either.
        let without = own.without_variables.iter();
        let without = without.filter(|name| !there.variables.contains_key(*name) && !there.secrets.contains_key(*name));
        let without: Vec<String> = without.cloned().collect();
        there.without_variables.extend(without);
        if *there == Setup::default() {
            all.projects.remove(new);
        }
        (all != *self).then_some(all)
    }
}

impl Reach {
    fn strictness(self) -> u8 {
        match self {
            Reach::Freely => 0,
            Reach::LookOnly => 1,
            Reach::AlwaysAsk => 2,
            Reach::Never => 3,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(reference: &str) -> Result<Secret, String> {
        Secret::try_from(reference.to_owned())
    }

    #[test]
    fn a_secret_itself_is_refused_and_not_repeated() {
        assert_eq!(secret("pass://work/mail/password").unwrap().reference(), "pass://work/mail/password");
        for wrong in ["hunter2", "pass://", "pass://work/mail", "pass://work//password", "https://a/b/c"] {
            // The same words for each, so nothing of what was given is in them.
            assert_eq!(
                secret(wrong).unwrap_err(),
                "a secret has to be a reference: pass://vault/item/field",
                "{wrong}"
            );
        }
        for wrong in
            [r#""hunter2""#, "8675309", "-8675309", "86753.09", "true", r#"["hunter2"]"#, r#"{"a": "hunter2"}"#]
        {
            let setup = format!(r#"{{"secrets": {{"TOKEN": {wrong}}}}}"#);
            let read = serde_json::from_str::<Setup>(&setup).unwrap_err().to_string();
            assert!(read.starts_with("a secret has to be a reference: pass://vault/item/field at line"), "{read}");
        }
    }

    #[test]
    fn a_project_that_moves_takes_its_setup_along_and_never_loosens_another() {
        let start = |tool: &str| if tool == "asks" { Reach::AlwaysAsk } else { Reach::Freely };
        let tools = |all: &[(&str, Reach)]| Setup {
            tools: all.iter().map(|(name, reach)| ((*name).to_owned(), *reach)).collect(),
            ..Setup::default()
        };
        let old = Setup {
            secrets: BTreeMap::from([("TOKEN".to_owned(), secret("pass://a/b/c").unwrap())]),
            servers: BTreeMap::from([("off".to_owned(), false), ("on".to_owned(), true)]),
            ..tools(&[
                ("gh", Reach::Never),
                ("curl", Reach::Freely),
                ("mine", Reach::AlwaysAsk),
                ("look", Reach::LookOnly),
            ])
        };
        let general = tools(&[("gh", Reach::Freely), ("curl", Reach::AlwaysAsk)]);
        let all = |projects: &[(&str, &Setup)]| Setups {
            agents_token: None,
            general: general.clone(),
            projects: projects.iter().map(|(home, setup)| ((*home).to_owned(), (*setup).clone())).collect(),
        };
        assert_eq!(all(&[("/old", &old)]).moved("/old", "/new", false, start), Some(all(&[("/new", &old)])));
        assert_eq!(all(&[]).moved("/old", "/new", false, start), None);
        // Another project is there: no secret, and nothing that allows more.
        let strict = Setup {
            servers: BTreeMap::from([("off".to_owned(), false)]),
            ..tools(&[("gh", Reach::Never), ("mine", Reach::AlwaysAsk), ("look", Reach::LookOnly)])
        };
        let joined = all(&[("/old", &old)]).moved("/old", "/new", true, start);
        assert_eq!(joined, Some(all(&[("/old", &old), ("/new", &strict)])));
        let own = tools(&[("gh", Reach::AlwaysAsk), ("mine", Reach::Never)]);
        let both = Setup {
            servers: BTreeMap::from([("off".to_owned(), false)]),
            ..tools(&[("gh", Reach::Never), ("mine", Reach::Never), ("look", Reach::LookOnly)])
        };
        let joined = all(&[("/old", &old), ("/new", &own)]).moved("/old", "/new", false, start);
        assert_eq!(joined, Some(all(&[("/old", &old), ("/new", &both)])));
        // A general secret that the project does without isn't given to its agents in another one.
        let without = Setup { without_variables: BTreeSet::from(["TOKEN".to_owned()]), ..Setup::default() };
        let joined = all(&[("/old", &without)]).moved("/old", "/new", true, start);
        assert_eq!(joined, Some(all(&[("/old", &without), ("/new", &without)])));
        let free = tools(&[("curl", Reach::Freely)]);
        assert_eq!(all(&[("/old", &free)]).moved("/old", "/new", true, start), None);
    }

    #[test]
    fn a_projects_own_line_wins_and_can_be_put_back() {
        let line = |name: &str, value: &str| BTreeMap::from([(name.to_owned(), value.to_owned())]);
        let general = Setup {
            tools: BTreeMap::from([("gh".into(), Reach::AlwaysAsk), ("just".into(), Reach::Freely)]),
            secrets: BTreeMap::from([("TOKEN".into(), secret("pass://a/b/c").unwrap())]),
            worktree_made: Some(vec!["just setup".into()]),
            ..Setup::default()
        };
        let own = Setup {
            tools: BTreeMap::from([("gh".into(), Reach::Never)]),
            variables: line("TOKEN", "none"),
            worktree_made: Some(Vec::new()),
            ..Setup::default()
        };
        let mut setups =
            Setups { agents_token: None, general: general.clone(), projects: BTreeMap::from([("/a".into(), own)]) };
        let found = setups.of("/a");
        assert_eq!((found.tools["gh"], found.tools["just"]), (Reach::Never, Reach::Freely));
        assert_eq!((&found.variables, found.secrets.len()), (&line("TOKEN", "none"), 0));
        assert_eq!(found.worktree_made, Some(Vec::new()));
        assert_eq!(setups.of("/b"), general);
        setups.projects.insert("/a".into(), Setup { without_variables: ["TOKEN".into()].into(), ..Setup::default() });
        assert_eq!(setups.of("/a"), Setup { secrets: BTreeMap::new(), ..general.clone() });
        setups.projects.insert("/a".into(), Setup::default());
        assert_eq!(setups.of("/a"), general);
    }
}
