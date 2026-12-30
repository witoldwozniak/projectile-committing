//! What the plugin for OpenCode found out where the agents run: `look` in `team/config/setups/index.ts`.

use serde::Deserialize;
use serde_json::Value;
use types::{Installed, Tool};

use crate::known;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Found {
    /// The project that the folder belongs to.
    pub home: String,
    tools: Vec<ToolFound>,
    /// `None`: it can't be told, and `problems` says why.
    pub envrc: Option<Envrc>,
    /// The project's own commands, with those of its `justfile`.
    pub commands: Vec<CommandFound>,
    pub servers: Vec<Server>,
    pub skills: Vec<Skill>,
    /// Automations of ended tasks, which wait for the user.
    pub held: Vec<Held>,
    /// The agents' own sign-in at Proton Pass, with which their secrets are read.
    pub pass: Pass,
    /// What keeps the setup from working, such as a secret that can't be read.
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct ToolFound {
    name: String,
    installed: Option<InstalledFound>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct InstalledFound {
    version: Option<String>,
    signed_in: Option<bool>,
    /// It uses a token that it was given, so a sign-in in a terminal changes nothing.
    token: bool,
    old: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Envrc {
    pub state: EnvrcState,
    pub file: Option<String>,
    /// What stands in one that isn't allowed, and the mark of just that. `None`: it is too long, or no text.
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub mark: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvrcState {
    /// There is no such file.
    None,
    Loaded,
    /// The user hasn't allowed it on the page, or not since it was changed.
    Blocked,
    /// `direnv` isn't installed.
    Missing,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CommandFound {
    pub name: String,
    pub about: String,
    pub run: String,
    pub from: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Justfile,
    Setup,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Server {
    pub name: String,
    pub on: bool,
}

/// An automation that is held back (`team/config/setups/automations.ts`).
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Held {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// What it runs, whole.
    pub runs: String,
    /// The conversation that a prompt goes to. `None`: a new one each time, or it is no prompt.
    pub to: Option<String>,
    pub when: String,
    pub why: String,
    /// For which end or limit of the task. The plugin gets it back when the user lets the automation go on.
    pub mark: Option<String>,
    /// Of the task. `None`: it was removed.
    pub goal: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Pass {
    pub state: PassState,
    /// The day on which the token ends, such as "2027-03-29". `None`: nobody could tell.
    pub ends: Option<String>,
    /// That is within a week.
    pub soon: bool,
    /// Why it doesn't work.
    pub why: Option<String>,
    /// The items that it opens, each as `pass://vault/item`. `None`: it wasn't made on the page "Set up", so nobody can tell.
    #[serde(default)]
    pub opens: Option<Vec<String>>,
}

impl Pass {
    /// Whether agents surely can't open what `reference` names.
    pub fn is_closed(&self, reference: &str) -> bool {
        // `pass://vault/item/field`, without the field.
        let item = reference.rsplit_once('/').map_or(reference, |(item, _)| item);
        self.opens.as_ref().is_some_and(|opens| !opens.iter().any(|one| one == item))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PassState {
    Works,
    /// `pass-cli` isn't installed.
    NoProgram,
    #[default]
    Missing,
    Refused,
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Shell,
    Code,
    Prompt,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub on: bool,
}

/// What stands between a tool and its use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Missing,
    /// It is older than this version, which the app needs.
    Old(String),
    SignedOut,
}

impl Found {
    pub fn read(answer: &Value) -> Result<Found, String> {
        Found::deserialize(answer)
            .map_err(|problem| format!("The plugin for project setups answered something else: {problem}"))
    }

    pub fn tool(&self, name: &str) -> Option<Tool> {
        let found = self.tools.iter().find(|tool| tool.name == name)?;
        let installed = found.installed.as_ref();
        Some(Tool {
            name: found.name.clone(),
            installed: installed.map(|it| Installed { version: it.version.clone(), signed_in: it.signed_in }),
        })
    }

    /// What to do about a tool whose token is refused.
    pub fn renew(&self, name: &str) -> Option<&'static str> {
        let given = self.tools.iter().find(|tool| tool.name == name)?.installed.as_ref()?.token;
        known::of(name)?.token.as_ref().filter(|_| given).map(|token| token.renew.as_str())
    }

    /// What is wrong with a tool. `None` also when nobody looked at it.
    pub fn trouble(&self, name: &str) -> Option<Trouble> {
        let found = self.tools.iter().find(|tool| tool.name == name)?;
        let Some(installed) = &found.installed else { return Some(Trouble::Missing) };
        if installed.signed_in == Some(false) {
            return Some(Trouble::SignedOut);
        }
        let oldest = known::of(name).and_then(|known| known.oldest.clone());
        oldest.filter(|_| installed.old).map(Trouble::Old)
    }

    /// Why a task that needs these tools can't begin, a sentence for each. For whoever starts tasks.
    pub fn in_the_way(&self, tools: &[&str]) -> Vec<String> {
        let words = tools.iter().filter_map(|name| {
            Some(match self.trouble(name)? {
                Trouble::Missing => format!("`{name}` isn't installed."),
                Trouble::Old(oldest) => format!("`{name}` is older than {oldest}, which the app needs."),
                Trouble::SignedOut if let Some(renew) = self.renew(name) => format!("`{name}` is signed out. {renew}"),
                Trouble::SignedOut => match known::of(name).and_then(|known| known.sign_in.as_ref()) {
                    Some(command) => format!("`{name}` is signed out. `{command}` signs in."),
                    None => format!("`{name}` is signed out."),
                },
            })
        });
        words.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenes::found;

    #[test]
    fn a_task_hears_what_is_in_its_way() {
        let said = found().in_the_way(&["just", "gh", "chezmoi", "cf", "proton-drive", "lamp"]);
        let wanted = [
            "`gh` is signed out. `gh auth login` signs in.",
            "`chezmoi` isn't installed.",
            "`cf` is older than 1.0.0, which the app needs.",
        ];
        assert_eq!(said, wanted);
    }

    #[test]
    fn an_answer_that_isnt_understood_is_an_error() {
        assert!(Found::read(&serde_json::json!({"home": "/a"})).is_err());
    }
}
