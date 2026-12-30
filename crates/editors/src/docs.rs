//! Docs: Markdown, written in Rune's own text area. The text of the file is what the user edits, so nothing in it can get
//! lost, and what the marks mean shows while writing. Reading shows it without the marks.

use look::{Look, size, space, text};
use rune::{El, Icon, Key, KeyEvent, LineFill, ScrollSpec, Span, TextEdit, TextStyle, Tx, col, el, row};
use rune_kit::{Markdown, TextArea, TextAreaMetrics};

use crate::{Editor, EditorsHost, File, Focus, Stands, merge};

/// How wide the text gets at most, so that lines stay easy to read.
const WIDTH: f32 = 760.0;
const WRITING: TextStyle = TextStyle::new(16.0, 400.0).lh(WRITING_LINE);
const WRITING_LINE: f32 = 26.0;
/// The sizes of the first three levels of headings. The others are as big as the text.
const HEADINGS: [f32; 3] = [24.0, 20.0, 17.0];

const NO_PICTURE: &str = "A picture can't be pasted into a document yet. Save it in the project's folder and write \
                          ![what it shows](picture.png) here.";

pub struct Docs;

impl Editor for Docs {
    fn name(&self) -> &'static str {
        "document"
    }
    fn kind(&self) -> look::Kind {
        look::Kind::Document
    }
    fn endings(&self) -> &'static [&'static str] {
        &[".md", ".markdown"]
    }
    fn blank(&self) -> String {
        "# Untitled\n\n".to_owned()
    }
    fn about(&self) -> &'static str {
        "Markdown."
    }
    fn check(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn merge(&self, base: &str, mine: &str, theirs: &str) -> Result<String, String> {
        merge::lines(base, mine, theirs)
    }
}

/// A document as it is written.
#[derive(Default)]
pub(crate) struct Doc {
    pub edit: TextEdit,
    /// The [`File::turn`] that `edit` has. `None` before the first.
    turn: Option<u64>,
    /// Every line of the file ends as on Windows. The text area gets plain ends, and the file keeps its own.
    windows: bool,
    reads: bool,
    /// The lines that an agent named, counted from 1. They are marked until the user writes.
    named: Option<(u32, u32)>,
    /// The text scrolls there with the next frame.
    goes: bool,
}

impl Doc {
    /// Takes over what changed in `file` by somebody else.
    pub fn follow(&mut self, file: &File) {
        // Until the file is open there is nothing to follow: its text would count as the user's first change.
        if self.turn == Some(file.turn()) || matches!(file.stands(), Stands::Reads | Stands::Shut(_)) {
            return;
        }
        let breaks = file.text().matches('\n').count();
        self.windows = breaks > 0 && file.text().matches("\r\n").count() == breaks;
        let text = if self.windows { file.text().replace("\r\n", "\n") } else { file.text().to_owned() };
        if self.turn.replace(file.turn()).is_none() {
            self.edit = TextEdit::new(text);
            self.edit.set_caret(0);
            return;
        }
        let place = |at: usize| moved(&self.edit.text, &text, at);
        let (anchor, focus) = (place(self.edit.anchor), place(self.edit.focus));
        // Undoing takes back their change by itself, and what the user did before it after that.
        self.edit.replace_text_recorded(text);
        self.edit.set_selection(anchor, focus);
    }

    /// Goes to these lines. A formatted text has none, so it is shown as it is written.
    pub fn go_to(&mut self, lines: (u32, u32)) {
        (self.named, self.goes, self.reads) = (Some(lines), true, false);
    }

    /// Where the named lines are in the text.
    fn marked(&self) -> Option<std::ops::Range<usize>> {
        let (first, last) = self.named?;
        let mut starts = self.edit.text.split_inclusive('\n').scan(0, |at, line| {
            let start = *at;
            *at += line.len();
            Some(start..start + line.trim_end_matches('\n').len())
        });
        let first = (first as usize).max(1);
        let start = starts.nth(first - 1)?;
        let end = starts.take((last as usize).saturating_sub(first)).last().unwrap_or_else(|| start.clone());
        Some(start.start..end.end)
    }

    /// The next key goes into the text: over the title of a fresh one, and otherwise where the caret was.
    pub fn focus(&mut self, fresh: bool, place: &(String, String), tx: &mut Tx) -> Focus {
        // Nothing can be written where it reads.
        if self.reads {
            return Focus::None;
        }
        if fresh {
            let title = lines(&self.edit.text, 0, 0);
            let mark = self.edit.text[title.clone()].bytes().take_while(|byte| b"# ".contains(byte)).count();
            self.edit.set_selection(mark, title.end);
        }
        tx.focus_when_shown(key("text", &place.0, &place.1), false);
        Focus::Has
    }

    /// Shows it as it reads.
    pub fn read(&mut self) {
        self.reads = true;
    }

    fn file(&self) -> String {
        if self.windows { self.edit.text.replace('\n', "\r\n") } else { self.edit.text.clone() }
    }
}

/// Where the place `at` of `old` is in `new`.
fn moved(old: &str, new: &str, at: usize) -> usize {
    let same = |(a, b): &(char, char)| a == b;
    let start: usize = old.chars().zip(new.chars()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
    if at <= start {
        return at;
    }
    let ends = old[start..].chars().rev().zip(new[start..].chars().rev());
    let end: usize = ends.take_while(same).map(|(c, _)| c.len_utf8()).sum();
    if at >= old.len() - end { new.len() - (old.len() - at) } else { new.floor_char_boundary(at.min(new.len() - end)) }
}

/// What a button above the text does with the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Heading,
    /// The same mark on both sides.
    Around(&'static str),
    Link,
    /// The mark at the start of each line.
    Lines(&'static str),
}

/// Every button: its key, what it does in words, and its picture.
const ACTS: [(&str, &str, Act, &Icon); 8] = [
    ("heading", "Heading", Act::Heading, &HEADING),
    ("bold", "Bold (Ctrl+B)", Act::Around("**"), &BOLD),
    ("italic", "Italic (Ctrl+I)", Act::Around("*"), &ITALIC),
    ("code", "Code (Ctrl+E)", Act::Around("`"), &CODE),
    ("link", "Link (Ctrl+K)", Act::Link, &LINK),
    ("list", "List", Act::Lines("- "), &LIST),
    ("tasks", "List of tasks", Act::Lines("- [ ] "), &TASKS),
    ("quote", "Quote", Act::Lines("> "), &QUOTE),
];

fn act(edit: &mut TextEdit, act: Act) {
    let (start, end) = edit.range();
    match act {
        Act::Around(mark) => around(edit, mark),
        Act::Link => {
            let words = edit.selected().to_owned();
            edit.insert(&format!("[{words}]()"));
            // Where the next thing to write goes: the words first, then the address.
            edit.set_caret(if words.is_empty() { start + 1 } else { end + 3 });
        }
        Act::Heading => {
            let line = lines(&edit.text, start, start);
            let level = edit.text[line.clone()].bytes().take_while(|b| *b == b'#').count();
            let words = edit.text[line.clone()].trim_start_matches('#').trim_start().to_owned();
            let mark = ["# ", "## ", "### ", ""][level.min(3)];
            replace(edit, line, &format!("{mark}{words}"));
        }
        Act::Lines(mark) => {
            let range = lines(&edit.text, start, end);
            let text = &edit.text[range.clone()];
            let takes_back = text.lines().all(|line| line.starts_with(mark));
            let changed = text.split('\n').map(|line| match line.strip_prefix(mark) {
                Some(rest) if takes_back => rest.to_owned(),
                _ => format!("{mark}{line}"),
            });
            let changed = changed.collect::<Vec<_>>().join("\n");
            replace(edit, range, &changed);
        }
    }
}

/// Puts `mark` on both sides of the selection or of the word at the caret, or takes it away there.
fn around(edit: &mut TextEdit, mark: &str) {
    let (mut start, mut end) = edit.range();
    if start == end {
        let word = |c: &char| c.is_alphanumeric();
        start -= edit.text[..start].chars().rev().take_while(word).map(char::len_utf8).sum::<usize>();
        end += edit.text[end..].chars().take_while(word).map(char::len_utf8).sum::<usize>();
    }
    let words = edit.text[start..end].to_owned();
    let (before, after) = (&edit.text[..start], &edit.text[end..]);
    // One star beside another belongs to a bold word, and three are both.
    let stars = before.len() - before.trim_end_matches('*').len();
    let marked = before.ends_with(mark) && after.starts_with(mark) && (mark != "*" || stars != 2);
    if marked {
        replace(edit, start - mark.len()..end + mark.len(), &words);
        edit.set_selection(start - mark.len(), end - mark.len());
    } else {
        replace(edit, start..end, &format!("{mark}{words}{mark}"));
        edit.set_selection(start + mark.len(), end + mark.len());
    }
}

/// The whole lines from the one with `start` to the one with `end`, without the last break.
fn lines(text: &str, start: usize, end: usize) -> std::ops::Range<usize> {
    let from = text[..start].rfind('\n').map_or(0, |at| at + 1);
    let to = text[end..].find('\n').map_or(text.len(), |at| end + at);
    from..to
}

pub(crate) fn replace(edit: &mut TextEdit, range: std::ops::Range<usize>, with: &str) {
    edit.set_selection(range.start, range.end);
    edit.insert(with);
}

/// How the text looks while it is written. It follows the marks line by line and may miss a rare form of Markdown: that
/// changes only how it looks here.
fn spans(text: &str, look: &Look) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut fence: Option<&str> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let (start, end) = (at, at + line.trim_end_matches(['\n', '\r']).len());
        at += line.len();
        let line = &text[start..end];
        let inner = line.trim_start();
        let fenced = ["```", "~~~"].into_iter().find(|mark| inner.starts_with(mark));
        if fence.is_some() || fenced.is_some() {
            spans.push(Span::new(start, end).mono().size(text::CODE.size).color(look.muted));
            fence = if fence.is_none() { fenced } else { fence.filter(|open| fenced != Some(open)) };
            continue;
        }
        let level = line.bytes().take_while(|b| *b == b'#').count();
        if (1..=6).contains(&level) && line[level..].starts_with([' ', '\t']) {
            let size = HEADINGS.get(level - 1).copied().unwrap_or(WRITING.size);
            spans.push(Span::new(start, end).weight(700.0).size(size));
            spans.push(Span::new(start, start + level).color(look.muted));
        }
        let indent = start + line.len() - inner.len();
        let mark = marks_line(inner);
        if mark > 0 {
            spans.push(Span::new(indent, indent + mark).color(look.muted));
        }
        inline(&text[indent + mark..end], indent + mark, look, &mut spans);
    }
    spans
}

/// How long the mark at the start of a line is: of a list, a task or a quote.
fn marks_line(line: &str) -> usize {
    let number = line.bytes().take_while(u8::is_ascii_digit).count();
    let list = ["- ", "* ", "+ ", "> "].into_iter().any(|mark| line.starts_with(mark));
    let ordered = number > 0 && [". ", ") "].into_iter().any(|mark| line[number..].starts_with(mark));
    let bullet = if list {
        2
    } else if ordered {
        number + 2
    } else {
        return 0;
    };
    let task = ["[ ] ", "[x] ", "[X] "].into_iter().any(|mark| line[bullet..].starts_with(mark));
    if task { bullet + 4 } else { bullet }
}

fn inline(text: &str, from: usize, look: &Look, spans: &mut Vec<Span>) {
    let mut at = 0;
    while let Some(found) = text[at..].find(['`', '*', '_', '[', '\\']) {
        at += found;
        let rest = &text[at..];
        let place = |start: usize, end: usize| Span::new(from + at + start, from + at + end);
        let mut both = |mark: usize, words: usize, style: fn(Span) -> Span| {
            spans.push(style(place(mark, mark + words)));
            spans.push(place(0, mark).color(look.muted));
            spans.push(place(mark + words, 2 * mark + words).color(look.muted));
            2 * mark + words
        };
        let after_word = text[..at].ends_with(char::is_alphanumeric);
        // The words between `mark` and the next one, when there are any and no space is at their ends.
        let between = |mark: &str| {
            let words = rest.strip_prefix(mark)?;
            let words = &words[..words.find(mark)?];
            (!words.is_empty() && words.trim() == words).then_some(words.len())
        };
        at += if let Some(escaped) = rest.strip_prefix('\\') {
            1 + escaped.chars().next().map_or(0, char::len_utf8)
        } else if let Some(words) = rest.strip_prefix('`').and_then(|words| words.find('`')) {
            both(1, words, |span| span.mono())
        } else if let Some(words) = between("**").or_else(|| between("__").filter(|_| !after_word)) {
            both(2, words, |span| span.weight(700.0))
        } else if let Some(words) = between("*").or_else(|| between("_").filter(|_| !after_word)) {
            both(1, words, |span| span.italic())
        } else if let Some((words, address)) = link(rest) {
            spans.push(place(1, 1 + words).color(look.link));
            spans.push(place(0, 1).color(look.muted));
            spans.push(place(1 + words, 1 + words + address).color(look.muted));
            1 + words + address
        } else {
            rest.chars().next().map_or(0, char::len_utf8)
        };
    }
}

/// How long the words of the link at the start of `text` are, and everything behind them.
fn link(text: &str) -> Option<(usize, usize)> {
    let words = text.strip_prefix('[')?.find(']')?;
    let address = text[words + 2..].strip_prefix('(')?.find(')')?;
    Some((words, address + 3))
}

/// The user wrote something.
pub(crate) fn wrote<H: EditorsHost>(s: &mut H, place: &(String, String), tx: &mut Tx) {
    let now = s.clock();
    let state = s.editors_mut();
    let (Some(file), Some(doc)) = (state.files.get_mut(place), state.docs.get(place)) else { return };
    file.change(doc.file(), doc.turn.expect("it was drawn"), now);
    state.docs.get_mut(place).into_iter().for_each(|doc| doc.named = None);
    crate::poll(s, tx);
}

/// A key that was pressed before the text area had the keyboard. Returns whether there is a document at `place`.
pub(crate) fn pressed<H: EditorsHost>(s: &mut H, place: &(String, String), key: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(doc) = s.editors_mut().docs.get_mut(place) else { return false };
    let before = doc.edit.text.clone();
    doc.edit.set_return_inserts_newline(true);
    doc.edit.key(key, None);
    if doc.edit.text != before {
        wrote(s, place, tx);
    }
    true
}

fn acts<H: EditorsHost>(s: &mut H, place: &(String, String), what: Act, tx: &mut Tx) {
    if let Some(doc) = s.editors_mut().docs.get_mut(place) {
        act(&mut doc.edit, what);
        wrote(s, place, tx);
        tx.focus(key("text", &place.0, &place.1), false);
    }
}

fn key(what: &str, directory: &str, path: &str) -> String {
    format!("doc-{what}-{directory}/{path}")
}

pub(crate) fn view<H: EditorsHost>(s: &H, session: &str, file: &File) -> El {
    let look = s.look();
    let place = (file.directory.clone(), file.path.clone());
    let doc = s.editors().docs.get(&place).expect("poll makes one for every open document");
    let key = |what: &str| key(what, &place.0, &place.1);
    let scrolls = |what: &str, text: El| {
        let page = col().w_full().max_w(WIDTH).padding(space::XL).child(text);
        let page = col().w_full().items_center().child(page);
        col().key(key(what)).w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(page)
    };
    let body = if doc.reads {
        scrolls("reading", reading(s, session, doc, &place))
    } else {
        scrolls("writing", writing(s, doc, &place))
    };
    col().w_full().h_full().child(above(s, doc, file)).child(look::line_across(look)).child(body)
}

/// The buttons, whether it is saved, and the switch between writing and reading.
fn above<H: EditorsHost>(s: &H, doc: &Doc, file: &File) -> El {
    let look = s.look();
    let place = (file.directory.clone(), file.path.clone());
    let key = |what: &str| key(what, &place.0, &place.1);
    let buttons = ACTS.map(|(name, says, what, glyph)| {
        let place = place.clone();
        let acts = move |s: &mut H, tx: &mut Tx| acts(s, &place, what, tx);
        look::icon_button(look, &key(name), says, glyph).on_press(acts)
    });
    let saved = if file.is_saved() { "Saved" } else { "Not saved yet" };
    let place = place.clone();
    let switch = move |s: &mut H, _: &mut Tx| {
        if let Some(doc) = s.editors_mut().docs.get_mut(&place) {
            doc.reads = !doc.reads;
        }
    };
    let switch = look::button(look, &key("switch"), if doc.reads { "Write" } else { "Read" }).on_press(switch);
    let saved = rune::text(saved).font(text::SMALL).color(look.muted).nowrap();
    // Its own row where the others leave no room.
    let right = row().key(key("right")).shrink_by(0.0).items_center().gap(space::S).child(saved).child(switch);
    row()
        .flex_wrap()
        .w_full()
        .min_h(size::HEADING)
        .shrink_by(0.0)
        .items_center()
        .gap(space::XS)
        .px(space::S)
        .children((!doc.reads).then_some(buttons).into_iter().flatten())
        .child(el().grow(1.0))
        .child(right)
}

fn writing<H: EditorsHost>(s: &H, doc: &Doc, place: &(String, String)) -> El {
    let look = s.look();
    let mut kit = (*look.kit()).clone();
    kit.metrics.text_area = Some(TextAreaMetrics { style: WRITING, padding: 0.0 });
    let (edits, wrote_in, keys) = (place.clone(), place.clone(), place.clone());
    let marked = doc.marked();
    let fills = marked.iter().map(|at| LineFill::new(at.start, at.end).bg(look.selected));
    let area = TextArea::new(&doc.edit)
        .plain()
        .label(format!("Text of {}", place.1))
        .width(None)
        // So that a click below the last line gets to the text.
        .rows(24)
        .return_inserts_newline(true)
        .line_home_end(true)
        .spans(spans(&doc.edit.text, look))
        .line_fills(fills)
        .on_edit_opt(move |s: &mut H| s.editors_mut().docs.get_mut(&edits).map(|doc| &mut doc.edit))
        .on_change(move |s: &mut H, tx: &mut Tx| wrote(s, &wrote_in, tx))
        .on_key_preview(move |s: &mut H, pressed: &KeyEvent, tx: &mut Tx| shortcut(s, &keys, pressed, tx))
        .build(&kit);
    let aim = marked.filter(|_| doc.goes).map(|at| aim::<H>(look, doc, at.start, place));
    col().key(key("text", &place.0, &place.1)).w_full().children(aim).child(col().key("area").w_full().child(area))
}

/// Lines wrap, and headings are higher, so only a layout knows where a line is. This lays out what is above `at` once more,
/// where nobody sees it, and scrolls by its height.
fn aim<H: EditorsHost>(look: &Look, doc: &Doc, at: usize, place: &(String, String)) -> El {
    let above = &doc.edit.text[..at.saturating_sub(1)];
    let place = place.clone();
    let copy = rune::rich(above.to_owned(), spans(above, look)).font(WRITING).wrap_anywhere().w_full();
    let copy = col().key(key("aim", &place.0, &place.1)).w_full().shrink_by(0.0).child(copy);
    let copy = copy.on_layout_tx(move |s: &mut H, [_, _, _, height], tx| {
        // What is above it shows where it stands.
        let y = if at == 0 { 0.0 } else { (height + space::XL - 4.0 * WRITING_LINE).max(0.0) };
        tx.scroll_to_instant(key("writing", &place.0, &place.1), 0.0, y);
        s.editors_mut().docs.get_mut(&place).into_iter().for_each(|doc| doc.goes = false);
    });
    col().w_full().h(0.0).opacity(0.0).child(copy)
}

fn shortcut<H: EditorsHost>(s: &mut H, place: &(String, String), pressed: &KeyEvent, tx: &mut Tx) -> bool {
    if let Key::Command('v' | 'V') = pressed.key {
        // The text area takes what is text, and nothing else.
        tx.read_clipboard(|s: &mut H, content, _| {
            if content.image().is_some() && content.text().trim().is_empty() {
                s.say(NO_PICTURE.to_owned());
            }
        });
        return false;
    }
    let Key::Text(letter) = &pressed.key else { return false };
    if !pressed.mods.cmd || pressed.mods.alt || pressed.mods.shift {
        return false;
    }
    let what = match letter.as_str() {
        "b" => Act::Around("**"),
        "i" => Act::Around("*"),
        "e" => Act::Around("`"),
        "k" => Act::Link,
        "s" => {
            s.editors_mut().files.get_mut(place).into_iter().for_each(File::save);
            crate::poll(s, tx);
            return true;
        }
        _ => return false,
    };
    acts(s, place, what, tx);
    true
}

fn reading<H: EditorsHost>(s: &H, session: &str, doc: &Doc, place: &(String, String)) -> El {
    let (session, path, ticked) = (session.to_owned(), place.1.clone(), place.clone());
    let link = s.focused_link().filter(|(path, _)| path.contains("read")).map(|(_, to)| to);
    look::ringed_link(Markdown::new(doc.edit.text.clone()), s.look(), link)
        .key(key("read", &place.0, &place.1))
        .windowed(true)
        .on_link_tx(move |s: &mut H, link, tx| s.follow(&session, link, Some(&path), false, tx))
        .on_link_key((place.clone(), "link"))
        .on_task_tx(move |s: &mut H, _, at, done, tx| {
            let Some(doc) = s.editors_mut().docs.get_mut(&ticked) else { return };
            // `at` is the bracket in front of the mark.
            replace(&mut doc.edit, at + 1..at + 2, if done { "x" } else { " " });
            wrote(s, &ticked, tx);
        })
        .render(&look::markdown(&s.look().kit()))
}

/// A picture on a button, drawn with lines.
const fn glyph(name: &'static str, body: &'static str) -> Icon {
    Icon { name, view: 16.0, body }
}

static HEADING: Icon =
    glyph("doc-heading", r#"<path d="M4 3v10M12 3v10M4 8h8" stroke="currentColor" stroke-width="1.5"/>"#);
static BOLD: Icon = glyph(
    "doc-bold",
    r#"<path d="M5 3h3.5a2.5 2.5 0 0 1 0 5H5zM5 8h4a2.5 2.5 0 0 1 0 5H5z" stroke="currentColor" stroke-width="2"/>"#,
);
static ITALIC: Icon =
    glyph("doc-italic", r#"<path d="M7 3h5M4 13h5M9.5 3l-3 10" stroke="currentColor" stroke-width="1.5"/>"#);
static CODE: Icon =
    glyph("doc-code", r#"<path d="M5.5 4L1.5 8l4 4M10.5 4l4 4-4 4" stroke="currentColor" stroke-width="1.5"/>"#);
static LINK: Icon = glyph(
    "doc-link",
    r#"<path d="M7 4.5l1.5-1.5a2.8 2.8 0 0 1 4 4L11 8.5M9 11.5L7.5 13a2.8 2.8 0 0 1-4-4L5 7.5M6 10l4-4" stroke="currentColor" stroke-width="1.5"/>"#,
);
static LIST: Icon = glyph(
    "doc-list",
    r#"<path d="M6 4h8M6 8h8M6 12h8M2 4h1.500M2 8h1.500M2 12h1.500" stroke="currentColor" stroke-width="1.5"/>"#,
);
static TASKS: Icon =
    glyph("doc-tasks", r#"<path d="M2.500 2.500h11v11h-11zM5 8l2 2 4-4" stroke="currentColor" stroke-width="1.5"/>"#);
static QUOTE: Icon = glyph(
    "doc-quote",
    r#"<path d="M3 3v10M6.500 5h7M6.500 8h7M6.500 11h4" stroke="currentColor" stroke-width="1.5"/>"#,
);

#[cfg(test)]
mod tests {
    use super::*;

    /// `|` is the caret, or both ends of the selection.
    fn edit(marked: &str) -> TextEdit {
        let mut ends = marked.match_indices('|').map(|(at, _)| at);
        let start = ends.next().unwrap();
        let end = ends.next().map_or(start, |end| end - 1);
        let mut edit = TextEdit::new(marked.replace('|', ""));
        edit.set_selection(start, end);
        edit
    }

    fn shown(edit: &TextEdit) -> String {
        let (start, end) = edit.range();
        let mut text = edit.text.clone();
        text.insert(end, '|');
        if start != end {
            text.insert(start, '|');
        }
        text
    }

    #[test]
    fn the_buttons_mark_and_unmark() {
        let bold = Act::Around("**");
        let italic = Act::Around("*");
        for (what, before, after) in [
            (bold, "a |big| day", "a **|big|** day"),
            (bold, "a **|big|** day", "a |big| day"),
            (bold, "a bi|g day", "a **|big|** day"),
            (italic, "a **|big|** day", "a ***|big|*** day"),
            (italic, "a ***|big|*** day", "a **|big|** day"),
            (bold, "a | day", "a **|** day"),
            (Act::Link, "a |big| day", "a [big](|) day"),
            (Act::Link, "a | day", "a [|]() day"),
            (Act::Heading, "one\ntw|o", "one\n# two|"),
            (Act::Heading, "# tw|o", "## two|"),
            (Act::Heading, "### tw|o", "two|"),
            (Act::Lines("- "), "one\nt|wo\nthr|ee\nfour", "one\n- two\n- three|\nfour"),
            (Act::Lines("- "), "|- two\n- three|", "two\nthree|"),
            (Act::Lines("> "), "|- two\n> three|", "> - two\n> > three|"),
        ] {
            let mut edit = edit(before);
            act(&mut edit, what);
            assert_eq!(shown(&edit), after, "{what:?} on {before}");
            edit.undo();
            assert_eq!(edit.text, before.replace('|', ""), "undone in one step");
        }
    }

    #[test]
    fn the_caret_stays_at_its_words() {
        let old = "żółw\none\ntwo\n";
        for (new, at, wanted) in [
            ("new\nżółw\none\ntwo\n", old.find("two").unwrap(), "two\n"),
            ("żółw\none\ntwo\nthree\n", old.find("one").unwrap(), "one\ntwo\nthree\n"),
            ("żółw\n", old.find("two").unwrap(), ""),
            ("ż", old.len(), ""),
        ] {
            let at = moved(old, new, at);
            assert_eq!(&new[at..], wanted, "in {new:?}");
        }
    }

    #[test]
    fn marks_show_what_they_mean_and_any_text_can_be_drawn() {
        let look = Look::dark();
        let styled = |text: &str, wanted: fn(&Span) -> bool| -> Vec<String> {
            let spans = spans(text, &look);
            spans
                .iter()
                .filter(|span| wanted(span))
                .map(|s| text[s.start as usize..s.end as usize].to_owned())
                .collect()
        };
        let text =
            "# Big\n**bold** and *slanted* `x*y*z` snake_case_name [there](a.md) \\*no\\*\n```\n# code\n```\n## Ü";
        assert_eq!(styled(text, |span| span.weight == Some(700.0)), ["# Big", "bold", "## Ü"]);
        assert_eq!(styled(text, |span| span.italic), ["slanted"]);
        assert_eq!(styled(text, |span| span.mono), ["x*y*z", "```", "# code", "```"]);
        let odd = "**`[ą](\\\n*\n- [ ] \n12) ```\n~~~\n```\n\r\n# \n[]()\u{301}\\ż_ą__ż__";
        let ends: Vec<_> = odd.char_indices().map(|(at, _)| at).collect();
        for start in &ends {
            for end in ends.iter().filter(|end| *end >= start) {
                let text = &odd[*start..*end];
                for span in spans(text, &look) {
                    assert!(text.get(span.start as usize..span.end as usize).is_some(), "{span:?} in {text:?}");
                }
            }
        }
    }
}
