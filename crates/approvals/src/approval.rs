//! A tool that asks before it runs. What is allowed, where and for how long stands above the buttons.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hasher as _};
use std::rc::Rc;

use host::Beside;
use look::{Look, corner, motion, space, text};
use rune::{El, GrowthSpec, Spring, Tx, col, row};
use serde_json::{Map, Value};
use types::{Answer, Approval, Automation, Change, ChangeKind, Fits, Item, Moved, Request, Runs};

use crate::card::{self, Card};
use crate::question::instead_field;
use crate::{ApprovalsHost, Outdated, asks, close_always, give, open_always, usable};

/// How tall the commands get before they scroll, and what the buttons cover.
const COMMANDS: f32 = 250.0;
const COVERS: f32 = 276.0;
/// More lines than this, or letters, are drawn in pieces, and only those near what is in sight.
const LINES: usize = 200;
const LETTERS: usize = 20_000;
/// How many lines a piece has.
const PIECE: usize = 50;

/// Something to judge by, in its box.
pub enum Line {
    /// Our own words, as a warning and as a heading.
    Says(Cow<'static, str>),
    Note(&'static str),
    /// The harness's or the agent's.
    Message(String),
    Code(String),
    /// A file that is changed, with the lines of the change below its name.
    Change(String),
    /// What says the same once more.
    Small(String),
    /// Opens the whole change of this file on the display.
    Open(String),
}

pub fn view<H: ApprovalsHost>(s: &H, session: &str, request: &Request, approval: &Approval) -> El {
    let look = s.look();
    let id = &*request.id;
    let mut card = Card::new(s, session, id);
    let by_itself = approval.automation.is_some();
    let fits = s.approvals().fits(session);
    let outdated = s.approvals().outdated.get(id).cloned().unwrap_or_default();
    let is_outdated = !outdated.files.is_empty();
    let files = outdated.files.join(", ");
    let names = card::name(&files);
    // Its name as it is, also when it is long: a server for tools can name them as it likes.
    let tool = || {
        card::code(look, &card::name(&approval.action)).shrink().px(space::XS).fill(look.selected).radius(corner::ROW)
    };
    let (verb, tool) = match (&approval.automation, types::wants(&approval.action)) {
        (Some(automation), _) => (format!("wants to {}", automation.wants()), None),
        (None, Some((_, alone))) => (format!("wants to {alone}"), None),
        (None, None) => ("wants to use".to_owned(), Some(tool())),
    };
    card.head(s, asks(s, session, request, &verb, tool));
    // It is one text to scroll, so nothing of it can be missed.
    let made;
    let evidence = match s.approvals().evidence(session) {
        Some(evidence) => evidence,
        // Nobody told that this session is on screen.
        None => {
            made = Rc::new(Evidence::new(approval, fits, &outdated));
            &made
        }
    };
    let amount = if evidence.whole { " in all" } else { " here" };
    card.long(s, "commands", COMMANDS, &(evidence.amount.clone() + amount), evidence.view::<H>(look, id));
    // The agent's own words for it, below what will run and quieter. They must not pass for the app's: whoever talked the agent into
    // something wrote them too.
    if let Some(title) = title(approval) {
        // One of its own marks would end the quote, and what comes after that would read as the app's words.
        let title = card::plain(title).replace(['"', '“', '”', '„', '‟', '«', '»', '＂', '″', '〞', '〝', '〟'], "'");
        let says = card::note(look, format!("The agent says: “{title}”"));
        card.add(says.max_lines(2).shrink_by(0.0));
    }

    let store = s.store();
    let of_thread = request.session.as_deref().and_then(|asker| store.session(asker)).map(|asker| &*asker.directory);
    let (says, color) = match (approval.folder.as_deref(), of_thread) {
        (Some(folder), Some(own)) if folder != own => {
            (format!("In another folder: {}", card::name(folder)), look.waits)
        }
        (Some(folder), _) | (None, Some(folder)) => (format!("In {}", card::name(folder)), look.muted),
        (None, None) => match &request.directory {
            Some(folder) => (format!("In {}", card::name(folder)), look.muted),
            None => ("The folder isn't known yet".to_owned(), look.waits),
        },
    };
    card.add(card::note(look, says).color(color).shrink_by(0.0));

    // Quiet, and it doesn't count down: nobody is to hurry because of it.
    if let Some(at) = store.denied_at(id) {
        let says = format!("Denied at {} if you don't answer", crate::time::clock(at));
        card.add(card::note(look, says).shrink_by(0.0));
    }

    let fact = |name: &str, what: El| {
        let name = rune::text(name.to_owned()).font(text::SMALL).color(look.muted).w(114.0).shrink_by(0.0);
        // Beside its name, or below it where that leaves only a word or two to a line.
        let all = row().w_full().shrink_by(0.0).flex_wrap().gap(2.0);
        all.child(name).child(what.grow(1.0).min_w(120.0))
    };
    let mut facts = Vec::new();
    if let Some(automation) = &approval.automation {
        let when = automation.when.as_deref().map_or_else(|| "Not known".to_owned(), card::name);
        facts.push(fact("When", card::note(look, when).color(look.waits)));
    }
    let known = approval.step.is_some();
    let sure = fits == Fits::Yes;
    let whole = evidence.whole;
    let says = match &approval.automation {
        // What it runs has to be known to be allowed for good.
        Some(Automation { runs: None, .. }) => None,
        Some(Automation { unattended: true, .. }) => {
            Some("All runs from now on. It doesn't ask again, and nobody watches it".to_owned())
        }
        Some(_) => Some("All runs from now on".to_owned()),
        None if is_outdated && !whole => {
            Some(format!("The whole change, also what isn't shown. It undoes what was changed in {names} since"))
        }
        None if is_outdated => Some(format!("The change above. It undoes what was changed in {names} since")),
        None if !whole => Some("The whole change, also what isn't shown, this one time".to_owned()),
        None if known && fits == Fits::No => Some("What will run, this one time".to_owned()),
        None if known && !sure => Some("The commands above, as far as the app can tell, this one time".to_owned()),
        // The button says it.
        None if known => Some(String::new()),
        None => Some("All of it, also what is missing above, this one time".to_owned()),
    };
    let allow = match by_itself {
        true => "Allow all runs",
        false if is_outdated => "Allow anyway",
        false => "Allow once",
    };
    let presses = match (by_itself, whole) {
        (_, true) => allow,
        (false, false) if is_outdated => "Allow anyway, also what isn't shown",
        (true, false) => "Allow all runs, shown or not",
        (false, false) => "Allow all, also what isn't shown",
    };
    let allowed = says.as_deref().unwrap_or("Not offered: it isn't known what would run");
    if !allowed.is_empty() {
        facts.push(fact(allow, card::note(look, allowed).color(look.waits)));
    }
    if is_outdated {
        let again = "Rejects this and the agent's other requests that came with it. The agent reads the file again and continues";
        facts.push(fact("Redo it", card::note(look, again).color(look.text)));
    }
    // Nothing is allowed for good that can't be seen whole, nor what nobody knows the extent of.
    let always = approval.can_always && !approval.always.is_empty();
    let always = always && known && sure && whole && !is_outdated && !by_itself;
    let open = always && s.approvals().always.as_deref() == Some(id);
    if open {
        facts.push(fact("Always allow", covers(s, request, approval)));
    }
    let live = usable(s, session, id);
    let (field, words) = instead_field(s, id, live);
    let (reject, rejects) = match words {
        None => ("Reject", "Rejects this and the agent's other requests that came with it. The agent stops."),
        Some(_) => (
            "Reject and send",
            "Rejects this and the agent's other requests that came with it. The agent continues with what you wrote.",
        ),
    };
    // A finger never sees the hint on the button.
    if look.icon >= look::size::TOUCH && !open {
        facts.push(fact(reject, card::note(look, rejects).color(look.text)));
    }
    if !facts.is_empty() {
        card.long(s, "covers", COVERS, "", col().w_full().shrink_by(0.0).gap(space::S).children(facts));
    }

    // Nobody allows something for good while what it covers is still below the edge.
    let covers_read = s.approvals().covers_read(session, id);
    let answer = |key: &str, says: &str, answer: Answer| {
        let (place, request) = (session.to_owned(), id.to_owned());
        let press = move |s: &mut H, tx: &mut Tx| give(s, &place, &request, answer.clone(), tx);
        let for_good = by_itself || key == "always";
        let can = live && (covers_read || !for_good || key == "reject" || key == "again");
        card::button(look, format!("{key}-{id}"), says, can.then_some(press))
    };
    let shows = |key: &str, says: &str, open: bool| {
        let (place, request) = (session.to_owned(), id.to_owned());
        let press = move |s: &mut H, tx: &mut Tx| open_always(s, &place, &request, open, tx);
        card::button(look, format!("{key}-{id}"), says, live.then_some(press))
    };
    if open {
        let always = answer("always", "Always allow", Answer::Always);
        let request = id.to_owned();
        // An agent that asks is at work, and otherwise the text box hears Escape and stops it.
        let back = move |s: &mut H, tx: &mut Tx| close_always(s, &request, tx);
        return card.view::<H>(vec![shows("back", "Back", false), always]).on_escape(back);
    }
    card.children.extend(field);
    let mut buttons = vec![answer("reject", reject, Answer::Reject).help(rejects)];
    if is_outdated {
        buttons.push(answer("again", "Ask to redo it", Answer::RejectWith(types::redo(&files))));
    }
    if always {
        buttons.push(shows("look-always", "Always allow…", true));
    }
    if says.is_some() {
        let once = answer("once", presses, if is_outdated { Answer::Anyway } else { Answer::Once });
        // Nothing invites to allow what can't be seen, or what undoes somebody's work.
        buttons.push(if whole && !is_outdated { card::main(look, once) } else { once });
    }
    card.view::<H>(buttons)
}

/// How the agent describes the command, in one or a few words. OpenCode's shell asks it for that.
fn title(approval: &Approval) -> Option<&str> {
    let step = approval.step.as_deref().filter(|step| step.tool == "shell" && approval.automation.is_none())?;
    let is_short = |title: &&str| title.lines().count() == 1 && title.chars().count() <= LONGEST;
    step.input.get(TITLE)?.as_str().filter(|title| !title.trim().is_empty()).filter(is_short)
}

/// What a shell calls that.
const TITLE: &str = "description";

/// A longer one stands with the rest of what was asked, and scrolls with it.
const LONGEST: usize = 120;

/// Whether `resources` say something that `line` doesn't: OpenCode leaves out what stands around the commands of a line, such as a
/// `cd`. When only signs stand between them, it's the same twice.
fn tells_more<'a>(line: &str, resources: impl Iterator<Item = &'a String>) -> bool {
    let mut rest = line;
    let signs = |between: &str| between.chars().all(|sign| sign.is_whitespace() || "&|;()\\".contains(sign));
    for resource in resources {
        let Some(at) = rest.find(resource.trim()).filter(|at| signs(&rest[..*at])) else { return true };
        rest = &rest[at + resource.trim().len()..];
    }
    !signs(rest)
}

/// What stands above the buttons to judge by, ready to be drawn.
pub struct Evidence {
    pieces: Vec<Piece>,
    /// How much there is of it, such as "84 lines".
    amount: String,
    large: bool,
    /// Large changes come here only in part.
    whole: bool,
}

/// Some lines of a [`Line`], which is one box however many pieces it has.
struct Piece {
    line: Line,
    first: bool,
    last: bool,
}

impl Evidence {
    pub fn new(approval: &Approval, fits: Fits, outdated: &Outdated) -> Evidence {
        let lines = lines(approval, fits, outdated);
        let told: Vec<&str> = lines.iter().filter_map(Line::told).collect();
        let large = told.iter().map(|told| told.lines().count()).sum::<usize>() > LINES
            || told.iter().map(|told| told.len()).sum::<usize>() > LETTERS;
        let amount = card::amount(&told.join("\n"));
        let whole = |line| vec![Piece { line, first: true, last: true }];
        let pieces = lines.into_iter().flat_map(|line| if large { line.pieces() } else { whole(line) }).collect();
        Evidence { pieces, amount, large, whole: missing(approval).is_empty() && !lacks_input(approval) }
    }

    #[cfg(test)]
    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.pieces.iter().map(|piece| &piece.line)
    }

    fn view<H: ApprovalsHost>(self: &Rc<Evidence>, look: &Look, id: &str) -> El {
        let all = col().w_full().shrink_by(0.0);
        if !self.large {
            return all.children((0..self.pieces.len()).map(|at| self.piece::<H>(look, id, at)));
        }
        let (evidence, id, key, count) = (Rc::clone(self), id.to_owned(), id.to_owned(), self.pieces.len());
        let all = all.key(format!("pieces-{id}")).selection_group(true);
        // Nothing grows here, so nothing moves.
        all.growth(GrowthSpec { spring: Spring::NONE, ..GrowthSpec::default() }).virtual_rows(
            count,
            PIECE as f32 * text::CODE.line_px(),
            move |_: &H, at| format!("{key}-{at}").into(),
            move |s: &H, at| evidence.piece::<H>(s.look(), &id, at),
        )
    }

    fn piece<H: ApprovalsHost>(&self, look: &Look, id: &str, at: usize) -> El {
        let Piece { line, first, last } = &self.pieces[at];
        let drawn = match line {
            Line::Says(says) => card::note(look, says.to_string()).color(look.waits),
            Line::Note(says) => card::note(look, *says),
            Line::Small(words) => card::code(look, words).font(text::SMALL.mono()).color(look.muted).px(space::S),
            Line::Message(words) => card::words(look, card::plain(words)),
            Line::Open(path) => {
                let item = Item::Asked { request: id.to_owned(), path: path.clone() };
                let opens = move |s: &mut H, tx: &mut Tx| s.show(item.clone(), Beside::Over, tx);
                let button = look::wrapping_button(look, &format!("whole-{path}-{id}"), "Open the whole change");
                row()
                    .w_full()
                    .shrink_by(0.0)
                    .child(button.preserve_focus_on_press(true).press_scale(motion::PRESSED).on_press(opens))
            }
            Line::Code(words) | Line::Change(words) => {
                let end = |is: bool, much: f32| if is { much } else { 0.0 };
                let (top, bottom) = (end(*first, corner::ROW), end(*last, corner::ROW));
                let around = col().w_full().shrink_by(0.0).px(space::S).fill(look.chat);
                let around = around.pt(end(*first, space::XS)).pb(end(*last, space::XS));
                around.corners([top, top, bottom, bottom]).children(match line {
                    Line::Change(_) => runs_of(look, words),
                    _ => vec![card::code(look, words).w_full()],
                })
            }
        };
        let gap = if *first && at > 0 { space::XS } else { 0.0 };
        col().w_full().shrink_by(0.0).pt(gap).child(drawn)
    }
}

impl Line {
    /// The same in pieces of [`PIECE`] lines.
    fn pieces(self) -> Vec<Piece> {
        let split = |words: &str, line: fn(String) -> Line| {
            let lines: Vec<&str> = words.split('\n').collect();
            let count = lines.len().div_ceil(PIECE);
            let piece = |(at, some): (usize, &[&str])| Piece {
                line: line(some.join("\n")),
                first: at == 0,
                last: at + 1 == count,
            };
            lines.chunks(PIECE).enumerate().map(piece).collect()
        };
        match self {
            Line::Code(words) => split(&words, Line::Code),
            Line::Change(words) => split(&words, Line::Change),
            Line::Small(words) => split(&words, Line::Small),
            line => vec![Piece { line, first: true, last: true }],
        }
    }

    pub fn told(&self) -> Option<&str> {
        match self {
            Line::Says(_) | Line::Note(_) | Line::Small(_) | Line::Open(_) => None,
            Line::Message(words) | Line::Code(words) | Line::Change(words) => Some(words),
        }
    }
}

/// The lines of a change, with what it adds in green and what it removes in red, as on the display. The sign stays in front of
/// each, for whoever can't tell the colors apart.
fn runs_of(look: &Look, words: &str) -> Vec<El> {
    let sign = |line: &str| line.chars().next().filter(|sign| "+-".contains(*sign));
    let lines: Vec<&str> = words.split('\n').collect();
    let run = |lines: &[&str]| {
        let run = card::code(look, &lines.join("\n")).w_full();
        match sign(lines[0]) {
            Some('+') => run.fill(look.chat.mix(look.done, TINT)),
            Some(_) => run.fill(look.chat.mix(look.failed, TINT)),
            None => run,
        }
    };
    lines.chunk_by(|one, other| sign(one) == sign(other)).map(run).collect()
}

/// How much of the color is in it: the words have to stay easy to read.
const TINT: f32 = 0.12;

/// The change without the two lines on top that only name the file once more, some by its full path.
fn without_index<'a>(patch: &'a str, path: &str) -> &'a str {
    let is_line = |line: &str| line.chars().all(|c| c == '=');
    let rest = patch.strip_prefix("Index: ").and_then(|named| {
        let rests = after_name(named, path).filter_map(|(_, rest)| rest.strip_prefix('\n')?.split_once('\n'));
        // The name can be another one than the path, such as where a file was before.
        let first = named.split_once('\n').and_then(|(_, rest)| rest.split_once('\n'));
        rests.chain(first).find(|(line, _)| is_line(line))
    });
    let patch = rest.map_or(patch, |(_, rest)| rest);
    patch.strip_suffix('\n').unwrap_or(patch)
}

/// The change without the names of the file on top, unless they say something else than what stands above it already.
fn without_names<'a>(patch: &'a str, path: &str, moves: &[Moved]) -> &'a str {
    let moved = moves.iter().find(|moved| moved.to == path);
    let Some(old) = patch.strip_prefix("--- ") else { return patch };
    let names = after_name(old, moved.map_or(path, |moved| &moved.from));
    let same = |(old, rest): (&str, &'a str)| rest.strip_prefix("\n+++ ")?.strip_prefix(old)?.strip_prefix('\n');
    names.filter_map(same).next().unwrap_or(patch)
}

/// What stands behind `name` at the start of `text`, where it may be a full path, with that path. A name can have line breaks, so
/// the first one doesn't have to be its end.
fn after_name<'a>(text: &'a str, name: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    // As long as it was: only one letter takes the place of another.
    let (slashes, name) = (text.replace('\\', "/"), name.replace('\\', "/"));
    let is_whole = |at: usize| at == 0 || slashes[..at].ends_with('/');
    let line = slashes.find('\n').unwrap_or(slashes.len());
    let ends = slashes.match_indices(&*name).map(|(at, _)| at).take_while(|at| *at <= line).filter(|at| is_whole(*at));
    let ends: Vec<usize> = ends.map(|at| at + name.len()).collect();
    ends.into_iter().map(|end| text.split_at(end))
}

/// The lines that `patch` adds or removes, with their sign.
fn changed(patch: &str) -> impl Iterator<Item = (char, &str)> {
    let body = patch.split('\n').skip_while(|line| !line.starts_with("@@"));
    body.filter_map(|line| Some((line.chars().next().filter(|sign| "+-".contains(*sign))?, &line[1..])))
}

/// `patch` with the blanks counted that nobody sees: those at the end of a line that it adds or removes, and all in two
/// lines that differ only in them.
fn with_blanks(patch: &str) -> String {
    let lines = |wanted: char| -> HashMap<u64, HashSet<&str>> {
        let mut lines: HashMap<u64, HashSet<&str>> = HashMap::new();
        for (_, line) in changed(patch).filter(|(sign, _)| *sign == wanted) {
            lines.entry(without_blanks(line)).or_default().insert(line);
        }
        lines
    };
    // Most new files have nothing to compare with.
    let has = |wanted: char| changed(patch).any(|(sign, _)| sign == wanted);
    let (removed, added) = if has('-') && has('+') { (lines('-'), lines('+')) } else { Default::default() };
    let mut body = false;
    let line = |line: &str| {
        body |= line.starts_with("@@");
        let Some(text) = line.strip_prefix(['+', '-']).filter(|_| body) else { return line.to_owned() };
        let sign = &line[..1];
        // The same line on both sides was only moved.
        let other = if sign == "+" { &removed } else { &added };
        let same = Some(text).filter(|text| !other.is_empty() && !text.trim().is_empty()).map(without_blanks);
        let differs = same.and_then(|same| other.get(&same)).is_some_and(|other| !other.contains(text));
        let end = text.trim_end_matches([' ', '\t', '\r']);
        let start = if differs { named_blanks(end) } else { end.to_owned() };
        format!("{sign}{start}{}", if end.len() < text.len() { named(&text[end.len()..]) } else { String::new() })
    };
    patch.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// The same number for lines that differ only in blanks.
fn without_blanks(line: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    line.split_whitespace().for_each(|word| hasher.write(word.as_bytes()));
    hasher.finish()
}

/// `text` with a name for all blanks but a single space.
fn named_blanks(text: &str) -> String {
    let mut told = String::new();
    let mut rest = text;
    while let Some(at) = rest.find([' ', '\t', '\r']) {
        let blanks = rest.len() - at - rest[at..].trim_start_matches([' ', '\t', '\r']).len();
        let some = &rest[at..at + blanks];
        told.push_str(&rest[..at]);
        told.push_str(&if some == " " { some.to_owned() } else { named(some) });
        rest = &rest[at + blanks..];
    }
    told + rest
}

/// Counts blanks, such as `⟨1 tab, 2 spaces⟩`.
fn named(blanks: &str) -> String {
    let count = |(letter, name): (char, &str)| match blanks.matches(letter).count() {
        0 => None,
        1 => Some(format!("1 {name}")),
        count => Some(format!("{count} {name}s")),
    };
    let named: Vec<String> = [(' ', "space"), ('\t', "tab"), ('\r', "CR")].into_iter().filter_map(count).collect();
    format!("⟨{}⟩", named.join(", "))
}

/// Whether only spaces, tabs and the ends of lines differ. Then what is removed and what is added can look the same.
fn blanks_only(patch: &str) -> bool {
    let seen = |wanted: char| {
        let lines = changed(patch).filter(move |(sign, _)| *sign == wanted);
        lines.flat_map(|(_, line)| line.chars()).filter(|letter| !letter.is_whitespace())
    };
    changed(patch).next().is_some() && seen('-').eq(seen('+'))
}

/// What has to be said about the files because the lines of the change don't show it.
fn unseen(approval: &Approval, outdated: &Outdated) -> Vec<Line> {
    let plain = |path: &String| card::name(path);
    let again = outdated.times > 1 && !outdated.same;
    let again = again.then(|| "The files changed once more, so again nothing was done.".to_owned());
    let outdated = outdated.files.iter().map(|path| {
        let path = card::name(path);
        let what = match outdated.times {
            0 | 1 => "was changed after the agent asked, so nothing was done yet",
            _ if outdated.same => "was changed once more, so again nothing was done",
            _ => "was changed after the agent asked",
        };
        format!("{path} {what}. Allowing undoes that change.")
    });
    let outdated = again.into_iter().chain(outdated);
    let uncompared = approval.uncompared.iter().map(|path| {
        let (new, path) = (may_be_there(approval, path), card::name(path));
        match new {
            true => format!("It isn't known whether {path} is there already. If it is, allowing replaces it."),
            false => format!("It isn't known whether {path} was changed after the agent asked."),
        }
    });
    let moves = approval.moves.iter();
    let moves = moves.map(|Moved { from, to }| {
        format!("{} is moved to {}. All of its content moves, not only these lines.", card::name(from), card::name(to))
    });
    let replaces = approval.replaces.iter().map(plain);
    let replaces = replaces.map(|path| format!("{path} is there already. Allowing replaces it."));
    outdated.chain(moves).chain(replaces).chain(uncompared).map(|says| Line::Says(says.into())).collect()
}

/// Whether something can be at `path`, which the change calls new or moves another file to, and nobody could look.
fn may_be_there(approval: &Approval, path: &str) -> bool {
    let added = |change: &Change| change.path == path && change.change == ChangeKind::Added;
    let comes = changes(approval).iter().any(added) || approval.moves.iter().any(|moved| moved.to == path);
    let known = approval.replaces.iter().any(|there| there == path);
    comes && !known && approval.uncompared.iter().any(|one| one == path)
}

/// The names in [`Approval::cut`] of which something really isn't here. The harness also names a file when it shortened only
/// what the agent wrote, while the change itself is whole.
fn missing(approval: &Approval) -> Vec<&str> {
    let has_all = |name: &str| {
        let mut parts = changes(approval).iter().filter(|change| change.path == name).peekable();
        parts.peek().is_some() && parts.all(is_whole)
    };
    approval.cut.iter().map(String::as_str).filter(|name| !has_all(name)).collect()
}

/// Whether all lines that `change` adds and removes are there.
fn is_whole(change: &Change) -> bool {
    let lines = |wanted: char| {
        let lines = change.patch.iter().flat_map(|patch| changed(patch));
        lines.filter(|(sign, _)| *sign == wanted).count()
    };
    lines('+') == change.added as usize && lines('-') == change.removed as usize
}

/// Whether `changes` say what a tool for files was given.
fn tells_all(changes: &[Change]) -> bool {
    !changes.is_empty() && changes.iter().all(|change| change.patch.is_some())
}

/// Whether something that the agent gives to the tool isn't here, and no change says it.
fn lacks_input(approval: &Approval) -> bool {
    approval.input_cut && !tells_all(changes(approval))
}

fn changes(approval: &Approval) -> &[Change] {
    approval.step.as_ref().map(|step| &*step.changes).unwrap_or_default()
}

/// Whether a change stands here with all of its indentation. OpenCode leaves out what all lines of a file's part share.
#[derive(Clone, Copy, PartialEq)]
enum Indentation {
    Whole,
    LeftOut,
    Unknown,
}

/// Compares `changes` with `written`, the patch as the agent wrote it.
fn indentation(written: &str, whole: bool, changes: &[Change]) -> Indentation {
    let mut parts: Vec<Vec<&str>> = Vec::new();
    for line in written.lines() {
        if ["*** Add File:", "*** Update File:", "*** Delete File:"].iter().any(|head| line.starts_with(head)) {
            parts.push(Vec::new());
        } else if let (Some(part), Some(added)) = (parts.last_mut(), line.strip_prefix('+')) {
            part.push(added);
        }
    }
    // A very long one comes here without its end, and then its last part isn't whole.
    if !whole {
        parts.pop();
    }
    // OpenCode makes one change of each part, in the same order.
    let all = changes.iter().enumerate().map(|(at, change)| {
        let shown = change.patch.iter().flat_map(|patch| changed(patch)).filter(|(sign, _)| *sign == '+');
        let shown: Vec<&str> = shown.map(|(_, line)| line.trim_end_matches('\r')).collect();
        match parts.get(at) {
            _ if shown.is_empty() => Indentation::Whole,
            Some(part) => compare(part, &shown),
            None => Indentation::Unknown,
        }
    });
    let all: Vec<Indentation> = all.collect();
    let is = |wanted| all.contains(&wanted);
    match (is(Indentation::LeftOut), is(Indentation::Unknown)) {
        (true, _) => Indentation::LeftOut,
        (false, true) => Indentation::Unknown,
        (false, false) => Indentation::Whole,
    }
}

/// Compares the lines that a part of a patch adds with those that are `shown` of it.
fn compare(part: &[&str], shown: &[&str]) -> Indentation {
    // The lines by what is in them. One can stand there several times, more or less indented.
    let mut same: HashMap<&str, HashSet<&str>> = HashMap::new();
    for line in part {
        same.entry(line.trim_start()).or_default().insert(line);
    }
    // How much can have been left out of every line so far.
    let mut left_out: Option<HashSet<usize>> = None;
    let (mut found, mut perhaps) = (true, false);
    for line in shown {
        let same = same.get(line.trim_start());
        let blanks = same.into_iter().flatten().filter_map(|one| one.strip_suffix(line));
        let depths: HashSet<usize> = blanks.map(|blanks| blanks.chars().count()).collect();
        found &= !depths.is_empty();
        let is_flat = depths.contains(&0);
        let deeper: HashSet<usize> = depths.into_iter().filter(|depth| *depth > 0).collect();
        // OpenCode takes an added line that starts with `++` for the head of a file, and leaves it as it is. So one that
        // the agent wrote without indentation says nothing about the others. Neither does a line of blanks alone, which can
        // have fewer than the others lose.
        if line.trim().is_empty() || line.starts_with("++") && is_flat {
            perhaps |= !deeper.is_empty();
            continue;
        }
        left_out = Some(left_out.map_or_else(|| deeper.clone(), |before| &before & &deeper));
    }
    match left_out {
        _ if !found => Indentation::Unknown,
        // The same lines can stand there without it too. Then nobody can tell, and it's said.
        Some(depths) if !depths.is_empty() => Indentation::LeftOut,
        None if perhaps => Indentation::LeftOut,
        _ => Indentation::Whole,
    }
}

/// How a value that a tool was given reads.
fn value(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

/// The command that will run, as whoever asks wrote it.
fn runs(approval: &Approval) -> Option<&str> {
    match &approval.automation {
        Some(Automation { runs: Some(Runs::Command(command)), .. }) => Some(command),
        Some(_) => None,
        None => approval.step.as_ref()?.input.get("command")?.as_str(),
    }
}

/// Whether it asks for the call itself, and not for something about it, such as another folder that a command reaches.
fn itself(approval: &Approval) -> bool {
    approval.automation.is_some() || approval.step.as_ref().is_some_and(|step| step.tool == approval.action)
}

/// All that is known of what is asked for, the main thing first.
pub fn lines(approval: &Approval, fits: Fits, outdated: &Outdated) -> Vec<Line> {
    let mut lines = unseen(approval, outdated);
    if lacks_input(approval) {
        lines.push(Line::Says("Only the beginning of the request is shown here.".into()));
    }
    for name in missing(approval) {
        lines.push(Line::Says(cut(approval, name).into()));
        if changes(approval).iter().any(|change| change.path == name) {
            lines.push(Line::Open(name.to_owned()));
        }
    }
    if fits == Fits::Unsure {
        lines.push(Line::Says("The app can't tell for certain what of this will run.".into()));
    }
    if fits == Fits::No {
        // Another plugin can change a call after the model wrote it. So what will really run comes first.
        lines.push(Line::Says("This will run, which isn't what the agent asked for:".into()));
        lines.extend(approval.resources.iter().map(|resource| Line::Code(resource.clone())));
        lines.push(Line::Note("What the agent asked for:"));
    }
    if !approval.message.is_empty() {
        lines.push(Line::Message(approval.message.clone()));
    }
    let code = |name: &str, value: &str| Line::Code(format!("{}: {value}", card::name(name)));
    if let Some(Automation { name, runs, .. }) = &approval.automation {
        lines.push(match runs {
            Some(Runs::Command(command)) => Line::Code(command.clone()),
            Some(Runs::Code(script)) => Line::Code(script.clone()),
            Some(Runs::Prompt(prompt)) => code("Message", prompt),
            None => Line::Says("It isn't known what it runs.".into()),
        });
        lines.push(code("Name", &card::name(name)));
    }

    let empty = Map::new();
    let step = approval.step.as_deref();
    let given = step.and_then(|step| step.input.as_object()).unwrap_or(&empty);
    let command = given.get("command").and_then(Value::as_str);
    lines.extend(command.map(|command| Line::Code(command.to_owned())));
    let changes = step.map(|step| &*step.changes).unwrap_or_default();
    let whole = tells_all(changes);
    let written = given.get("patchText").and_then(Value::as_str).filter(|_| whole);
    let written = written.map(|written| (written, indentation(written, !approval.input_cut, changes)));
    let written = written.filter(|(_, indentation)| *indentation != Indentation::Whole);
    lines.extend(written.map(|(_, indentation)| {
        Line::Says(match indentation {
            Indentation::Unknown if approval.input_cut => {
                "Some of the indentation may be missing here. The beginning of the agent's own patch is below.".into()
            }
            Indentation::Unknown => {
                "Some of the indentation may be missing here. The agent's own patch is below.".into()
            }
            _ if approval.input_cut => {
                "Some of the indentation is missing here. The beginning of the agent's own patch is below.".into()
            }
            _ => "Some of the indentation is missing here. The agent's own patch is below.".into(),
        })
    }));
    let missing = missing(approval);
    lines.extend(changes.iter().flat_map(|change| {
        let all_here = is_whole(change) || !missing.contains(&&*change.path);
        let blanks = all_here && change.patch.as_deref().is_some_and(blanks_only);
        let blanks = blanks.then(|| {
            let path = card::name(&change.path);
            Line::Says(format!("In {path}, only spaces, tabs or line ends change.").into())
        });
        let mut lines: Vec<Line> = blanks.into_iter().collect();
        let Change { path, added, removed, patch, change } = change;
        let what = match change {
            // The harness calls it new all the same.
            ChangeKind::Added if approval.replaces.contains(path) => "Replaces",
            ChangeKind::Added if may_be_there(approval, path) => "Writes",
            ChangeKind::Added => "New file",
            ChangeKind::Modified | ChangeKind::Repository { .. } => "Changes",
            ChangeKind::Deleted => "Deletes",
        };
        let head = format!("{what}: {} (+{added} -{removed})", card::name(path));
        let patch = patch.as_ref().map(|patch| without_names(without_index(patch, path), path, &approval.moves));
        // A name with line breaks can hold lines that look like the change. Where it still stands in the patch, nothing is
        // colored, so that they don't pass for what is added.
        let odd = |patch: &&str| path.contains('\n') && !patch.starts_with("@@");
        let whole = format!("{head}{}", patch.map_or_else(String::new, |patch| format!("\n{}", with_blanks(patch))));
        lines.push(if patch.as_ref().is_some_and(odd) { Line::Code(whole) } else { Line::Change(whole) });
        if !all_here {
            let path = card::name(path);
            lines.push(Line::Says(format!("The rest of the change to {path} isn't shown.").into()));
        }
        lines
    }));

    // What the harness made of it. It leaves out some of a call, such as `cd`.
    let resources = || approval.resources.iter().filter(|resource| *resource != "*");
    let of_command = runs(approval).is_some() && itself(approval);
    let same = match runs(approval).filter(|_| of_command && fits == Fits::Yes) {
        Some(line) => !tells_more(line, resources()),
        // The changes name their files, and so does what a tool was given.
        None if of_command => false,
        None => resources().all(|to| {
            let is_given = given.values().any(|given| given.as_str() == Some(to));
            is_given && !given.contains_key("command") || changes.iter().any(|change| change.path == *to)
        }),
    };
    if resources().next().is_some() && fits != Fits::No && !same {
        if step.is_some() || of_command {
            lines.push(Line::Note(if of_command { "The commands in it:" } else { "It is about:" }));
        }
        let main = (step.is_none() && !of_command) || fits == Fits::Unsure;
        // A command can have several lines, and a file has a name.
        let told = |to: &String| if of_command || approval.action == "shell" { to.clone() } else { card::name(to) };
        lines.extend(resources().map(|to| if main { Line::Code(told(to)) } else { Line::Small(told(to)) }));
    }

    // The changes say what was given to a tool for files.
    let named = |given: &Value| approval.automation.as_ref().is_some_and(|own| given.as_str() == Some(&own.name));
    let is_title = |name: &str| name == TITLE && title(approval).is_some();
    let rest = given.iter().filter(|(name, given)| *name != "command" && !whole && !named(given) && !is_title(name));
    lines.extend(rest.map(|(name, given)| code(name, &value(given))));
    if let Some((written, _)) = written {
        lines.push(Line::Note(match !approval.input_cut {
            true => "The patch as the agent wrote it:",
            false => "The beginning of the patch as the agent wrote it:",
        }));
        lines.push(Line::Code(written.to_owned()));
    }
    let more = approval.input.iter().filter(|(name, _)| !given.contains_key(name));
    lines.extend(more.map(|(name, given)| code(name, given)));
    if step.is_none() {
        lines.push(Line::Says("The request didn't load completely, so something may be missing here.".into()));
    }
    lines
}

/// Says that of `name`, a file, only the beginning is shown, and how much there is.
fn cut(approval: &Approval, name: &str) -> String {
    // A patch can change one file in several parts.
    let parts: Vec<&Change> = changes(approval).iter().filter(|change| change.path == name).collect();
    let name = card::name(name);
    if parts.is_empty() {
        return format!("Only the beginning of what is written to {name} is shown here.");
    }
    let shown: usize = parts.iter().filter_map(|part| part.patch.as_ref()).map(String::len).sum();
    let (added, removed) =
        parts.iter().fold((0, 0), |(added, removed), part| (added + part.added, removed + part.removed));
    let (shown, lines) = (shown.div_ceil(1000), if added == 1 { "line" } else { "lines" });
    format!(
        "Only the first {shown} KB of the change to {name} are shown here. In all, it adds {added} {lines} and removes {removed}."
    )
}

/// What "Always allow" would allow, for whom and for how long.
fn covers<H: ApprovalsHost>(s: &H, request: &Request, approval: &Approval) -> El {
    let (look, store) = (s.look(), s.store());
    if approval.always.is_empty() {
        return card::note(look, "Not offered: it isn't known what it would allow");
    }
    let action = card::name(&approval.action);
    let (says, patterns) = if approval.always.iter().any(|pattern| pattern == "*") {
        let says = match &*approval.action {
            "shell" => "Every command".to_owned(),
            "edit" => "Every change to a file".to_owned(),
            _ => format!("Every use of {action}"),
        };
        (says, None)
    } else {
        // Two commands of one line can lead to the same one.
        let patterns: BTreeSet<String> = approval.always.iter().map(|pattern| card::name(pattern)).collect();
        let patterns = patterns.into_iter().collect::<Vec<_>>().join("\n");
        let every =
            if approval.action == "shell" { "Every command".to_owned() } else { format!("Every use of {action}") };
        let says = format!("{every} that fits this, where * is anything:");
        (says, Some(card::code(look, &patterns).w_full()))
    };
    let project = store.home_of_request(request).map(|home| store.projects.name(home));
    let project = project.map_or_else(|| "the project".to_owned(), |name| format!("the project {}", card::name(name)));
    let whom = format!(
        "For all agents in {project} and its clones, from now on, also requests that are open now. You can't undo this in the app."
    );
    // A command's pattern goes on to its end, and `>` belongs to it.
    let writes = patterns.is_some() && runs(approval).is_some() && itself(approval);
    let writes = writes.then(|| card::note(look, "Also when it writes to a file with >").color(look.waits));
    let says = card::note(look, says).color(look.text);
    col().gap(2.0).child(says).children(patterns).children(writes).child(card::note(look, whom).color(look.waits))
}
