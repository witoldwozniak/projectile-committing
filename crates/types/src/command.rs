//! Finds a command inside a line for a shell. It knows just enough of the shell's language to never take words for a
//! command that aren't one, and finds nothing when in doubt.

/// Whether each of `parts` is one of the commands in `line`, from its beginning to its end. The line is read once, however
/// many parts there are.
pub fn has_all<'a>(line: &str, parts: impl IntoIterator<Item = &'a str>) -> bool {
    let line = even(line);
    let line = line.trim();
    let begins = begins(line);
    let ends = |rest: &str| {
        let rest = rest.trim_start_matches(' ');
        rest.is_empty() || rest.starts_with([';', '&', '|', ')', '`', '\n'])
    };
    parts.into_iter().all(|part| {
        let part = even(part);
        let part = part.trim();
        let found = || begins.iter().any(|at| line[*at..].strip_prefix(part).is_some_and(ends));
        !part.is_empty() && (line == part || found())
    })
}

/// `text` with one space for each gap. A line that goes on behind a backslash is one line.
fn even(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace("\\\n", " ");
    let mut even = String::with_capacity(text.len());
    for letter in text.chars() {
        let gap = if letter == '\n' { '\n' } else { ' ' };
        if !letter.is_whitespace() {
            even.push(letter);
        } else if even.ends_with([' ', '\n']) {
            if gap == '\n' {
                even.pop();
                even.push('\n');
            }
        } else {
            even.push(gap);
        }
    }
    even
}

/// What the text at some place stands in.
#[derive(Clone, Copy, PartialEq)]
enum Inside {
    /// `(…)`, a group of commands.
    Group,
    /// `$(…)`, `<(…)` or `>(…)`, whose result is a word of the command around it.
    Result,
    /// `(…)` with something else in it, such as a list.
    Other,
    Ticks,
    Quotes,
}

/// Words after which another command begins.
const LEADS: [&str; 9] = ["if", "then", "elif", "else", "while", "until", "do", "!", "{"];

/// Where a command can begin in `line`.
fn begins(line: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut inside: Vec<Inside> = Vec::new();
    // Whether the next word is the first of a command, and where the word at hand began.
    let mut first = true;
    let mut word: Option<usize> = None;
    let mut letters = line.char_indices().peekable();
    while let Some((at, letter)) = letters.next() {
        let quoted = inside.last() == Some(&Inside::Quotes);
        let next = letters.peek().map(|(_, next)| *next);
        let before = line[..at].chars().next_back();
        if word.is_none() && first && !quoted && !" \n;&|()#".contains(letter) {
            found.push(at);
        }
        if word.is_none() && !quoted && !" \n;&|()".contains(letter) {
            word = Some(at);
        }
        match letter {
            '\\' => _ = letters.next(),
            '"' if quoted => _ = inside.pop(),
            '"' => inside.push(Inside::Quotes),
            '\'' if !quoted => while letters.next().is_some_and(|(_, letter)| letter != '\'') {},
            '`' if inside.contains(&Inside::Ticks) => {
                while inside.pop().is_some_and(|ended| ended != Inside::Ticks) {}
                (first, word) = (false, Some(at));
            }
            '`' => {
                inside.push(Inside::Ticks);
                (first, word) = (true, None);
            }
            '(' if before == Some('$') || (!quoted && matches!(before, Some('<' | '>'))) => {
                inside.push(Inside::Result);
                (first, word) = (true, None);
            }
            _ if quoted => {}
            // The text for a program follows on the next lines, and nothing in it is a command.
            '<' if next == Some('<') && before != Some('<') && !line[at..].starts_with("<<<") => {
                let end = line[at..].find('\n').map_or(line.len(), |end| at + end);
                let mut more = begins(&line[..end].replace("<<", "< "));
                more.retain(|begin| *begin > at);
                found.extend(more);
                return found;
            }
            '#' if word == Some(at) => {
                while letters.next_if(|(_, letter)| *letter != '\n').is_some() {}
                word = None;
            }
            '(' if word.is_none() && first => inside.push(Inside::Group),
            '(' => {
                inside.push(Inside::Other);
                (first, word) = (false, None);
            }
            ')' => {
                // One that nothing opened ends the pattern of a `case`.
                let ended = inside.pop();
                (first, word) = (ended.is_none(), if ended == Some(Inside::Result) { Some(at) } else { None });
            }
            _ if inside.last() == Some(&Inside::Other) => {}
            '&' if matches!(before, Some('<' | '>')) || next == Some('>') => {}
            '|' if before == Some('>') => {}
            ';' | '&' | '|' | '\n' => (first, word) = (true, None),
            ' ' => {
                if let Some(begin) = word.take() {
                    first &= leads(&line[begin..at]);
                }
            }
            _ => {}
        }
    }
    found
}

/// Whether a command follows on `word`, the first of one: `NAME=value` or a word of the shell itself.
fn leads(word: &str) -> bool {
    let is_name = |name: &str| {
        !name.is_empty()
            && !name.starts_with(|letter: char| letter.is_ascii_digit())
            && name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
    };
    LEADS.contains(&word) || word.split_once('=').is_some_and(|(name, _)| is_name(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(line: &str, part: &str) -> bool {
        has_all(line, [part])
    }

    #[test]
    fn each_of_several_has_to_be_a_command() {
        let line = "cd docs && rm a | sort; echo 'rm b'";
        assert!(has_all(line, ["rm a", "sort", "echo 'rm b'"]));
        assert!(has_all(line, []));
        for wrong in [["rm b", "rm a"], ["rm a", "rm b"], ["rm a", ""]] {
            assert!(!has_all(line, wrong), "{wrong:?}");
        }
    }

    #[test]
    fn a_command_is_found_where_one_can_begin() {
        for (line, part) in [
            ("rm -rf docs", "rm -rf docs"),
            ("cd docs && rm -rf *", "rm -rf *"),
            ("a; rm x", "rm x"),
            ("a|rm x", "rm x"),
            ("a\nrm x\nb", "rm x"),
            ("(cd a; rm x)", "rm x"),
            ("echo $(rm x)", "rm x"),
            ("echo $(rm x)", "echo $(rm x)"),
            ("echo \"it is $(rm x)\"", "rm x"),
            ("echo `rm x` b", "rm x"),
            ("A=1 B='2 3' rm x", "rm x"),
            ("if true; then rm x; fi", "rm x"),
            ("{ rm x; }", "rm x"),
            ("diff <(rm x) b", "rm x"),
            ("rm  -rf \\\n   docs", "rm -rf docs"),
            ("rm -rf docs", "rm -rf \\\n docs"),
            ("rm x > out 2>&1 && b", "rm x > out 2>&1"),
            ("case a in a) rm x;; esac", "rm x"),
            ("cat <<END | rm x\ntext\nEND", "rm x"),
            ("cat <<END\nrm x\nEND", "cat <<END\nrm x\nEND"),
            ("rm 'a;b' && c", "rm 'a;b'"),
        ] {
            assert!(has(line, part), "{part:?} in {line:?}");
        }
    }

    #[test]
    fn words_that_do_not_run_are_no_command() {
        for (line, part) in [
            ("echo rm -rf docs", "rm -rf docs"),
            ("echo \"; rm -rf docs\"", "rm -rf docs"),
            ("echo '; rm -rf docs'", "rm -rf docs"),
            ("echo '$(rm x)'", "rm x"),
            ("echo \\; rm x", "rm x"),
            ("echo \"\\\"; rm x\"", "rm x"),
            ("echo {rm x}", "rm x"),
            ("echo $(a) rm x", "rm x"),
            ("echo `a` rm x", "rm x"),
            ("a # ; rm x", "rm x"),
            ("cat <<END\nrm x\nEND", "rm x"),
            ("list=(rm x)", "rm x"),
            ("list=(a; rm x)", "rm x"),
            ("rm xyz", "rm x"),
            ("rm x y", "rm x"),
            ("rm x > out", "rm x"),
            ("ls", "rm x"),
            ("ls", ""),
        ] {
            assert!(!has(line, part), "{part:?} in {line:?}");
        }
    }

    /// Whatever stands around it: no word of an `echo` in quotes is ever found.
    #[test]
    fn odd_lines_do_not_stop_it() {
        const PIECES: [&str; 14] = ["$(", ")", "`", "\"", "'", "\\", "<<", "(", "{", ";", "\n", " ", "ż", "#"];
        for case in 0..PIECES.len().pow(4) {
            let line: String = (0..4).map(|at| PIECES[case / PIECES.len().pow(at) % PIECES.len()]).collect();
            has(&line, "rm x");
            assert!(has(&line, &line) || even(&line).trim().is_empty(), "{line:?}");
            assert!(!has(&format!("echo 'rm x' {line}"), "rm x"), "{line:?}");
        }
    }
}
