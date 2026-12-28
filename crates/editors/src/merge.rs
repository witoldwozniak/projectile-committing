//! Brings two changes of the same text together, for [`crate::Editor::merge`].

use serde_json::Value;

/// For text in lines: Markdown, HTML, CSV. Both may change any lines, as long as they aren't the same or next to each
/// other.
pub fn lines(base: &str, mine: &str, theirs: &str) -> Result<String, String> {
    diffy::merge(base, mine, theirs).map_err(|_| "Somebody else changed the same lines as you.".to_owned())
}

/// For JSON: both may change any fields, as long as they aren't the same. A list of objects that each have an `id` counts
/// as objects by that name, in the order of whoever moved them. Any other list is one value.
pub fn json(base: &Value, mine: &Value, theirs: &Value) -> Result<Value, String> {
    three(Some(base), Some(mine), Some(theirs), &mut Vec::new())
        .map(|all| all.expect("neither side can delete everything"))
}

fn three<'a>(
    base: Option<&'a Value>,
    mine: Option<&'a Value>,
    theirs: Option<&'a Value>,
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
                let merged = three(base.get(name), mine.get(name), theirs.get(name), at)?;
                at.pop();
                merged.into_iter().for_each(|value| drop(all.insert(name.clone(), value)));
            }
            Ok(Some(Value::Object(all)))
        }
        (base, Some(Value::Array(mine)), Some(Value::Array(theirs))) => {
            let base = base.as_array().map_or(&[][..], Vec::as_slice);
            let (Some(old), Some(my), Some(their)) = (ids(base), ids(mine), ids(theirs)) else { return Err(torn(at)) };
            let find = |all: &'a [Value], id: &str| all.iter().find(|one| one["id"] == *id);
            // Who changed the order sets it, and what the other one added goes behind what it stood behind there.
            let kept = |of: &[&str], other: &[&str]| -> Vec<String> {
                of.iter().filter(|id| other.contains(id)).map(|id| (*id).to_owned()).collect()
            };
            let i_moved = kept(&my, &old) != kept(&old, &my);
            let (first, second) = if i_moved { (&my, &their) } else { (&their, &my) };
            let mut order = first.clone();
            for (place, id) in second.iter().enumerate().filter(|(_, id)| !first.contains(id)) {
                let before = second[..place].iter().rev().find_map(|id| order.iter().position(|known| known == id));
                order.insert(before.map_or(0, |before| before + 1), id);
            }
            let mut all = Vec::new();
            for id in order {
                at.push(id.to_owned());
                all.extend(three(find(base, id), find(mine, id), find(theirs, id), at)?);
                at.pop();
            }
            Ok(Some(Value::Array(all)))
        }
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
        let both = json(&base, &mine, &theirs).unwrap();
        let list = json!([{"id": "x", "at": 5, "color": "red"}, {"id": "t"}, {"id": "y", "at": 1}, {"id": "m"}]);
        assert_eq!(both, json!({"a": 2, "list": list}));
    }

    #[test]
    fn who_moved_something_decides_the_order() {
        let list = |ids: &str| Value::Array(ids.chars().map(|id| json!({"id": id})).collect());
        for (mine, theirs, wanted) in [("cab", "abcd", "cdab"), ("abcd", "cab", "cdab"), ("ab", "abcd", "abd")] {
            assert_eq!(json(&list("abc"), &list(mine), &list(theirs)).unwrap(), list(wanted), "{mine} and {theirs}");
        }
    }

    #[test]
    fn the_same_field_is_asked_about() {
        let words = json(&json!({"a": {"b": 1}}), &json!({"a": {"b": 2}}), &json!({"a": {"b": 3}})).unwrap_err();
        assert!(words.contains("a › b"), "{words}");
        // Changed here and deleted there, and lists without names.
        assert!(json(&json!({"a": 1}), &json!({"a": 2}), &json!({})).is_err());
        assert!(json(&json!([1]), &json!([1, 2]), &json!([1, 3])).is_err());
        assert!(json(&json!([{"id": "a"}]), &json!([{"id": "a"}, {"id": "a"}]), &json!([])).is_err());
    }
}
