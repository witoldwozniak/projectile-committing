//! `hot-check BEFORE AFTER FILE...` compares files in two copies of the repository. For each one that can't go into a
//! running window it says a line: `restart FILE`, or `syntax FILE: PROBLEM` for one that is only half written.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use rune_cli::guard::{GuardOutcome, check_edit_in_crate};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(before), Some(after)) = (args.next(), args.next()) else {
        return Err("Usage: hot-check BEFORE AFTER FILE...".into());
    };
    let changed: Vec<String> = args.collect();
    for line in check(before.as_ref(), after.as_ref(), &changed)? {
        println!("{line}");
    }
    Ok(())
}

fn check(before: &Path, after: &Path, changed: &[String]) -> Result<Vec<String>, Box<dyn Error>> {
    // A constant can be the length of an array in another crate, so the sources of all of them count.
    let mut all = Vec::new();
    sources(&before.join("crates"), &mut all)?;
    let mut lines = Vec::new();
    for file in changed {
        let others = all.iter().filter(|path| **path != before.join(file)).map(|path| {
            let changed =
                path.strip_prefix(before).ok().filter(|path| changed.iter().any(|file| Path::new(file) == *path));
            fs::read_to_string(changed.map_or_else(|| path.clone(), |changed| after.join(changed)))
        });
        let others = others.collect::<Result<Vec<_>, _>>()?;
        let old = fs::read_to_string(before.join(file))?;
        let new = fs::read_to_string(after.join(file))?;
        match check_edit_in_crate(&old, &new, others.iter().map(String::as_str)) {
            GuardOutcome::Compatible => {}
            GuardOutcome::RestartNeeded => lines.push(format!("restart {file}")),
            GuardOutcome::SyntaxError(problem) => lines.push(format!("syntax {file}: {problem}")),
        }
    }
    Ok(lines)
}

fn sources(folder: &Path, all: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            sources(&path, all)?;
        } else if path.extension().is_some_and(|ending| ending == "rs") {
            all.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is said about a change of the first of these files, in a crate, while the second is in another one.
    fn said(old: &str, new: &str, elsewhere: &str) -> Vec<String> {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("hot-check-{}-{next}", std::process::id()));
        for (copy, text) in [("before", old), ("after", new)] {
            for (name, text) in [("one", text), ("two", elsewhere)] {
                let source = folder.join(copy).join("crates").join(name);
                fs::create_dir_all(&source).unwrap();
                fs::write(source.join("lib.rs"), text).unwrap();
            }
        }
        let lines = check(&folder.join("before"), &folder.join("after"), &["crates/one/lib.rs".into()]).unwrap();
        fs::remove_dir_all(folder).unwrap();
        lines
    }

    #[test]
    fn only_what_keeps_the_state_as_it_is_goes_into_the_window() {
        let restart = ["restart crates/one/lib.rs"];
        assert!(said("fn a() -> u32 { 1 }", "fn a() -> u32 { 2 }", "").is_empty());
        assert_eq!(said("struct A { b: u8 }", "struct A { b: u8, c: u8 }", ""), restart);
        assert_eq!(said("fn a() {}", "fn a(b: u8) {}", ""), restart);
        assert!(said("fn a() {}", "fn a() {", "")[0].starts_with("syntax crates/one/lib.rs: "));
    }

    #[test]
    fn a_constant_that_is_a_length_in_another_crate_needs_a_restart() {
        let (one, two) = ("pub const LONG: usize = 1;", "pub const LONG: usize = 2;");
        assert!(said(one, two, "").is_empty());
        assert_eq!(said(one, two, "struct A { b: [u8; one::LONG] }"), ["restart crates/one/lib.rs"]);
    }
}
