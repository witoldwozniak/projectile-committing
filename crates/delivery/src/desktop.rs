//! The desktop over D-Bus: its notifications, and whether it wants quiet, is locked or saves power.
//!
//! - `org.freedesktop.Notifications` shows notifications and tells of clicks. Its property `Inhibited`, which KDE has, says
//!   whether the user doesn't want to be disturbed.
//! - `org.freedesktop.ScreenSaver`, or GNOME's own, says whether the screen is locked.
//! - `org.freedesktop.UPower.PowerProfiles` on the system's bus says whether the computer saves power.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use rune_dbus::{
    Connection, MatchRule, Message, PollSource, SubscriptionId, TryRecv, Value, VarDict, WakeReceiver, WakeSender,
    poll_until, wake_channel,
};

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
    /// Shows a notification. One with the same key takes the place of the last.
    fn show(&mut self, key: &str, title: &str, text: &str);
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
    /// Whether the user doesn't want to be disturbed.
    Quiet(bool),
    Locked(bool),
    SavesPower(bool),
    /// What is wrong, and `None` when it is well again.
    Problem(Option<String>),
}

enum Asked {
    Show { key: String, title: String, text: String },
    Close(String),
}

/// The real one.
pub struct Bus {
    asked: WakeSender<Asked>,
}

impl Desktop for Bus {
    fn show(&mut self, key: &str, title: &str, text: &str) {
        self.ask(Asked::Show { key: key.to_owned(), title: title.to_owned(), text: text.to_owned() });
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
/// they say, from other threads.
pub fn connect(address: Option<String>, tell: impl Fn(News) + Send + Sync + 'static) -> Result<Bus, String> {
    let (asked, asks) = wake_channel().map_err(|problem| format!("The system has no room for a channel: {problem}"))?;
    let tell: Arc<dyn Fn(News) + Send + Sync> = Arc::new(tell);
    let teller = tell.clone();
    thread::spawn(move || {
        // What is shown outlives a break in the connection.
        let mut shown = Shown::default();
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
#[derive(Default)]
struct Shown {
    /// The desktop's number of each, by its key.
    numbers: HashMap<String, u32>,
    /// Comes right before the click that it belongs to.
    token: Option<(u32, String)>,
}

impl Shown {
    fn key(&self, number: u32) -> Option<String> {
        self.numbers.iter().find(|(_, known)| **known == number).map(|(key, _)| key.clone())
    }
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

fn carry_out(bus: &Connection, asked: Asked, shown: &mut Shown, marks_up: bool, tell: &dyn Fn(News)) {
    let call = |member: &str| (Some(NOTIFICATIONS), NOTIFICATIONS_PATH, Some(NOTIFICATIONS), member.to_owned());
    match asked {
        Asked::Show { key, title, text } => {
            // What an agent wrote may hold a link or a picture.
            let text = if marks_up { escape(&text) } else { text };
            let hints: BTreeMap<&str, Value> = BTreeMap::from([
                ("desktop-entry", Value::Str(APP.into())),
                // The sounds are our own.
                ("suppress-sound", Value::Bool(true)),
            ]);
            let old = shown.numbers.get(&key).copied().unwrap_or(0);
            let actions = vec!["default", "Open"];
            let body = (NAME, old, APP, title.as_str(), text.as_str(), actions, hints, -1_i32);
            let (to, path, interface, member) = call("Notify");
            match bus.call::<_, u32>(to, path, interface, &member, &body, CALL) {
                Ok(number) => {
                    shown.numbers.insert(key, number);
                    tell(News::Problem(None));
                }
                Err(why) => tell(News::Problem(Some(format!("The desktop didn't show \"{title}\": {why}")))),
            }
        }
        Asked::Close(key) => {
            if let Some(number) = shown.numbers.remove(&key) {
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
            let Ok((number, _)) = message.decode_body::<(u32, String)>() else { return };
            // Every program hears of every click.
            let Some(key) = shown.key(number) else { return };
            let token = shown.token.take().filter(|(of, _)| *of == number).map(|(_, token)| token);
            tell(News::Clicked { key, token });
        }
        Some("NotificationClosed") => {
            let Ok((number, _)) = message.decode_body::<(u32, u32)>() else { return };
            shown.numbers.retain(|_, known| *known != number);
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
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, Sender, channel};

    use rune_dbus::{CallContext, DbusDecode as _, Decoder, EncodedBody, Interface, MethodError};

    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    /// A bus of our own.
    struct Daemon(Child, String);

    impl Daemon {
        fn start() -> Daemon {
            let mut daemon = Command::new("dbus-daemon");
            daemon.args(["--session", "--nofork", "--nopidfile", "--print-address"]).stdout(Stdio::piped());
            let mut daemon = daemon.spawn().expect("dbus-daemon is installed");
            let mut address = String::new();
            BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
            Daemon(daemon, address.trim().to_owned())
        }
    }

    impl Drop for Daemon {
        fn drop(&mut self) {
            self.0.kill().unwrap();
            self.0.wait().unwrap();
        }
    }

    #[derive(Debug, PartialEq)]
    enum Got {
        Shown { replaces: u32, title: String, text: String, actions: Vec<String> },
        Closed(u32),
    }

    /// Stands in for the desktop's notifications.
    struct Server {
        got: Mutex<Sender<Got>>,
        next: Mutex<u32>,
    }

    impl Interface for Server {
        fn name(&self) -> &'static str {
            NOTIFICATIONS
        }

        fn call(&self, _: &CallContext, member: &str, args: &mut Decoder) -> Result<EncodedBody, MethodError> {
            let wrong = |problem: rune_dbus::Error| MethodError::invalid_args(problem.to_string());
            let got = self.got.lock().unwrap();
            match member {
                "GetCapabilities" => EncodedBody::encode(&(vec!["body", "body-markup", "actions"],)).map_err(wrong),
                "Notify" => {
                    String::decode(args).map_err(wrong)?;
                    let replaces = u32::decode(args).map_err(wrong)?;
                    String::decode(args).map_err(wrong)?;
                    let (title, text) = (String::decode(args).map_err(wrong)?, String::decode(args).map_err(wrong)?);
                    let actions = Vec::<String>::decode(args).map_err(wrong)?;
                    let hints = VarDict::decode(args).map_err(wrong)?;
                    assert_eq!(hints["suppress-sound"], Value::Bool(true));
                    assert_eq!(i32::decode(args).map_err(wrong)?, -1);
                    got.send(Got::Shown { replaces, title, text, actions }).unwrap();
                    let mut next = self.next.lock().unwrap();
                    *next += 1;
                    EncodedBody::encode(&(if replaces == 0 { *next } else { replaces },)).map_err(wrong)
                }
                "CloseNotification" => {
                    let number = u32::decode(args).map_err(wrong)?;
                    got.send(Got::Closed(number)).unwrap();
                    Ok(EncodedBody::empty())
                }
                other => Err(MethodError::unknown_method(other)),
            }
        }

        fn get_property(&self, name: &str) -> Option<Result<Value, MethodError>> {
            (name == "Inhibited").then_some(Ok(Value::Bool(true)))
        }
    }

    /// The stand-in's connection answers in a thread of its own.
    fn serve_on(address: &str) -> (Connection, Receiver<Got>) {
        let bus = Connection::connect_address(address, LONG).unwrap();
        let (got, all) = channel();
        bus.serve_at(NOTIFICATIONS_PATH, Server { got: Mutex::new(got), next: Mutex::new(0) });
        bus.request_name(NOTIFICATIONS, 0, LONG).unwrap();
        let answers = bus.clone();
        thread::spawn(move || {
            loop {
                let mut sources = [PollSource::read(answers.as_fd())];
                if poll_until(&mut sources, None).is_err() || answers.pump_incoming().is_err() {
                    return;
                }
            }
        });
        (bus, all)
    }

    #[test]
    fn a_notification_is_shown_replaced_clicked_and_taken_back() {
        let daemon = Daemon::start();
        let (server, got) = serve_on(&daemon.1);
        let (tell, news) = channel();
        let mut desktop = connect(Some(daemon.1.clone()), move |what| {
            // Whether this computer saves power is none of this test's business.
            if !matches!(what, News::SavesPower(_)) {
                tell.send(what).ok();
            }
        })
        .unwrap();
        let next = || news.recv_timeout(LONG).unwrap();
        assert_eq!([next(), next(), next()], [News::Quiet(true), News::Locked(false), News::Problem(None)]);

        desktop.show("a", "Waits", "<a href=\"https://example.com\">Look</a> & see");
        let actions = vec!["default".to_owned(), "Open".to_owned()];
        let text = "&lt;a href=\"https://example.com\"&gt;Look&lt;/a&gt; &amp; see".to_owned();
        let first = Got::Shown { replaces: 0, title: "Waits".into(), text, actions: actions.clone() };
        assert_eq!(got.recv_timeout(LONG), Ok(first));
        assert_eq!(next(), News::Problem(None));
        desktop.show("a", "Still waits", "");
        let second = Got::Shown { replaces: 1, title: "Still waits".into(), text: String::new(), actions };
        assert_eq!(got.recv_timeout(LONG), Ok(second));
        assert_eq!(next(), News::Problem(None));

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
        desktop.show("b", "Next", "");
        assert!(matches!(got.recv_timeout(LONG), Ok(Got::Shown { replaces: 0, .. })), "closed once");
    }

    #[test]
    fn a_desktop_without_notifications_is_said() {
        let daemon = Daemon::start();
        let (tell, news) = channel();
        let _desktop = connect(Some(daemon.1.clone()), move |what| {
            tell.send(what).ok();
        });
        let said = std::iter::from_fn(|| news.recv_timeout(LONG).ok());
        let problem = said.filter_map(|what| if let News::Problem(problem) = what { problem } else { None }).next();
        assert!(problem.unwrap().contains("shows no notifications"));
    }
}
