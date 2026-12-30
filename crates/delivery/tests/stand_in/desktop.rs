//! A bus of its own with a stand-in for the desktop's notifications, for the tests here and those in `tests/live/`.

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use rune_dbus::{
    CallContext, Connection, DbusDecode as _, Decoder, EncodedBody, Interface, MethodError, PollSource, Value, VarDict,
    poll_until,
};

pub const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
pub const PATH: &str = "/org/freedesktop/Notifications";
/// It doesn't show one with this title.
pub const REFUSED: &str = "Refused";
pub const LONG: Duration = Duration::from_secs(10);

/// A bus of our own.
pub struct Daemon(Child, pub String);

impl Daemon {
    pub fn start() -> Daemon {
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
pub enum Got {
    Shown { replaces: u32, title: String, text: String, actions: Vec<String> },
    Closed(u32),
}

/// Stands in for the desktop's notifications.
struct Server {
    got: Mutex<Sender<Got>>,
    next: Mutex<u32>,
    quiet: bool,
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
                if title == REFUSED {
                    return Err(MethodError::failed("too many notifications"));
                }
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
        (name == "Inhibited").then_some(Ok(Value::Bool(self.quiet)))
    }
}

/// The stand-in's connection answers in a thread of its own. `quiet`: the user doesn't want to be disturbed.
pub fn serve_on(address: &str, quiet: bool) -> (Connection, Receiver<Got>) {
    let bus = Connection::connect_address(address, LONG).unwrap();
    let (got, all) = channel();
    bus.serve_at(PATH, Server { got: Mutex::new(got), next: Mutex::new(0), quiet });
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
