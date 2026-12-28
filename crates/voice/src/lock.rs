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
    let savers = ["org.freedesktop.ScreenSaver", "org.gnome.ScreenSaver"].map(|name| {
        let rule = MatchRule::signal().interface(name).member("ActiveChanged");
        let locked = locked.clone();
        follow(Connection::session_timeout(ANSWERS), rule, move |_, message| {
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
    let login = follow(Connection::system_timeout(ANSWERS), rule, move |bus, _| {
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
