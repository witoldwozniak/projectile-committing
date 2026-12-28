//! What the user is told, and in which way: the rules under "Notifications" and "Sounds" in docs/plan.md.

use serde::{Deserialize, Serialize};
use types::tracker::MessageRef;
use types::{Notifications, Settings, Sound};

/// Something to tell the user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// Names it. A later one with the same key takes its place.
    pub key: String,
    pub kind: Kind,
    pub title: String,
    pub text: String,
    /// What stands in place of `text` while the screen is locked: no command, and nothing that was said.
    #[serde(skip)]
    pub text_when_locked: String,
    /// What a click opens.
    pub opens: Opens,
    /// The session that it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The folder of its project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    /// The answers that it offers as buttons.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// An approval, a question, or a session that stands still until the user says how to go on.
    Question,
    Failure,
    Merge,
    /// A task or a thread.
    Finished,
    /// An agent answered in a conversation.
    Message,
    Reminder,
    /// A limit that is nearly used up, or a banked reset that ends.
    Usage,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Opens {
    Message(MessageRef),
    Session(String),
    Home,
    Usage,
}

/// How the user is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// By the system.
    System,
    /// By a note in the window.
    Window,
}

/// What the user looks at.
#[derive(Clone, Copy, Debug, Default)]
pub struct Looking<'a> {
    /// A window has the focus.
    pub at_window: bool,
    /// The sessions that are on screen in it.
    pub shows: &'a [String],
}

/// Whether the setting and the project let it through at all.
pub fn wanted(notice: &Notice, settings: &Settings) -> bool {
    let muted = notice.home.as_ref().is_some_and(|home| settings.muted.contains(home));
    match (settings.notifications, notice.kind) {
        (Notifications::Off, _) => false,
        // The user asked for a reminder, so a muted project doesn't keep it back.
        (_, Kind::Reminder | Kind::Usage) => true,
        (Notifications::NeedsUser, Kind::Question | Kind::Failure) | (Notifications::Everything, _) => !muted,
        (Notifications::NeedsUser, Kind::Merge | Kind::Finished | Kind::Message) => false,
    }
}

fn on_screen(notice: &Notice, looking: Looking) -> bool {
    // A reminder says something that the messages on the screen don't.
    notice.kind != Kind::Reminder
        && looking.at_window
        && notice.session.as_ref().is_some_and(|session| looking.shows.contains(session))
}

pub fn way(notice: &Notice, settings: &Settings, looking: Looking) -> Option<Way> {
    if !wanted(notice, settings) || on_screen(notice, looking) {
        None
    } else if !looking.at_window {
        Some(Way::System)
    } else {
        settings.notes_in_window.then_some(Way::Window)
    }
}

/// The sound that goes with it. Whether somebody talks or doesn't want to be disturbed is asked when it is played.
pub fn sound(notice: &Notice, settings: &Settings, looking: Looking) -> Option<Sound> {
    let sound = match notice.kind {
        Kind::Question => Sound::Question,
        Kind::Failure => Sound::Failure,
        Kind::Merge => Sound::Merge,
        Kind::Finished => Sound::Finished,
        Kind::Message => Sound::Message,
        Kind::Reminder | Kind::Usage => return None,
    };
    let plays =
        wanted(notice, settings) && !on_screen(notice, looking) && settings.sounds && !settings.silent.contains(&sound);
    plays.then_some(sound)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 7] =
        [Kind::Question, Kind::Failure, Kind::Merge, Kind::Finished, Kind::Message, Kind::Reminder, Kind::Usage];

    fn notice(kind: Kind) -> Notice {
        let [title, text, text_when_locked] = [const { String::new() }; 3];
        let (session, home) = (Some("ses_1".into()), Some("/work/a".into()));
        let (opens, choices) = (Opens::Home, Vec::new());
        Notice { key: "a".into(), kind, title, text, text_when_locked, opens, session, home, choices }
    }

    fn settings(notifications: Notifications) -> Settings {
        Settings { notifications, ..Settings::default() }
    }

    fn told(settings: &Settings) -> Vec<Kind> {
        KINDS.into_iter().filter(|kind| way(&notice(*kind), settings, Looking::default()).is_some()).collect()
    }

    #[test]
    fn each_setting_lets_through_what_it_says() {
        assert_eq!(told(&settings(Notifications::Off)), []);
        let needs = [Kind::Question, Kind::Failure, Kind::Reminder, Kind::Usage];
        assert_eq!(told(&settings(Notifications::NeedsUser)), needs);
        assert_eq!(told(&Settings::default()), needs, "it starts with that");
        assert_eq!(told(&settings(Notifications::Everything)), KINDS);
        let muted = Settings { muted: ["/work/a".into()].into(), ..settings(Notifications::Everything) };
        assert_eq!(told(&muted), [Kind::Reminder, Kind::Usage]);
    }

    #[test]
    fn a_window_with_the_focus_shows_it_itself_and_nothing_about_what_is_on_screen() {
        let everything = settings(Notifications::Everything);
        let question = notice(Kind::Question);
        let away = Looking { at_window: false, shows: &["ses_1".into()] };
        assert_eq!(way(&question, &everything, away), Some(Way::System), "nobody looks at that window");
        let elsewhere = Looking { at_window: true, shows: &["ses_2".into()] };
        assert_eq!(way(&question, &everything, elsewhere), Some(Way::Window));
        assert_eq!(sound(&question, &everything, elsewhere), Some(Sound::Question));
        let there = Looking { at_window: true, shows: &["ses_1".into()] };
        assert_eq!((way(&question, &everything, there), sound(&question, &everything, there)), (None, None));
        assert_eq!(way(&notice(Kind::Reminder), &everything, there), Some(Way::Window));
        let no_notes = Settings { notes_in_window: false, ..everything };
        assert_eq!(way(&question, &no_notes, elsewhere), None);
        assert_eq!(way(&question, &no_notes, away), Some(Way::System));
    }

    #[test]
    fn sounds_can_be_off_together_and_one_by_one() {
        let play = |settings: &Settings| -> Vec<Sound> {
            KINDS.into_iter().filter_map(|kind| sound(&notice(kind), settings, Looking::default())).collect()
        };
        let all = [Sound::Question, Sound::Failure, Sound::Merge, Sound::Finished, Sound::Message];
        let everything = settings(Notifications::Everything);
        assert_eq!(play(&everything), all);
        assert_eq!(play(&settings(Notifications::NeedsUser)), all[..2]);
        assert_eq!(play(&settings(Notifications::Off)), []);
        assert_eq!(play(&Settings { sounds: false, ..everything.clone() }), []);
        assert_eq!(play(&Settings { muted: ["/work/a".into()].into(), ..everything.clone() }), []);
        for (at, silent) in all.into_iter().enumerate() {
            let mut rest = all.to_vec();
            rest.remove(at);
            assert_eq!(play(&Settings { silent: [silent].into(), ..everything.clone() }), rest);
        }
    }
}
