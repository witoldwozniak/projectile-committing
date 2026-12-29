//! What the user chose for the whole app. The window writes it to `~/.config/projectile-committing/settings.json`, and the
//! program that delivers to agents reads it there, because it works on when the window is closed (`format/settings.json`).
//! Whoever needs another setting asks the coordinator for a field here.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::agents::When;
use crate::{BankedReset, ModelChoice};

/// A field that isn't in the file has the value it starts with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// What Enter does while an agent works. Ctrl+Enter does the other.
    pub enter: When,
    pub web_links: WebLinks,
    pub file_links: FileLinks,

    /// What new threads start with, by the project's folder.
    pub project_models: BTreeMap<String, ModelChoice>,
    /// What they start with in all other projects. `None` leaves it to the harness.
    pub model: Option<ModelChoice>,
    pub favorites: Vec<ModelChoice>,

    pub notifications: Notifications,
    /// Whether a note in the window takes the place of a notification while the window has the focus.
    pub notes_in_window: bool,
    /// Notifications show commands and what was said also while the screen is locked.
    pub words_when_locked: bool,
    /// Projects that are silent, by their folders.
    pub muted: BTreeSet<String>,
    pub sounds: bool,
    /// Sounds that are off by themselves.
    pub silent: BTreeSet<Sound>,

    /// Movement becomes a short fade, also when the system doesn't ask for it.
    pub less_motion: bool,
    pub colors: Colors,
    /// How large everything in the window is, in percent. `None` is as large as the text on the desktop.
    pub size: Option<u16>,

    /// The computer stays awake while an agent works.
    pub stay_awake: bool,
    /// Threads go on by themselves after a restart.
    pub go_on: bool,
    pub look_for_updates: bool,
    /// Looks for nothing that can wait while the screen is locked or the computer saves power.
    pub rest_when_locked: bool,

    /// Banked resets that the user entered, by [`crate::Plan::provider`].
    pub resets: BTreeMap<String, Vec<BankedReset>>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            enter: When::Now,
            web_links: WebLinks::Display,
            file_links: FileLinks::Dialog,
            project_models: BTreeMap::new(),
            model: None,
            favorites: Vec::new(),
            notifications: Notifications::NeedsUser,
            notes_in_window: true,
            words_when_locked: false,
            muted: BTreeSet::new(),
            sounds: true,
            silent: BTreeSet::new(),
            less_motion: false,
            colors: Colors::Dark,
            size: None,
            stay_awake: true,
            go_on: true,
            look_for_updates: true,
            rest_when_locked: true,
            resets: BTreeMap::new(),
        }
    }
}

/// Where a link to a web page opens. Ctrl and a click does the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebLinks {
    /// In the built-in browser, as a tab on the display.
    Display,
    /// In the user's own browser.
    Browser,
}

/// Where a link to a file opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileLinks {
    /// Over the window.
    Dialog,
    /// As a tab on the display.
    Display,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Notifications {
    /// None, reminders included.
    Off,
    /// Approvals, questions and failures. Reminders too.
    NeedsUser,
    Everything,
}

/// What a sound goes with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    Merge,
    Question,
    Failure,
    Finished,
    Message,
}

/// The two sets of colors in the crate `look`: dark, and a lighter dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Colors {
    Dark,
    Lighter,
}
