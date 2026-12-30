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
    /// Such as "ChatGPT Pro". Only the provider's own name, such as "Claude", when it doesn't tell its plans apart.
    pub name: String,
    pub limits: Vec<Limit>,
    /// The banked resets, one entry for each. `None`: the provider doesn't tell them.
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
    /// How long it is from one renewal to the next, when that is always the same.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lasts: Option<Time>,
    /// The provider refuses to go on until then.
    pub used_up: bool,
    /// The ids of the models it counts. Empty: all of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
}

/// A reset that was kept for later. It is lost at `until`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankedReset {
    pub until: Time,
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

/// How far a limit goes when it is used on as fast as since its last renewal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// It lasts until it renews.
    Lasts,
    /// It is used up at this time, before it renews.
    Ends(Time),
}

/// How much of its time a limit must have behind it before its pace says anything: a tenth, which is 30 minutes of five hours
/// and 17 hours of a week. One long run at the beginning would tell of an end that never comes.
const YOUNG: f64 = 0.1;

impl Limit {
    /// How much of its time has gone at `at`, from 0 to 1. `None` when nobody told, and once it has renewed.
    pub fn gone(&self, at: Time) -> Option<f64> {
        let (renews, lasts) = (self.renews?, self.lasts.filter(|lasts| *lasts > 0)?);
        let left = renews - at;
        // One that renews later than it lasts began at another time than this app thinks.
        (left > 0 && left <= lasts).then(|| 1.0 - left as f64 / lasts as f64)
    }

    /// `at` is when `percent` was read. `None` while it is too early to tell, and for one that is used up.
    pub fn pace(&self, at: Time) -> Option<Pace> {
        let gone = self.gone(at).filter(|gone| *gone >= YOUNG)?;
        let used = self.percent.filter(|_| !self.used_up)? / 100.0;
        if used <= gone {
            return Some(Pace::Lasts);
        }
        let (renews, lasts) = (self.renews?, self.lasts?);
        let whole = gone / used * lasts as f64;
        Some(Pace::Ends((renews - lasts + whole as Time).max(at)))
    }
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

    #[test]
    fn the_pace_says_whether_a_limit_lasts_and_nothing_too_early() {
        const HOUR: Time = 3_600_000;
        // It began at 0 and renews after 100 hours.
        let limit = |percent| Limit {
            percent: Some(percent),
            renews: Some(100 * HOUR),
            lasts: Some(100 * HOUR),
            ..Limit::default()
        };
        assert_eq!(limit(50.0).pace(50 * HOUR), Some(Pace::Lasts), "just enough");
        assert_eq!(limit(0.0).pace(50 * HOUR), Some(Pace::Lasts));
        assert_eq!(limit(75.0).pace(60 * HOUR), Some(Pace::Ends(80 * HOUR)));
        assert_eq!(limit(90.0).pace(9 * HOUR), None, "too early");
        assert_eq!(limit(50.0).pace(25 * HOUR), Some(Pace::Ends(50 * HOUR)));
        assert_eq!(limit(75.0).gone(60 * HOUR), Some(0.6));
        for at in [100 * HOUR, 101 * HOUR, -HOUR] {
            assert_eq!((limit(50.0).gone(at), limit(50.0).pace(at)), (None, None), "it is another round: {at}");
        }
        assert_eq!(Limit { used_up: true, ..limit(100.0) }.pace(60 * HOUR), None);
        assert_eq!(Limit { lasts: None, ..limit(75.0) }.pace(60 * HOUR), None);
        assert_eq!(Limit { percent: None, ..limit(0.0) }.pace(60 * HOUR), None);
    }
}
