//! The places in the app as they stand behind the `#` of the page's address. A notification carries one
//! (`crates/phone-server/src/notes.rs`), and the page keeps the open one there, so a reload comes back to it.

use host::Place;
use types::tracker::MessageRef;

/// The place that `address` names. Nothing else of it is trusted: an id that nobody knows opens nothing.
pub fn read(address: &str) -> Option<Place> {
    let address = address.trim_start_matches('#');
    match address.split_once('/') {
        Some(("session", id)) if !id.is_empty() => Some(Place::Session(id.to_owned())),
        Some(("request", id)) if !id.is_empty() => Some(Place::Request(id.to_owned())),
        Some(("message", rest)) => {
            let (session, message) = rest.split_once('/')?;
            let known = !session.is_empty() && !message.is_empty();
            known.then(|| Place::Message(MessageRef { session: session.to_owned(), message: message.to_owned() }))
        }
        None if address == "home" => Some(Place::Home),
        _ => None,
    }
}

/// The address of the open place.
pub fn write(place: &Place) -> String {
    match place {
        Place::Session(id) => format!("#session/{id}"),
        Place::Request(id) => format!("#request/{id}"),
        Place::Message(message) => format!("#message/{}/{}", message.session, message.message),
        _ => "#home".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_survives_its_address() {
        let message = Place::Message(MessageRef { session: "ses_1".into(), message: "msg_1".into() });
        for place in [Place::Home, Place::Session("ses_1".into()), Place::Request("per_1".into()), message] {
            assert_eq!(read(&write(&place)), Some(place));
        }
        for odd in ["", "#", "#session/", "#session", "#message/a", "#message//b", "#other/x", "#https://example.com"] {
            assert_eq!(read(odd), None, "{odd}");
        }
    }
}
