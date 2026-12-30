//! Looks in every scene for the words that nobody should see. `docs/words.md` has them, and what to say instead.

use look::Look;

use crate::scenes;

const DOCUMENT: &str = include_str!("../../../docs/words.md");

/// Where one of the words is right. The first is the beginning of the scenes' names, the second what stands in the line.
const RIGHT: [(&str, &str); 6] = [
    ("", "OpenCode's default"),
    ("", "(Git worktree)"),
    // The web server of the project's own, which an agent starts.
    ("display/project-page", "A local server gives it both."),
    ("display/project-page", "Ask for a server"),
    // The page that counts them.
    ("projects/usage", "okens"),
    ("projects/old-limits", "okens"),
];

/// What is still to be mended: the beginning of the scenes' names, and the word. It goes from here with its text, because one
/// that is in none of these scenes any more fails the test. Nothing is added here.
const TO_MEND: [(&str, &str); 14] = [
    ("accounts/", "opencode"),
    ("accounts/", "server"),
    ("accounts/", "token"),
    ("projects/", "worktree"),
    ("projects/old-limits", "opencode"),
    ("projects/settings", "harness"),
    ("projects/settings", "opencode"),
    ("projects/settings", "server"),
    ("projects/usage", "opencode"),
    ("setup/", "token"),
    ("tools/", "opencode"),
    ("tools/", "server"),
    ("tools/", "token"),
    ("tools/", "worktree"),
];

/// The words in the first column of the table under "Words that nobody sees".
fn unseen_words() -> Vec<String> {
    let table = DOCUMENT.split("| Never visible |").nth(1).expect("the document has the table");
    let rows = table.lines().skip(2).map_while(|line| line.strip_prefix("| "));
    rows.map(|row| row.split(" |").next().expect("a row has a cell").to_lowercase()).collect()
}

/// Whether `line` has `word` as a word of its own, or its plural.
fn has(line: &str, word: &str) -> bool {
    let line = line.to_lowercase();
    line.match_indices(word).any(|(at, _)| {
        let is_letter = |char: Option<char>| char.is_some_and(char::is_alphanumeric);
        let after = &line[at + word.len()..];
        let after = after.strip_prefix('s').unwrap_or(after);
        !is_letter(line[..at].chars().next_back()) && !is_letter(after.chars().next())
    })
}

#[test]
fn a_word_is_found_whole_and_in_the_plural() {
    assert!(has("The work tracker isn't there.", "tracker") && has("Two Servers", "server"));
    assert!(has("It counts from the next turn.", "next turn"));
    assert!(!has("It is preserved", "server") && !has("Observers watch", "server") && !has("Serverless", "server"));
}

#[test]
fn no_scene_shows_a_word_of_the_insides() {
    let unseen = unseen_words();
    assert!(unseen.len() >= 8 && unseen.iter().any(|word| word == "opencode"), "{unseen:?}");
    let mut found = Vec::new();
    let mut met = [false; TO_MEND.len()];
    // The gallery itself is the program that reads a PDF for them, and this is a test and not the gallery.
    for scene in scenes().iter().filter(|scene| !scene.name.starts_with("pdf/")) {
        let mut drawn = scene.draw(Look::dark());
        drawn.frame(1.0);
        for line in drawn.words().lines() {
            for word in unseen.iter().filter(|word| has(line, word)) {
                if RIGHT.iter().any(|(name, words)| scene.name.starts_with(name) && line.contains(words)) {
                    continue;
                }
                match TO_MEND.iter().position(|(name, later)| scene.name.starts_with(name) && later == word) {
                    Some(at) => met[at] = true,
                    None => found.push(format!("{}: \u{201c}{word}\u{201d} in \u{201c}{line}\u{201d}", scene.name)),
                }
            }
        }
    }
    assert!(found.is_empty(), "docs/words.md says what to write instead:\n{}", found.join("\n"));
    let gone: Vec<_> = TO_MEND.iter().zip(met).filter(|(_, met)| !met).map(|(one, _)| one).collect();
    assert!(gone.is_empty(), "this is mended, so take it out of the list: {gone:?}");
}
