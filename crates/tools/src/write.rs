//! What a button writes into a project's `AGENTS.md`, for everybody who works there: its rules, and the lines of its
//! setup that are nobody's secret. Each stands between two marks, so writing it again replaces it and nothing else.

use types::Setup;

/// Which part of the file it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    Rules,
    Setup,
}

impl Block {
    fn marks(self) -> (&'static str, &'static str) {
        match self {
            Block::Rules => ("<!-- rules: written by Projectile Committing -->", "<!-- end of rules -->"),
            Block::Setup => ("<!-- setup: written by Projectile Committing -->", "<!-- end of setup -->"),
        }
    }
}

pub fn rules(texts: &[&str]) -> String {
    let lines = texts.iter().map(|text| format!("- {}\n", text.trim().replace('\n', "\n  ")));
    format!("## Rules\n\n{}", lines.collect::<String>())
}

/// The commands and what a new worktree needs. No variable's value, no secret's place, and not how far agents may go:
/// those are the user's own matter.
pub fn setup(setup: &Setup) -> String {
    let mut text = "## Working here\n".to_owned();
    if !setup.commands.is_empty() {
        text += "\n";
        for command in setup.commands.values() {
            text += &format!("- `{}`: {}\n", command.run, command.about);
        }
    }
    let list = |text: &mut String, title: &str, commands: &Option<Vec<String>>| {
        if let Some(commands) = commands.as_ref().filter(|commands| !commands.is_empty()) {
            *text += &format!("\n{title}\n\n```sh\n{}\n```\n", commands.join("\n"));
        }
    };
    list(&mut text, "In a new worktree:", &setup.worktree_made);
    list(&mut text, "Before a worktree is removed:", &setup.worktree_removed);
    text
}

/// `file` with the block in it: in place of the one that is there, or at the end. An empty text takes it out.
pub fn put(file: &str, block: Block, text: &str) -> Result<String, String> {
    let (start, end) = block.marks();
    let whole = if text.is_empty() { String::new() } else { format!("{start}\n{}\n{end}", text.trim_end()) };
    let found = (file.find(start), file.find(end));
    let new = match found {
        (Some(from), Some(to)) if from < to => format!("{}{whole}{}", &file[..from], &file[to + end.len()..]),
        (None, None) if whole.is_empty() => file.to_owned(),
        (None, None) if file.trim().is_empty() => whole,
        (None, None) => format!("{}\n\n{whole}", file.trim_end()),
        _ => return Err("AGENTS.md has one of the marks of this app without the other. Put it right first.".into()),
    };
    Ok(if new.is_empty() { new } else { format!("{}\n", new.trim_end()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::{ProjectCommand, Secret};

    #[test]
    fn a_block_is_replaced_and_the_rest_stays() {
        let first = put("# Mine\n", Block::Rules, &rules(&["One."])).unwrap();
        let both = put(&first, Block::Setup, "## Working here\n").unwrap();
        let again = put(&both, Block::Rules, &rules(&["Two.\nAnd more."])).unwrap();
        assert!(again.starts_with("# Mine\n") && again.contains("- Two.\n  And more.") && !again.contains("One."));
        assert!(again.contains("## Working here"));
        assert_eq!(put(&again, Block::Rules, &rules(&["Two.\nAnd more."])).unwrap(), again);
        let none = put(&put(&again, Block::Rules, "").unwrap(), Block::Setup, "").unwrap();
        assert_eq!(none, "# Mine\n");
        assert!(put("<!-- end of rules -->", Block::Rules, "x").is_err());
    }

    #[test]
    fn nothing_private_is_written() {
        let line = ProjectCommand { about: "Lights all lamps".into(), run: "just light".into() };
        let full = Setup {
            tools: [("podman".into(), types::Reach::Never)].into(),
            variables: [("PLACE".into(), "at-home".into())].into(),
            secrets: [("TOKEN".into(), Secret::try_from("pass://private/lamp/token".to_owned()).unwrap())].into(),
            commands: [("light".into(), line)].into(),
            worktree_made: Some(vec!["bun install".into()]),
            ..Setup::default()
        };
        let text = setup(&full);
        assert!(text.contains("- `just light`: Lights all lamps") && text.contains("bun install"));
        for private in ["PLACE", "at-home", "TOKEN", "pass://", "podman"] {
            assert!(!text.contains(private), "{private} is in {text}");
        }
    }
}
