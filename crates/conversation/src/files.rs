//! The files that an agent worked with in a conversation, so that their names in its words can be opened.

use std::collections::BTreeSet;

use types::{Message, Part, StepState, Talk};

/// The tools that have one file as their business. One that they are done with is there, or was.
const TOOLS: [&str; 7] = ["read", "write", "edit", "multiedit", "patch", "apply_patch", "canvas_show"];

/// Paths in the folder of the session.
#[derive(Debug, Default)]
pub(crate) struct Files {
    directory: String,
    known: BTreeSet<String>,
}

impl Files {
    /// Whether these are the files of a session in `directory`.
    pub fn are_in(&self, directory: &str) -> bool {
        self.directory.strip_suffix('/') == Some(directory.trim_end_matches('/'))
    }

    pub fn of(talk: &Talk, directory: &str) -> Files {
        let mut files = Files { directory: format!("{}/", directory.trim_end_matches('/')), known: BTreeSet::new() };
        let replies = talk.messages.iter().filter_map(|message| match message {
            Message::Reply(reply) => Some(&reply.parts),
            _ => None,
        });
        for part in replies.flatten() {
            let Part::Step(step) = part else { continue };
            if step.state != StepState::Done {
                continue;
            }
            let named = ["path", "file"].into_iter().find_map(|key| step.input.get(key)?.as_str());
            let named = named.filter(|_| TOOLS.contains(&&*step.tool));
            let changed = step.changes.iter().map(|change| &*change.path);
            let paths: Vec<String> = named.into_iter().chain(changed).filter_map(|path| files.inside(path)).collect();
            files.known.extend(paths);
        }
        files
    }

    /// `path` as it stands in the folder of the session, if it does.
    fn inside(&self, path: &str) -> Option<String> {
        let path = path.strip_prefix(&self.directory).unwrap_or(path);
        let path = path.strip_prefix("./").unwrap_or(path);
        let is_inside = !path.starts_with(['/', '~']) && path.split('/').all(|part| !matches!(part, "" | "." | ".."));
        is_inside.then(|| path.to_owned())
    }

    /// Where `code` leads when it is one of the files, with a line behind it or not. Its name is enough when only one of
    /// them is called that.
    pub fn link(&self, code: &str) -> Option<String> {
        let mut path = code;
        // A line, and a place in it.
        for _ in 0..2 {
            path = path
                .rsplit_once(':')
                .filter(|(_, line)| !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit()))
                .map_or(path, |(path, _)| path);
        }
        let place = &code[path.len()..];
        let wanted = self.inside(path)?;
        let ends = |known: &&String| known.strip_suffix(&*wanted).is_some_and(|before| before.ends_with('/'));
        let found = self.known.get(&wanted).or_else(|| {
            let mut all = self.known.iter().filter(ends);
            all.next().filter(|_| all.next().is_none())
        })?;
        // These two mean something in a link.
        Some(found.replace('%', "%25").replace('#', "%23") + place)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_path_or_by_a_name_that_only_one_has() {
        let known = ["src/lamp.rs", "docs/rooms.md", "a/mod.rs", "b/mod.rs", "docs/50% #1.md", "Makefile"];
        let files = Files { directory: "/work/".into(), known: known.map(str::to_owned).into() };
        for (code, link) in [
            ("src/lamp.rs", "src/lamp.rs"),
            ("./src/lamp.rs", "src/lamp.rs"),
            ("/work/src/lamp.rs", "src/lamp.rs"),
            ("src/lamp.rs:12", "src/lamp.rs:12"),
            ("lamp.rs:12:5", "src/lamp.rs:12:5"),
            ("b/mod.rs", "b/mod.rs"),
            ("Makefile", "Makefile"),
            ("docs/50% #1.md", "docs/50%25 %231.md"),
        ] {
            assert_eq!(files.link(code).as_deref(), Some(link), "{code}");
        }
        for other in [
            "mod.rs",
            "amp.rs",
            "src",
            "/etc/lamp.rs",
            "../src/lamp.rs",
            "/other/src/lamp.rs",
            "lamp.rs:",
            ":12",
            "",
            "cargo test",
        ] {
            assert_eq!(files.link(other), None, "{other}");
        }
    }
}
