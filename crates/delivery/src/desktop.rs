//! The desktop over D-Bus: its notifications, and whether it wants quiet, is locked or saves power.
//!
//! - `org.freedesktop.Notifications` shows notifications and tells of clicks. Its property `Inhibited`, which KDE has, says
//!   whether the user doesn't want to be disturbed.
//! - `org.freedesktop.ScreenSaver`, or GNOME's own, says whether the screen is locked.
//! - `org.freedesktop.UPower.PowerProfiles` on the system's bus says whether the computer saves power.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use rune_dbus::{
    Connection, MatchRule, Message, PollSource, SubscriptionId, TryRecv, Value, VarDict, WakeReceiver, WakeSender,
    poll_until, wake_channel,
};
use serde::{Deserialize, Serialize};

use crate::files;
use crate::notices::Choice;

/// How long a call may take. The first one can start the program that answers.
const CALL: Duration = Duration::from_secs(10);
/// The wait before a new try to connect.
const AGAIN: Duration = Duration::from_secs(5);

/// The entry in the app menu, which gives a notification its name and its icon.
const APP: &str = "dev.witoldwozniak.projectile-committing";
const NAME: &str = "Projectile Committing";

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// The screen's lock: interface and path. GNOME has only its own.
const LOCKS: [(&str, &str); 2] = [
    ("org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver"),
    ("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver"),
];
const POWER: &str = "org.freedesktop.UPower.PowerProfiles";
const POWER_PATH: &str = "/org/freedesktop/UPower/PowerProfiles";
const SAVES: &str = "power-saver";

pub trait Desktop {
    /// Shows a notification, with a button for each choice. One with the same key takes the place of the last.
    /// [`News::Shown`] or [`News::NotShown`] says how it went, as soon as the desktop can be reached.
    fn show(&mut self, key: &str, title: &str, text: &str, choices: &[Choice]);
    /// Takes it back, if it is still there.
    fn close(&mut self, key: &str);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Clicked {
        key: String,
        /// Lets a window come to the front.
        token: Option<String>,
    },
    /// One of its buttons was clicked, by [`Choice::id`].
    Chose {
        key: String,
        choice: String,
    },
    /// The desktop took it, by [`Desktop::show`]'s key.
    Shown(String),
    /// It didn't. [`News::Problem`] says why.
    NotShown(String),
    /// It isn't there any more.
    Gone(String),
    /// Whether the user doesn't want to be disturbed.
    Quiet(bool),
    Locked(bool),
    SavesPower(bool),
    /// What is wrong, and `None` when it is well again.
    Problem(Option<String>),
}

enum Asked {
    Show { key: String, title: String, text: String, choices: Vec<Choice> },
    Close(String),
}

/// The real one.
pub struct Bus {
    asked: WakeSender<Asked>,
}

impl Desktop for Bus {
    fn show(&mut self, key: &str, title: &str, text: &str, choices: &[Choice]) {
        let (title, text) = (title.to_owned(), text.to_owned());
        self.ask(Asked::Show { key: key.to_owned(), title, text, choices: choices.to_vec() });
    }

    fn close(&mut self, key: &str) {
        self.ask(Asked::Close(key.to_owned()));
    }
}

impl Bus {
    fn ask(&self, asked: Asked) {
        assert!(self.asked.send(asked).is_ok(), "the thread for the desktop runs for good");
    }
}

/// Connects to both buses. `address` is that of the session's bus, `None` for the one of this desktop. `tell` gets what
/// they say, from other threads. `file` keeps which notifications are there, so that the next start can take them back.
pub fn connect(
    address: Option<String>,
    file: PathBuf,
    tell: impl Fn(News) + Send + Sync + 'static,
) -> Result<Bus, String> {
    let (asked, asks) = wake_channel().map_err(|problem| format!("The system has no room for a channel: {problem}"))?;
    let tell: Arc<dyn Fn(News) + Send + Sync> = Arc::new(tell);
    let teller = tell.clone();
    thread::spawn(move || {
        // What is shown outlives a break in the connection.
        let mut shown = Shown::read(file);
        loop {
            let connected = match &address {
                Some(address) => Connection::connect_address(address, CALL),
                None => Connection::session(),
            };
            let Err(why) = connected.and_then(|bus| serve(&bus, &asks, &mut shown, &*teller));
            teller(News::Problem(Some(format!("The desktop shows no notifications: {why}"))));
            thread::sleep(AGAIN);
        }
    });
    thread::spawn(move || {
        // A computer without it has no such mode, so nothing is wrong then.
        let Err(why) = power(&*tell);
        eprintln!("Whether the computer saves power isn't known: {why}");
    });
    Ok(Bus { asked })
}

/// The notifications that are there.
struct Shown {
    file: PathBuf,
    kept: Kept,
    /// Comes right before the click that it belongs to.
    token: Option<(u32, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    /// Who gave the numbers. Another one uses them for something else.
    server: String,
    /// The desktop's number of each, by its key.
    numbers: BTreeMap<String, u32>,
}

impl Shown {
    fn read(file: PathBuf) -> Shown {
        let kept = files::read(&file).unwrap_or_else(|why| {
            // All that is lost is taking a few of them back.
            eprintln!("{why}");
            None
        });
        Shown { file, kept: kept.unwrap_or_default(), token: None }
    }

    fn key(&self, number: u32) -> Option<String> {
        self.kept.numbers.iter().find(|(_, known)| **known == number).map(|(key, _)| key.clone())
    }

    fn change(&mut self, change: impl FnOnce(&mut Kept)) {
        let before = self.kept.clone();
        change(&mut self.kept);
        if self.kept != before
            && let Err(why) = files::write(&self.file, &self.kept)
        {
            eprintln!("{why}");
        }
    }
}

/// Names the program that shows notifications now, as long as it runs.
fn server(bus: &Connection) -> rune_dbus::Result<String> {
    const BUS: &str = "org.freedesktop.DBus";
    let ask = |member: &str| bus.call::<_, String>(Some(BUS), "/org/freedesktop/DBus", Some(BUS), member, &(), CALL);
    let owner: String =
        bus.call(Some(BUS), "/org/freedesktop/DBus", Some(BUS), "GetNameOwner", &(NOTIFICATIONS,), CALL)?;
    Ok(format!("{} {owner}", ask("GetId")?))
}

fn changed(name: &str, path: &str) -> MatchRule {
    MatchRule::signal().sender(name).path(path).interface(PROPERTIES).member("PropertiesChanged").arg(0, name)
}

/// The new value of a property, when the signal has it.
fn property(message: &Message, name: &str) -> Option<Value> {
    let (_, mut changed, _) = message.decode_body::<(String, VarDict, Vec<String>)>().ok()?;
    changed.remove(name).map(Value::into_unwrapped)
}

fn serve(
    bus: &Connection,
    asks: &WakeReceiver<Asked>,
    shown: &mut Shown,
    tell: &dyn Fn(News),
) -> rune_dbus::Result<std::convert::Infallible> {
    // One subscription for all of its signals keeps a token before its click. Only the server's count.
    let from_server = MatchRule::signal().sender(NOTIFICATIONS).interface(NOTIFICATIONS).path(NOTIFICATIONS_PATH);
    let clicks = bus.subscribe(from_server, CALL)?;
    let quiet = bus.subscribe(changed(NOTIFICATIONS, NOTIFICATIONS_PATH), CALL)?;
    let can: Vec<String> =
        bus.call(Some(NOTIFICATIONS), NOTIFICATIONS_PATH, Some(NOTIFICATIONS), "GetCapabilities", &(), CALL)?;
    let server = server(bus)?;
    if shown.kept.server != server {
        shown.change(|kept| *kept = Kept { server, numbers: BTreeMap::new() });
    }
    let marks_up = can.iter().any(|can| can == "body-markup");
    // Not every desktop has it. Without it, nobody asks for quiet.
    let inhibited = bus.get_property::<bool>(NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS, "Inhibited", CALL);
    tell(News::Quiet(inhibited.unwrap_or(false)));
    let mut locks: Vec<SubscriptionId> = Vec::new();
    let mut locked = false;
    for (name, path) in LOCKS {
        locks.push(bus.subscribe(MatchRule::signal().interface(name).member("ActiveChanged"), CALL)?);
        // One of the two isn't there.
        locked |= bus.call::<_, bool>(Some(name), path, Some(name), "GetActive", &(), CALL).unwrap_or(false);
    }
    tell(News::Locked(locked));
    tell(News::Problem(None));

    loop {
        asks.clear_wakeup();
        loop {
            match asks.try_recv() {
                TryRecv::Item(asked) => carry_out(bus, asked, shown, marks_up, tell),
                TryRecv::Empty => break,
                TryRecv::Closed => return Err(rune_dbus::Error::Cancelled),
            }
        }
        while let Some(message) = bus.try_next_signal(clicks) {
            take(&message, shown, tell);
        }
        while let Some(message) = bus.try_next_signal(quiet) {
            if let Some(Value::Bool(quiet)) = property(&message, "Inhibited") {
                tell(News::Quiet(quiet));
            }
        }
        for lock in &locks {
            while let Some(message) = bus.try_next_signal(*lock) {
                if let Ok(locked) = message.decode_body::<bool>() {
                    tell(News::Locked(locked));
                }
            }
        }
        // A call above can have read something from the bus that is in none of the queues now.
        let mut sources = [PollSource::read(bus.as_fd()), PollSource::read(asks.as_fd())];
        poll_until(&mut sources, None)?;
        bus.pump_incoming()?;
    }
}

/// What an agent wrote may hold letters that nobody sees, and that turn others around, so that a sentence reads as another one.
/// The window spells them out, and in the few words here they are left out. Emoji need the two that join letters.
fn seen(text: &str) -> String {
    let hidden = |letter: char| {
        matches!(letter, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
            || letter.is_control() && letter != '\n'
    };
    text.chars().filter(|letter| !hidden(*letter)).collect()
}

fn carry_out(bus: &Connection, asked: Asked, shown: &mut Shown, marks_up: bool, tell: &dyn Fn(News)) {
    let call = |member: &str| (Some(NOTIFICATIONS), NOTIFICATIONS_PATH, Some(NOTIFICATIONS), member.to_owned());
    match asked {
        Asked::Show { key, title, text, choices } => {
            let (title, text) = (seen(&title), seen(&text));
            // What an agent wrote may hold a link or a picture.
            let text = if marks_up { escape(&text) } else { text };
            let hints: BTreeMap<&str, Value> = BTreeMap::from([
                ("desktop-entry", Value::Str(APP.into())),
                // The sounds are our own.
                ("suppress-sound", Value::Bool(true)),
                // GNOME hides it on the lock screen then.
                ("x-gnome-privacy-scope", Value::Str("user".into())),
            ]);
            let old = shown.kept.numbers.get(&key).copied().unwrap_or(0);
            let mut actions = vec!["default", "Open"];
            // The answer is matched by the id, so that one stays as it is.
            let labels: Vec<String> = choices.iter().map(|choice| seen(&choice.label)).collect();
            actions.extend(choices.iter().zip(&labels).flat_map(|(choice, label)| [&*choice.id, &**label]));
            let body = (NAME, old, APP, title.as_str(), text.as_str(), actions, hints, -1_i32);
            let (to, path, interface, member) = call("Notify");
            match bus.call::<_, u32>(to, path, interface, &member, &body, CALL) {
                Ok(number) => {
                    shown.change(|kept| {
                        kept.numbers.insert(key.clone(), number);
                    });
                    tell(News::Problem(None));
                    tell(News::Shown(key));
                }
                Err(why) => {
                    tell(News::Problem(Some(format!("The desktop didn't show \"{title}\": {why}"))));
                    tell(News::NotShown(key));
                }
            }
        }
        Asked::Close(key) => {
            if let Some(number) = shown.kept.numbers.get(&key).copied() {
                shown.change(|kept| {
                    kept.numbers.remove(&key);
                });
                let (to, path, interface, member) = call("CloseNotification");
                // The desktop may have forgotten it already.
                bus.call::<_, ()>(to, path, interface, &member, &(number,), CALL).ok();
            }
        }
    }
}

fn take(message: &Message, shown: &mut Shown, tell: &dyn Fn(News)) {
    match message.header.member.as_deref() {
        Some("ActivationToken") => shown.token = message.decode_body::<(u32, String)>().ok(),
        Some("ActionInvoked") => {
            let Ok((number, action)) = message.decode_body::<(u32, String)>() else { return };
            // Every program hears of every click.
            let Some(key) = shown.key(number) else { return };
            let token = shown.token.take().filter(|(of, _)| *of == number).map(|(_, token)| token);
            tell(if action == "default" { News::Clicked { key, token } } else { News::Chose { key, choice: action } });
        }
        Some("NotificationClosed") => {
            let Ok((number, _)) = message.decode_body::<(u32, u32)>() else { return };
            let Some(key) = shown.key(number) else { return };
            shown.change(|kept| {
                kept.numbers.remove(&key);
            });
            tell(News::Gone(key));
        }
        _ => {}
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Whether the computer saves power, for as long as the system's bus is there.
fn power(tell: &dyn Fn(News)) -> rune_dbus::Result<std::convert::Infallible> {
    let bus = Connection::system()?;
    let changes = bus.subscribe(changed(POWER, POWER_PATH), CALL)?;
    let profile = bus.get_property::<String>(POWER, POWER_PATH, POWER, "ActiveProfile", CALL)?;
    tell(News::SavesPower(profile == SAVES));
    loop {
        let message = bus.wait_signal(changes, None, None)?;
        if let Some(Value::Str(profile)) = property(&message, "ActiveProfile") {
            tell(News::SavesPower(profile == SAVES));
        }
    }
}

#[cfg(test)]
#[path = "../tests/stand_in/desktop.rs"]
mod stand_in;

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::stand_in::{Daemon, Got, LONG, REFUSED, serve_on};
    use super::*;
    use crate::files::tests::nowhere;

    #[test]
    fn a_notification_is_shown_replaced_clicked_and_taken_back() {
        let (daemon, folder) = (Daemon::start(), nowhere());
        let (server, got) = serve_on(&daemon.1, true);
        let (tell, news) = channel();
        let mut desktop = connect(Some(daemon.1.clone()), folder.join("shown.json"), move |what| {
            // Whether this computer saves power is none of this test's business.
            if !matches!(what, News::SavesPower(_)) {
                tell.send(what).ok();
            }
        })
        .unwrap();
        let next = || news.recv_timeout(LONG).unwrap();
        assert_eq!([next(), next(), next()], [News::Quiet(true), News::Locked(false), News::Problem(None)]);

        desktop.show("a", "Waits", "<a href=\"https://example.com\">Look</a> & see", &[]);
        let actions = vec!["default".to_owned(), "Open".to_owned()];
        let text = "&lt;a href=\"https://example.com\"&gt;Look&lt;/a&gt; &amp; see".to_owned();
        let first = Got::Shown { replaces: 0, title: "Waits".into(), text, actions: actions.clone() };
        assert_eq!(got.recv_timeout(LONG), Ok(first));
        assert_eq!([next(), next()], [News::Problem(None), News::Shown("a".into())]);
        desktop.show("a", "Still waits", "", &[]);
        let second = Got::Shown { replaces: 1, title: "Still waits".into(), text: String::new(), actions };
        assert_eq!(got.recv_timeout(LONG), Ok(second));
        assert_eq!([next(), next()], [News::Problem(None), News::Shown("a".into())]);

        let emit = |member: &str, number: u32, word: &str| {
            server.emit_signal(None, NOTIFICATIONS_PATH, NOTIFICATIONS, member, &(number, word)).unwrap();
        };
        emit("ActionInvoked", 77, "default");
        emit("ActivationToken", 1, "token");
        emit("ActionInvoked", 1, "default");
        assert_eq!(next(), News::Clicked { key: "a".into(), token: Some("token".into()) }, "77 isn't ours");

        let quiet = VarDict::from_iter([("Inhibited".to_owned(), Value::Bool(false))]);
        server.emit_properties_changed(NOTIFICATIONS_PATH, NOTIFICATIONS, quiet, &[]).unwrap();
        assert_eq!(next(), News::Quiet(false));
        let (name, path) = LOCKS[0];
        server.emit_signal(None, path, name, "ActiveChanged", &(true,)).unwrap();
        assert_eq!(next(), News::Locked(true));

        desktop.close("a");
        assert_eq!(got.recv_timeout(LONG), Ok(Got::Closed(1)));
        desktop.close("a");
        let stop = Choice { id: "stop".into(), label: "Stop".into() };
        desktop.show("b", "Next", "", &[stop]);
        let Ok(Got::Shown { replaces: 0, actions, .. }) = got.recv_timeout(LONG) else { panic!("closed once") };
        assert_eq!(actions, ["default", "Open", "stop", "Stop"]);
        assert_eq!([next(), next()], [News::Problem(None), News::Shown("b".into())]);
        emit("ActionInvoked", 3, "stop");
        assert_eq!(next(), News::Chose { key: "b".into(), choice: "stop".into() });

        // One that the desktop refuses is said, and by its key.
        desktop.show("e", REFUSED, "", &[]);
        assert!(matches!(next(), News::Problem(Some(why)) if why.contains("too many notifications")));
        assert_eq!(next(), News::NotShown("e".into()));

        // The next start knows what is there, and takes it back.
        let mut later = connect(Some(daemon.1.clone()), folder.join("shown.json"), |_| {}).unwrap();
        later.close("b");
        assert_eq!(got.recv_timeout(LONG), Ok(Got::Closed(3)));
        // The numbers of another desktop are somebody else's.
        let other = Daemon::start();
        let (_bus, closed) = serve_on(&other.1, true);
        desktop.show("c", "One more", "", &[]);
        assert!(matches!(got.recv_timeout(LONG), Ok(Got::Shown { .. })));
        assert_eq!([next(), next()], [News::Problem(None), News::Shown("c".into())]);
        let mut elsewhere = connect(Some(other.1.clone()), folder.join("shown.json"), |_| {}).unwrap();
        elsewhere.close("c");
        elsewhere.show("d", "Here", "", &[]);
        assert!(matches!(closed.recv_timeout(LONG), Ok(Got::Shown { replaces: 0, .. })), "nothing was closed there");
        // The threads of the three go on until the test ends, and may write there.
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn letters_that_nobody_sees_turn_nothing_around() {
        assert_eq!(seen("rm \u{202e}txt.exe\u{202c}\u{200b}\u{7}\nLook 👩\u{200d}🚀"), "rm txt.exe\nLook 👩\u{200d}🚀");
    }

    #[test]
    fn a_button_reads_as_what_it_does_and_keeps_its_id() {
        let (daemon, folder) = (Daemon::start(), nowhere());
        let (_server, got) = serve_on(&daemon.1, true);
        let mut desktop = connect(Some(daemon.1.clone()), folder.join("shown.json"), |_| {}).unwrap();
        // The answer is matched by the id, so even one with such letters arrives as it is.
        let id = "al\u{200b}low\u{202e}";
        let choice = Choice { id: id.into(), label: "Al\u{200b}low \u{202e}txt.exe\u{202c}".into() };
        desktop.show("a", "Waits", "", &[choice]);
        let Ok(Got::Shown { actions, .. }) = got.recv_timeout(LONG) else { panic!("it is shown") };
        assert_eq!(actions, ["default", "Open", id, "Allow txt.exe"]);
        // The thread goes on until the test ends, and may write there.
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn a_desktop_without_notifications_is_said() {
        let (daemon, folder) = (Daemon::start(), nowhere());
        let (tell, news) = channel();
        let _desktop = connect(Some(daemon.1.clone()), folder.join("shown.json"), move |what| {
            tell.send(what).ok();
        });
        let said = std::iter::from_fn(|| news.recv_timeout(LONG).ok());
        let problem = said.filter_map(|what| if let News::Problem(problem) = what { problem } else { None }).next();
        assert!(problem.unwrap().contains("shows no notifications"));
    }
}
