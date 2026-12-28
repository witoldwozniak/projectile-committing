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
    pub models: Vec<Model>,
    /// The model that the settings name for new conversations.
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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    /// Without the slash.
    pub name: String,
    pub description: String,
    pub kind: ShortcutKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutKind {
    Command,
    Skill,
}

impl Catalog {
    pub fn model(&self, choice: &ModelChoice) -> Option<&Model> {
        self.models.iter().find(|model| model.provider == choice.provider && model.id == choice.id)
    }
}
