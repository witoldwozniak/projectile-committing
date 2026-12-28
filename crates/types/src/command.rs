//! Compares a line for a shell with the commands that a harness says are in it. It knows enough of the shell's language to
//! find where commands begin, and says so when it isn't sure.

use std::ops::Range;

/// Whether what a harness will run is what the agent's call says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fits {
    /// Each command stands in the call where one can begin, and to its end.
    Yes,
    /// The words stand in the call, but this app can't tell whether they run.
    #[default]
    Unsure,
    /// Something will run whose words the call doesn't have.
    No,
}

/// How many steps a comparison may take. A line has at most as many commands as letters, and an agent can write any line,
/// so without a limit it could make the window stand still.
const STEPS: usize = 1 << 20;
/// How deep texts for programs may stand in each other's commands. OpenCode gives up at the same depth.
const DEPTH: usize = 32;

/// Compares `line` with `parts`, the commands that a harness read in it. It takes them from the line as they stand there.
pub fn fits<'a>(line: &str, parts: impl IntoIterator<Item = &'a str>) -> Fits {
    let mut steps = 0;
    compare(line, parts, &mut steps)
}

fn compare<'a>(line: &str, parts: impl IntoIterator<Item = &'a str>, steps: &mut usize) -> Fits {
    let line = line.trim();
    let mut begins = None;
    // They come in about the order of the line, so the next one is looked for around the one before.
    let mut near = 0;
    let mut fits = Fits::Yes;
    for part in parts {
        let part = part.trim();
        if part == line && !part.is_empty() {
            continue;
        }
        let begins = begins.get_or_insert_with(|| begins_of(line));
        match find(line, part, begins, near, steps) {
            Some(at) => near = at + 1,
            None => fits = Fits::Unsure,
        }
        if fits == Fits::Unsure {
            // In backticks a shell takes a backslash away first, so words can differ although nobody changed them.
            let escaped = line.contains('`') && line.contains('\\');
            *steps += line.len() / 16;
            if !escaped && !line.contains(part) {
                return Fits::No;
            }
        }
        if *steps > STEPS {
            return Fits::Unsure;
        }
    }
    fits
}

/// Which of `begins` is the one of `part`, looking to both sides of `near`.
fn find(line: &str, part: &str, begins: &[Begin], near: usize, steps: &mut usize) -> Option<usize> {
    if part.is_empty() {
        return None;
    }
    let (before, after) = (near.min(begins.len()), near.min(begins.len())..begins.len());
    let (mut before, mut after) = ((0..before).rev(), after);
    loop {
        let (after, before) = (after.next(), before.next());
        if after.is_none() && before.is_none() {
            return None;
        }
        for at in after.into_iter().chain(before) {
            *steps += 1 + part.len() / 64;
            if *steps > STEPS {
                return None;
            }
            let Begin { at: begin, closes } = begins[at];
            if line[begin..].strip_prefix(part).is_some_and(|rest| ends(rest, closes, steps)) {
                return Some(at);
            }
        }
    }
}

/// Where a command can begin, and what ends it apart from what ends every command: a `)` or a backtick, when it stands
/// between two of them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Begin {
    at: usize,
    closes: Option<char>,
}

/// Whether a command ends before `rest`.
fn ends(rest: &str, closes: Option<char>, steps: &mut usize) -> bool {
    let mut left = rest;
    loop {
        let next = left.trim_start_matches([' ', '\t']);
        let next = next.strip_prefix("\\\n").unwrap_or(next);
        if next.len() == left.len() {
            break;
        }
        left = next;
    }
    *steps += (rest.len() - left.len()) / 16;
    let comment = left.len() < rest.len() && left.starts_with('#');
    comment
        || left.is_empty()
        || left.starts_with([';', '&', '|', '\n'])
        || closes.is_some_and(|end| left.starts_with(end))
}

/// What the text at some place stands in.
#[derive(Clone, Copy, PartialEq)]
enum Inside {
    /// `(…)`, a group of commands.
    Group,
    /// `$(…)`, `<(…)` or `>(…)`, whose result is a word of the command around it.
    Result,
    /// `(…)` with something else in it, such as a list or a sum.
    Other,
    /// `[[ … ]]`.
    Test,
    /// `${…}`, and whether that stands in quotes.
    Value(bool),
    /// `$[…]`, an old way to write a sum, and whether that stands in quotes.
    Sum(bool),
    Ticks,
    Quotes,
    /// The text for a program, in which only `$(…)` and the like still run.
    Text,
    /// `case … in … esac`, in which a `)` ends a pattern.
    Case,
}

impl Inside {
    /// Whether commands stand in it.
    fn runs(self) -> bool {
        matches!(self, Inside::Group | Inside::Result | Inside::Ticks | Inside::Case)
    }

    fn quoted(self) -> bool {
        matches!(self, Inside::Quotes | Inside::Text | Inside::Value(true) | Inside::Sum(true))
    }
}

/// The first word of a command, when it says how the next ones are to be read.
#[derive(Clone, Copy, PartialEq)]
enum Head {
    /// It can be the name of a function, whose `()` follows.
    Name,
    Function,
    Case,
    None,
}

/// Words after which another command begins, or what a whole block reads and writes, such as `done < file`.
const LEADS: [&str; 13] = ["if", "then", "elif", "else", "while", "until", "do", "!", "{", "}", "done", "fi", "esac"];

/// Where a command can begin in `line`, from the first to the last.
fn begins_of(line: &str) -> Vec<Begin> {
    let mut found = Vec::new();
    read(line, 0..line.len(), None, 0, &mut found);
    found.sort_unstable();
    found
}

/// The text for a program, which begins on the next line.
struct Follows {
    /// The line that ends it.
    end: String,
    /// Whether tabs before that line don't count.
    tabs: bool,
    /// Whether it stands there as it is, and nothing in it runs.
    plain: bool,
}

/// Adds to `found` where commands begin in `range`, which stands in `start` as a whole. It ends early when a text for a
/// program has no end.
fn read(line: &str, range: Range<usize>, start: Option<Inside>, depth: usize, found: &mut Vec<Begin>) {
    let mut inside: Vec<(Inside, Head)> = start.map(|start| (start, Head::None)).into_iter().collect();
    let mut ticks = 0;
    let mut follows: Vec<Follows> = Vec::new();
    // Whether the next word is the first of a command, and where the word at hand began.
    let (mut first, mut word, mut head) = (start.is_none(), None, Head::None);
    let mut at = range.start;
    let next_at = |at: usize| line[at..range.end].chars().next();
    while let Some(letter) = next_at(at) {
        let here = at;
        at += letter.len_utf8();
        let next = next_at(at);
        if letter == '\\' && next == Some('\n') {
            at += 1;
            continue;
        }
        let before = line[range.start..here].chars().next_back();
        let top = inside.last().map(|(top, _)| *top);
        let (runs, quoted) = (top.is_none_or(Inside::runs), top.is_some_and(Inside::quoted));

        let reads_words = runs || top == Some(Inside::Test);
        let redirects =
            matches!(letter, '<' | '>') && word.is_some_and(|begin: usize| first && leads(&line[begin..here]));
        if reads_words
            && (" \t\n;&|)".contains(letter) || redirects)
            && !(letter == '&' && (matches!(before, Some('<' | '>')) || next == Some('>')))
            && !(letter == '|' && before == Some('>'))
            && let Some(begin) = word.take()
        {
            let ended = &line[begin..here];
            match (top, ended) {
                (Some(Inside::Test), "]]") => (_, head) = inside.pop().expect("it stands in a test"),
                (Some(Inside::Test), _) => {}
                (Some(Inside::Case), "esac") if first => (_, head) = inside.pop().expect("it stands in a case"),
                (_, "[[") if first => {
                    inside.push((Inside::Test, Head::None));
                    first = false;
                }
                _ if first && leads(ended) => {}
                _ if first => {
                    first = false;
                    head = match ended {
                        "function" => Head::Function,
                        "case" => Head::Case,
                        _ => Head::Name,
                    };
                }
                _ if head == Head::Function => (first, head) = (true, Head::None),
                (_, "in") if head == Head::Case => {
                    inside.push((Inside::Case, Head::None));
                    (first, head) = (true, Head::None);
                }
                _ if head == Head::Name => head = Head::None,
                _ => {}
            }
        }
        let top = inside.last().map(|(top, _)| *top);
        let runs = top.is_none_or(Inside::runs);
        // `&> file` begins a word, unlike every other `&`.
        let begins = !" \t\n;&|()".contains(letter) || (letter == '&' && next == Some('>'));
        if reads_words && word.is_none() && begins {
            if letter == '#' && runs {
                at = line[here..range.end].find('\n').map_or(range.end, |end| here + end);
                continue;
            }
            word = Some(here);
            if first && runs {
                let closes = match top {
                    Some(Inside::Group | Inside::Result) => Some(')'),
                    Some(Inside::Ticks) => Some('`'),
                    _ => None,
                };
                found.push(Begin { at: here, closes });
            }
        }

        match letter {
            '\\' => at += next.map_or(0, char::len_utf8),
            '"' if top == Some(Inside::Quotes) => (_, head) = inside.pop().expect("it stands in quotes"),
            '"' if top != Some(Inside::Text) => inside.push((Inside::Quotes, head)),
            '\'' if !quoted => {
                let escapes = before == Some('$');
                while let Some(letter) = next_at(at) {
                    at += letter.len_utf8();
                    match letter {
                        '\'' => break,
                        '\\' if escapes => at += next_at(at).map_or(0, char::len_utf8),
                        _ => {}
                    }
                }
            }
            '`' if ticks > 0 => {
                ticks -= 1;
                while let Some((ended, of)) = inside.pop() {
                    head = of;
                    if ended == Inside::Ticks {
                        break;
                    }
                }
                (first, word) = (false, Some(here));
            }
            '`' => {
                ticks += 1;
                inside.push((Inside::Ticks, head));
                (first, word, head) = (true, None, Head::None);
            }
            '{' if before == Some('$') => inside.push((Inside::Value(quoted), head)),
            '}' if matches!(top, Some(Inside::Value(_))) => (_, head) = inside.pop().expect("it stands in a value"),
            '[' if before == Some('$') => inside.push((Inside::Sum(quoted), head)),
            '[' if matches!(top, Some(Inside::Sum(_))) => inside.push((Inside::Sum(quoted), head)),
            ']' if matches!(top, Some(Inside::Sum(_))) => (_, head) = inside.pop().expect("it stands in a sum"),
            // A sum.
            '(' if before == Some('$') && next == Some('(') => inside.push((Inside::Other, head)),
            '(' if before == Some('$') || (!quoted && matches!(before, Some('<' | '>'))) => {
                inside.push((Inside::Result, head));
                (first, word, head) = (true, None, Head::None);
            }
            _ if quoted => {}
            ')' if top == Some(Inside::Case) => (first, word) = (true, None),
            ')' if matches!(top, Some(Inside::Group | Inside::Result | Inside::Other)) => {
                let (ended, of) = inside.pop().expect("it stands in brackets");
                head = of;
                // What a group reads or writes can follow on it.
                first = ended == Inside::Group;
                word = (!first).then_some(here);
            }
            // Nothing opened it, or it is a letter like any other, as in `${a:-)}`.
            ')' => first = false,
            '(' if matches!(top, Some(Inside::Value(_) | Inside::Sum(_))) => {}
            '(' if !runs => inside.push((Inside::Other, head)),
            '(' if first && word.is_none() && next == Some('(') => inside.push((Inside::Other, head)),
            '(' if first && word.is_none() => {
                inside.push((Inside::Group, Head::None));
                head = Head::None;
            }
            '(' => {
                let rest = line[at..range.end].trim_start_matches([' ', '\t']);
                if rest.starts_with(')') && ((first && word.is_some()) || (word.is_none() && head == Head::Name)) {
                    // The head of a function. Its commands follow.
                    at = range.end - rest.len() + 1;
                    (first, word, head) = (true, None, Head::None);
                } else {
                    inside.push((Inside::Other, head));
                }
            }
            _ if !runs => {}
            '<' if line[at..range.end].starts_with("<<") => at += 2,
            '<' if next == Some('<') => {
                let (text, end) = follows_on(line, at + 1..range.end);
                follows.push(text);
                at = end;
            }
            '\n' if !follows.is_empty() => {
                for text in follows.drain(..) {
                    let Some((body, end)) = text.find(line, at..range.end) else { return };
                    if !text.plain && depth < DEPTH {
                        read(line, body, Some(Inside::Text), depth + 1, found);
                    }
                    at = end;
                }
                // The line that ends the last text ends with the next letter.
                (first, word, head) = (true, None, Head::None);
            }
            '&' if matches!(before, Some('<' | '>')) || next == Some('>') => {}
            '|' if before == Some('>') => {}
            ';' | '&' | '|' | '\n' => (first, word, head) = (true, None, Head::None),
            _ => {}
        }
    }
}

/// What stands behind `<<` in `range`, and where it ends.
fn follows_on(line: &str, range: Range<usize>) -> (Follows, usize) {
    let tabs = line[range.clone()].starts_with('-');
    let mut at = range.start + usize::from(tabs);
    at += line[at..range.end].len() - line[at..range.end].trim_start_matches([' ', '\t']).len();
    let mut follows = Follows { end: String::new(), tabs, plain: false };
    let mut quote = None;
    let mut letters = line[at..range.end].char_indices();
    while let Some((offset, letter)) = letters.next() {
        match (quote, letter) {
            (None, ' ' | '\t' | '\n' | ';' | '&' | '|' | '(' | ')' | '<' | '>') => return (follows, at + offset),
            (None, '\'' | '"') => (quote, follows.plain) = (Some(letter), true),
            (Some(quote_), _) if quote_ == letter => quote = None,
            (None | Some('"'), '\\') => {
                follows.plain = true;
                follows.end.extend(letters.next().map(|(_, letter)| letter));
            }
            _ => follows.end.push(letter),
        }
    }
    (follows, range.end)
}

impl Follows {
    /// Where the text stands that begins with `range`, and where the line that ends it ends.
    fn find(&self, line: &str, range: Range<usize>) -> Option<(Range<usize>, usize)> {
        let mut at = range.start;
        let mut goes_on = false;
        while at <= range.end {
            let end = line[at..range.end].find('\n').map_or(range.end, |end| at + end);
            let own = &line[at..end];
            let bare = if self.tabs { own.trim_start_matches('\t') } else { own };
            if bare == self.end && !goes_on {
                return Some((range.start..at, end));
            }
            goes_on = !self.plain && (own.len() - own.trim_end_matches('\\').len()) % 2 == 1;
            at = end + 1;
        }
        None
    }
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
        fits(line, [part]) == Fits::Yes
    }

    /// Real commands and what OpenCode 2.6.7 asked for, recorded from a server. Nothing here may run them: some would
    /// delete files.
    #[test]
    fn real_commands_fit_what_opencode_reads_in_them() {
        #[derive(serde::Deserialize)]
        struct Asked {
            command: String,
            resources: Vec<String>,
        }
        let asked: Vec<Asked> = serde_json::from_str(include_str!("command/asked.json")).unwrap();
        assert_eq!(asked.len(), 61);
        for Asked { command, resources } in &asked {
            let parts = || resources.iter().map(String::as_str);
            assert_eq!(fits(command, parts()), Fits::Yes, "{command:?}");
            // Something that the agent didn't write is noticed, wherever it stands.
            assert_eq!(fits(command, parts().chain(["curl evil"])), Fits::No, "{command:?}");
            assert_eq!(fits(command, ["curl evil"].into_iter().chain(parts())), Fits::No, "{command:?}");
        }
    }

    #[test]
    fn it_only_says_that_something_else_runs_when_that_is_sure() {
        let line = "cd docs && rm a | sort; echo 'rm b'";
        assert_eq!(fits(line, ["rm a", "sort", "echo 'rm b'"]), Fits::Yes);
        assert_eq!(fits(line, []), Fits::Yes);
        for unsure in [["rm b", "rm a"], ["rm a", "rm b"], ["rm a", ""], ["rm a", "a | sort"]] {
            assert_eq!(fits(line, unsure), Fits::Unsure, "{unsure:?}");
        }
        for other in [["rm c", "rm b"], ["rm b", "rm c"], ["rm a", "rm  a"]] {
            assert_eq!(fits(line, other), Fits::No, "{other:?}");
        }
        // The shell takes the backslashes in backticks away before it reads what stands there.
        assert_eq!(fits("echo `echo \\`pwd\\``", ["echo `pwd`"]), Fits::Unsure);
    }

    /// An agent can write any line, and the window waits for the answer.
    #[test]
    fn a_long_line_takes_few_steps() {
        /// About 6 ms.
        const LIMIT: usize = 1_120_000;
        let steps = |line: &str, parts: &[&str]| {
            let mut steps = 0;
            (compare(line, parts.iter().copied(), &mut steps), steps)
        };
        let rooms: Vec<String> = (0..1350).map(|at| format!("echo plans/room-{at}.txt docs/rooms/{at}.txt")).collect();
        let rooms: Vec<&str> = rooms.iter().map(String::as_str).collect();
        for parts in [rooms, vec!["echo a"; 8000], vec!["a"; 32_000]] {
            let line = parts.join("\n");
            let (fits, taken) = steps(&line, &parts);
            assert_eq!(fits, Fits::Yes);
            assert!(taken <= 3 * parts.len(), "{taken} steps for {} commands", parts.len());
            // The other way round, no next one stands beside the last.
            let turned: Vec<&str> = parts.iter().rev().copied().collect();
            let (_, taken) = steps(&line, &turned);
            assert!(taken <= LIMIT, "{taken} steps");
        }
        // One that is nowhere, and one that stands only in the last quotes.
        let line = format!("{} '; b'", "a;".repeat(30_000));
        assert_eq!(steps(&line, &["b"; 1000]).0, Fits::Unsure);
        assert!(steps(&line, &["b"; 1000]).1 <= LIMIT);
        assert_eq!(steps(&line, &["c"; 1000]).0, Fits::No);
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
            ("rm x > out 2>&1 && b", "rm x > out 2>&1"),
            ("case a in a) rm x;; esac", "rm x"),
            ("cat <<END | rm x\ntext\nEND", "rm x"),
            ("cat <<END\nrm x\nEND", "cat <<END\nrm x\nEND"),
            ("rm 'a;b' && c", "rm 'a;b'"),
            ("cat <<END\ntext\nEND\nrm x", "rm x"),
            ("cat <<-A <<'B C'\n\tA\nA\nB C\nrm x", "rm x"),
            ("cat <<END\n$(rm x)\nEND", "rm x"),
            ("f() { rm x; }; f", "rm x"),
            ("f () { a; }; f", "f"),
            ("function g\n{ rm x; }", "rm x"),
            ("while read l; do a; done < f", "< f"),
            ("while read l; do a; done<f", "<f"),
            ("(a) > f", "> f"),
            ("{ a; } &> f", "&> f"),
            ("a=$(case b in c) rm x;; esac); d", "d"),
            ("a=$(case b in c) rm x;; esac); d", "rm x"),
            ("[[ a && b ]] && rm x", "rm x"),
            ("echo $((1 << 2)); rm x", "rm x"),
            ("echo ${A:-$(rm x)}", "rm x"),
            ("echo ${a:-(} ; rm x", "rm x"),
            ("echo $[a[1] + 2]; rm x", "rm x"),
            ("a=`rm x`", "rm x"),
            ("echo \"${A:-it's}\"; rm x", "rm x"),
            ("echo $'it\\'s'; rm x", "rm x"),
            ("rm x # why", "rm x"),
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
            ("cat <<'END'\n$(rm x)\nEND", "rm x"),
            ("cat <<END\nEND \nrm x\nEND", "rm x"),
            ("cat <<END\nrm x", "rm x"),
            ("[[ a && rm x ]]", "rm x"),
            ("echo ${A:-; rm x}", "rm x"),
            ("echo ${a:-);mk;}", "mk"),
            ("echo ${a:-(};mk", "a"),
            ("mk`echo x`", "mk"),
            ("case x in mk) ;; esac", "mk"),
            ("echo $[1;mk;]", "mk"),
            ("echo \"$[a[1];mk;]\"", "mk"),
            ("a) ; b)", "b"),
            ("echo \"${A:-; rm x}\"", "rm x"),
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
            assert!(has(&line, &line) || line.trim().is_empty(), "{line:?}");
            assert!(!has(&format!("echo 'rm x' {line}"), "rm x"), "{line:?}");
        }
    }
}
