//! What agents use up: the limits of subscriptions, tokens and money, and how full a conversation is. What nobody told is
//! `None` and shown as "unknown", never guessed.

use serde::{Deserialize, Serialize};

use crate::{ModelChoice, Time, Tokens};

/// A subscription or a budget, with its limits.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    /// The [`ModelChoice::provider`] that it pays for.
    pub provider: String,
    /// Such as "Claude Max".
    pub name: String,
    pub limits: Vec<Limit>,
    /// The banked resets, one entry for each. `None`: the provider doesn't tell, and the user enters them in
    /// [`crate::Settings::resets`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets: Option<Vec<BankedReset>>,
}

/// So much may be used until it renews.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limit {
    /// Such as "5 hours" or "Week".
    pub name: String,
    /// From 0 to 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renews: Option<Time>,
    /// The provider refuses to go on until then.
    pub used_up: bool,
    /// The ids of the models it counts. Empty: all of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
}

/// A reset that was kept for later. It is lost at `until`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankedReset {
    /// Tells it from another one that is lost at the same time. Empty when the provider told it, and in older files.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub until: Time,
}

impl BankedReset {
    /// One that the user entered.
    pub fn new(until: Time) -> BankedReset {
        let mut random = [0; 8];
        getrandom::fill(&mut random).expect("the system has random numbers");
        BankedReset { id: format!("{:016x}", u64::from_le_bytes(random)), until }
    }
}

/// Why a provider refused: a limit is used up. Other failures aren't this.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsedUp {
    /// The [`ModelChoice::provider`].
    pub provider: String,
    /// The [`Limit::name`], when the provider said which.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renews: Option<Time>,
}

/// How full a conversation is, in tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Context {
    pub used: u64,
    /// What the model can hold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds: Option<u64>,
}

/// Whose use is asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageOf {
    All,
    /// By [`crate::Project::id`].
    Project(String),
    /// A conversation or a thread, without the threads that it started. A task is its session and those.
    Session(String),
}

/// What one model used. Sums over models, projects or threads are for whoever draws them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spent {
    pub model: ModelChoice,
    pub tokens: Tokens,
    /// In US dollars, at the prices of the provider's API.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    /// A subscription paid for it, so `cost` is only what it would have cost.
    pub subscription: bool,
}

/// A program or a model that has a newer version.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Versions {
    pub programs: Vec<Version>,
    /// Models that weren't there the last time.
    pub models: Vec<ModelChoice>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Version {
    /// Such as "OpenCode", "Claude Code" or "Codex".
    pub program: String,
    /// `None`: it isn't installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed: Option<String>,
    /// `None`: it couldn't be found out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newest: Option<String>,
}

impl Plan {
    /// The limit that is closest to running out. Those that nobody told aren't counted.
    pub fn closest(&self) -> Option<&Limit> {
        let known = self.limits.iter().filter(|limit| limit.used_up || limit.percent.is_some());
        let how_far = |limit: &Limit| if limit.used_up { 100.0 } else { limit.percent.unwrap_or(0.0) };
        known.max_by(|a, b| how_far(a).total_cmp(&how_far(b)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_that_nobody_told_is_not_the_closest() {
        let limit = |name: &str, percent, used_up| Limit { name: name.into(), percent, used_up, ..Limit::default() };
        let mut plan = Plan { limits: vec![limit("Week", None, false)], ..Plan::default() };
        assert_eq!(plan.closest(), None);
        plan.limits.push(limit("5 hours", Some(80.0), false));
        plan.limits.push(limit("Month", Some(20.0), false));
        assert_eq!(plan.closest().unwrap().name, "5 hours");
        plan.limits.push(limit("Day", None, true));
        assert_eq!(plan.closest().unwrap().name, "Day");
    }
}
