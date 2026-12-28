//! Stands between the program and OpenCode, and kills the program at a moment that the test chose.

use std::io::{Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// The letter is on its way and didn't get there.
    BeforeItArrives,
    /// OpenCode has it, and the program doesn't know that yet.
    BeforeTheAnswer,
}

pub type Kill = Box<dyn FnOnce() + Send>;

/// What happens at the next letter: the moment, what has to be true before the kill, and the kill.
type Trap = Arc<Mutex<Option<(Moment, Kill)>>>;

pub struct Proxy {
    pub address: String,
    trap: Trap,
}

impl Proxy {
    pub fn start(server: &str) -> Proxy {
        let server = server.trim_start_matches("http://").to_owned();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let trap = Trap::default();
        let set = trap.clone();
        thread::spawn(move || {
            for ours in listener.incoming() {
                // The program or the server can be gone at any time here.
                let (Ok(ours), Ok(theirs)) = (ours, TcpStream::connect(&server)) else { continue };
                let (back, out) = (ours.try_clone().unwrap(), theirs.try_clone().unwrap());
                let (up, down) = (set.clone(), set.clone());
                let letter = Arc::new(Mutex::new(false));
                let sent = letter.clone();
                thread::spawn(move || {
                    pass(ours, out, |bytes| {
                        let text = String::from_utf8_lossy(bytes);
                        if text.starts_with("POST ") && text.contains("/synthetic HTTP/1.1") {
                            *sent.lock().unwrap() = true;
                            return !springs(&up, Moment::BeforeItArrives);
                        }
                        true
                    });
                });
                thread::spawn(move || {
                    pass(theirs, back, |_| !*letter.lock().unwrap() || !springs(&down, Moment::BeforeTheAnswer));
                });
            }
        });
        Proxy { address, trap }
    }

    pub fn kill_at(&self, moment: Moment, kill: Kill) {
        *self.trap.lock().unwrap() = Some((moment, kill));
    }

    /// Whether it happened.
    pub fn killed(&self) -> bool {
        self.trap.lock().unwrap().is_none()
    }
}

fn springs(trap: &Trap, now: Moment) -> bool {
    let mut trap = trap.lock().unwrap();
    let Some((_, kill)) = trap.take_if(|(moment, _)| *moment == now) else { return false };
    kill();
    true
}

/// Hands everything on for as long as `goes_on` says so.
fn pass(mut from: TcpStream, mut to: TcpStream, goes_on: impl Fn(&[u8]) -> bool) {
    let mut bytes = [0; 65536];
    while let Ok(read @ 1..) = from.read(&mut bytes) {
        if !goes_on(&bytes[..read]) || to.write_all(&bytes[..read]).is_err() {
            break;
        }
    }
    from.shutdown(Shutdown::Both).ok();
    to.shutdown(Shutdown::Both).ok();
}
