//! Tells when the screen is locked, because then nobody expects to be listened to.

use std::thread;
use std::time::Duration;

use rune_dbus::{Connection, MatchRule};

const ANSWERS: Duration = Duration::from_secs(5);
const LOGIN: &str = "org.freedesktop.login1";
/// The session of the desktop, also for a program that the desktop started outside of it.
const SESSION: &str = "/org/freedesktop/login1/session/auto";

/// The programs that lock the screen, and say so. Each has its object at the path of the same name.
const SAVERS: [&str; 5] = [
    "org.freedesktop.ScreenSaver",
    "org.gnome.ScreenSaver",
    "org.cinnamon.ScreenSaver",
    "org.mate.ScreenSaver",
    "org.xfce.ScreenSaver",
];

/// Calls `locked` each time, from another thread. Desktops say it in different places, so it listens in all of them.
pub fn watch(locked: impl Fn() + Clone + Send + 'static) -> Result<(), String> {
    watch_on(&session, &system, locked)
}

/// Whether the screen is locked now. An error means that nobody says so.
pub fn is_locked() -> Result<bool, String> {
    is_locked_on(&session, &system)
}

fn session() -> rune_dbus::Result<Connection> {
    Connection::session_timeout(ANSWERS)
}

fn system() -> rune_dbus::Result<Connection> {
    Connection::system_timeout(ANSWERS)
}

type Bus<'a> = &'a dyn Fn() -> rune_dbus::Result<Connection>;

fn is_locked_on(session: Bus, system: Bus) -> Result<bool, String> {
    let hint =
        |bus: Connection| bus.get_property(LOGIN, SESSION, "org.freedesktop.login1.Session", "LockedHint", ANSWERS);
    if system().and_then(hint).is_ok_and(|locked: bool| locked) {
        return Ok(true);
    }
    // A desktop that never sets that hint looks unlocked for ever, so "no" counts only from a program that locks.
    let unknown = "This desktop doesn't say whether the screen is locked";
    let bus = session().map_err(|why| format!("{unknown} ({why})"))?;
    let mut answers = SAVERS.iter().filter_map(|name| {
        // Asking one that doesn't run could start it.
        let bus_name = "org.freedesktop.DBus";
        let runs =
            bus.call(Some(bus_name), "/org/freedesktop/DBus", Some(bus_name), "NameHasOwner", &(*name,), ANSWERS);
        let (true,) = runs.ok()? else { return None };
        let path = format!("/{}", name.replace('.', "/"));
        bus.call(Some(name), &path, Some(name), "GetActive", &(), ANSWERS).ok().map(|(active,): (bool,)| active)
    });
    let first = answers.next().ok_or(unknown)?;
    Ok(first || answers.any(|active| active))
}

fn watch_on(session: Bus, system: Bus, locked: impl Fn() + Clone + Send + 'static) -> Result<(), String> {
    let savers = SAVERS.map(|name| {
        let rule = MatchRule::signal().interface(name).member("ActiveChanged");
        let locked = locked.clone();
        follow(session(), rule, move |_, message| {
            if message.decode_body::<(bool,)>().is_ok_and(|(active,)| active) {
                locked();
            }
        })
    });
    let rule = MatchRule::signal()
        .sender(LOGIN)
        .interface("org.freedesktop.DBus.Properties")
        .member("PropertiesChanged")
        .path_namespace("/org/freedesktop/login1/session");
    let login = follow(system(), rule, move |bus, _| {
        if bus
            .get_property::<bool>(LOGIN, SESSION, "org.freedesktop.login1.Session", "LockedHint", ANSWERS)
            .unwrap_or(false)
        {
            locked();
        }
    });
    if savers.iter().chain([&login]).all(Result::is_err) {
        let why = login.expect_err("all of them failed");
        return Err(format!("This desktop doesn't say when the screen is locked ({why})"));
    }
    Ok(())
}

fn follow(
    bus: rune_dbus::Result<Connection>,
    rule: MatchRule,
    each: impl Fn(&Connection, &rune_dbus::Message) + Send + 'static,
) -> Result<(), String> {
    let bus = bus.map_err(|why| why.to_string())?;
    let signals = bus.subscribe(rule, ANSWERS).map_err(|why| why.to_string())?;
    thread::spawn(move || {
        while let Ok(message) = bus.wait_signal(signals, None, None) {
            each(&bus, &message);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc::channel;

    use rune_dbus::{CallContext, Decoder, EncodedBody, Interface, MethodError, Value};

    use super::*;

    /// A bus of its own, that ends with the test.
    struct Bus(Child, String);

    impl Bus {
        fn new() -> Bus {
            let mut program = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address"])
                .stdout(Stdio::piped())
                .spawn()
                .expect("the test needs dbus-daemon");
            let mut address = String::new();
            BufReader::new(program.stdout.take().unwrap()).read_line(&mut address).unwrap();
            Bus(program, address.trim().to_owned())
        }

        fn connect(&self) -> rune_dbus::Result<Connection> {
            Connection::connect_address(&self.1, ANSWERS)
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            self.0.kill().unwrap();
            self.0.wait().unwrap();
        }
    }

    /// The login service, with a session that is locked or not.
    struct Session(bool);

    impl Interface for Session {
        fn name(&self) -> &'static str {
            "org.freedesktop.login1.Session"
        }

        fn call(&self, _: &CallContext<'_>, name: &str, _: &mut Decoder<'_>) -> Result<EncodedBody, MethodError> {
            Err(MethodError::unknown_method(name))
        }

        fn get_property(&self, name: &str) -> Option<Result<Value, MethodError>> {
            (name == "LockedHint").then_some(Ok(Value::Bool(self.0)))
        }
    }

    #[test]
    fn it_is_told_when_the_screen_is_locked_and_not_when_it_is_unlocked() {
        let (session, system) = (Bus::new(), Bus::new());
        let (send, locks) = channel();
        watch_on(&|| session.connect(), &|| system.connect(), move || send.send(()).unwrap()).unwrap();
        let waits = |what: &str, expected: bool| {
            let wait = Duration::from_millis(if expected { 5000 } else { 300 });
            assert_eq!(locks.recv_timeout(wait).is_ok(), expected, "{what}");
        };
        let desktop = session.connect().unwrap();
        for name in ["org.freedesktop.ScreenSaver", "org.gnome.ScreenSaver"] {
            for active in [true, false] {
                desktop.emit_signal(None, "/ScreenSaver", name, "ActiveChanged", &(active,)).unwrap();
                waits(name, active);
            }
        }
        let login = system.connect().unwrap();
        login.request_name(LOGIN, 0, ANSWERS).unwrap();
        for locked in [true, false] {
            login.serve_at(SESSION, Session(locked));
            // It says that something has changed at the session's real path, and is then asked what.
            let path = "/org/freedesktop/login1/session/_32";
            login.emit_properties_changed(path, "org.freedesktop.login1.Session", Default::default(), &[]).unwrap();
            // Answers the question.
            let nothing = login.subscribe(MatchRule::signal().interface("no.such"), ANSWERS).unwrap();
            assert!(login.wait_signal(nothing, Some(Duration::from_millis(300)), None).is_err());
            waits(LOGIN, locked);
        }
    }

    /// A program that locks the screen, and says whether it has.
    struct Saver(&'static str, bool);

    impl Interface for Saver {
        fn name(&self) -> &'static str {
            self.0
        }

        fn call(&self, _: &CallContext<'_>, name: &str, _: &mut Decoder<'_>) -> Result<EncodedBody, MethodError> {
            assert_eq!(name, "GetActive");
            Ok(EncodedBody::encode(&(self.1,))?)
        }
    }

    /// Answers on this connection until the test ends.
    fn serve(bus: &Connection, name: &str) {
        bus.request_name(name, 0, ANSWERS).unwrap();
        let bus = bus.clone();
        thread::spawn(move || {
            let nothing = bus.subscribe(MatchRule::signal().interface("no.such"), ANSWERS).unwrap();
            bus.wait_signal(nothing, None, None).ok();
        });
    }

    #[test]
    fn it_knows_whether_the_screen_is_locked_already_or_that_nobody_says() {
        // The hint of the login service and the answer of the desktop, if there are any.
        for (hint, saver, locked) in [
            (None, None, None),
            (Some(false), None, None),
            (Some(true), None, Some(true)),
            (Some(false), Some(false), Some(false)),
            (Some(false), Some(true), Some(true)),
            (Some(true), Some(false), Some(true)),
            (None, Some(false), Some(false)),
        ] {
            let (session, system) = (Bus::new(), Bus::new());
            let (desktop, login) = (session.connect().unwrap(), system.connect().unwrap());
            if let Some(hint) = hint {
                login.serve_at(SESSION, Session(hint));
                serve(&login, LOGIN);
            }
            if let Some(active) = saver {
                desktop.serve_at("/org/gnome/ScreenSaver", Saver("org.gnome.ScreenSaver", active));
                serve(&desktop, "org.gnome.ScreenSaver");
            }
            let known = is_locked_on(&|| session.connect(), &|| system.connect());
            assert_eq!(known.ok(), locked, "{hint:?} {saver:?}");
        }
    }
}
