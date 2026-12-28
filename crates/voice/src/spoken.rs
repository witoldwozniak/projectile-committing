//! What of an answer is said. The agent writes Markdown, a few letters at a time, and this makes sentences of it as soon
//! as each is complete. Code, tables and long lists stay on the screen.

use std::mem::take;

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
            self.list.push(entry.to_owned());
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

fn entry(line: &str) -> Option<&str> {
    let rest = match line.chars().next()? {
        '-' | '*' | '+' | '•' => &line[line.chars().next()?.len_utf8()..],
        c if c.is_ascii_digit() => line.trim_start_matches(|c: char| c.is_ascii_digit()).strip_prefix(['.', ')'])?,
        _ => return None,
    };
    let text = rest.strip_prefix(' ')?.trim_start();
    Some(text.strip_prefix("[ ] ").or(text.strip_prefix("[x] ")).unwrap_or(text))
}

/// Where the first sentence ends, when more than white space tells that it does.
fn end_of_sentence(text: &str) -> Option<usize> {
    let (mut code, mut brackets) = (false, 0_i32);
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '`' => code = !code,
            '(' | '[' => brackets += 1,
            ')' | ']' => brackets -= 1,
            '.' | '!' | '?' | '…' | ':' | ';' if !code && brackets <= 0 => {
                let mut end = at + c.len_utf8();
                while let Some((next, closing)) = chars.peek().copied()
                    && matches!(closing, '.' | '!' | '?' | '"' | '”' | '\'' | '’' | '*' | '_' | ')')
                {
                    end = next + closing.len_utf8();
                    chars.next();
                }
                let followed = chars.peek().is_some_and(|(_, next)| next.is_whitespace());
                if followed && !(c == '.' && end == at + 1 && goes_on(&text[..at])) {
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

/// Text without its Markdown, the way one would read it to someone.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        if c == '`' {
            if let Some((code, left)) = after.split_once('`') {
                out.push_str(&code_in_words(code));
                rest = left;
                continue;
            }
        } else if c == '!'
            && after.starts_with('[')
            && let Some((_, _, left)) = link(after)
        {
            rest = left;
            continue;
        } else if c == '['
            && let Some((label, _, left)) = link(rest)
        {
            out.push_str(&plain(label));
            rest = left;
            continue;
        } else if c == '<' && after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            if let Some((_, left)) = after.split_once('>') {
                rest = left;
                continue;
            }
        } else if (rest.starts_with("https://") || rest.starts_with("http://")) && !out.ends_with(char::is_alphanumeric)
        {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let address = rest[..end].trim_end_matches(['.', ',', ')', ';', ':', '!', '?']);
            let host = address.split("//").nth(1).unwrap_or_default().split('/').next().unwrap_or_default();
            out.push_str(host.trim_start_matches("www."));
            rest = &rest[address.len()..];
            continue;
        }
        let inside_word = out.ends_with(char::is_alphanumeric) && after.starts_with(char::is_alphanumeric);
        match c {
            '*' | '`' | '~' | '|' => {}
            '_' if inside_word => out.push(' '),
            '_' => {}
            // Pictures and marks have no sound.
            c if is_picture(c) => {}
            c => out.push(c),
        }
        rest = after;
    }
    let words: Vec<String> = out.split_whitespace().map(path_in_words).collect();
    words.join(" ")
}

/// `[label](address)`, and what follows.
fn link(text: &str) -> Option<(&str, &str, &str)> {
    let (label, rest) = text.strip_prefix('[')?.split_once("](")?;
    let (address, rest) = rest.split_once(')')?;
    Some((label, address, rest))
}

/// `Store::used_up()` becomes "Store used up".
fn code_in_words(code: &str) -> String {
    path_in_words(code).replace("::", " ").replace("()", "").replace(['_', '{', '}', '<', '>', '"', '$'], " ")
}

/// Of a path only its last part is said.
fn path_in_words(word: &str) -> String {
    let parts: Vec<&str> = word.trim_end_matches('/').split('/').collect();
    let is_path = parts.len() > 2 || (parts.len() == 2 && (parts[0].is_empty() || parts[1].contains('.')));
    if !is_path || word.contains(' ') {
        return word.to_owned();
    }
    parts.last().copied().unwrap_or(word).to_owned()
}

fn is_picture(c: char) -> bool {
    matches!(u32::from(c), 0x2190..=0x21FF | 0x2300..=0x23FF | 0x2500..=0x27BF | 0x2B00..=0x2BFF | 0xFE00..=0xFE0F | 0x200D | 0x1F000..=0x1FAFF)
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
                "The timeout in lib.rs was too short, e.g. for a slow disk.",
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
        assert_eq!(
            all("Look 🎉 at https://www.example.com/a/b?c=d, and `Store::used_up()`."),
            ["Look at example.com, and Store used up."]
        );
    }
}
