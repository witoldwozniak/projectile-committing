//! Tells the program that delivers (`crates/delivery`) of each new phone. That one asks the user, in every open window and by a
//! notification, whether the phone is theirs, and says the answer on our own socket (`control.rs`).

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::phones::{Phone, Phones};

/// Its socket in the data folder.
const SOCKET: &str = "delivery.sock";
/// How often to look for a phone that it doesn't know of. It may not run, and is asked again then.
const LOOK: Duration = Duration::from_secs(1);
/// How long it may take to answer.
const PATIENCE: Duration = Duration::from_secs(5);

pub fn start(folder: PathBuf, phones: Arc<Mutex<Phones>>) {
    std::thread::spawn(move || {
        loop {
            let all = || phones.lock().expect("nobody panics while holding it");
            let new: Vec<Phone> = all().all().iter().filter(|phone| !phone.told).cloned().collect();
            for phone in new {
                if tell(&folder, &phone)
                    && let Err(problem) = all().was_told(&phone)
                {
                    eprintln!("{problem}");
                }
            }
            std::thread::sleep(LOOK);
        }
    });
}

/// Returns whether the other program has kept it. It does that before it answers, and takes the same one twice as one.
fn tell(folder: &Path, phone: &Phone) -> bool {
    // Nobody there: the user says it with `keep`, or it is told later.
    let Ok(mut stream) = UnixStream::connect(folder.join(SOCKET)) else { return false };
    let mut said = json!({ "paired": { "id": phone.id, "name": phone.name, "at": phone.paired } });
    if phone.let_in {
        said["paired"]["let_in"] = true.into();
    }
    let asked = stream.set_read_timeout(Some(PATIENCE)).and_then(|()| stream.write_all(format!("{said}\n").as_bytes()));
    if asked.is_err() {
        return false;
    }
    let end = Instant::now() + PATIENCE;
    // It tells every connection more than this.
    let mut lines = BufReader::new(stream).lines().take_while(|_| Instant::now() < end).map_while(Result::ok);
    lines.any(|line| serde_json::from_str::<Value>(&line).is_ok_and(|line| line["paired"] == phone.id.as_str()))
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc::channel;

    use super::*;
    use crate::harness::now;
    use crate::phones::tests::Folder;

    /// The other program hears of a new phone until it has it. Then the phone is let in, by the user on the `note` or by a
    /// command.
    fn told(note: bool) {
        let folder = Folder::new();
        let phones = Arc::new(Mutex::new(Phones::read(&folder.0).unwrap()));
        let code = phones.lock().unwrap().new_code(now());
        phones.lock().unwrap().pair(&code, "iPhone", now()).unwrap().unwrap();
        let phone = phones.lock().unwrap().all()[0].clone();
        assert!(!tell(&folder.0, &phone), "nobody is there");
        let listener = UnixListener::bind(folder.0.join(SOCKET)).unwrap();
        let (heard, hears) = channel();
        let id = phone.id.clone();
        std::thread::spawn(move || {
            let has = format!("{{\"rests\":true}}\n{{\"paired\":\"{id}\"}}\n");
            // It goes away without a word, then it takes another one, and then it has this one.
            for answer in ["".to_owned(), "{\"paired\":\"other\"}\n".into(), has.clone(), has] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
                heard.send(line).unwrap();
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        start(folder.0.clone(), phones.clone());
        let mut line = json!({ "paired": { "id": phone.id, "name": "iPhone", "at": phone.paired } });
        let heard = |line: &Value| {
            let said: Value = serde_json::from_str(&hears.recv_timeout(4 * PATIENCE).unwrap()).unwrap();
            assert_eq!(said, *line);
        };
        let kept = || {
            let end = Instant::now() + PATIENCE;
            while !phones.lock().unwrap().all()[0].told {
                assert!(Instant::now() < end, "it isn't written down");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        (0..3).for_each(|_| heard(&line));
        kept();
        assert!(hears.recv_timeout(2 * LOOK).is_err(), "it is told again");

        // The user's word on the note needs no other one, and a command does.
        let keep = |command| phones.lock().unwrap().keep(&phone.id, command, now()).unwrap();
        if note {
            keep(false);
            keep(true);
            assert!(hears.recv_timeout(2 * LOOK).is_err(), "the user is told of their own word");
        } else {
            keep(true);
            line["paired"]["let_in"] = true.into();
            heard(&line);
            kept();
        }
    }

    #[test]
    fn a_phone_that_the_user_let_in_is_told_once() {
        told(true);
    }

    #[test]
    fn a_phone_that_a_command_let_in_is_told_again() {
        told(false);
    }
}
