//! The way from a capture to the text box, for the test with a real server.

use host::{Done, Insert, Place};
use rune::Tx;
use types::Attachment;

use crate::add;
use crate::scenes::here;

/// What the capture of this window in `captures/` puts into the text box when the user adds it.
pub fn added() -> (String, Vec<Attachment>) {
    let mut window = here::window(look::Look::dark());
    let Place::Session(session) = window.place.clone() else { unreachable!("the scene shows a conversation") };
    window.clock += 1.0;
    add(&mut window, here::WINDOW, &session, &mut Tx::default());
    let (mut words, mut files) = (String::new(), Vec::new());
    for done in window.done {
        match done {
            Done::Inserted(_, Insert::Text(text)) => words.push_str(&text),
            Done::Inserted(_, Insert::Attachment(file)) => files.push(file),
            other => unreachable!("adding a capture does nothing else: {other:?}"),
        }
    }
    (words, files)
}
