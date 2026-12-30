//! The tracker, as the phone reaches it: through the program on the computer, which signs the calls in. The browser
//! fetches (`web.rs`), and what it gets is read here. The window's own connection is in `crates/tracker`.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender, channel};

use serde::Deserialize;
use serde_json::Value;
use types::tracker::{Change, KINDS, Record, Save, Tracker, Update};
use types::{Refusal, Ticket, Waker};

/// What the browser heard. The numbers are HTTP statuses, 0 when there was no answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    /// The answer to a list of all records.
    List(u16, String),
    /// One change, as JSON.
    Changed(String),
    Lost,
    /// The answer to the change `ticket`.
    Answer(Ticket, u16, String),
}

/// Fetches in the browser. All it hears goes to the sender, and then the waker is called.
pub trait Fetcher {
    /// Lists all records and then listens to what changes, again after each break.
    fn listen(&mut self, heard: Sender<Heard>, waker: Waker);
    /// Asks for a change of `record`, its id and what follows it in the address. Those of one page go out one after the
    /// other.
    fn change(&mut self, ticket: Ticket, method: &'static str, record: &str, body: String);
}

/// When a change is done: after the app has heard of it, so that it is drawn already.
enum Until {
    Revision(u64),
    Gone(String),
}

/// A change of the record `id`.
struct Asked {
    ticket: Ticket,
    id: String,
    removes: bool,
}

pub struct Records<F> {
    fetcher: F,
    tickets: u64,
    heard: Option<Receiver<Heard>>,
    /// What was asked and isn't answered yet.
    asked: Vec<Asked>,
    ids: HashSet<String>,
    revision: u64,
    /// Nothing is heard until all records are listed again.
    offline: bool,
    waiting: Vec<(Ticket, Until)>,
    refused: Vec<Update>,
}

#[derive(Deserialize)]
struct List {
    revision: u64,
    records: Vec<Value>,
}

#[derive(Deserialize)]
struct Changed {
    revision: u64,
    id: String,
    record: Option<Value>,
}

/// A record of a kind that this version knows. A newer tracker can have others, which nothing here could show.
fn known(record: Value) -> Result<Option<Record>, String> {
    let kind = record["kind"].as_str().unwrap_or_default();
    if !kind.is_empty() && !KINDS.contains(&kind) {
        return Ok(None);
    }
    let read = serde_json::from_value(record);
    read.map(Some).map_err(|e| format!("One of the saved tasks or notes can't be read by this version: {e}."))
}

/// An answer as JSON, and null when it isn't any.
fn answer(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_default()
}

/// What an answer other than a good one says.
fn message(status: u16, text: &str) -> String {
    match answer(text)["message"].as_str() {
        Some(message) => message.to_owned(),
        None if status == 0 => "The computer doesn't answer.".to_owned(),
        None => format!("The part of the app that keeps tasks refused it (status {status})."),
    }
}

impl<F: Fetcher> Records<F> {
    pub fn new(fetcher: F) -> Records<F> {
        Records {
            fetcher,
            tickets: 0,
            heard: None,
            asked: Vec::new(),
            ids: HashSet::new(),
            revision: 0,
            offline: true,
            waiting: Vec::new(),
            refused: Vec::new(),
        }
    }

    fn take(&mut self, heard: Heard, news: &mut Vec<Update>) -> Result<(), String> {
        match heard {
            Heard::Lost => return Err("Tasks can't be reached right now.".into()),
            Heard::List(200, text) => {
                let list: List = serde_json::from_str(&text).map_err(|e| unreadable(&e))?;
                let mut records = Vec::new();
                for record in list.records {
                    records.extend(known(record)?);
                }
                self.offline = false;
                self.ids = records.iter().map(|record| record.id.clone()).collect();
                news.push(Update::All(records));
                self.done(list.revision, None, news);
            }
            Heard::List(status, text) => return Err(message(status, &text)),
            Heard::Changed(text) => {
                let changed: Changed = serde_json::from_str(&text).map_err(|e| unreadable(&e))?;
                match changed.record.map(known).transpose()? {
                    None => {
                        self.ids.remove(&changed.id);
                        news.push(Update::Removed { id: changed.id.clone(), revision: changed.revision });
                    }
                    Some(Some(record)) => {
                        self.ids.insert(record.id.clone());
                        news.push(Update::Record(Box::new(record)));
                    }
                    Some(None) => {}
                }
                self.done(changed.revision, Some(&changed.id), news);
            }
            Heard::Answer(ticket, status, text) => self.answered(ticket, status, &text, news),
        }
        Ok(())
    }

    fn answered(&mut self, ticket: Ticket, status: u16, text: &str, news: &mut Vec<Update>) {
        let at = self.asked.iter().position(|asked| asked.ticket == ticket).expect("only what was asked is answered");
        let Asked { id, removes, .. } = self.asked.swap_remove(at);
        let refuse = |why| Update::Refused { ticket, why };
        let until = match (status, removes) {
            (204, true) => Until::Gone(id),
            (200, false) => {
                match serde_json::from_str::<Value>(text).ok().and_then(|saved| saved["revision"].as_u64()) {
                    Some(revision) => Until::Revision(revision),
                    None => {
                        return news.push(refuse(Refusal::Unsure(
                            "Whether it was saved isn't known: the answer can't be read.".into(),
                        )));
                    }
                }
            }
            (409, _) => {
                // The app may not have heard of the removal: it was before the list, or the news is still on its way. When
                // nothing is heard, the number may be one of an older file.
                let removed = answer(text)["removed"].as_u64().filter(|_| !self.offline);
                news.extend(removed.map(|revision| Update::Removed { id, revision }));
                return news.push(refuse(Refusal::Changed(message(status, text))));
            }
            // It may have arrived before the connection broke.
            (0, _) => return news.push(refuse(Refusal::Unsure(message(status, text)))),
            _ if answer(text)["error"] == "unsure" => return news.push(refuse(Refusal::Unsure(message(status, text)))),
            _ => return news.push(refuse(Refusal::Failed(message(status, text)))),
        };
        let seen = match &until {
            // The tracker has it, and nobody can say when the app will hear of it.
            _ if self.offline => true,
            Until::Revision(revision) => *revision <= self.revision,
            Until::Gone(id) => !self.ids.contains(id),
        };
        if seen { news.push(Update::Done(ticket)) } else { self.waiting.push((ticket, until)) }
    }

    /// Everything up to `revision` was heard, `about` last.
    fn done(&mut self, revision: u64, about: Option<&str>, news: &mut Vec<Update>) {
        self.revision = revision;
        let ids = &self.ids;
        self.waiting.retain(|(ticket, until)| {
            let waits = match until {
                Until::Revision(wanted) => *wanted > revision,
                // One that was made again since is heard of too, and only as it is now.
                Until::Gone(id) => ids.contains(id) && about != Some(id),
            };
            if !waits {
                news.push(Update::Done(*ticket));
            }
            waits
        });
    }
}

fn unreadable(e: &serde_json::Error) -> String {
    format!("The saved tasks can't be read by this version: {e}.")
}

impl<F: Fetcher> Tracker for Records<F> {
    fn connect(&mut self, waker: Waker) {
        let (sender, heard) = channel();
        self.heard = Some(heard);
        self.fetcher.listen(sender, waker);
    }

    fn send(&mut self, change: Change) -> Ticket {
        self.tickets += 1;
        let ticket = Ticket(self.tickets);
        let (id, method, from, body) = match change {
            Change::Save { id, content, revision } => {
                let body = serde_json::to_string(&Save { revision, content }).expect("a record can be written");
                (id, "PUT", String::new(), body)
            }
            Change::Remove { id, revision } => (id, "DELETE", format!("?revision={revision}"), String::new()),
        };
        if !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_') {
            let why = Refusal::Failed(format!("\"{id}\" is no id of a record."));
            self.refused.push(Update::Refused { ticket, why });
            return ticket;
        }
        self.asked.push(Asked { ticket, id: id.clone(), removes: method == "DELETE" });
        self.fetcher.change(ticket, method, &format!("{id}{from}"), body);
        ticket
    }

    fn poll(&mut self) -> Vec<Update> {
        let mut news = std::mem::take(&mut self.refused);
        let heard: Vec<Heard> = self.heard.iter().flat_map(Receiver::try_iter).collect();
        for heard in heard {
            if let Err(why) = self.take(heard, &mut news) {
                news.push(Update::Offline(why));
                // What the tracker had confirmed until then is done, whether the app heard of it or not. The numbers can
                // start again when an older file took the place of the records.
                self.offline = true;
                news.extend(self.waiting.drain(..).map(|(ticket, _)| Update::Done(ticket)));
            }
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct Played {
        heard: Option<Sender<Heard>>,
        asked: Vec<(Ticket, &'static str, String)>,
    }

    impl Fetcher for Rc<RefCell<Played>> {
        fn listen(&mut self, heard: Sender<Heard>, _: Waker) {
            self.borrow_mut().heard = Some(heard);
        }
        fn change(&mut self, ticket: Ticket, method: &'static str, id: &str, _: String) {
            self.borrow_mut().asked.push((ticket, method, id.to_owned()));
        }
    }

    /// The body of an example in `format/tracker/`.
    fn example(name: &str) -> Value {
        let file = format!("{}/../../format/tracker/{name}", env!("CARGO_MANIFEST_DIR"));
        let example: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        example["response"]["body"].clone()
    }

    fn connected() -> (Records<Rc<RefCell<Played>>>, Rc<RefCell<Played>>) {
        let played = Rc::new(RefCell::new(Played::default()));
        let mut records = Records::new(played.clone());
        records.connect(std::sync::Arc::new(|| {}));
        (records, played)
    }

    fn hear(played: &Rc<RefCell<Played>>, heard: Heard) {
        played.borrow().heard.as_ref().unwrap().send(heard).unwrap();
    }

    #[test]
    fn all_records_of_the_example_arrive() {
        let (mut records, played) = connected();
        let mut list = example("list.json");
        let count = list["records"].as_array().unwrap().len();
        let mut newer = list["records"][0].clone();
        newer["kind"] = "from_the_future".into();
        list["records"].as_array_mut().unwrap().push(newer);
        hear(&played, Heard::List(200, list.to_string()));
        let news = records.poll();
        assert!(matches!(&news[..], [Update::All(all)] if all.len() == count), "{news:?}");
    }

    #[test]
    fn a_change_is_done_once_the_app_has_heard_of_it() {
        let (mut records, played) = connected();
        let list = example("list.json");
        let revision = list["revision"].as_u64().unwrap();
        let record = list["records"][0].clone();
        hear(&played, Heard::List(200, list.to_string()));
        records.poll();
        let id = record["id"].as_str().unwrap().to_owned();
        let content = serde_json::from_value::<Record>(record.clone()).unwrap().content;
        let ticket = records.send(Change::Save { id: id.clone(), content, revision: 1 });
        assert_eq!(played.borrow().asked, [(ticket, "PUT", id.clone())]);
        let next = serde_json::json!({ "revision": revision + 1 }).to_string();
        hear(&played, Heard::Answer(ticket, 200, next));
        assert!(records.poll().is_empty());
        let changed = serde_json::json!({ "revision": revision + 1, "id": id, "record": record }).to_string();
        hear(&played, Heard::Changed(changed));
        let news = records.poll();
        assert!(matches!(&news[..], [Update::Record(_), Update::Done(done)] if *done == ticket), "{news:?}");

        let ticket = records.send(Change::Remove { id: id.clone(), revision: 7 });
        assert_eq!(played.borrow().asked.last(), Some(&(ticket, "DELETE", format!("{id}?revision=7"))));
        hear(&played, Heard::Answer(ticket, 204, String::new()));
        assert!(records.poll().is_empty());
        let gone = serde_json::json!({ "revision": revision + 2, "id": id, "record": null }).to_string();
        hear(&played, Heard::Changed(gone));
        assert_eq!(records.poll(), [Update::Removed { id, revision: revision + 2 }, Update::Done(ticket)]);
    }

    #[test]
    fn what_goes_wrong_is_said() {
        let (mut records, played) = connected();
        hear(&played, Heard::Lost);
        assert!(matches!(&records.poll()[..], [Update::Offline(_)]));
        let odd = records.send(Change::Remove { id: "../mcp".into(), revision: 1 });
        assert!(matches!(&records.poll()[..], [Update::Refused { ticket, .. }] if *ticket == odd));
        assert!(played.borrow().asked.is_empty());
        let unsure = r#"{"error": "unsure", "message": "The disk didn't confirm it."}"#;
        for (status, text, name) in
            [(0, "", "unsure"), (409, "", "changed"), (403, "", "failed"), (500, "", "failed"), (500, unsure, "unsure")]
        {
            let ticket = records.send(Change::Remove { id: "issue_1".into(), revision: 1 });
            hear(&played, Heard::Answer(ticket, status, text.into()));
            let news = records.poll();
            let [Update::Refused { why, .. }] = &news[..] else { panic!("{news:?}") };
            let found = match why {
                Refusal::Unsure(_) => "unsure",
                Refusal::Changed(_) => "changed",
                _ => "failed",
            };
            assert_eq!(found, name);
        }
    }

    /// Otherwise a button would wait for a number that never comes, because an older file took the place of the records.
    #[test]
    fn what_was_confirmed_is_done_when_the_connection_breaks() {
        let (mut records, played) = connected();
        hear(&played, Heard::List(200, r#"{"revision": 5, "records": []}"#.into()));
        records.poll();
        let remove = || Change::Remove { id: "issue_1".into(), revision: 1 };
        let content = serde_json::from_value::<Record>(example("list.json")["records"][0].clone()).unwrap().content;
        let before = records.send(Change::Save { id: "issue_1".into(), content, revision: 0 });
        hear(&played, Heard::Answer(before, 200, r#"{"revision": 9}"#.into()));
        assert!(records.poll().is_empty());
        hear(&played, Heard::Lost);
        assert!(matches!(&records.poll()[..], [Update::Offline(_), Update::Done(done)] if *done == before));
        let after = records.send(remove());
        hear(&played, Heard::Answer(after, 204, String::new()));
        assert_eq!(records.poll(), [Update::Done(after)]);
    }

    #[test]
    fn a_removal_that_was_not_heard_of_is_told_with_the_refusal() {
        let (mut records, played) = connected();
        let list = example("list.json");
        hear(&played, Heard::List(200, list.to_string()));
        records.poll();
        let content = serde_json::from_value::<Record>(list["records"][0].clone()).unwrap().content;
        let refused = example("conflict-removed.json");
        let number = refused["removed"].as_u64().unwrap();
        let mut save = || {
            let change = Change::Save { id: "issue_9".into(), content: content.clone(), revision: 1 };
            let ticket = records.send(change);
            hear(&played, Heard::Answer(ticket, 409, refused.to_string()));
            records.poll()
        };
        let news = save();
        let [Update::Removed { id, revision }, Update::Refused { why: Refusal::Changed(_), .. }] = &news[..] else {
            panic!("{news:?}")
        };
        assert_eq!((&**id, *revision), ("issue_9", number));
        hear(&played, Heard::Lost);
        let news = save();
        assert!(!news.iter().any(|update| matches!(update, Update::Removed { .. })), "{news:?}");
    }
}
