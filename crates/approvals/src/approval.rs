//! A tool that asks before it runs. What is allowed, where and for how long stands above the buttons.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use host::Beside;
use look::{Look, corner, motion, space, text};
use rune::{El, GrowthSpec, Spring, Tx, col, row};
use serde_json::{Map, Value};
use types::{Answer, Approval, Automation, Change, ChangeKind, Fits, Item, Moved, Request, Runs};

use crate::card::{self, Card};
use crate::{ApprovalsHost, asks, give, usable};

/// How tall the commands get before they scroll, and what the buttons cover.
const COMMANDS: f32 = 220.0;
const COVERS: f32 = 240.0;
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
    let outdated = s.approvals().outdated.get(id).map(Vec::as_slice).unwrap_or_default();
    let names = outdated.iter().map(|path| card::plain(path)).collect::<Vec<_>>().join(", ");
    // Its name as it is, also when it is long: a server for tools can name them as it likes.
    let tool = card::code(look, &approval.action).shrink().px(space::XS).fill(look.selected).radius(corner::ROW);
    let verb = if by_itself { "wants to set up something that runs by itself, with" } else { "wants to use" };
    card.head(s, asks(s, session, request, verb, Some(tool)));

    // It is one text to scroll, so nothing of it can be missed.
    let made;
    let evidence = match s.approvals().evidence(session) {
        Some(evidence) => evidence,
        // Nobody told that this session is on screen.
        None => {
            made = Rc::new(Evidence::new(approval, fits, outdated));
            &made
        }
    };
    let amount = if evidence.whole { " in all" } else { " here" };
    card.long(s, "commands", COMMANDS, &(evidence.amount.clone() + amount), evidence.view::<H>(look, id));

    let fact = |name: &str, what: El| {
        let name = rune::text(name.to_owned()).font(text::SMALL).color(look.muted).w(92.0).shrink_by(0.0);
        row().w_full().shrink_by(0.0).gap(space::S).child(name).child(what.grow(1.0).min_w(0.0))
    };
    let store = s.store();
    let of_thread = request.session.as_deref().and_then(|asker| store.session(asker)).map(|asker| &*asker.directory);
    let (what, folder) = match (&approval.folder, of_thread) {
        (Some(folder), _) => ("Starts in", &**folder),
        (None, Some(folder)) => ("Thread's folder", folder),
        (None, None) => ("Folder", request.directory.as_deref().unwrap_or("Not known yet")),
    };
    let mut facts = vec![fact(what, card::note(look, card::plain(folder)).color(look.text))];
    if let Some(automation) = &approval.automation {
        let when = automation.when.as_deref().map_or_else(|| "It isn't known when".to_owned(), card::plain);
        facts.push(fact("When", card::note(look, when).color(look.waits)));
    }
    let known = approval.step.is_some();
    let sure = fits == Fits::Yes;
    let whole = evidence.whole;
    let says = match &approval.automation {
        // What it runs has to be known to be allowed for good.
        Some(Automation { runs: None, .. }) => None,
        Some(Automation { unattended: true, .. }) => {
            Some("All runs from now on. It doesn't ask again, and nobody watches".to_owned())
        }
        Some(_) => Some("All runs from now on".to_owned()),
        None if !outdated.is_empty() && !whole => {
            Some(format!("The whole change, also what isn't shown. It undoes what changed in {names} since"))
        }
        None if !outdated.is_empty() => Some(format!("What stands above. It undoes what changed in {names} since")),
        None if !whole => Some("The whole change, this one time, also what isn't shown".to_owned()),
        None if known && fits == Fits::No => Some("What OpenCode will run, this one time".to_owned()),
        None if known && !sure => Some("What OpenCode reads in it, this one time".to_owned()),
        None if known => Some("What stands above, this one time".to_owned()),
        None => Some("The whole call, this one time, also what is missing above".to_owned()),
    };
    let allow = match by_itself {
        true => "Allow every run",
        false if !outdated.is_empty() => "Allow anyway",
        false => "Allow once",
    };
    let presses = match (by_itself, whole) {
        (_, true) => allow,
        (false, false) if !outdated.is_empty() => "Allow anyway, also what isn't shown",
        (true, false) => "Allow every run, shown or not",
        (false, false) => "Allow all, also what isn't shown",
    };
    let allowed = says.as_deref().unwrap_or("Not offered here: it isn't known what it would run");
    let color = if by_itself || !known || !sure || !whole || !outdated.is_empty() { look.waits } else { look.text };
    facts.push(fact(allow, card::note(look, allowed).color(color)));
    // Nothing is allowed for good that can't be seen whole.
    let always = approval.can_always && known && sure && whole && outdated.is_empty() && !by_itself;
    if always {
        facts.push(fact("Always allow", covers(s, request, approval)));
    } else if approval.can_always && !by_itself {
        facts.push(fact(
            "Always allow",
            card::note(
                look,
                match fits {
                    _ if !known => "Not offered here: the whole call isn't known",
                    _ if !outdated.is_empty() => "Not offered here: a file was changed after the agent asked",
                    _ if !whole => "Not offered here: only a part of the change is shown",
                    Fits::No => "Not offered here: the call isn't what will run",
                    _ => "Not offered here: it isn't sure what will run",
                },
            ),
        ));
    }
    let rejects = "Also what else its message asks for. The agent stops";
    facts.push(fact("Reject", card::note(look, rejects).color(look.text)));
    if !outdated.is_empty() {
        let again =
            "Rejects it, and what else its message asks for. The agent goes on, and is told to read the file again";
        facts.push(fact("Look again", card::note(look, again).color(look.text)));
    }
    card.long(s, "covers", COVERS, "", col().w_full().shrink_by(0.0).gap(space::S).children(facts));

    let live = usable(s, session, id);
    // Nobody allows something for good while what it covers is still below the edge.
    let covers_read = s.approvals().covers_read(session, id);
    let answer = |key: &str, says: &str, answer: Answer| {
        let (place, request) = (session.to_owned(), id.to_owned());
        let press = move |s: &mut H, tx: &mut Tx| give(s, &place, &request, answer.clone(), tx);
        let for_good = by_itself || key == "always";
        let can = live && (covers_read || !for_good || key == "reject" || key == "again");
        card::button(look, format!("{key}-{id}"), says, can.then_some(press))
    };
    let mut buttons = vec![answer("reject", "Reject", Answer::Reject)];
    if !outdated.is_empty() {
        let words = format!("{} changed since you read it. Read it again before you change it.", outdated.join(", "));
        buttons.push(answer("again", "Let it look again", Answer::RejectWith(words)));
    }
    if always && !approval.always.is_empty() {
        buttons.push(answer("always", "Always allow", Answer::Always));
    }
    if says.is_some() {
        let once = answer("once", presses, if outdated.is_empty() { Answer::Once } else { Answer::Anyway });
        // Nothing invites to allow what can't be seen, or what undoes somebody's work.
        buttons.push(if whole && outdated.is_empty() { card::main(look, once) } else { once });
    }
    card.view::<H>(buttons)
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
    pub fn new(approval: &Approval, fits: Fits, outdated: &[String]) -> Evidence {
        let lines = lines(approval, fits, outdated);
        let told: Vec<&str> = lines.iter().filter_map(Line::told).collect();
        let large = told.iter().map(|told| told.lines().count()).sum::<usize>() > LINES
            || told.iter().map(|told| told.len()).sum::<usize>() > LETTERS;
        let amount = card::amount(&told.join("\n"));
        let whole = |line| vec![Piece { line, first: true, last: true }];
        let pieces = lines.into_iter().flat_map(|line| if large { line.pieces() } else { whole(line) }).collect();
        Evidence { pieces, amount, large, whole: missing(approval).is_empty() }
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
                let opens = move |s: &mut H, tx: &mut Tx| s.show(item.clone(), Beside::Tab, tx);
                let button = look::button(look, &format!("whole-{path}-{id}"), "Open the whole change");
                row().w_full().shrink_by(0.0).child(button.press_scale(motion::PRESSED).on_press(opens))
            }
            Line::Code(words) => {
                let end = |is: bool, much: f32| if is { much } else { 0.0 };
                let (top, bottom) = (end(*first, corner::ROW), end(*last, corner::ROW));
                let around = col().w_full().shrink_by(0.0).px(space::S).fill(look.chat);
                let around = around.pt(end(*first, space::XS)).pb(end(*last, space::XS));
                around.corners([top, top, bottom, bottom]).child(card::code(look, words).w_full())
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
            Line::Small(words) => split(&words, Line::Small),
            line => vec![Piece { line, first: true, last: true }],
        }
    }

    pub fn told(&self) -> Option<&str> {
        match self {
            Line::Says(_) | Line::Note(_) | Line::Small(_) | Line::Open(_) => None,
            Line::Message(words) | Line::Code(words) => Some(words),
        }
    }
}

/// The change without the two lines on top that only name the file once more.
fn without_index<'a>(patch: &'a str, path: &str) -> &'a str {
    let rest = patch.strip_prefix("Index: ").and_then(|rest| rest.strip_prefix(path)?.strip_prefix('\n'));
    let rest = rest.and_then(|rest| rest.split_once('\n')).filter(|(line, _)| line.chars().all(|c| c == '='));
    let patch = rest.map_or(patch, |(_, rest)| rest);
    patch.strip_suffix('\n').unwrap_or(patch)
}

/// The lines that `patch` adds or removes, with their sign.
fn changed(patch: &str) -> impl Iterator<Item = (char, &str)> {
    let body = patch.split('\n').skip_while(|line| !line.starts_with("@@"));
    body.filter_map(|line| Some((line.chars().next().filter(|sign| "+-".contains(*sign))?, &line[1..])))
}

/// `patch` with the spaces and tabs counted that stand at the end of a line it adds or removes, where nobody sees them.
fn with_ends(patch: &str) -> String {
    let mut body = false;
    let line = |line: &str| {
        body |= line.starts_with("@@");
        let blanks = line.len() - line.trim_end_matches([' ', '\t', '\r']).len();
        if !body || blanks == 0 || !line.starts_with(['+', '-']) {
            return line.to_owned();
        }
        let (seen, end) = line.split_at(line.len() - blanks);
        let named = |(letter, name)| (end.matches(letter).count(), name);
        let named = [(' ', "space"), ('\t', "tab"), ('\r', "CR")].map(named);
        let named = named.iter().filter(|(count, _)| *count > 0);
        let named = named.map(|(count, name)| format!("{count} {name}{}", if *count == 1 { "" } else { "s" }));
        format!("{seen}⟨{}⟩", named.collect::<Vec<_>>().join(", "))
    };
    patch.split('\n').map(line).collect::<Vec<_>>().join("\n")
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
fn unseen(approval: &Approval, outdated: &[String]) -> Vec<Line> {
    let plain = |path: &String| card::plain(path);
    let outdated = outdated.iter().map(plain);
    let outdated = outdated.map(|path| {
        format!("{path} was changed after the agent asked, so nothing was done yet. Allowing undoes that change.")
    });
    let uncompared = approval.uncompared.iter().map(plain);
    let uncompared = uncompared.map(|path| format!("It isn't known whether {path} was changed after the agent asked."));
    let moves = approval.moves.iter();
    let moves = moves.map(|Moved { from, to }| format!("{} is moved to {}.", card::plain(from), card::plain(to)));
    let replaces = approval.replaces.iter().map(plain);
    let replaces = replaces.map(|path| format!("Something is at {path} already. Allowing replaces it."));
    outdated.chain(uncompared).chain(moves).chain(replaces).map(|says| Line::Says(says.into())).collect()
}

/// The names in [`Approval::cut`] of which something really isn't here. The harness also names a file when it shortened only
/// what the agent wrote, while the change itself is whole.
fn missing(approval: &Approval) -> Vec<&str> {
    let whole = |change: &&Change| {
        let count = |wanted: char| {
            let lines = change.patch.iter().flat_map(|patch| changed(patch));
            lines.filter(|(sign, _)| *sign == wanted).count()
        };
        count('+') == change.added as usize && count('-') == change.removed as usize
    };
    let is_whole =
        |name: &str| changes(approval).iter().find(|change| change.path == name).is_some_and(|one| whole(&one));
    approval.cut.iter().map(String::as_str).filter(|name| !is_whole(name)).collect()
}

fn changes(approval: &Approval) -> &[Change] {
    approval.step.as_ref().map(|step| &*step.changes).unwrap_or_default()
}

/// Whether `written`, a patch as the agent wrote it, has lines that `changes` show in another way. OpenCode leaves out the
/// indentation that all lines of a change share.
fn differs(written: &str, changes: &[Change]) -> bool {
    let written: HashSet<&str> = written.split('\n').map(|line| line.trim_end_matches('\r')).collect();
    let mut shown = changes.iter().filter_map(|change| change.patch.as_deref()).flat_map(changed);
    shown.any(|(sign, line)| sign == '+' && !written.contains(&*format!("+{}", line.trim_end_matches('\r'))))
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
pub fn lines(approval: &Approval, fits: Fits, outdated: &[String]) -> Vec<Line> {
    let mut lines = unseen(approval, outdated);
    for name in missing(approval) {
        lines.push(Line::Says(cut(approval, name).into()));
        if changes(approval).iter().any(|change| change.path == name) {
            lines.push(Line::Open(name.to_owned()));
        }
    }
    if fits == Fits::Unsure {
        lines.push(Line::Says("This app can't tell for sure what of this will run.".into()));
    }
    if fits == Fits::No {
        // Another plugin can change a call after the model wrote it. So what will really run comes first.
        lines.push(Line::Says("OpenCode will run this, which isn't what the agent's call says:".into()));
        lines.extend(approval.resources.iter().map(|resource| Line::Code(resource.clone())));
        lines.push(Line::Note("The agent's call:"));
    }
    if !approval.message.is_empty() {
        lines.push(Line::Message(approval.message.clone()));
    }
    let code = |name: &str, value: &str| Line::Code(format!("{name}: {value}"));
    if let Some(Automation { name, runs, .. }) = &approval.automation {
        lines.push(match runs {
            Some(Runs::Command(command)) => Line::Code(command.clone()),
            Some(Runs::Code(script)) => Line::Code(script.clone()),
            Some(Runs::Prompt(prompt)) => code("An agent is told", prompt),
            None => Line::Says("It isn't known what it runs.".into()),
        });
        lines.push(code("Its name", name));
    }

    let empty = Map::new();
    let step = approval.step.as_deref();
    let given = step.and_then(|step| step.input.as_object()).unwrap_or(&empty);
    let command = given.get("command").and_then(Value::as_str);
    lines.extend(command.map(|command| Line::Code(command.to_owned())));
    let changes = step.map(|step| &*step.changes).unwrap_or_default();
    let whole = !changes.is_empty() && changes.iter().all(|change| change.patch.is_some());
    let written = given.get("patchText").and_then(Value::as_str).filter(|written| whole && differs(written, changes));
    if written.is_some() {
        lines.push(Line::Says(
            "OpenCode leaves out some of the indentation here. The patch itself stands below.".into(),
        ));
    }
    lines.extend(changes.iter().flat_map(|change| {
        let blanks = !approval.cut.contains(&change.path) && change.patch.as_deref().is_some_and(blanks_only);
        let blanks = blanks.then(|| {
            let path = card::plain(&change.path);
            Line::Says(format!("In {path} only spaces, tabs or the ends of lines change.").into())
        });
        let mut lines: Vec<Line> = blanks.into_iter().collect();
        let Change { path, added, removed, patch, change } = change;
        let what = match change {
            ChangeKind::Added => "New file",
            ChangeKind::Modified => "Changes",
            ChangeKind::Deleted => "Deletes",
        };
        let patch =
            patch.as_ref().map_or_else(String::new, |patch| format!("\n{}", with_ends(without_index(patch, path))));
        lines.push(Line::Code(format!("{what}: {path} (+{added} -{removed}){patch}")));
        lines
    }));

    // What the harness made of it. It leaves out some of a call, such as `cd`.
    let resources = || approval.resources.iter().filter(|resource| *resource != "*");
    if resources().next().is_some() && fits != Fits::No {
        let of_command = runs(approval).is_some() && itself(approval);
        if step.is_some() || of_command {
            lines.push(Line::Note(if of_command { "What OpenCode reads in it:" } else { "OpenCode asks for:" }));
        }
        let main = (step.is_none() && !of_command) || fits == Fits::Unsure;
        lines.extend(resources().map(|to| if main { Line::Code(to.clone()) } else { Line::Small(to.clone()) }));
    }

    // The changes say what was given to a tool for files.
    let named = |given: &Value| approval.automation.as_ref().is_some_and(|own| given.as_str() == Some(&own.name));
    let rest = given.iter().filter(|(name, given)| *name != "command" && !whole && !named(given));
    lines.extend(rest.map(|(name, given)| code(name, &value(given))));
    if let Some(written) = written {
        lines.push(Line::Note("The patch as the agent wrote it:"));
        lines.push(Line::Code(written.to_owned()));
    }
    let more = approval.input.iter().filter(|(name, _)| !given.contains_key(name));
    lines.extend(more.map(|(name, given)| code(name, given)));
    if step.is_none() {
        lines.push(Line::Says(
            "This is all that is known: the whole call didn't load, so something may be missing.".into(),
        ));
    }
    lines
}

/// Says that of `name`, a file, only the beginning is shown, and how much there is.
fn cut(approval: &Approval, name: &str) -> String {
    let change = changes(approval).iter().find(|change| change.path == name);
    let name = card::plain(name);
    match change {
        Some(Change { added, removed, patch, .. }) => {
            let shown = patch.as_ref().map_or(0, |patch| patch.len().div_ceil(1000));
            format!(
                "Only the first {shown} KB of the change to {name} stand here. In all it adds {added} {} and removes \
                 {removed}.",
                if *added == 1 { "line" } else { "lines" }
            )
        }
        None => format!("Only the beginning of what is written to {name} stands here."),
    }
}

/// What "Always allow" would allow, for whom and for how long.
fn covers<H: ApprovalsHost>(s: &H, request: &Request, approval: &Approval) -> El {
    let (look, store) = (s.look(), s.store());
    if approval.always.is_empty() {
        return card::note(look, "Not offered here: it isn't known what it would cover");
    }
    let action = card::plain(&approval.action);
    let (says, patterns) = if approval.always.iter().any(|pattern| pattern == "*") {
        (format!("Every use of {action}, whatever it is given"), None)
    } else {
        // Two commands of one line can lead to the same one.
        let patterns: BTreeSet<String> = approval.always.iter().map(|pattern| card::plain(pattern)).collect();
        let patterns = patterns.into_iter().collect::<Vec<_>>().join("\n");
        let says = format!("Every use of {action} that fits this, where * is anything:");
        (says, Some(card::code(look, &patterns).w_full()))
    };
    let project = store.home_of_request(request).map(|home| store.projects.name(home));
    let project = project.map_or_else(|| "the project".to_owned(), |name| format!("the project {}", card::plain(name)));
    let whom = format!(
        "For every agent in {project} and its clones, from now on, also what waits already. Can't be taken back here."
    );
    // A command's pattern goes on to its end, and `>` belongs to it.
    let writes = patterns.is_some() && runs(approval).is_some() && itself(approval);
    let writes = writes.then(|| card::note(look, "Also when it writes to a file with >").color(look.waits));
    let says = card::note(look, says).color(look.text);
    col().gap(2.0).child(says).children(patterns).children(writes).child(card::note(look, whom).color(look.waits))
}
