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
pub const SOCKET: &str = "delivery.sock";
/// How often to look for a phone that it doesn't know of. It may not run, and is asked again then.
const LOOK: Duration = Duration::from_secs(1);
/// How long it may take to answer.
const PATIENCE: Duration = Duration::from_secs(5);

/// Whether it runs, so the user will be asked about a new phone.
pub fn runs(folder: &Path) -> bool {
    UnixStream::connect(folder.join(SOCKET)).is_ok()
}

/// Held while the other program is told of a phone, and while its answer about one is dealt with. So it's never told of a
/// phone that it has answered about already.
pub type Turn = Arc<Mutex<()>>;

pub fn start(folder: PathBuf, phones: Arc<Mutex<Phones>>, turn: Turn) {
    std::thread::spawn(move || {
        loop {
            let all = || phones.lock().expect("nobody panics while holding it");
            let new: Vec<Phone> = all().all().iter().filter(|phone| !phone.told).cloned().collect();
            for phone in new {
                let _turn = turn.lock().expect("nobody panics while holding it");
                if !all().all().iter().any(|now| now.id == phone.id && !now.told) {
                    continue;
                }
                if tell(&folder, &phone)
                    && let Err(problem) = all().was_told(&phone.id)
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
    // Nobody there. It is told later.
    let Ok(mut stream) = UnixStream::connect(folder.join(SOCKET)) else { return false };
    let said = json!({ "paired": { "id": phone.id, "name": phone.name, "at": phone.paired } });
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

    #[test]
    fn it_is_told_until_the_other_program_has_it() {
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
        start(folder.0.clone(), phones.clone(), Turn::default());
        let line = json!({ "paired": { "id": phone.id, "name": "iPhone", "at": phone.paired } });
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
    }

    #[test]
    fn it_is_never_told_of_a_phone_that_it_has_answered_about() {
        let folder = Folder::new();
        let phones = Arc::new(Mutex::new(Phones::read(&folder.0).unwrap()));
        let listener = UnixListener::bind(folder.0.join(SOCKET)).unwrap();
        for name in ["kept", "removed"] {
            let mut phones = phones.lock().unwrap();
            let code = phones.new_code(now());
            phones.pair(&code, name, now()).unwrap().unwrap();
        }
        let ids: Vec<String> = phones.lock().unwrap().all().iter().map(|phone| phone.id.clone()).collect();
        let turn = Turn::default();
        crate::control::listen(&folder.0, phones.clone(), turn.clone(), "https://home.example/".into()).unwrap();
        // It hears of each, hangs instead of answering, and then says what the user said.
        start(folder.0.clone(), phones, turn);
        let hangs = listener.accept().unwrap();
        let answers = ["keep", "remove"].into_iter().zip(ids).map(|(what, id)| {
            let mut stream = UnixStream::connect(folder.0.join("phone.sock")).unwrap();
            stream.write_all(format!("{{\"{what}\":\"{id}\"}}\n").as_bytes()).unwrap();
            stream
        });
        let answers: Vec<UnixStream> = answers.collect();
        drop(hangs);
        for (stream, right) in answers.into_iter().zip(["{\"kept\":true}\n", "{\"removed\":true}\n"]) {
            // Another turn can be before it.
            let mut line = String::new();
            listener.set_nonblocking(true).unwrap();
            let mut reader = BufReader::new(stream);
            reader.get_ref().set_read_timeout(Some(3 * PATIENCE)).unwrap();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line, right);
        }
        // Those from before the answers.
        while listener.accept().is_ok() {}
        std::thread::sleep(2 * LOOK);
        assert!(listener.accept().is_err(), "it is told again");
    }
}
