//! What of an answer is said. The agent writes Markdown, a few letters at a time, and this makes sentences of it as soon
//! as each is complete. Code, tables and long lists stay on the screen.

use std::mem::take;

use crate::aloud::JOINS;

/// A list with more entries than this isn't read out.
const LONG_LIST: usize = 5;

/// Words that end with a dot in the middle of a sentence.
const SHORT: &[&str] = &[
    "e.g", "i.e", "etc", "vs", "mr", "mrs", "ms", "dr", "prof", "approx", "np", "tzn", "tj", "itp", "itd", "m.in",
    "ok", "nr", "ul", "godz", "min", "max", "ew", "wg", "tzw", "pkt", "str", "św", "jw",
];

/// Turns one answer into sentences.
#[derive(Default)]
pub struct Sentences {
    /// The line that is being written.
    line: String,
    /// Whether what kind of line it is has been settled, and it is text whose sentences are said as they come.
    text: bool,
    /// The sentence so far, from this line and those before it.
    sentence: String,
    /// The characters that end the block of code we are in.
    fence: Option<String>,
    list: Vec<String>,
    long: bool,
    said: bool,
    kept: bool,
}

impl Sentences {
    pub fn write(&mut self, text: &str) -> Vec<String> {
        let mut out = Vec::new();
        for c in text.chars() {
            if c == '\n' {
                let line = take(&mut self.line);
                self.end_of_line(&line, &mut out);
                self.text = false;
                continue;
            }
            self.line.push(c);
            if !self.text && self.fence.is_none() && is_text(&self.line) {
                self.text = true;
                self.end_of_list(&mut out);
                self.join();
                self.sentence.push_str(&take(&mut self.line));
                self.complete(&mut out);
            } else if self.text {
                self.sentence.push_str(&take(&mut self.line));
                if c.is_whitespace() {
                    self.complete(&mut out);
                }
            }
        }
        self.count(out)
    }

    /// The rest, when nothing more comes.
    pub fn end(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        let line = take(&mut self.line);
        self.end_of_line(&line, &mut out);
        self.flush(&mut out);
        self.end_of_list(&mut out);
        self.count(out)
    }

    /// Whether everything stayed on the screen, so the user would hear nothing at all.
    pub fn only_on_screen(&self) -> bool {
        self.kept && !self.said
    }

    fn count(&mut self, out: Vec<String>) -> Vec<String> {
        let out: Vec<String> = out.iter().map(|text| plain(text)).filter(|text| has_words(text)).collect();
        self.said |= !out.is_empty();
        out
    }

    fn end_of_line(&mut self, line: &str, out: &mut Vec<String>) {
        let trimmed = line.trim();
        if let Some(fence) = &self.fence {
            if trimmed.starts_with(fence.as_str()) && trimmed.trim_matches(['`', '~']).is_empty() {
                self.fence = None;
            }
            return;
        }
        if self.text {
            // A sentence can go on in the next line.
            return;
        }
        if trimmed.is_empty() {
            self.flush(out);
            return;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            self.flush(out);
            self.end_of_list(out);
            let mark = trimmed.chars().next().expect("it has three");
            self.fence = Some(trimmed.chars().take_while(|c| *c == mark).collect());
            self.kept = true;
        } else if trimmed.starts_with('|') {
            self.flush(out);
            self.end_of_list(out);
            self.kept = true;
        } else if let Some(entry) = entry(trimmed) {
            self.flush(out);
            self.list.push(entry);
            self.long |= self.list.len() > LONG_LIST;
        } else if trimmed.chars().all(|c| matches!(c, '-' | '*' | '_' | '=' | ' ')) {
            self.flush(out);
        } else if trimmed.starts_with(['#', '>']) {
            self.flush(out);
            self.end_of_list(out);
            self.sentence = trimmed.trim_start_matches(['#', '>', ' ']).to_owned();
            if trimmed.starts_with('#') {
                self.flush(out);
            }
        } else if !self.list.is_empty() {
            // Too short to tell, and below a list: it belongs to the last entry.
            let last = self.list.last_mut().expect("it isn't empty");
            last.push(' ');
            last.push_str(trimmed);
        } else {
            self.join();
            self.sentence.push_str(trimmed);
        }
    }

    fn end_of_list(&mut self, out: &mut Vec<String>) {
        let list = take(&mut self.list);
        if take(&mut self.long) {
            self.kept = true;
            return;
        }
        for entry in list {
            self.sentence = entry;
            self.sentence.push(' ');
            self.complete(out);
            self.flush(out);
        }
    }

    fn join(&mut self) {
        if !self.sentence.is_empty() && !self.sentence.ends_with(char::is_whitespace) {
            self.sentence.push(' ');
        }
    }

    /// Takes the sentences that are complete.
    fn complete(&mut self, out: &mut Vec<String>) {
        while let Some(end) = end_of_sentence(&self.sentence) {
            let rest = self.sentence.split_off(end);
            out.push(std::mem::replace(&mut self.sentence, rest.trim_start().to_owned()));
        }
    }

    fn flush(&mut self, out: &mut Vec<String>) {
        self.sentence.push(' ');
        self.complete(out);
        out.push(take(&mut self.sentence));
    }
}

/// Whether a line that begins like this is certainly plain text.
fn is_text(begin: &str) -> bool {
    let begin = begin.trim_start();
    let Some(first) = begin.chars().next() else { return false };
    if first.is_ascii_digit() {
        // `12.` may begin a list.
        let rest = begin.trim_start_matches(|c: char| c.is_ascii_digit());
        return match rest.chars().next() {
            None => false,
            Some('.' | ')') => rest.chars().nth(1).is_some_and(|c| c != ' '),
            Some(_) => true,
        };
    }
    match first {
        '#' | '|' | '>' | '+' => false,
        '`' | '~' => begin.chars().count() >= 3 && !begin.starts_with("```") && !begin.starts_with("~~~"),
        '-' | '*' | '_' | '=' | '•' => {
            // `**bold**` begins a text, `* ` and `---` don't.
            begin.chars().any(|c| !matches!(c, '-' | '*' | '_' | '=' | '•' | ' '))
                && !begin.trim_start_matches(first).starts_with(' ')
        }
        _ => true,
    }
}

/// The text of an entry. A number in front of it is said too, because the user may refer to it.
fn entry(line: &str) -> Option<String> {
    let mark = line.chars().next()?;
    if mark.is_ascii_digit() {
        let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let number = &line[..line.len() - rest.len()];
        return Some(format!("{number}, {}", rest.strip_prefix(['.', ')'])?.strip_prefix(' ')?.trim_start()));
    }
    let rest = line.strip_prefix(['-', '*', '+', '•'])?;
    Some(rest.strip_prefix(' ')?.trim_start().to_owned())
}

/// Where the first sentence ends, when more than white space tells that it does. Not inside of marks that are still open,
/// because what they do to the words is only known once they close.
fn end_of_sentence(text: &str) -> Option<usize> {
    let (mut code, mut brackets, mut open) = (false, 0_i32, None);
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '`' => code = !code,
            '*' | '_' | '~' if !code => {
                let run = text[at..].len() - text[at..].trim_start_matches(c).len();
                (1..run).for_each(|_| {
                    chars.next();
                });
                let before = text[..at].chars().next_back();
                let after = text[at + run..].chars().next();
                let marks = &text[at..at + run];
                if open == Some(marks) {
                    open = before.is_some_and(char::is_whitespace).then_some(marks);
                } else if open.is_none()
                    && (c != '~' || run == 2)
                    && !before.is_some_and(char::is_alphanumeric)
                    && after.is_some_and(|after| !after.is_whitespace())
                {
                    open = Some(marks);
                }
            }
            '(' | '[' => brackets += 1,
            ')' | ']' => brackets -= 1,
            '.' | '!' | '?' | '…' | ':' | ';' if !code && brackets <= 0 && open != Some("~~") => {
                let mut end = at + c.len_utf8();
                while let Some((next, closing)) = chars.peek().copied()
                    && (matches!(closing, '.' | '!' | '?' | '"' | '”' | '\'' | '’' | ')')
                        || open.is_some_and(|marks| marks.starts_with(closing)))
                {
                    if open.is_some_and(|marks| text[next..].starts_with(marks)) {
                        end = next + open.take().map_or(0, str::len);
                        while chars.peek().is_some_and(|(at, _)| *at < end) {
                            chars.next();
                        }
                        continue;
                    }
                    end = next + closing.len_utf8();
                    chars.next();
                }
                let followed = chars.peek().is_some_and(|(_, next)| next.is_whitespace());
                if open.is_none() && followed && !(c == '.' && end == at + 1 && goes_on(&text[..at])) {
                    return Some(end);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether the dot after this belongs to a word or a number, and not to the sentence.
fn goes_on(before: &str) -> bool {
    let word = before.rsplit(|c: char| c.is_whitespace() || c == '(').next().unwrap_or_default();
    SHORT.contains(&word.to_lowercase().as_str())
        || (word.chars().count() == 1 && word.chars().all(char::is_alphabetic) && word != "I" && word != "a")
}

fn has_words(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// Text without its Markdown. Only what is surely a mark of Markdown goes. Everything else stays for `aloud.rs`, which
/// finds words for it.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        if c == '`' {
            let marks = rest.len() - rest.trim_start_matches('`').len();
            if let Some((code, left)) = rest[marks..].split_once(&rest[..marks]) {
                out.push_str(code.trim());
                rest = left;
                continue;
            }
        } else if c == '~' && rest.starts_with("~~") {
            // Struck out: it doesn't count any more, so all of it goes.
            if let Some((_, left)) = rest[2..].split_once("~~") {
                rest = left;
                continue;
            }
        } else if c == '!'
            && after.starts_with('[')
            && let Some((label, left)) = link(after)
        {
            out.push_str(&plain(label));
            rest = left;
            continue;
        } else if c == '['
            && let Some((label, left)) = link(rest)
        {
            out.push_str(&plain(label));
            rest = left;
            continue;
        } else if c == '<'
            && let Some(left) = tag(rest, out.chars().next_back())
        {
            if !out.ends_with(char::is_alphanumeric) || !left.starts_with(char::is_alphanumeric) || is_break(rest) {
                out.push(' ');
            }
            rest = left;
            continue;
        } else if matches!(c, '*' | '_')
            && let Some((inside, left)) = emphasis(rest, out.chars().next_back())
        {
            out.push_str(&plain(inside));
            rest = left;
            continue;
        }
        out.push(c);
        rest = after;
    }
    // Some spaces belong to a number, which `aloud` has to know.
    let space = |c: char| c.is_whitespace() && !JOINS.contains(&c);
    out.split(space).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `[label](address)`, and what follows.
fn link(text: &str) -> Option<(&str, &str)> {
    let (label, rest) = text.strip_prefix('[')?.split_once("](")?;
    let (_, rest) = rest.split_once(')')?;
    Some((label, rest))
}

/// `*this*`, `**this**` and `_this_`, and what follows. The marks have to stand at the edges of words: in `2*3*4` they
/// are signs.
fn emphasis(text: &str, before: Option<char>) -> Option<(&str, &str)> {
    let mark = text.chars().next()?;
    let count = text.len() - text.trim_start_matches(mark).len();
    if count > 3 || before.is_some_and(char::is_alphanumeric) {
        return None;
    }
    let (marks, inside) = text.split_at(count);
    if inside.starts_with(char::is_whitespace) {
        return None;
    }
    inside.match_indices(marks).find_map(|(at, _)| {
        let (inside, left) = (&inside[..at], &inside[at + count..]);
        let closes = !inside.is_empty()
            && !inside.ends_with(|c: char| c.is_whitespace() || c == mark)
            && !left.starts_with(|c: char| c.is_alphanumeric() || c == mark);
        closes.then_some((inside, left))
    })
}

const TAGS: &[&str] = &[
    "a", "b", "br", "code", "details", "div", "em", "hr", "i", "img", "kbd", "li", "ol", "p", "pre", "small", "span",
    "strong", "sub", "summary", "sup", "u", "ul",
];

/// Tags that stand alone, and part the words beside them.
const ALONE: &[&str] = &["br", "hr", "img"];

fn is_break(text: &str) -> bool {
    ALONE.iter().any(|name| text[1..].to_ascii_lowercase().starts_with(name))
}

/// What follows a tag of HTML. `<b and c>` is none, and neither is what stands right after a name, as in `Vec<a>`, unless
/// it is closed again.
fn tag(text: &str, before: Option<char>) -> Option<&str> {
    let (inside, left) = text.strip_prefix('<')?.split_once('>')?;
    if before.is_some_and(char::is_alphanumeric)
        && !is_break(text)
        && !inside.starts_with('/')
        && !left.contains(&format!("</{}>", inside.split(' ').next().unwrap_or_default()))
    {
        return None;
    }
    let inside = inside.strip_prefix('/').unwrap_or(inside).trim_end_matches('/').trim_end();
    let (name, more) = inside.split_once(' ').unwrap_or((inside, ""));
    let known = TAGS.contains(&name.to_ascii_lowercase().as_str());
    (known && more.split_whitespace().all(|one| one.contains("=\"") || one.ends_with('"'))).then_some(left)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Vec<String> {
        let mut sentences = Sentences::default();
        let mut out = sentences.write(text);
        out.extend(sentences.end());
        out
    }

    const ANSWER: &str = "I found it. The **timeout** in `crates/voice/src/lib.rs` was too short, e.g. for a slow disk.\n\
        Here is the change:\n\n```rust\nlet timeout = 30;\n// All good. Really.\n```\n\n\
        | Test | Time |\n|---|---|\n| one | 3 s |\n\nAll *tests* pass now. Shall I open a [pull request](https://example.com/a.b)?\n";

    #[test]
    fn code_and_tables_are_not_read() {
        assert_eq!(
            all(ANSWER),
            [
                "I found it.",
                "The timeout in crates/voice/src/lib.rs was too short, e.g. for a slow disk.",
                "Here is the change:",
                "All tests pass now.",
                "Shall I open a pull request?"
            ]
        );
    }

    #[test]
    fn it_makes_no_difference_in_what_pieces_the_answer_comes() {
        for size in 1..60 {
            let mut sentences = Sentences::default();
            let letters: Vec<char> = ANSWER.chars().collect();
            let mut out: Vec<String> =
                letters.chunks(size).flat_map(|piece| sentences.write(&piece.iter().collect::<String>())).collect();
            out.extend(sentences.end());
            assert_eq!(out, all(ANSWER), "in pieces of {size}");
        }
    }

    #[test]
    fn a_sentence_is_there_before_the_answer_is_finished() {
        let mut sentences = Sentences::default();
        assert_eq!(sentences.write("The tests pass. I'll op"), ["The tests pass."]);
        assert_eq!(sentences.write("en a pull request"), [""; 0]);
        assert_eq!(sentences.end(), ["I'll open a pull request"]);
    }

    #[test]
    fn a_short_list_is_read_and_a_long_one_is_not() {
        assert_eq!(
            all("Two things:\n- the *test*\n- the docs\n\nDone."),
            ["Two things:", "the test", "the docs", "Done."]
        );
        assert_eq!(all("Files:\n1. a\n2. b\n3. c\n4. d\n5. e\n6. f\n\nDone."), ["Files:", "Done."]);
    }

    #[test]
    fn numbers_and_short_words_do_not_end_a_sentence() {
        assert_eq!(
            all("Version 1.2.3 is out, np. dla Linuksa. 3.5 s is fine."),
            ["Version 1.2.3 is out, np. dla Linuksa.", "3.5 s is fine."]
        );
    }

    #[test]
    fn an_answer_that_is_only_code_is_known_as_such() {
        let mut sentences = Sentences::default();
        assert!(sentences.write("```\nls\n```\n").is_empty() && sentences.end().is_empty());
        assert!(sentences.only_on_screen());
    }
}
