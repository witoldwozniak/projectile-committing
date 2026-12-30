//! Sheets: Univer in a browser (`web/sheets/`), and its own format, which is JSON with every cell by its row and column,
//! its value and its formula.
//!
//! What Univer doesn't know, or fills in by itself, doesn't reach the file ([`merge::onto`]). The values of formulas do,
//! with the user's next change, because an agent that reads the file can't calculate them. Only looking at a sheet writes
//! nothing. A value that the file has and Univer can't calculate, such as one from another program or of a function that it
//! doesn't know, stays as long as the formula and all that it is calculated from are the same (`web/sheets/stored.ts`): the
//! page shows an error there, and the file keeps the value. After that nobody knows it, and the file has the error too.

use std::collections::HashSet;

use serde_json::{Map, Value, json};

use crate::{Asset, Editor, merge};

#[cfg(not(target_arch = "wasm32"))]
const PAGE: &[Asset] = include!("../web/sheets/dist/assets.rs");
#[cfg(target_arch = "wasm32")]
const PAGE: &[Asset] = &[];

/// The most that Excel takes too.
const MOST_ROWS: u64 = 1_048_576;
const MOST_COLUMNS: u64 = 16_384;

pub struct Sheets;

impl Editor for Sheets {
    fn name(&self) -> &'static str {
        "sheet"
    }
    fn kind(&self) -> look::Kind {
        look::Kind::Sheet
    }
    fn endings(&self) -> &'static [&'static str] {
        &[".sheet.json", ".univer.json"]
    }
    fn blank(&self) -> String {
        let sheet = json!({"id": "sheet1", "name": "Sheet1", "rowCount": 200, "columnCount": 26, "cellData": {}});
        let blank = json!({
            "id": "book",
            "name": "",
            "sheetOrder": ["sheet1"],
            "styles": {},
            "sheets": {"sheet1": sheet},
        });
        merge::pretty(&blank, "\n")
    }
    fn about(&self) -> &'static str {
        "Univer's JSON. \"sheets\" has each sheet under its id, with the same \"id\" and a \"name\" inside, and \"sheetOrder\" \
         names all of them. \"cellData\" has the cells by row and column, both counted from 0: {\"0\": {\"1\": {\"v\": 5}}} is \
         B1. A cell has a value \"v\", or a formula \"f\" such as \"=SUM(B1:B3)\". Leave out the \"v\" of a formula: it is \
         calculated when the sheet is open and saved with the user's next change. A style \"s\" can be {\"bl\": 1} for \
         bold."
    }
    fn check(&self, text: &str) -> Result<(), String> {
        let file = merge::parse(text)?;
        if file["id"].as_str().is_none_or(str::is_empty) {
            return Err("it has no \"id\".".to_owned());
        }
        let Some(sheets) = file["sheets"].as_object().filter(|sheets| !sheets.is_empty()) else {
            return Err("it has no \"sheets\".".to_owned());
        };
        let order = file["sheetOrder"].as_array().map(Vec::as_slice).unwrap_or_default();
        let ordered: HashSet<_> = order.iter().filter_map(Value::as_str).collect();
        // Univer leaves out a sheet that isn't in the order, and makes an empty one for a name without a sheet.
        if ordered.len() != order.len()
            || ordered.len() != sheets.len()
            || !sheets.keys().all(|id| ordered.contains(&**id))
        {
            return Err("its \"sheetOrder\" doesn't name each of its \"sheets\" once.".to_owned());
        }
        for (id, sheet) in sheets {
            if sheet["id"] != **id {
                return Err(format!("the sheet \"{id}\" has another \"id\" inside."));
            }
            for (count, most) in [("rowCount", MOST_ROWS), ("columnCount", MOST_COLUMNS)] {
                let whole = |count: &Value| count.as_u64().is_some_and(|count| (1..=most).contains(&count));
                if !sheet.get(count).is_none_or(whole) {
                    return Err(format!(
                        "the \"{count}\" of the sheet \"{id}\" isn't a whole number from 1 to {most}."
                    ));
                }
            }
            let Some(rows) = sheet.get("cellData").map_or(Some(&Map::new()), Value::as_object).cloned() else {
                return Err(format!("the \"cellData\" of the sheet \"{id}\" isn't an object."));
            };
            for (row, columns) in &rows {
                let place = |number: &String| number.parse::<u32>().is_ok_and(|parsed| parsed.to_string() == *number);
                let columns = columns.as_object().filter(|_| place(row));
                let whole = |cells: &Map<String, Value>| {
                    cells.iter().all(|(column, cell)| place(column) && (cell.is_object() || cell.is_null()))
                };
                if !columns.is_some_and(whole) {
                    let shape = "{\"0\": {\"0\": {\"v\": 1}}}";
                    return Err(format!(
                        "row \"{row}\" of the sheet \"{id}\" isn't written as {shape}: row, column, cell."
                    ));
                }
            }
        }
        Ok(())
    }
    fn merge(&self, base: &str, mine: &str, theirs: &str) -> Result<String, String> {
        let (base, mut my, mut theirs) = (merge::parse(base)?, merge::parse(mine)?, merge::parse(theirs)?);
        for (id, sheet) in base["sheets"].as_object().into_iter().flatten() {
            let (i, they) = (&my["sheets"][id], &theirs["sheets"][id]);
            let changed = |other: &Value| ["cellData", "mergeData"].iter().any(|of| sheet[*of] != other[*of]);
            // Cells go by their place, so a row that one inserted would get what the other wrote in the row before it.
            let name = sheet["name"].as_str().unwrap_or(id);
            if changed(i) && changed(they) && (moved(sheet, i) || moved(sheet, they)) {
                return Err(format!("One of you moved cells of the sheet \"{name}\" while the other changed some."));
            }
            if hides(sheet, i, they) || hides(sheet, they, i) {
                return Err(format!(
                    "One of you merged cells of the sheet \"{name}\", and the other wrote into one that is hidden now."
                ));
            }
        }
        // What is calculated isn't what somebody did. Both have values of the same formulas, from different numbers, and
        // where only one has another formula or none, the values of the old one don't count. The editor calculates anew.
        let formula = |cell: Option<&Map<String, Value>>| {
            cell.and_then(|cell| {
                Some((cell.get("f").cloned(), cell.get("si").cloned())).filter(|of| *of != (None, None))
            })
        };
        let (mine_before, theirs_before) = (my.clone(), theirs.clone());
        formulas(&mut theirs, |at, cell| {
            let (now, mine) = (formula(Some(cell)), cell_at(&mine_before, at));
            if formula(mine) == now {
                take_value(cell, mine);
            } else if formula(cell_at(&base, at)) == now {
                take_value(cell, cell_at(&base, at));
            }
        });
        formulas(&mut my, |at, cell| {
            let now = formula(Some(cell));
            if formula(cell_at(&base, at)) == now && formula(cell_at(&theirs_before, at)) != now {
                take_value(cell, cell_at(&base, at));
            }
        });
        Ok(merge::pretty(&merge::json(&base, &my, &theirs, &["rev"])?, mine))
    }
    fn page(&self) -> Option<&'static [Asset]> {
        Some(PAGE)
    }
    fn write(&self, text: &str, before: &str, after: &str) -> Result<String, String> {
        let (file, before, after) = (merge::parse(text)?, merge::parse(before)?, merge::parse(after)?);
        let mut changed = merge::onto(&file, &before, &after);
        // What parts of Univer that aren't here keep in the file.
        let named =
            |list: &Value, name: &Value| list.as_array().is_some_and(|all| all.iter().any(|one| one["name"] == *name));
        if let Some(kept) = changed["resources"].as_array_mut() {
            for resource in file["resources"].as_array().into_iter().flatten() {
                let name = &resource["name"];
                if !named(&before["resources"], name) && !kept.iter().any(|one| one["name"] == *name) {
                    kept.push(resource.clone());
                }
            }
        }
        formulas(&mut changed, |at, cell| take_value(cell, cell_at(&after, at)));
        Ok(merge::pretty(&changed, text))
    }
}

/// Runs `f` for every cell with a formula, with its sheet, row and column.
fn formulas(file: &mut Value, f: impl Fn([&str; 3], &mut Map<String, Value>)) {
    for (sheet, about) in file["sheets"].as_object_mut().into_iter().flatten() {
        for (row, cells) in about.get_mut("cellData").and_then(Value::as_object_mut).into_iter().flatten() {
            for (column, cell) in cells.as_object_mut().into_iter().flatten() {
                let cell = cell.as_object_mut().filter(|cell| ["f", "si"].iter().any(|name| cell.contains_key(*name)));
                cell.into_iter().for_each(|cell| f([sheet, row, column], cell));
            }
        }
    }
}

fn cell_at<'a>(file: &'a Value, [sheet, row, column]: [&str; 3]) -> Option<&'a Map<String, Value>> {
    file["sheets"][sheet]["cellData"][row][column].as_object()
}

/// Gives `cell` the value of `from`, and its kind.
fn take_value(cell: &mut Map<String, Value>, from: Option<&Map<String, Value>>) {
    let Some(from) = from else { return };
    for name in ["v", "t"] {
        match from.get(name) {
            Some(value) => drop(cell.insert(name.to_owned(), value.clone())),
            None => drop(cell.shift_remove(name)),
        }
    }
}

/// Whether `one` merged cells of the sheet `base` so that a cell that the `other` wrote into can't be seen any more. Only the
/// first cell of merged ones is.
fn hides(base: &Value, one: &Value, other: &Value) -> bool {
    let old = base["mergeData"].as_array().map_or(&[][..], Vec::as_slice);
    let new = one["mergeData"].as_array().into_iter().flatten().filter(|merged| !old.contains(merged));
    let mut new = new.filter_map(|merged| {
        let [top, bottom, left, right] =
            ["startRow", "endRow", "startColumn", "endColumn"].map(|side| merged[side].as_u64());
        Some((top?, bottom?, left?, right?))
    });
    let rows = || other["cellData"].as_object().into_iter().flatten();
    new.any(|(top, bottom, left, right)| {
        rows().filter_map(|(row, cells)| Some((row.parse().ok()?, row, cells.as_object()?))).any(|(at, row, cells)| {
            (top..=bottom).contains(&at)
                && cells.iter().any(|(column, cell)| {
                    let inside = column.parse().is_ok_and(|to| (left..=right).contains(&to) && (at, to) != (top, left));
                    inside && content(cell).is_some() && content(cell) != content(&base["cellData"][row][column])
                })
        })
    })
}

/// What a cell says: its formula, or its value.
fn content(cell: &Value) -> Option<String> {
    [&cell["f"], &cell["v"]].into_iter().find(|value| !value.is_null()).map(Value::to_string)
}

/// Whether something in the sheet `new` stands in another place than in `old`. It also says so when somebody typed what
/// they deleted elsewhere: then the user is asked once too often.
fn moved(old: &Value, new: &Value) -> bool {
    let cells = |sheet: &Value, other: &Value| -> HashSet<String> {
        let rows = sheet["cellData"].as_object().into_iter().flatten();
        let cells = rows.flat_map(|(row, cells)| cells.as_object().into_iter().flatten().map(move |cell| (row, cell)));
        let differs = cells.filter(|(row, (column, cell))| content(cell) != content(&other["cellData"][*row][*column]));
        differs.filter_map(|(_, (_, cell))| content(cell)).collect()
    };
    let grew = ["rowCount", "columnCount"].iter().any(|count| old[*count] != new[*count]);
    grew || !cells(old, new).is_disjoint(&cells(new, old))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet with `rows`. A text that starts with "=" is a formula.
    fn sheet(rows: Value) -> String {
        let numbered = |list: &Value, f: &dyn Fn(&Value) -> Value| -> Value {
            let all = list.as_array().unwrap().iter().enumerate();
            all.map(|(at, one)| (at.to_string(), f(one))).collect::<Map<_, _>>().into()
        };
        let cell = |cell: &Value| match cell.as_str().and_then(|text| text.strip_prefix('=').and(Some(text))) {
            Some(formula) => json!({"f": formula, "v": 0}),
            None => json!({"v": cell}),
        };
        let mut file = merge::parse(&Sheets.blank()).unwrap();
        file["sheets"]["sheet1"]["cellData"] = numbered(&rows, &|row| numbered(row, &cell));
        file.to_string()
    }

    fn merged(mine: Value, theirs: Value) -> Result<Value, String> {
        let base = sheet(json!([["Lamp", 2], ["Rope", 3], ["All", "=SUM(B1:B2)"]]));
        Sheets.merge(&base, &sheet(mine), &sheet(theirs)).map(|both| merge::parse(&both).unwrap())
    }

    #[test]
    fn a_new_one_can_be_opened() {
        assert_eq!(Sheets.check(&Sheets.blank()), Ok(()));
        assert_eq!(Sheets.check(&sheet(json!([["a", "=1+1"]]))), Ok(()));
    }

    #[test]
    fn says_why_a_file_stays_shut() {
        let changed = |f: fn(&mut Value)| {
            let mut file = merge::parse(&sheet(json!([["a"]]))).unwrap();
            f(&mut file);
            file.to_string()
        };
        for (text, why) in [
            ("a,b".to_owned(), "it isn't valid JSON"),
            ("{}".to_owned(), "it has no \"id\""),
            (changed(|file| file["sheets"] = json!({})), "it has no \"sheets\""),
            (changed(|file| file["sheetOrder"] = json!([])), "\"sheetOrder\""),
            (changed(|file| file["sheetOrder"] = json!(["sheet1", "sheet1"])), "\"sheetOrder\""),
            (changed(|file| file["sheets"]["sheet1"]["rowCount"] = json!("many")), "\"rowCount\""),
            (changed(|file| file["sheets"]["sheet1"]["rowCount"] = json!(-5)), "\"rowCount\""),
            (changed(|file| file["sheets"]["sheet1"]["rowCount"] = json!(2.5)), "\"rowCount\""),
            (changed(|file| file["sheets"]["sheet1"]["columnCount"] = json!(1e9)), "\"columnCount\""),
            (changed(|file| file["sheets"]["sheet1"]["columnCount"] = json!(0)), "\"columnCount\""),
            (changed(|file| file["sheets"]["sheet1"]["id"] = json!("x")), "another \"id\" inside"),
            (changed(|file| file["sheets"]["sheet1"]["cellData"] = json!([[1]])), "isn't an object"),
            (changed(|file| file["sheets"]["sheet1"]["cellData"] = json!({"0": [1]})), "row \"0\""),
            (changed(|file| file["sheets"]["sheet1"]["cellData"] = json!({"0": {"A": {}}})), "row \"0\""),
            (changed(|file| file["sheets"]["sheet1"]["cellData"] = json!({"01": {}})), "row \"01\""),
        ] {
            let said = Sheets.check(&text).expect_err(&text);
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn other_cells_come_together_and_calculated_ones_don_t_tear() {
        let (mine, theirs) = (
            json!([["Lamp", 5], ["Rope", 3], ["All", "=SUM(B1:B2)"]]),
            json!([["Lamp", 2], ["Rope", 9], ["All", "=SUM(B1:B2)"]]),
        );
        let with = |rows: &Value, all: i32| {
            let mut file = merge::parse(&sheet(rows.clone())).unwrap();
            file["sheets"]["sheet1"]["cellData"]["2"]["1"]["v"] = json!(all);
            file.to_string()
        };
        let base = sheet(json!([["Lamp", 2], ["Rope", 3], ["All", "=SUM(B1:B2)"]]));
        let both = Sheets.merge(&base, &with(&mine, 8), &with(&theirs, 11)).unwrap();
        let both = merge::parse(&both).unwrap();
        assert_eq!(cell_at(&both, ["sheet1", "0", "1"]).unwrap()["v"], 5);
        assert_eq!(cell_at(&both, ["sheet1", "1", "1"]).unwrap()["v"], 9);
    }

    #[test]
    fn a_row_that_moved_is_asked_about() {
        let inserted = json!([["New", 1], ["Lamp", 2], ["Rope", 3], ["All", "=SUM(B1:B3)"]]);
        let wrote = json!([["Lamp", 2], ["Rope", 4], ["All", "=SUM(B1:B2)"]]);
        for (mine, theirs) in [(&inserted, &wrote), (&wrote, &inserted)] {
            assert!(merged(mine.clone(), theirs.clone()).unwrap_err().contains("moved cells"));
        }
        // Alone it is no problem.
        assert!(merged(inserted, json!([["Lamp", 2], ["Rope", 3], ["All", "=SUM(B1:B2)"]])).is_ok());
    }

    #[test]
    fn a_save_brings_calculated_values_and_keeps_the_unknown() {
        let file = json!({"sheets": {"a": {"cellData": {"0": {"0": {"v": 1, "note": "n"}, "1": {"f": "=A1*2"}}}}},
            "resources": [{"name": "PIVOT", "data": "{}"}]});
        let view = |one: i32| {
            json!({"sheets": {"a": {"cellData": {"0": {"0": {"v": one, "t": 2},
            "1": {"f": "=A1*2", "v": one * 2, "t": 2}}}}}, "resources": [{"name": "NAMES", "data": one.to_string()}]})
        };
        let saved = Sheets.write(&file.to_string(), &view(1).to_string(), &view(4).to_string()).unwrap();
        let wanted = json!({"sheets": {"a": {"cellData": {"0": {"0": {"v": 4, "note": "n"},
            "1": {"f": "=A1*2", "v": 8, "t": 2}}}}},
            "resources": [{"name": "NAMES", "data": "4"}, {"name": "PIVOT", "data": "{}"}]});
        assert_eq!(merge::parse(&saved).unwrap(), wanted);
    }

    /// A file with one sheet that has `about` in it.
    fn with(about: Value) -> String {
        let mut file = merge::parse(&Sheets.blank()).unwrap();
        for (name, value) in about.as_object().unwrap() {
            file["sheets"]["sheet1"][name] = value.clone();
        }
        file.to_string()
    }

    #[test]
    fn a_calculated_cell_that_nobody_touched_is_not_asked_about() {
        // An agent leaves the values of formulas out, and the editor calculates them.
        let base = with(json!({"cellData": {"0": {"0": {"v": 1}, "1": {"f": "=A1*2"}}}}));
        let mine = with(json!({"cellData": {"0": {"0": {"v": 4, "t": 2}, "1": {"f": "=A1*2", "v": 8, "t": 2}}}}));
        for theirs in [json!({"f": "=A1*3"}), json!({"f": "=A1*3", "v": 3}), json!({"v": "none"})] {
            let their = with(json!({"cellData": {"0": {"0": {"v": 1}, "1": theirs}}}));
            for (mine, their) in [(&mine, &their), (&their, &mine)] {
                let both = merge::parse(&Sheets.merge(&base, mine, their).unwrap()).unwrap();
                let cells = &both["sheets"]["sheet1"]["cellData"]["0"];
                assert_eq!((&cells["0"]["v"], &cells["1"]), (&json!(4), &theirs));
            }
        }
    }

    #[test]
    fn what_merged_cells_would_get_wrong_is_asked_about() {
        let merged = |row: u32| json!([{"startRow": row, "endRow": row + 1, "startColumn": 0, "endColumn": 1}]);
        let cells = json!({"0": {"0": {"v": "Lamp"}}, "9": {"0": {"v": "All"}}});
        let base = with(json!({"rowCount": 20, "cellData": cells, "mergeData": merged(5)}));
        let mut wrote = cells.clone();
        wrote["6"] = json!({"1": {"v": 7}});
        let wrote = |merge: Value| with(json!({"rowCount": 20, "cellData": wrote, "mergeData": merge}));
        let inserted = with(json!({"rowCount": 21, "cellData": {"0": {"0": {"v": "Lamp"}}, "9": {"0": {"v": "All"}}},
            "mergeData": merged(6)}));
        let hides = with(json!({"rowCount": 20, "cellData": cells,
            "mergeData": [merged(5)[0], {"startRow": 0, "endRow": 2, "startColumn": 0, "endColumn": 0}]}));
        let asks = |mine: &str, theirs: &str, why: &str| {
            for (mine, theirs) in [(mine, theirs), (theirs, mine)] {
                let said = Sheets.merge(&base, mine, theirs).expect_err(why);
                assert!(said.contains(why), "{said}");
            }
        };
        asks(&inserted, &wrote(merged(5)), "moved cells");
        let below = with(json!({"rowCount": 20, "mergeData": merged(5),
            "cellData": {"0": {"0": {"v": "Lamp"}}, "1": {"0": {"v": "Rope"}}, "9": {"0": {"v": "All"}}}}));
        asks(&hides, &below, "merged cells");
        // The cell that stays to be seen, and one elsewhere, are no problem.
        for (place, value) in [("0", "Lamps"), ("9", "Sum")] {
            let mut cells = cells.clone();
            cells[place]["0"]["v"] = json!(value);
            let theirs = with(json!({"rowCount": 20, "cellData": cells, "mergeData": merged(5)}));
            let both = merge::parse(&Sheets.merge(&base, &hides, &theirs).unwrap()).unwrap();
            let sheet = &both["sheets"]["sheet1"];
            assert_eq!(sheet["cellData"][place]["0"]["v"], value);
            assert_eq!(sheet["mergeData"].as_array().unwrap().len(), 2);
        }
    }
}
