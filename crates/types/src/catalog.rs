use serde::{Deserialize, Serialize};

/// A model, and how hard it thinks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelChoice {
    pub provider: String,
    pub id: String,
    /// One of [`Model::efforts`]. `None` leaves it to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// What can be picked in one folder.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Catalog {
    pub agents: Vec<Agent>,
    /// Who models are reached through, also those that the user is signed out of.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<Provider>,
    /// Only those that can be used now.
    pub models: Vec<Model>,
    /// The model that answers where neither the conversation nor its agent has one. `None`: the harness has none yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_model: Option<ModelChoice>,
    /// What a `/` in the text box offers.
    pub shortcuts: Vec<Shortcut>,
}

/// A role that can answer, such as "coordinator".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Whether a person can talk to it. The others only work for agents.
    pub for_people: bool,
    /// The model that it answers with in a conversation that has none of its own. `None`: the harness's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelChoice>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Model {
    pub provider: String,
    pub provider_name: String,
    pub id: String,
    pub name: String,
    /// From the least to the most.
    pub efforts: Vec<String>,
    /// How many tokens a conversation with it can have.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds: Option<u64>,
}

/// Who a model is reached through.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub signed_in: bool,
    /// It is paid by the month, so a run costs nothing more.
    pub subscription: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    /// For [`crate::Prompt::shortcut`]. Two can have the same name.
    pub id: String,
    /// Without the slash.
    pub name: String,
    pub description: String,
    pub kind: ShortcutKind,
    pub from: ShortcutFrom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutKind {
    Command,
    Skill,
}

/// Where a shortcut comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutFrom {
    Harness,
    /// The user's own settings.
    User,
    Project,
}

impl Catalog {
    pub fn model(&self, choice: &ModelChoice) -> Option<&Model> {
        self.models.iter().find(|model| model.provider == choice.provider && model.id == choice.id)
    }
}
