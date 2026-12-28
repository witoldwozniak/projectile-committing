//! Tells when the screen is locked, because then nobody expects to be listened to.

use std::thread;
use std::time::Duration;

use rune_dbus::{Connection, MatchRule};

const ANSWERS: Duration = Duration::from_secs(5);
const LOGIN: &str = "org.freedesktop.login1";
/// The session of the desktop, also for a program that the desktop started outside of it.
const SESSION: &str = "/org/freedesktop/login1/session/auto";

/// Calls `locked` each time, from another thread. Desktops say it in different places, so it listens in all of them.
pub fn watch(locked: impl Fn() + Clone + Send + 'static) -> Result<(), String> {
    watch_on(|| Connection::session_timeout(ANSWERS), || Connection::system_timeout(ANSWERS), locked)
}

fn watch_on(
    session: impl Fn() -> rune_dbus::Result<Connection>,
    system: impl Fn() -> rune_dbus::Result<Connection>,
    locked: impl Fn() + Clone + Send + 'static,
) -> Result<(), String> {
    let savers = ["org.freedesktop.ScreenSaver", "org.gnome.ScreenSaver"].map(|name| {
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
        return Err(format!("Voice can't tell when the screen is locked, so switch it off before you leave ({why})"));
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
        watch_on(|| session.connect(), || system.connect(), move || send.send(()).unwrap()).unwrap();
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
}
