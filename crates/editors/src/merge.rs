//! Brings two changes of the same text together, for [`crate::Editor::merge`].

use std::collections::{HashMap, HashSet};

use serde_json::Value;

/// For text in lines: Markdown, HTML, CSV. Both may change any lines, as long as they aren't the same or next to each
/// other.
pub fn lines(base: &str, mine: &str, theirs: &str) -> Result<String, String> {
    diffy::merge(base, mine, theirs).map_err(|_| "Somebody else changed the same lines as you.".to_owned())
}

/// The JSON in `text`, or where it stops being JSON.
pub fn parse(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|odd| format!("it isn't valid JSON: {odd}."))
}

/// JSON as the web editors write it, two spaces deep. It ends with a line break if `like` does.
pub fn pretty(json: &Value, like: &str) -> String {
    let text = serde_json::to_string_pretty(json).expect("JSON can always be written");
    if like.ends_with('\n') { text + "\n" } else { text }
}

/// For JSON: both may change any fields, as long as they aren't the same. A list of objects that each have an `id` counts
/// as objects by that name, in the order of whoever moved them. Any other list is one value. When both changed a field
/// that `counts` names, mine stays: it is for what an editor counts by itself with every change.
pub fn json(base: &Value, mine: &Value, theirs: &Value, counts: &[&str]) -> Result<Value, String> {
    three(Some(base), Some(mine), Some(theirs), counts, &mut Vec::new())
        .map(|all| all.expect("neither side can delete everything"))
}

/// Does to `file` what turns `before` into `after`. Both are how an editor writes the file, once as it opened it and once
/// as the user left it. What the editor left out or filled in by itself is in both or in neither, so that stays as it is
/// in `file`. Lists of objects that each have an `id` are changed object by object.
pub fn onto(file: &Value, before: &Value, after: &Value) -> Value {
    change(Some(file), Some(before), Some(after)).expect("an editor doesn't write nothing")
}

fn change(file: Option<&Value>, before: Option<&Value>, after: Option<&Value>) -> Option<Value> {
    if before == after {
        return file.cloned();
    }
    match (file, after?) {
        (Some(Value::Object(file)), Value::Object(after)) => {
            let mut all = serde_json::Map::new();
            for name in file.keys().chain(after.keys().filter(|name| !file.contains_key(*name))) {
                let value = change(file.get(name), before.and_then(|before| before.get(name)), after.get(name));
                value.into_iter().for_each(|value| drop(all.insert(name.clone(), value)));
            }
            Some(Value::Object(all))
        }
        (Some(Value::Array(file)), Value::Array(after)) => {
            let before = before.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
            let (Some(old), Some(was), Some(is)) = (ids(file), ids(before), ids(after)) else {
                return Some(Value::Array(after.clone()));
            };
            // The editor doesn't know the others, so they stay behind what they stood behind.
            let known: HashSet<_> = was.iter().chain(&is).copied().collect();
            let order = inserted(&is, &old, |id| !known.contains(id));
            let (file, before, after) = (named(&old, file), named(&was, before), named(&is, after));
            let one = |id: &str| {
                let after = after.get(id).copied();
                change(file.get(id).copied(), before.get(id).copied(), after).or(after.cloned())
            };
            Some(Value::Array(order.into_iter().filter_map(one).collect()))
        }
        (_, after) => Some(after.clone()),
    }
}

/// The objects of `list` by their `ids`. A board can have ten thousand shapes, so none of them is searched for.
fn named<'a>(ids: &[&'a str], list: &'a [Value]) -> HashMap<&'a str, &'a Value> {
    ids.iter().copied().zip(list).collect()
}

/// `order` with those of `from` that `wanted` picks, each behind what it stands behind in `from`.
fn inserted<'a>(order: &[&'a str], from: &[&'a str], wanted: impl Fn(&str) -> bool) -> Vec<&'a str> {
    let known: HashSet<_> = order.iter().copied().collect();
    // Those that come behind each one, and at the start.
    let mut behind: HashMap<Option<&str>, Vec<&'a str>> = HashMap::new();
    let mut last = None;
    for id in from {
        if known.contains(id) {
            last = Some(*id);
        } else if wanted(id) {
            behind.entry(last).or_default().push(id);
        }
    }
    let all = [None].into_iter().chain(order.iter().map(|id| Some(*id)));
    all.flat_map(|id| id.into_iter().chain(behind.remove(&id).unwrap_or_default())).collect()
}

fn three<'a>(
    base: Option<&'a Value>,
    mine: Option<&'a Value>,
    theirs: Option<&'a Value>,
    counts: &[&str],
    at: &mut Vec<String>,
) -> Result<Option<Value>, String> {
    if mine == theirs || theirs == base {
        return Ok(mine.cloned());
    }
    if mine == base {
        return Ok(theirs.cloned());
    }
    match (base.unwrap_or(&Value::Null), mine, theirs) {
        (base, Some(Value::Object(mine)), Some(Value::Object(theirs))) => {
            let mut all = serde_json::Map::new();
            for name in mine.keys().chain(theirs.keys().filter(|name| !mine.contains_key(*name))) {
                at.push(name.clone());
                let merged = three(base.get(name), mine.get(name), theirs.get(name), counts, at)?;
                at.pop();
                merged.into_iter().for_each(|value| drop(all.insert(name.clone(), value)));
            }
            Ok(Some(Value::Object(all)))
        }
        (base, Some(Value::Array(mine)), Some(Value::Array(theirs))) => {
            let base = base.as_array().map_or(&[][..], Vec::as_slice);
            let (Some(old), Some(my), Some(their)) = (ids(base), ids(mine), ids(theirs)) else { return Err(torn(at)) };
            // Who changed the order sets it, and what the other one added goes behind what it stood behind there.
            let kept = |of: &[&str], other: &[&str]| -> Vec<String> {
                let other: HashSet<_> = other.iter().copied().collect();
                of.iter().filter(|id| other.contains(*id)).map(|id| (*id).to_owned()).collect()
            };
            let i_moved = kept(&my, &old) != kept(&old, &my);
            let (first, second) = if i_moved { (&my, &their) } else { (&their, &my) };
            let order = inserted(first, second, |_| true);
            let (base, mine, theirs) = (named(&old, base), named(&my, mine), named(&their, theirs));
            let find = |all: &HashMap<&str, &'a Value>, id: &str| all.get(id).copied();
            let mut all = Vec::new();
            for id in order {
                at.push(id.to_owned());
                all.extend(three(find(&base, id), find(&mine, id), find(&theirs, id), counts, at)?);
                at.pop();
            }
            Ok(Some(Value::Array(all)))
        }
        (_, mine, _) if at.last().is_some_and(|name| counts.contains(&name.as_str())) => Ok(mine.cloned()),
        _ => Err(torn(at)),
    }
}

fn torn(at: &[String]) -> String {
    format!("Somebody else changed the same as you: {}.", at.join(" › "))
}

/// The names of the objects in `list`. `None` when one has none, or two have the same.
fn ids(list: &[Value]) -> Option<Vec<&str>> {
    let ids = list.iter().map(|one| one["id"].as_str()).collect::<Option<Vec<_>>>()?;
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    sorted.dedup();
    (sorted.len() == ids.len()).then_some(ids)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn lines_that_are_apart_come_together() {
        let base = "# Plan\n\none\n\ntwo\n\nthree\n";
        let mine = base.replace("one", "ONE");
        let theirs = base.replace("three", "THREE\n\nfour");
        assert_eq!(lines(base, &mine, &theirs).unwrap(), "# Plan\n\nONE\n\ntwo\n\nTHREE\n\nfour\n");
        assert!(lines(base, &mine, &base.replace("one", "eins")).is_err());
    }

    #[test]
    fn fields_and_objects_come_together() {
        let base = json!({"a": 1, "list": [{"id": "x", "at": 1}, {"id": "y", "at": 1}], "gone": 1});
        let mine = json!({"a": 2, "list": [{"id": "x", "at": 5}, {"id": "y", "at": 1}, {"id": "m"}], "gone": 1});
        let theirs = json!({"a": 1, "list": [{"id": "x", "at": 1, "color": "red"}, {"id": "t"}, {"id": "y", "at": 1}]});
        let both = json(&base, &mine, &theirs, &[]).unwrap();
        let list = json!([{"id": "x", "at": 5, "color": "red"}, {"id": "t"}, {"id": "y", "at": 1}, {"id": "m"}]);
        assert_eq!(both, json!({"a": 2, "list": list}));
    }

    #[test]
    fn who_moved_something_decides_the_order() {
        let list = |ids: &str| Value::Array(ids.chars().map(|id| json!({"id": id})).collect());
        for (mine, theirs, wanted) in [("cab", "abcd", "cdab"), ("abcd", "cab", "cdab"), ("ab", "abcd", "abd")] {
            assert_eq!(
                json(&list("abc"), &list(mine), &list(theirs), &[]).unwrap(),
                list(wanted),
                "{mine} and {theirs}"
            );
        }
    }

    #[test]
    fn what_is_added_stands_behind_what_it_stood_behind() {
        for (order, from, wanted) in [
            ("abc", "xaybz", "xaybzc"),
            ("cba", "axybz", "cbzaxy"),
            ("", "xyz", "xyz"),
            ("ab", "xyz", "xyzab"),
            ("abc", "bxcya", "abxcy"),
        ] {
            let (order, from): (Vec<_>, Vec<_>) = (order.split("").collect(), from.split("").collect());
            let letters = |all: &[&'static str]| all.iter().copied().filter(|one| !one.is_empty()).collect::<Vec<_>>();
            assert_eq!(inserted(&letters(&order), &letters(&from), |_| true).concat(), wanted);
        }
    }

    /// Searched for one by one, ten thousand took half a minute.
    #[test]
    fn a_large_board_is_saved_in_a_moment() {
        let list = |count: u32, x: u32| {
            json!((0..count).map(|id| json!({"id": format!("e{id}"), "x": x})).collect::<Vec<_>>())
        };
        let (before, after) = (list(20_000, 1), list(20_001, 1));
        let began = std::time::Instant::now();
        assert_eq!(onto(&before, &before, &after), after);
        assert_eq!(json(&before, &after, &list(20_000, 2), &[]).unwrap()[19_999]["x"], 2);
        assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    }

    #[test]
    fn the_same_field_is_asked_about() {
        let words = json(&json!({"a": {"b": 1}}), &json!({"a": {"b": 2}}), &json!({"a": {"b": 3}}), &[]).unwrap_err();
        assert!(words.contains("a › b"), "{words}");
        // Changed here and deleted there, and lists without names.
        assert!(json(&json!({"a": 1}), &json!({"a": 2}), &json!({}), &[]).is_err());
        assert!(json(&json!([1]), &json!([1, 2]), &json!([1, 3]), &[]).is_err());
        assert!(json(&json!([{"id": "a"}]), &json!([{"id": "a"}, {"id": "a"}]), &json!([]), &[]).is_err());
    }

    #[test]
    fn counters_never_tear() {
        let one = |version: u32, x: u32, color: &str| json!([{"id": "a", "version": version, "x": x, "color": color}]);
        let both = json(&one(1, 1, "red"), &one(2, 5, "red"), &one(3, 1, "blue"), &["version"]).unwrap();
        assert_eq!(both, one(2, 5, "blue"));
    }

    #[test]
    fn only_what_the_user_did_reaches_the_file() {
        let file = json!({"mine": {"deep": [1, 2.50]}, "list": [{"id": "new-kind"}, {"id": "a", "x": 1, "own": 7},
            {"id": "b"}, {"id": "odd"}], "size": "10"});
        // The editor left out what it doesn't know, filled in a color, and made a number of the size.
        let before =
            json!({"list": [{"id": "a", "x": 1, "color": "black"}, {"id": "b", "color": "black"}], "size": 10});
        assert_eq!(onto(&file, &before, &before), file);
        let after =
            json!({"list": [{"id": "c", "x": 3}, {"id": "a", "x": 2, "color": "red"}], "size": 10, "grid": true});
        let wanted = json!({"mine": {"deep": [1, 2.50]}, "list": [{"id": "new-kind"}, {"id": "c", "x": 3},
            {"id": "a", "x": 2, "own": 7, "color": "red"}, {"id": "odd"}], "size": "10", "grid": true});
        assert_eq!(onto(&file, &before, &after), wanted);
    }
}
