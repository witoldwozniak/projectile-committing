//! What an agent did on the way to its answer: a line for each step, which opens to what went in and what came out.

use host::Beside;
use look::{Look, Ringed, corner, motion, size, space, text};
use rune::{El, Icon, Tx, col, el, icon, row};
use rune_kit::diff::{DiffState, DiffView};
use rune_theme_opencode::icons as shared;
use types::{Attachment, Change, FileLinks, Item, Reply, Step, StepState, Store};

use crate::page::Goes;
use crate::state::{Attached, draws_picture, step_fold};
use crate::view::{Drawing, fold};
use crate::{ConversationHost, dense, ours};

/// The most lines of output that are drawn. The newest matter most.
const LINES: usize = 200;
/// Higher than this, what is in a step scrolls by itself.
const HIGH: f32 = 360.0;

/// The width of the labels beside what went into a tool of ours.
const LABELS: f32 = 72.0;

/// What a tool does, in words for while it runs and for after.
struct Verb {
    glyph: &'static Icon,
    does: &'static str,
    did: &'static str,
}

fn verb(tool: &str) -> Option<Verb> {
    let (glyph, does, did): (&'static Icon, _, _) = match tool {
        "shell" | "bash" => (&shared::CONSOLE, "Running", "Ran"),
        "read" => (&shared::GLASSES, "Reading", "Read"),
        "write" => (&shared::PLUS, "Writing", "Wrote"),
        "edit" | "patch" | "apply_patch" | "multiedit" => (&shared::PENCIL_LINE, "Changing", "Changed"),
        "glob" | "grep" | "list" | "search" | "codesearch" => {
            (&shared::MAGNIFYING_GLASS_MENU, "Searching for", "Searched for")
        }
        "webfetch" => (&shared::GLOBE, "Opening", "Opened"),
        "websearch" => (&shared::GLOBE, "Searching the web for", "Searched the web for"),
        "question" => (&shared::HELP, "Asking you:", "Asked you:"),
        "subagent" | "task" => (&shared::BRANCH_OUT, "Starting", "Started"),
        "skill" => (&shared::POST_SKILL, "Loading the skill", "Loaded the skill"),
        "todowrite" | "todo" => (&shared::CHECKLIST, "Updating its list", "Updated its list"),
        "canvas_show" | "display_open" => (&shared::OUTLINE_BROWSER_ANNOTATE, "Showing you", "Showed you"),
        "canvas_close" | "display_close" => (&shared::OUTLINE_BROWSER_ANNOTATE, "Closing", "Closed"),
        "canvas_read" => (&shared::EYE, "Reading your terminal", "Read your terminal"),
        "canvas_look" | "display_look" => (&shared::EYE, "Looking at your display", "Looked at your display"),
        _ => {
            let tool = ours::tool(tool)?;
            (tool.glyph, tool.does, tool.did)
        }
    };
    Some(Verb { glyph, does, did })
}

/// What the step is about, when its title doesn't say it.
fn about(store: &Store, step: &Step) -> String {
    if let Some(about) = ours::about(store, step) {
        return about;
    }
    if !step.title.trim().is_empty() {
        return step.title.trim().to_owned();
    }
    let said = |key: &str| step.input.get(key).and_then(|value| value.as_str());
    let question = step.input.pointer("/questions/0/question").and_then(|value| value.as_str());
    let keys = ["description", "file", "path", "command", "pattern", "query", "url", "name"];
    let found = keys.into_iter().find_map(said).or(question).unwrap_or_default();
    found.lines().next().unwrap_or_default().to_owned()
}

/// What the step is about, or at least its tool.
pub(crate) fn name(store: &Store, step: &Step) -> String {
    let about = about(store, step);
    if about.is_empty() { step.tool.replace('_', " ") } else { about }
}

/// Such as "Read docs/rooms.md".
pub(crate) fn words(store: &Store, step: &Step, goes: Goes) -> String {
    let about = about(store, step);
    let named = name(store, step);
    // The title of a command says already what it does.
    let titled = !step.title.trim().is_empty() && step.input.get("command").is_some_and(|it| *it != *step.title);
    let verb = match (goes, verb(&step.tool)) {
        (Goes::Failed, _) => return format!("Failed: {named}"),
        (Goes::BrokeOff, _) => return format!("Cut off: {named}"),
        (Goes::Stopped, _) => return format!("Stopped: {named}"),
        (Goes::Refused, _) if step.tool == "question" => return format!("You didn't answer: {named}"),
        (Goes::Refused, _) if step.said.as_deref().is_some_and(|said| types::said_with_redo(said).is_some()) => {
            return format!("You asked the agent to redo this: {named}");
        }
        (Goes::Refused, _) => return format!("You rejected this: {named}"),
        (Goes::Denied, _) => return format!("Not allowed: {named}"),
        _ if titled => return about,
        (_, None) => step.tool.replace('_', " "),
        (Goes::Runs, Some(verb)) => verb.does.to_owned(),
        (Goes::Done, Some(verb)) => ours::tool(&step.tool).map_or(verb.did, |tool| ours::did(step, &tool)).to_owned(),
    };
    if about.is_empty() { verb.trim_end_matches(':').to_owned() } else { format!("{verb} {about}") }
}

/// The three dots of a step that runs.
pub(crate) fn dots(look: &Look) -> El {
    let dot = |at| el().size(4.0, 4.0).radius(2.0).fill(look.muted).looping(motion::runs(at));
    row().shrink_by(0.0).gap(3.0).items_center().children((0..3).map(dot))
}

pub(crate) fn step<H: ConversationHost>(s: &H, d: &Drawing, reply: &Reply, step: &Step, goes: Goes) -> El {
    let look = s.look();
    let key = step_fold(&d.session, &step.id);
    let room = s.conversation().room(&d.session);
    let failed = matches!(goes, Goes::Failed | Goes::BrokeOff);
    let (color, glyph) = match verb(&step.tool) {
        _ if failed => (look.failed, &shared::CIRCLE_EXCLAMATION),
        Some(verb) => (look.muted, verb.glyph),
        None => (look.muted, &shared::MCP),
    };
    let counts =
        step.changes.iter().fold((0, 0), |(added, removed), change| (added + change.added, removed + change.removed));
    let runs = goes == Goes::Runs;
    let open = room.is_open(&key);
    let words = look::plain(&words(s.store(), step, goes));
    let line = row()
        .key(key.clone())
        .role("button")
        .label(words.clone())
        .expanded(open)
        .focusable(true)
        .w_full()
        .min_h(dense(look, size::LOW))
        .px(space::XS)
        .gap(space::S)
        .items_center()
        .radius(corner::ROW)
        .hover(look.hover)
        .ring(look)
        .child(icon(glyph, size::SMALL_SIGN).color(color))
        .child(rune::text(words).font(text::SMALL).color(color).truncate().shrink().min_w(0.0))
        .children((counts != (0, 0)).then(|| lines(look, Some(counts))))
        .children(runs.then(|| dots(look)))
        .on_press({
            let (session, key, changes) = (d.session.clone(), key.clone(), step.changes.clone());
            move |s: &mut H, _: &mut Tx| toggle(s, &session, &key, &changes)
        });
    // Why it failed stands there without a click.
    let why = match goes {
        Goes::Stopped => None,
        Goes::Denied => {
            // Another agent may answer here by now.
            let agent = reply.agent.as_deref().unwrap_or(&d.agent);
            let is_thread = s.store().family.parent(&d.session).is_some();
            Some(denied(agent, &s.store().agent_name(&d.session, agent), &step.tool, is_thread))
        }
        // What the app said in their place isn't their word.
        Goes::Refused => own_words(step).map(quoted),
        _ => step.error.as_deref().filter(|_| !open).and_then(|error| error.lines().next()).map(str::to_owned),
    };
    let why = why.or_else(|| ours::falls_short(step).filter(|_| !open));
    let why = why.map(|why| {
        let why = rune::text(look::plain(&why)).font(text::SMALL).color(look.muted).selectable(true).wrap_anywhere();
        row().w_full().pl(space::XS + size::SMALL_SIGN + space::S).child(why.max_w(text::MEASURE).shrink().min_w(0.0))
    });
    let inside = room.draws(&key).then(|| details(s, d, &reply.id, step, &key));
    col().w_full().child(line).children(why).child(fold(format!("inside-{key}"), open, inside))
}

fn quoted(words: &str) -> String {
    format!("“{words}”")
}

/// What the user said when they refused `step`, without what the app said in their place.
fn own_words(step: &Step) -> Option<&str> {
    let said = step.said.as_deref()?;
    Some(types::said_with_redo(said).unwrap_or(said)).filter(|own| !own.is_empty())
}

/// Why the rules of the agent `role`, which is called `name`, don't allow a step, and what one can do. In a thread nobody can
/// pick another agent.
fn denied(role: &str, name: &str, tool: &str, is_thread: bool) -> String {
    let does = match tool {
        "shell" => "run this command",
        "edit" | "write" | "patch" => "change files",
        "read" | "glob" | "grep" => "read this",
        _ => "do this",
    };
    match role {
        "coordinator" => {
            format!("The Coordinator gives work to Workers and may not {does} itself. Ask it to start a task.")
        }
        _ if is_thread => format!("The agent {name} may not {does}."),
        _ => format!("The agent {name} may not {does}. In a channel you can pick another agent."),
    }
}

/// What the person answered to a question, as their own words. `asks`: the question stands above, because no step says it.
pub(crate) fn answer(look: &Look, step: &Step, asks: bool) -> El {
    let questions = step.input.get("questions").and_then(|all| all.as_array()).into_iter().flatten();
    let questions: Vec<&str> = questions.filter_map(|one| one.get("question")?.as_str()).collect();
    let asked = (asks && !questions.is_empty()).then(|| {
        let words = rune::text(look::plain(&questions.join(" · "))).font(text::PROSE).color(look.text);
        row().w_full().child(words.selectable(true).wrap_anywhere().max_w(text::MEASURE).shrink().min_w(0.0))
    });
    let you = rune::text("You").font(text::NAME).color(look.tint("You").name).nowrap().shrink_by(0.0);
    let said = rune::text(look::plain(step.said.as_deref().unwrap_or_default())).font(text::PROSE).color(look.text);
    let said = said.selectable(true).wrap_anywhere().max_w(text::MEASURE).shrink().min_w(0.0);
    let said = row().w_full().gap(space::S).py(space::XS).child(you).child(said);
    col().w_full().children(asked).child(said)
}

/// Such as "+12 −3".
pub(crate) fn lines(look: &Look, counts: Option<(u32, u32)>) -> El {
    let number = |words: String, color| rune::text(words).font(text::SMALL).color(color).nowrap();
    let row = row().shrink_by(0.0).gap(space::XS);
    match counts {
        Some((added, removed)) => {
            row.child(number(format!("+{added}"), look.done)).child(number(format!("\u{2212}{removed}"), look.failed))
        }
        None => row,
    }
}

fn toggle<H: ConversationHost>(s: &mut H, session: &str, key: &str, changes: &[Change]) {
    let now = s.clock();
    let room = s.conversation_mut().room_mut(session);
    room.toggle(key, now);
    if room.is_open(key) {
        let patches = changes.iter().filter_map(|change| change.patch.as_deref());
        let files: Vec<_> = patches.flat_map(rune_kit::diff::parse).collect();
        if !files.is_empty() {
            room.diffs.insert(key.to_owned(), DiffState::new(files));
        }
    }
}

fn details<H: ConversationHost>(s: &H, d: &Drawing, reply: &str, step: &Step, key: &str) -> El {
    let look = s.look();
    let mut parts: Vec<El> = Vec::new();
    let is_ours = ours::tool(&step.tool).is_some();
    let says = if is_ours { ours::says(s.store(), step) } else { Vec::new() };
    for (at, (label, words)) in says.into_iter().enumerate() {
        // In a column of its own no word of an agent can stand where the labels are.
        let label = rune::text(label).font(text::SMALL).color(look.muted).nowrap().w(LABELS).shrink_by(0.0);
        let words = rune::text(look::plain(words)).font(text::SMALL).color(look.text).selectable(true).wrap_anywhere();
        let line = row().key(format!("{key}-says-{at}")).w_full().gap(space::S).items_start();
        parts.push(line.child(label).child(words.grow(1.0).max_w(text::MEASURE).min_w(0.0)));
    }
    if let Some(command) = step.input.get("command").and_then(|command| command.as_str()) {
        parts.push(code(look, &format!("{key}-command"), &format!("$ {command}")));
    } else if let Some(prompt) = step.input.get("prompt").and_then(|prompt| prompt.as_str()) {
        parts.push(code(look, &format!("{key}-prompt"), prompt));
    } else if verb(&step.tool).is_none() && !step.input.is_null() {
        let input = serde_json::to_string_pretty(&step.input).expect("a value can be written");
        parts.push(code(look, &format!("{key}-input"), &input));
    }
    let room = s.conversation().room(&d.session);
    if let Some(diff) = room.diffs.get(key) {
        parts.push(changes(s, d, key, diff));
    } else if let Some(content) = step.input.get("content").and_then(|content| content.as_str()) {
        parts.push(code(look, &format!("{key}-content"), content));
    } else if is_ours {
        // The rest of it is for the agent.
        let answer = ours::answer(step).filter(|_| step.state == StepState::Done);
        parts.extend(answer.map(|answer| code(look, &format!("{key}-output"), &answer)));
    } else if !step.output.trim().is_empty() {
        parts.push(code(look, &format!("{key}-output"), step.output.trim_end()));
    }
    if let Some(error) = &step.error {
        parts.push(code(look, &format!("{key}-error"), error));
    }
    if !step.files.is_empty() {
        parts.push(files(s, d, (reply, Some(step)), &step.files));
    }
    if parts.is_empty() {
        parts.push(rune::text("Nothing more is known about this step.").font(text::SMALL).color(look.muted));
    }
    col().w_full().pt(space::XS).pb(space::S).gap(space::XS).children(parts)
}

/// The address of the file called `name` out of `step`, when that is a file in `directory`, the folder of the project.
fn in_project(name: &str, step: &Step, directory: &str) -> Option<String> {
    let root = directory.trim_end_matches('/');
    let path = match name.strip_prefix('/') {
        Some(_) => name.strip_prefix(root)?.strip_prefix('/')?,
        // OpenCode's own tool names it from there on. Any other can call what it made as it likes.
        None if step.tool == "read" => name,
        None => return None,
    };
    // A link can't lead there.
    if path.is_empty()
        || [root, path].iter().any(|part| part.contains([':', '\\']))
        || path.split('/').any(|part| part == "..")
    {
        return None;
    }
    Some(format!("{root}/{path}").replace('%', "%25").replace('#', "%23"))
}

/// The files that came with the message, or out of its step. One opens with a click when something can show it, and
/// otherwise says why not.
pub(crate) fn files<H: ConversationHost>(
    s: &H,
    d: &Drawing,
    (message, step): (&str, Option<&Step>),
    files: &[Attachment],
) -> El {
    let look = s.look();
    let how = match s.settings().file_links {
        FileLinks::Dialog => Beside::Over,
        FileLinks::Display => Beside::Tab,
    };
    let id = step.map(|step| &*step.id);
    let directory = s.store().session(&d.session).map_or("", |session| &session.directory);
    let file = |(at, file): (usize, &Attachment)| {
        // A tool names it by its whole path.
        let name = file.name.trim().rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or(&file.mime);
        let picture = file.is_picture();
        // A tool's file as it is now, like a link to it. A picture stays the one of the message, with the others there.
        let there = step.and_then(|step| in_project(file.name.trim(), step, directory));
        let there = there.filter(|_| !picture || file.data.is_none());
        let glyph = if picture { &shared::PHOTO } else { &shared::FILE_DOCUMENT };
        let words = rune::text(name.to_owned()).font(text::SMALL).color(look.text).truncate();
        let chip = row()
            .max_w_full()
            .h(if picture { dense(look, size::LOW) } else { size::LOW })
            .px(space::S)
            .gap(space::XS)
            .items_center()
            .radius(corner::ROW)
            .fill(look.raised)
            .child(icon(glyph, size::SMALL_SIGN).color(look.muted))
            .child(words.shrink().min_w(0.0));
        let place =
            Attached { session: d.session.to_string(), message: message.to_owned(), step: id.map(str::to_owned), at };
        let known = place.name(file);
        let pictures = &s.conversation().pictures.small;
        // Until it was asked for, its place is kept, so that nothing jumps twice.
        let shown = match pictures.knows(&known) {
            true => pictures.draw(look, &known),
            false => (picture && file.data.is_some()).then(|| look::small::empty(look)),
        };
        let chip = shown.unwrap_or(chip).key(format!("attached-{message}-{}-{at}", id.unwrap_or_default()));
        // It asks for itself while its row is drawn, also when it can't be shown: then nobody tries again.
        let chip = if picture && file.data.is_some() {
            let gone = known.clone();
            chip.help(name.to_owned())
                .on_mount(move |s: &mut H, _: &mut Tx| draws_picture(s, &known, Some(place.clone())))
                .on_unmount(move |s: &mut H, _: &mut Tx| draws_picture(s, &gone, None))
        } else {
            chip
        };
        if let (None, Err(why)) = (&there, file.shows()) {
            return chip.help(why.to_owned());
        }
        let item = Item::Attached {
            session: d.session.to_string(),
            message: message.to_owned(),
            step: id.map(str::to_owned),
            at,
        };
        chip.role("button")
            .label(format!("Show {name}"))
            .focusable(true)
            // Whoever clicks only looks, and goes on writing where they were.
            .keyboard_focus_only()
            .preserve_focus_on_press(true)
            .hover(look.selected)
            .press_scale(motion::PRESSED)
            .ring(look)
            .on_press(move |s: &mut H, tx: &mut Tx| {
                let Item::Attached { session, .. } = &item else { unreachable!("it was made above") };
                match &there {
                    Some(link) => s.follow(session, link, None, false, tx),
                    None => s.show(item.clone(), how, tx),
                }
            })
    };
    row().w_full().flex_wrap().gap(space::XS).children(files.iter().enumerate().map(file))
}

/// Words of a program, as they came. Like code in a message, the box is as wide as its longest line needs.
fn code(look: &Look, key: &str, words: &str) -> El {
    let count = words.lines().count();
    let left = count.saturating_sub(LINES);
    let shown: String = match left {
        0 => words.to_owned(),
        _ => words.lines().skip(left).collect::<Vec<_>>().join("\n"),
    };
    let more = (left > 0)
        .then(|| rune::text(format!("{left} lines before these are left out")).font(text::SMALL).color(look.muted));
    let words = rune::text(look::plain(&shown)).font(text::CODE).color(look.text).selectable(true).wrap_anywhere();
    col()
        .key(key.to_owned())
        .w_full()
        .max_w(crate::view::room_for(&shown))
        .max_h(HIGH)
        .scroll(rune::ScrollSpec::default())
        .padding(space::S)
        .gap(space::XS)
        .radius(corner::ROW)
        .fill(look.sunken)
        .children(more)
        .child(words.w_full())
}

fn changes<H: ConversationHost>(s: &H, d: &Drawing, key: &str, diff: &DiffState) -> El {
    const FILE: f32 = size::ROW;
    let lines = |file: &rune_kit::diff::FileDiff| file.hunks.iter().map(|hunk| hunk.lines.len() + 1).sum::<usize>();
    let high =
        diff.files().iter().map(|file| FILE + (lines(file) - 1) as f32 * text::CODE.line_px()).sum::<f32>() + space::S;
    let (get, at) = ((d.session.clone(), key.to_owned()), (d.session.clone(), key.to_owned()));
    let view = DiffView::new(
        move |s: &H| s.conversation().diff(&get.0, &get.1),
        move |s: &mut H| s.conversation_mut().diff_mut(&at.0, &at.1),
    );
    let view = view.key(format!("{key}-diff")).header_height(FILE).code_font(text::CODE).build(s, &d.kit);
    col()
        .w_full()
        .h(high.min(HIGH))
        .radius(corner::ROW)
        .clip_rounded(corner::ROW)
        .border(size::LINE, s.look().line)
        .child(view.grow(1.0).min_h(0.0).w_full())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link can't lead there, so the content of the message is shown.
    #[test]
    fn a_folder_with_a_colon_in_its_name_has_no_links_to_its_files() {
        let step = Step { tool: "read".into(), ..Step::default() };
        for name in ["docs/pier.pdf", "/work/pier: old/docs/pier.pdf"] {
            assert_eq!(in_project(name, &step, "/work/pier: old"), None, "{name}");
        }
        assert_eq!(in_project("docs/pier.pdf", &step, "/work").as_deref(), Some("/work/docs/pier.pdf"));
    }
}
