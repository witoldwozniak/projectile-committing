//! Whiteboards: Excalidraw in a browser (`web/whiteboard/`), and its own format, which is JSON with an entry for every
//! shape.
//!
//! Excalidraw keeps the fields of a shape that it doesn't know. It drops shapes of a kind that it doesn't know, unknown
//! fields beside the shapes, and pictures that no shape shows, and it fills in what an agent left out. None of that
//! reaches the file: only what the user changed does ([`merge::onto`]).

use serde_json::{Value, json};

use crate::{Asset, Editor, merge};

#[cfg(not(target_arch = "wasm32"))]
const PAGE: &[Asset] = include!("../web/whiteboard/dist/assets.rs");
#[cfg(target_arch = "wasm32")]
const PAGE: &[Asset] = &[];

/// What Excalidraw changes by itself with every change of a shape.
const COUNTS: [&str; 4] = ["version", "versionNonce", "updated", "index"];

pub struct Whiteboard;

impl Editor for Whiteboard {
    fn name(&self) -> &'static str {
        "whiteboard"
    }
    fn kind(&self) -> look::Kind {
        look::Kind::Whiteboard
    }
    fn endings(&self) -> &'static [&'static str] {
        &[".excalidraw", ".excalidraw.json"]
    }
    fn blank(&self) -> String {
        let blank = json!({
            "type": "excalidraw",
            "version": 2,
            "source": "https://github.com/witoldwozniak/projectile-committing",
            "elements": [],
            "appState": {"viewBackgroundColor": "#ffffff"},
            "files": {},
        });
        merge::pretty(&blank, "\n")
    }
    fn about(&self) -> &'static str {
        "Excalidraw's JSON: {\"type\": \"excalidraw\", \"elements\": [...]}. Every element needs an \"id\" of its own, a \
         \"type\" (rectangle, ellipse, diamond, line, arrow, text), \"x\", \"y\", \"width\" and \"height\". A line or an \
         arrow also has \"points\" from [0, 0]. A text has \"text\" and \"originalText\", which are the same unless it is \
         wrapped, and \"fontSize\". Colors are \"strokeColor\" and \"backgroundColor\". Everything else may be left out. \
         The board shows light colors dark and dark ones light."
    }
    fn check(&self, text: &str) -> Result<(), String> {
        let file = merge::parse(text)?;
        if file["type"] != "excalidraw" {
            return Err("it isn't an Excalidraw file: its \"type\" has to be \"excalidraw\".".to_owned());
        }
        let Some(shapes) = file["elements"].as_array() else {
            return Err("it has no list of \"elements\".".to_owned());
        };
        for part in ["appState", "files"] {
            if !matches!(file.get(part), None | Some(Value::Null | Value::Object(_))) {
                return Err(format!("its \"{part}\" isn't an object."));
            }
        }
        // Shapes are told apart by their ids. Excalidraw gives new ones to those that have none or share one, and then it
        // can't be known which one the user changed.
        let mut known = std::collections::HashSet::new();
        for (at, shape) in shapes.iter().enumerate() {
            let Some(id) = shape["id"].as_str().filter(|id| !id.is_empty()) else {
                return Err(format!("element {} of its \"elements\" has no \"id\".", at + 1));
            };
            if !known.insert(id) {
                return Err(format!("two of its \"elements\" have the id \"{id}\"."));
            }
        }
        Ok(())
    }
    fn merge(&self, base: &str, mine: &str, theirs: &str) -> Result<String, String> {
        let both = merge::json(&merge::parse(base)?, &merge::parse(mine)?, &merge::parse(theirs)?, &COUNTS)?;
        Ok(merge::pretty(&both, mine))
    }
    fn page(&self) -> Option<&'static [Asset]> {
        Some(PAGE)
    }
    fn write(&self, text: &str, before: &str, after: &str) -> Result<String, String> {
        let changed = merge::onto(&merge::parse(text)?, &merge::parse(before)?, &merge::parse(after)?);
        Ok(merge::pretty(&changed, text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(shapes: Value) -> String {
        json!({"type": "excalidraw", "elements": shapes}).to_string()
    }

    #[test]
    fn a_new_one_can_be_opened() {
        assert_eq!(Whiteboard.check(&Whiteboard.blank()), Ok(()));
    }

    #[test]
    fn says_why_a_file_stays_shut() {
        for (text, why) in [
            ("{", "it isn't valid JSON"),
            ("[]", "it isn't an Excalidraw file"),
            (r#"{"type": "excalidraw"}"#, "no list of \"elements\""),
            (r#"{"type": "excalidraw", "elements": [], "files": []}"#, "\"files\" isn't an object"),
            (&board(json!([{"id": "a"}, {"type": "arrow"}])), "element 2"),
            (&board(json!([{"id": "a"}, {"id": "a"}])), "the id \"a\""),
        ] {
            let said = Whiteboard.check(text).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn two_who_change_the_same_shape_don_t_tear_it_by_counting() {
        let at = |x: i32, color: &str, version: i32| {
            board(json!([{"id": "a", "x": x, "color": color, "version": version, "versionNonce": version * 7}]))
        };
        let both = Whiteboard.merge(&at(0, "red", 1), &at(5, "red", 2), &at(0, "blue", 3)).unwrap();
        assert_eq!(merge::parse(&both).unwrap(), merge::parse(&at(5, "blue", 2)).unwrap());
        assert!(Whiteboard.merge(&at(0, "red", 1), &at(5, "red", 2), &at(6, "red", 2)).is_err());
    }
}
