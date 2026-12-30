//! The page: a section for each kind of line, dense rows, and at the end what the limits can't prevent.

use std::collections::{BTreeMap, BTreeSet};

use look::{Look, Mark, Ringed, corner, size, space, text};
use rune::{El, Tx, col, el, row, spacer};
use rune_kit::{Switch, TextInput};
use serde_json::json;
use types::{AGENTS_TOKEN, ProjectCommand, Reach, Secret, Setup};

use crate::found::{EnvrcState, Found, Kind, PassState, Source, Trouble};
use crate::write::{self, Block};
use crate::{Run, State, ToolsHost, change, change_all, decide, known, rules, secretish};

pub const REACHES: [(Reach, &str, &str); 4] = [
    (Reach::Freely, "freely", "Allow"),
    (Reach::LookOnly, "look", "Read-only"),
    (Reach::AlwaysAsk, "ask", "Ask"),
    (Reach::Never, "never", "Block"),
];

/// The least room of what a tool is called and how it is, beside how far agents may go with it.
const NAMED: f32 = 280.0;

/// What the limits are worth, in plain words. The judge in `team/config/setups/judge.ts` is what they describe.
const LIMITS: &[&str] = &[
    "Reading a command's text is a help against mistakes, not a wall. Two limits are firm. A tool that is set to \"Block\" is replaced by a program that only says no, wherever a command calls it by its name. And a secret that isn't set here isn't handed over.",
    "Before a command runs, the app looks in its text for the tools above and for what your settings deny: also behind `sudo`, `sh -c`, a full path, a pipe or a second line. When the text doesn't say what will run, it asks. A variable further back isn't seen: `B=main; git push origin $B` passes a denial of `git push * main`.",
    "It doesn't look into files. An agent can write a script and run it, and nothing in that script is compared with these limits. The same goes for recipes, for code in other languages such as Python, and for programs that start others by themselves, such as `make`, `tmux` or `git` with a pager of its own. Such a script can read and change whatever you can, also the folders of this app with its sign-ins.",
    "What stands on this page changes only here. When a program changes the file behind it, nothing is taken over, and you are asked. While the app is off, a program could also change what the app remembers, and then nobody notices. Only a sandbox around agents' commands would prevent all of that.",
    "No agent may use the program that runs the agents, `opencode`, because it acts as you: an agent could answer its own requests with it. Nor may it use `projectile-committing-phone`, because a phone that it connects could do the same. A script that starts one of them by its full path still gets around that, and so does a script in `package.json` that does, or a program that finds the password by itself, such as `Service.discover()` in `bun -e`.",
    "Agents have no tool to read the conversations of other projects, write to them or start one there. But their commands run as you, so a program could still read files of other projects.",
    "The stricter rule always wins. When a thread asks for everything, it also asks for a tool that is allowed here, and \"Allow always\" on a request doesn't change what is set here.",
    "Secrets are hidden in what a command prints, as they are and in the forms that programs print by themselves, such as hex and Base64. That is against accidents: changed in another way, or in pieces, they show. An agent can still read every secret its thread was given, and could write it to a file or send it somewhere.",
    "An automation isn't given secrets, because what it prints can't be kept clean of them. Their variables aren't set there. It is asked for once, when it is made, and goes on also when its tool is limited later. Only one that a Worker made is held back once its task ended.",
    "Agents use `pass-cli` with their own sign-in, and never with yours: a command that calls it by its path or names its variables is refused, and one that starts a clean shell for it is asked for. One that hides its name, and a script that calls it by its full path, aren't seen.",
    "While a secret can't be read, no command of an agent runs in the project. And files that an allowed `.envrc` loads count at once when they change, without being allowed again.",
];

fn page<'a, H: ToolsHost>(s: &'a H, home: Option<&str>) -> Page<'a, H> {
    Page { s, look: s.look(), home: home.map(str::to_owned), setup: setup_of(s, home), found: found_of(s, home) }
}

/// The section with the secrets alone, for its scenes.
pub(crate) fn secrets_of<H: ToolsHost>(s: &H, home: Option<&str>) -> El {
    page(s, home).secrets()
}

/// The section with the variables alone, for its scene.
pub(crate) fn variables_of<H: ToolsHost>(s: &H, home: Option<&str>) -> El {
    page(s, home).variables()
}

/// The page for all projects, or for the project in the folder `home`.
pub fn view<H: ToolsHost>(s: &H, home: Option<&str>) -> El {
    let look = s.look();
    let page = page(s, home);
    let about = "Tools, secrets, variables, commands and rules for agents.";
    let whose = if home.is_none() { " They are for all projects, and each project can have its own." } else { "" };
    let about = words(format!("{about}{whose}"), text::BODY, look.muted).w_full().wrap();
    let above = [about].into_iter().chain(page.differs()).chain(page.troubles());
    let above = Some(col().w_full().gap(space::L).children(above));
    let sections = [
        ("held", 300.0, page.held()),
        ("tools", 700.0, Some(page.tools())),
        ("variables", 260.0, Some(page.variables())),
        ("secrets", 320.0, Some(page.secrets())),
        ("commands", 320.0, Some(page.commands())),
        ("worktrees", 260.0, Some(page.worktrees())),
        ("switches", 260.0, page.switches()),
        ("rules", 320.0, Some(rules::section_of(s, home))),
        ("share", 200.0, Some(page.share())),
        ("limits", 320.0, Some(page.limits())),
    ];
    let parts = sections
        .into_iter()
        .filter_map(|(key, about, content)| Some(look::Part { key: format!("setup-{key}"), about, content: content? }));
    let parts = parts.collect();
    let scrolls = look::page(look, s.pages(), H::pages, "setup-scroll", above, None, parts);
    col()
        .key("setup-page")
        .w_full()
        .h_full()
        .fill(look.chat)
        .child(page.heading())
        .child(look::line_across(look))
        .child(scrolls.min_h(0.0))
}

fn setup_of<H: ToolsHost>(s: &H, home: Option<&str>) -> Setup {
    home.map_or_else(|| s.setups().general.clone(), |home| s.setups().of(home))
}

fn found_of<'a, H: ToolsHost>(s: &'a H, home: Option<&str>) -> Option<&'a Result<Found, String>> {
    let folder = home.map(str::to_owned).or_else(|| s.anywhere())?;
    s.tools().about(&folder)
}

struct Page<'a, H> {
    s: &'a H,
    look: &'a Look,
    home: Option<String>,
    /// What holds here, the general lines with the project's own.
    setup: Setup,
    found: Option<&'a Result<Found, String>>,
}

/// Where a line of a project comes from.
#[derive(Clone, Copy, PartialEq)]
enum From {
    /// The page is for all projects, so nothing needs to be said.
    Here,
    General,
    Own,
}

/// The button that writes `block`, and whether that was done.
pub(crate) fn written<H: ToolsHost>(s: &H, home: Option<&str>, block: Block, button: El) -> El {
    let done = s.tools().wrote.as_ref().is_some_and(|(at, what)| Some(at.as_str()) == home && *what == block);
    let said = done.then(|| words("AGENTS.md has it.".into(), text::SMALL, s.look().muted));
    row().items_center().gap(space::S).child(button).children(said)
}

impl<H: ToolsHost> Page<'_, H> {
    fn own(&self) -> Option<&Setup> {
        self.home.as_ref().and_then(|home| self.s.setups().projects.get(home))
    }

    fn from(&self, own: impl Fn(&Setup) -> bool) -> From {
        match (&self.home, self.own()) {
            (None, _) => From::Here,
            (Some(_), Some(setup)) if own(setup) => From::Own,
            (Some(_), _) => From::General,
        }
    }

    fn found(&self) -> Option<&Found> {
        self.found.and_then(|found| found.as_ref().ok())
    }

    fn heading(&self) -> El {
        let look = self.look;
        let title = match &self.home {
            None => "Environment of all projects".to_owned(),
            Some(home) => format!("Environment of {}", self.s.store().projects.name(home)),
        };
        let mut line = row().w_full().h(size::HEADING).shrink_by(0.0).items_center().gap(space::S).px(space::XL);
        if let Some(home) = &self.home {
            line = line.child(look::project(look, self.s.store().projects.name(home), 26.0));
        }
        line.child(rune::text(title).role("heading").font(text::HEADING).color(look.text).truncate())
    }

    /// What keeps the setup from working now.
    fn troubles(&self) -> Option<El> {
        let look = self.look;
        let said: Vec<String> = match self.found {
            Some(Ok(found)) => found.problems.clone(),
            Some(Err(problem)) => vec![problem.clone()],
            None => Vec::new(),
        };
        if said.is_empty() {
            return None;
        }
        let lines = said.into_iter().map(|problem| words(problem, text::BODY, look.text).wrap_anywhere());
        Some(self.alert("setup-problems", lines.collect()))
    }

    /// Something else wrote into the setup: the user drops that or takes it over.
    fn differs(&self) -> Option<El> {
        let differs = self.s.differs()?;
        let look = self.look;
        let back = small_button(look, "put-back", "Leave mine").on_press(|s: &mut H, _: &mut Tx| {
            s.put_back();
            s.tools_mut().asked.clear();
        });
        let keep = differs.can_stay.then(|| {
            small_button(look, "keep-it", "Take it over").on_press(|s: &mut H, _: &mut Tx| {
                s.keep_it();
                s.tools_mut().asked.clear();
            })
        });
        let small = |says: String| words(says, text::SMALL, look.muted).w_full().wrap_anywhere();
        let says = words(differs.says.clone(), text::BODY, look.text).w_full().wrap_anywhere();
        // The first ones are in the sentence already.
        let listed = differs.listed();
        let listed = listed.iter().skip(if listed.len() > 8 { 0 } else { listed.len() }).cloned().map(small);
        let about = "Did you edit the file yourself? Then take it over. If not, a program did, maybe one that an agent started. All that it wrote is in ~/.config/projectile-committing/setups.outside.json until you decide.";
        let buttons = row().gap(space::S).child(back).children(keep);
        let lines = [says].into_iter().chain(listed).chain([small(about.into()), buttons]);
        Some(self.alert("setup-differs", lines.collect()))
    }

    /// Automations of ended tasks: only the user lets them go on.
    fn held(&self) -> Option<El> {
        let look = self.look;
        let home = self.home.as_ref()?;
        let held = &self.found()?.held;
        let rows = held.iter().map(|one| {
            let goal = one.goal.as_ref().map_or("a task that was removed".into(), |goal| format!("the task \"{goal}\""));
            let kind = match (one.kind, &one.to) {
                (Kind::Shell, _) => "A command",
                (Kind::Code, _) => "A script",
                (Kind::Prompt, Some(_)) => "A message to a conversation",
                (Kind::Prompt, None) => "A message that starts a new conversation each time. An empty one is still made at each run, until you delete this",
            };
            let about = format!("{kind}, {}. Made for {goal}. {}", one.when, one.why);
            let runs = words(one.runs.clone(), text::CODE, look.text).w_full().wrap_anywhere();
            let id = one.id.clone();
            let buttons = if self.s.tools().deleting.as_ref() == Some(&one.id) {
                let home = home.clone();
                let delete = small_button(look, &format!("delete-for-good-{id}"), "Delete it for good").on_press({
                    let id = id.clone();
                    move |s: &mut H, _: &mut Tx| decide(s, &home, "delete_automation", json!({ "id": id }))
                });
                let keep = small_button(look, &format!("keep-automation-{id}"), "Keep it")
                    .on_press(|s: &mut H, _: &mut Tx| s.tools_mut().deleting = None);
                let asks = words("This can't be undone.".into(), text::SMALL, look.waits).nowrap();
                row().items_center().gap(space::S).child(asks).child(delete).child(keep)
            } else {
                let (home, saw) = (home.clone(), json!({ "id": id, "runs": one.runs, "to": one.to, "when": one.when, "why": one.why, "mark": one.mark }));
                let go = small_button(look, &format!("let-go-{id}"), "Let it go on")
                    .on_press(move |s: &mut H, _: &mut Tx| decide(s, &home, "let_go", saw.clone()));
                let key = format!("delete-automation-{id}");
                let delete = small_button(look, &key, "Delete it")
                    .on_press(move |s: &mut H, _: &mut Tx| s.tools_mut().deleting = Some(id.clone()));
                row().items_center().gap(space::S).child(go).child(delete)
            };
            col()
                .key(format!("held-{}", one.id))
                .w_full()
                .gap(space::XS)
                .child(words(one.name.clone(), text::BODY, look.text).w_full().wrap_anywhere())
                .child(words(about, text::SMALL, look.muted).w_full().wrap_anywhere())
                .child(col().w_full().fill(look.sunken).radius(corner::ROW).padding(space::S).child(runs))
                .child(buttons)
        });
        let about = "Workers made them for tasks that ended since, or that were given less. They don't run until you let them. One that was running just then goes to its end.";
        (!held.is_empty()).then(|| self.section("Automations that are held back", about, rows.collect(), None))
    }

    fn alert(&self, key: &str, lines: Vec<El>) -> El {
        let look = self.look;
        let bar = el().w(3.0).h_full().shrink_by(0.0).fill(look.failed);
        let inside = col().grow(1.0).min_w(0.0).gap(space::XS).padding(space::M).children(lines);
        row().key(key.to_owned()).role("alert").w_full().fill(look.sunken).radius(corner::ROW).child(bar).child(inside)
    }

    fn tools(&self) -> El {
        let rows = known::names(&self.setup).into_iter().map(|name| self.tool(&name));
        let add = self.add("tool", &[("tool", "Another command, such as docker", 1.0)], |s, home| {
            let name = s.tools().fields.text("tool").to_owned();
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c)) {
                return Err("A command's name has letters, digits, dots and dashes.".into());
            }
            change(s, home, |setup| {
                setup.tools.entry(name).or_insert(Reach::AlwaysAsk);
            });
            Ok(())
        });
        let about = "What agents may do with each. \"Read-only\" lets them read and asks for everything else. A tool that you add starts with \"Ask\".";
        self.section("Command-line tools", about, rows.collect(), Some(add))
    }

    fn tool(&self, name: &str) -> El {
        let look = self.look;
        let known = known::of(name);
        let reach = known::reach(&self.setup, name);
        let trouble = self.found().and_then(|found| found.trouble(name));
        let tool = self.found().and_then(|found| found.tool(name));
        let installed = tool.as_ref().and_then(|tool| tool.installed.as_ref());
        let mut state = row().items_center().gap(space::S).shrink_by(0.0);
        if let Some(version) = installed.and_then(|it| it.version.as_ref()) {
            state = state.child(words(version.clone(), text::SMALL, look.muted));
        }
        state = match &trouble {
            Some(Trouble::Missing) => state.child(look::mark(look, Mark::Quiet, "not installed")),
            Some(Trouble::Old(oldest)) => {
                state.child(look::mark(look, Mark::Waits, &format!("too old, needs {oldest}")))
            }
            Some(Trouble::SignedOut) => state.child(look::mark(look, Mark::Failed, "signed out")),
            None => match installed.map(|it| it.signed_in) {
                Some(Some(true)) => state.child(look::mark(look, Mark::Done, "signed in")),
                // Only where there is a sign-in to know of.
                Some(None) if known.is_some_and(|known| known.sign_in.is_some()) => {
                    state.child(look::mark(look, Mark::Quiet, "sign-in unknown"))
                }
                _ => state,
            },
        };
        let signed_out = trouble == Some(Trouble::SignedOut);
        let renew = self.found().filter(|_| signed_out).and_then(|found| found.renew(name));
        let sign_in = known.and_then(|known| known.sign_in.clone()).filter(|_| signed_out && renew.is_none());
        if let Some(command) = sign_in {
            let says = format!("Opens a terminal with `{command}`");
            let by_hand = format!("run `{command}` in a terminal of your own");
            let run = Run { name: format!("Sign in to {name}"), command, by_hand };
            let button = small_button(look, &format!("sign-in-{name}"), "Sign in").help(says);
            state = state.child(button.on_press(move |s: &mut H, tx: &mut Tx| s.terminal(run.clone(), tx)));
        }
        let from = self.from(|own| own.tools.contains_key(name));
        let about = known.map_or("Added by you", |known| known.about.as_str());
        let what = row()
            .grow(1.0)
            .flex_basis(NAMED)
            .min_w(0.0)
            .items_center()
            .gap(space::S)
            .child(words(name.to_owned(), text::CODE, look.text).nowrap())
            .child(words(about.to_owned(), text::SMALL, look.muted).truncate().shrink())
            .child(state);
        let reaches = row()
            .max_w_full()
            .items_center()
            .gap(space::S)
            .children(self.origin(from, &format!("tool-{name}"), {
                let name = name.to_owned();
                move |setup: &mut Setup| {
                    setup.tools.remove(&name);
                }
            }))
            .child(self.reaches(name, reach));
        // In a narrow column how far agents may go stands below the name.
        let first = row().w_full().flex_wrap().items_center().gaps(space::XS, space::S).child(what);
        let first = first.child(spacer()).child(reaches);
        let more = match (reach, known) {
            (Reach::LookOnly, Some(known)) => Some(format!("Reads without asking: {}", known.looks())),
            (Reach::LookOnly, None) => {
                Some("The app doesn't know which of its commands only read, so it asks for each.".into())
            }
            (Reach::Freely, Some(known)) => {
                known.always_says.as_ref().map(|says| format!("Always asks: {}", says.replace('`', "")))
            }
            _ => None,
        };
        let more = more.map(|more| words(more, text::SMALL, look.muted).w_full().wrap());
        let renew = renew.map(|says| words(says.replace('`', ""), text::SMALL, look.waits).w_full().wrap());
        self.line(&format!("tool-{name}"))
            .child(col().w_full().gap(space::XS).child(first).children(renew).children(more))
    }

    /// The four levels beside each other.
    fn reaches(&self, name: &str, now: Reach) -> El {
        let look = self.look;
        let cells = REACHES.map(|(reach, key, label)| {
            let (home, tool) = (self.home.clone(), name.to_owned());
            let on = reach == now;
            let cell = row()
                .key(format!("reach-{name}-{key}"))
                .role("radio")
                .label(format!("{name}: {label}"))
                .a11y_selected(on)
                .focusable(true)
                .ring(look)
                .h(size::LOW)
                .px(space::S)
                .center()
                .radius(corner::ROW)
                .hover(look.selected)
                .child(words(label.to_owned(), text::SMALL, if on { look.on_fill } else { look.muted }).nowrap());
            let cell = if on { cell.fill(look.accent) } else { cell };
            cell.on_press(move |s: &mut H, _: &mut Tx| {
                change(s, home.as_deref(), |setup| {
                    setup.tools.insert(tool.clone(), reach);
                });
            })
        });
        row()
            .key(format!("reaches-{name}"))
            .role("radiogroup")
            .label(format!("What agents may do with {name}"))
            .shrink_by(0.0)
            .padding(2.0)
            .gap(2.0)
            .radius(corner::ROW)
            .fill(look.sunken)
            .children(cells)
    }

    fn variables(&self) -> El {
        let look = self.look;
        let mut rows: Vec<El> = self.envrc().into_iter().collect();
        for (name, value) in &self.setup.variables {
            let from = self.from(|own| own.variables.contains_key(name));
            let warning = secretish::variable(name, value).then(|| {
                let says = "This looks like a secret, and it is stored where everybody at this computer can read it. Put it into Proton Pass and set its place under \"Secrets\".";
                words(says.into(), text::SMALL, look.waits).w_full().wrap()
            });
            let line = self.pair(&format!("variable-{name}"), name, value, from, true);
            rows.push(col().key(format!("variable-{name}-all")).w_full().child(line).children(warning));
        }
        rows.extend(self.left_out(
            |general| general.variables.keys().chain(general.secrets.keys()).cloned().collect(),
            |own| &own.without_variables,
            "variable",
        ));
        let add = self.add(
            "variable",
            &[("variable-name", "NAME", 0.6), ("variable-value", "Value, not for secrets", 1.0)],
            |s, home| {
                let fields = &s.tools().fields;
                let (name, value) = (named(fields.text("variable-name"))?, fields.text("variable-value").to_owned());
                change(s, home, |setup| {
                    setup.secrets.remove(&name);
                    setup.without_variables.remove(&name);
                    setup.variables.insert(name, value);
                });
                Ok(())
            },
        );
        let about = "Every command of an agent has them. They are stored and shown as they are, so put passwords and keys under \"Secrets\".";
        self.section("Variables", about, rows, Some(add))
    }

    fn envrc(&self) -> Option<El> {
        let look = self.look;
        self.home.as_ref()?;
        let envrc = self.found()?.envrc.as_ref()?;
        let file = envrc.file.clone().unwrap_or_default();
        let (mark, says) = match envrc.state {
            EnvrcState::None => return None,
            EnvrcState::Loaded => (Mark::Done, "Allowed. Its variables are in every command."),
            EnvrcState::Blocked => (
                Mark::Waits,
                "Not allowed yet, so its variables are missing. Read it, then allow it. The app never does that by itself.",
            ),
            EnvrcState::Missing => (Mark::Failed, "`direnv` isn't installed, so its variables are missing."),
        };
        let line = self
            .line("envrc")
            .child(words(file.rsplit('/').next().unwrap_or_default().to_owned(), text::CODE, look.text).nowrap())
            .child(look::mark(look, mark, says).wrap().shrink().min_w(0.0))
            .child(spacer());
        if envrc.state != EnvrcState::Blocked {
            return Some(line);
        }
        let (Some(content), Some(mark)) = (&envrc.text, &envrc.mark) else {
            let says = "It is too long to be shown here, or it isn't text, so it can't be allowed.";
            let says = words(says.into(), text::SMALL, look.waits).w_full().wrap();
            return Some(col().w_full().gap(space::XS).child(line).child(says));
        };
        let sees = (file.clone(), mark.clone());
        // One that changed since is read again.
        if self.s.tools().reading.as_ref() != Some(&sees) {
            let read = small_button(look, "envrc-read", "Read and allow");
            return Some(
                line.child(read.on_press(move |s: &mut H, _: &mut Tx| s.tools_mut().reading = Some(sees.clone()))),
            );
        }
        let (shown, odd) = plain(content);
        let careful = (odd > 0).then(|| {
            let says = format!("Careful: signs in this file that are no plain text: {odd}. They stand here as \\u{{…}}, because they could hide what the file does. Letters with accents look like that too.");
            words(says, text::SMALL, look.waits).w_full().wrap()
        });
        let shown = words(shown, text::CODE, look.text).w_full().wrap_anywhere();
        let shown =
            col().key("envrc-text").w_full().fill(look.sunken).radius(corner::ROW).padding(space::S).child(shown);
        let home = self.found()?.home.clone();
        let input = json!({ "file": file, "mark": mark });
        let allow = small_button(look, "envrc-allow", "Allow just this").on_press(move |s: &mut H, _: &mut Tx| {
            s.tools_mut().reading = None;
            decide(s, &home, "allow_envrc", input.clone());
        });
        let close =
            small_button(look, "envrc-close", "Not now").on_press(|s: &mut H, _: &mut Tx| s.tools_mut().reading = None);
        let about = format!(
            "This is all of {file}. Once you allow it, it runs before each command of an agent here, as you. When it changes, you are asked again, but not when a file changes that it loads."
        );
        let about = words(about, text::SMALL, look.muted).w_full().wrap_anywhere();
        let buttons = row().gap(space::S).child(allow).child(close);
        Some(col().w_full().gap(space::XS).child(line).children(careful).child(shown).child(about).child(buttons))
    }

    fn secrets(&self) -> El {
        let mut rows: Vec<El> = Vec::new();
        for (name, secret) in &self.setup.secrets {
            let from = self.from(|own| own.secrets.contains_key(name));
            rows.push(self.pair(&format!("secret-{name}"), name, secret.reference(), from, true));
        }
        let add = self.add(
            "secret",
            &[("secret-name", "NAME", 0.6), ("secret-place", "pass://vault/item/field", 1.0)],
            |s, home| {
                let fields = &s.tools().fields;
                let (name, place) = (named(fields.text("secret-name"))?, fields.text("secret-place").to_owned());
                let secret = match Secret::try_from(place) {
                    Ok(secret) => secret,
                    Err(problem) => {
                        // It may be the secret itself, so it doesn't stay on the screen.
                        s.tools_mut().fields.clear(&["secret-place"]);
                        return Err(format!("Nothing was stored: {problem}."));
                    }
                };
                change(s, home, |setup| {
                    setup.variables.remove(&name);
                    setup.without_variables.remove(&name);
                    setup.secrets.insert(name, secret);
                });
                Ok(())
            },
        );
        let about = "Only where each one is in Proton Pass. The app reads it when a thread starts and never stores or shows it. Agents have a sign-in of their own there, which the page \"Set up\" makes. It opens what stands here and nothing else.";
        let add = col().w_full().gap(space::XS).children(self.sign_in()).child(add).children(self.agents_token());
        self.section("Secrets", about, rows, Some(add))
    }

    /// How it is with the agents' sign-in at Proton Pass. When something is missing, the way to the page that makes one stands
    /// here, before a secret that nobody can read stops every command.
    fn sign_in(&self) -> Option<El> {
        let look = self.look;
        let Found { pass, home, .. } = self.found()?;
        let fields = &self.s.tools().fields;
        let adds = ["secret-name", "secret-place"].iter().any(|name| !fields.text(name).is_empty());
        let needed = adds || !self.setup.secrets.is_empty();
        let small = |says: String, color| words(says, text::SMALL, color).w_full().wrap_anywhere();
        let closed: Vec<&str> = self
            .setup
            .secrets
            .iter()
            .filter(|(_, secret)| pass.is_closed(secret.reference()))
            .map(|(name, _)| name.as_str())
            .collect();
        let stops = "no command of an agent runs where a secret is set";
        let warns = match pass.state {
            PassState::Works if !closed.is_empty() => {
                let closed = closed.join(", ");
                format!(
                    "Agents can't open {closed} yet, and until then {stops}. One click on the page \"Set up\" opens what your projects name."
                )
            }
            PassState::Works if pass.soon => {
                let ends = pass.ends.as_deref().unwrap_or("a day soon");
                format!(
                    "The agents' sign-in at Proton Pass ends on {ends}. After that, {stops}. The page \"Set up\" makes a new one."
                )
            }
            PassState::Works => {
                let until = pass.ends.as_ref().map_or_else(
                    || {
                        "When it ends isn't known. It lasts as long as you chose when you made it, such as 3 months."
                            .to_owned()
                    },
                    |ends| format!("It ends on {ends}. The project's timeline says so a week before."),
                );
                let says = small(format!("The agents' sign-in at Proton Pass works. {until}"), look.muted);
                return Some(col().key("pass-works").w_full().gap(space::XS).child(says));
            }
            _ if !needed => {
                let says = "Agents aren't signed in to Proton Pass. They need that once you add a secret.";
                return Some(small(says.into(), look.muted).key("pass-later"));
            }
            _ => {
                let why = pass.why.as_deref().unwrap_or_default();
                format!("{why} Until this is done, {stops}. The page \"Set up\" does it.")
            }
        };
        let waits = !self.s.tools().deciding.is_empty();
        let set_up =
            small_button(look, "set-up-pass", "Set up").on_press(|s: &mut H, tx: &mut Tx| s.go(host::Place::SetUp, tx));
        let check = small_button(look, "check-pass", if waits { "Checking…" } else { "Check" });
        let home = home.clone();
        let check = check.on_press(move |s: &mut H, _: &mut Tx| {
            // One at a time.
            if s.tools().deciding.is_empty() {
                decide(s, &home, "check_sign_in", json!({}));
            }
        });
        let last = "If you saved the agents' sign-in yourself, press \"Check\". The app then tries whether it is there and works, with your own sign-in at Proton Pass, and doesn't show it.";
        let last = words(last.into(), text::SMALL, look.muted).grow(1.0).min_w(0.0).wrap();
        let last = row().w_full().items_center().gap(space::S).child(set_up).child(check).child(last);
        let warns = words(warns, text::BODY, look.waits).w_full().wrap_anywhere();
        let lead = col().key("pass-lead").role("group").w_full().gap(space::S).py(space::S);
        Some(lead.child(warns).child(last))
    }

    /// Where the agents' own sign-in for Proton Pass is. There is one for all projects.
    fn agents_token(&self) -> Option<El> {
        if self.home.is_some() {
            return None;
        }
        let look = self.look;
        let set = self.s.setups().agents_token.as_ref();
        let place = set.map_or(AGENTS_TOKEN, |set| set.reference());
        let back = set.is_some().then(|| {
            icon(look, "remove-token", "Back to the usual place", "×")
                .on_press(|s: &mut H, _: &mut Tx| change_all(s, |setups| setups.agents_token = None))
        });
        let line = self
            .line("token")
            .child(words("The agents' sign-in".into(), text::BODY, look.text).nowrap())
            .child(words(place.to_owned(), text::CODE, look.muted).truncate().shrink())
            .child(spacer())
            .children(back);
        let hint = "Another place for it: pass://vault/item/field";
        let other = self.add("token", &[("token-place", hint, 1.0)], |s, _| {
            let place = Secret::try_from(s.tools().fields.text("token-place").to_owned()).map_err(|problem| {
                // It may be the token itself, so it doesn't stay on the screen.
                s.tools_mut().fields.clear(&["token-place"]);
                format!("Nothing was stored: {problem}.")
            })?;
            change_all(s, |setups| setups.agents_token = Some(place));
            Ok(())
        });
        let when = words("The app reads it from there.".into(), text::SMALL, look.muted);
        Some(col().w_full().pt(space::S).child(line).child(when).child(other))
    }

    fn commands(&self) -> El {
        let look = self.look;
        let mut rows: Vec<El> = Vec::new();
        for (name, command) in &self.setup.commands {
            let from = self.from(|own| own.commands.contains_key(name));
            let line = self.pair(&format!("command-{name}"), &format!("/{name}"), &command.run, from, true);
            let warning = secretish::text(&command.run).then(|| {
                words("This looks like it holds a secret. Commands are stored as they are. Use a variable under \"Secrets\".".into(), text::SMALL, look.waits).w_full().wrap()
            });
            let about = words(command.about.clone(), text::SMALL, look.muted).w_full().wrap();
            rows.push(col().key(format!("command-{name}-all")).w_full().child(line).child(about).children(warning));
        }
        rows.extend(self.left_out(
            |general| general.commands.keys().cloned().collect(),
            |own| &own.without_commands,
            "command",
        ));
        let recipes = self.found().filter(|_| self.home.is_some()).into_iter().flat_map(|found| &found.commands);
        for recipe in recipes
            .filter(|command| command.from == Source::Justfile && !self.setup.commands.contains_key(&command.name))
        {
            let line = self
                .line(&format!("recipe-{}", recipe.name))
                .child(words(format!("/{}", recipe.name), text::CODE, look.text).nowrap())
                .child(words(recipe.about.clone(), text::SMALL, look.muted).truncate().shrink())
                .child(spacer())
                .child(look::badge(look, "justfile"));
            rows.push(line);
        }
        let fields = [
            ("command-name", "name", 0.4),
            ("command-run", "What it runs, such as just light", 1.0),
            ("command-about", "What it does", 0.8),
        ];
        let add = self.add("command", &fields, |s, home| {
            let fields = &s.tools().fields;
            let name = fields.text("command-name").trim_start_matches('/').to_owned();
            let (run, about) = (fields.text("command-run").to_owned(), fields.text("command-about").to_owned());
            if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || "_-:".contains(c)) {
                return Err("The name stands behind the slash, so it has only letters, digits and dashes.".into());
            }
            if run.is_empty() {
                return Err("What should it run?".into());
            }
            let about = if about.is_empty() { format!("Runs {run}") } else { about };
            change(s, home, |setup| {
                setup.without_commands.remove(&name);
                setup.commands.insert(name, ProjectCommand { about, run });
            });
            Ok(())
        });
        let about = "You start them with a slash in the text box, and agents know them, too. Recipes of a `justfile` are there by themselves.";
        self.section("Commands", about, rows, Some(add))
    }

    fn worktrees(&self) -> El {
        let look = self.look;
        let list = |key: &'static str,
                    title: &str,
                    now: &Option<Vec<String>>,
                    of: fn(&mut Setup) -> &mut Option<Vec<String>>,
                    own: bool| {
            let from = self.from(|_| own);
            let lines = now.iter().flatten().enumerate().map(|(index, command)| {
                let (home, commands) = (self.home.clone(), now.clone().unwrap_or_default());
                let take = icon(look, &format!("{key}-remove-{index}"), "Take it out", "×").on_press(
                    move |s: &mut H, _: &mut Tx| {
                        let mut left = commands.clone();
                        left.remove(index);
                        change(s, home.as_deref(), |setup| *of(setup) = Some(left));
                    },
                );
                let warning =
                    secretish::text(command).then(|| look::mark(look, Mark::Waits, "looks like it holds a secret"));
                self.line(&format!("{key}-{index}"))
                    .child(words(command.clone(), text::CODE, look.text).truncate().shrink())
                    .children(warning)
                    .child(spacer())
                    .child(take)
            });
            let origin = self.origin(from, key, move |setup| *of(setup) = None);
            let top = row()
                .w_full()
                .items_center()
                .gap(space::S)
                .pt(space::S)
                .child(words(title.to_owned(), text::NAME, look.text))
                .child(spacer())
                .children(origin);
            let none = now.as_ref().is_none_or(Vec::is_empty).then(|| words("Nothing".into(), text::SMALL, look.muted));
            let commands = now.clone().unwrap_or_default();
            let add = self.add(
                key,
                if key == "made" {
                    &[("made", "Such as bun install", 1.0)]
                } else {
                    &[("removed", "Such as just clean", 1.0)]
                },
                move |s, home| {
                    let command = s.tools().fields.text(key).to_owned();
                    if command.is_empty() {
                        return Err("What should it run?".into());
                    }
                    let all = commands.iter().cloned().chain([command]).collect();
                    change(s, home, |setup| *of(setup) = Some(all));
                    Ok(())
                },
            );
            col()
                .key(format!("worktree-{key}"))
                .w_full()
                .gap(space::XS)
                .child(top)
                .children(none)
                .children(lines)
                .child(add)
        };
        let own = self.own();
        let rows = vec![
            list(
                "made",
                "After one is made",
                &self.setup.worktree_made,
                |setup| &mut setup.worktree_made,
                own.is_some_and(|own| own.worktree_made.is_some()),
            ),
            list(
                "removed",
                "Before one is removed",
                &self.setup.worktree_removed,
                |setup| &mut setup.worktree_removed,
                own.is_some_and(|own| own.worktree_removed.is_some()),
            ),
        ];
        let about = "Commands that run in each new copy of the project (Git worktree), one after the other. When one fails, the copy isn't used, and you see what it said.";
        self.section("Separate copies", about, rows, None)
    }

    /// MCP servers and skills. There is nothing to show before the plugin says which there are.
    fn switches(&self) -> Option<El> {
        let found = self.found()?;
        let servers = found.servers.iter().map(|server| {
            self.switch(
                "server",
                &server.name,
                &server.name,
                "MCP server",
                server.on,
                |setup| &mut setup.servers,
                |setup| &setup.servers,
            )
        });
        let skills = found.skills.iter().map(|skill| {
            self.switch(
                "skill",
                &skill.id,
                &skill.name,
                "Skill",
                skill.on,
                |setup| &mut setup.skills,
                |setup| &setup.skills,
            )
        });
        let rows: Vec<El> = servers.chain(skills).collect();
        (!rows.is_empty()).then(|| {
            self.section("MCP servers and skills", "Which of those on this computer agents may use.", rows, None)
        })
    }

    #[expect(clippy::too_many_arguments, reason = "servers and skills differ in each of them")]
    fn switch(
        &self,
        kind: &str,
        id: &str,
        name: &str,
        what: &str,
        found: bool,
        of: fn(&mut Setup) -> &mut BTreeMap<String, bool>,
        set: fn(&Setup) -> &BTreeMap<String, bool>,
    ) -> El {
        let look = self.look;
        // What was just switched counts before the plugin has looked again.
        let on = set(&self.setup).get(id).copied().unwrap_or(found);
        let from = self.from(|own| set(own).contains_key(id));
        let (home, key, line) = (self.home.clone(), format!("{kind}-{id}"), id.to_owned());
        let back = line.clone();
        let toggle = Switch::new(on).key(format!("switch-{key}")).label(name.to_owned()).hide_label().on_toggle(
            move |s: &mut H| {
                change(s, home.as_deref(), |setup| {
                    of(setup).insert(line.clone(), !on);
                });
            },
        );
        self.line(&key)
            .child(words(name.to_owned(), text::BODY, look.text).truncate().shrink())
            .child(words(what.to_owned(), text::SMALL, look.muted).nowrap())
            .child(spacer())
            .children(self.origin(from, &key, move |setup| {
                of(setup).remove(&back);
            }))
            .child(toggle.build(&look.kit()))
    }

    /// The button that writes what is nobody's secret into the project.
    fn share(&self) -> El {
        let look = self.look;
        let Some(home) = self.home.clone() else { return el() };
        let setup = self.setup.clone();
        let home_now = home.clone();
        let button =
            look::button(look, "write-setup", "Write into AGENTS.md").on_press(move |s: &mut H, _: &mut Tx| {
                s.write(&home, Block::Setup, write::setup(&setup));
            });
        let about = "Writes the commands, and what a separate copy needs, into the project for others who work there. No variables, no secrets and no limits.";
        self.section("For others", about, vec![written(self.s, Some(&home_now), Block::Setup, button)], None)
    }

    fn limits(&self) -> El {
        let look = self.look;
        let open = self.s.tools().limits;
        let says = if open { "Less" } else { "What they can't prevent" };
        let more = small_button(look, "limits", says)
            .expanded(open)
            .on_press(|s: &mut H, _: &mut Tx| s.tools_mut().limits ^= true);
        let lines = LIMITS.iter().filter(|_| open);
        let lines = lines.map(|limit| words((*limit).replace('`', ""), text::SMALL, look.muted).w_full().wrap());
        let about = "These limits prevent mistakes, not attacks. An agent that hides what it does in a script can get around them.";
        self.section("Limits", about, lines.collect(), Some(row().child(more)))
    }

    fn section(&self, title: &str, about: &str, rows: Vec<El>, add: Option<El>) -> El {
        section(self.look, title, about, rows, add)
    }

    fn line(&self, key: &str) -> El {
        line(self.look, key)
    }

    /// A name with what belongs to it, and what can be done with the line.
    fn pair(&self, key: &str, name: &str, value: &str, from: From, removable: bool) -> El {
        let look = self.look;
        let line = self
            .line(key)
            .child(words(name.to_owned(), text::CODE, look.text).nowrap())
            .child(words(value.to_owned(), text::CODE, look.muted).truncate().shrink())
            .child(spacer());
        let name = name.trim_start_matches('/').to_owned();
        let kind = key.split('-').next().unwrap_or_default().to_owned();
        let home = self.home.clone();
        match from {
            From::Own => line.children(self.origin(from, key, move |setup| take_out(setup, &kind, &name))),
            From::Here if removable => line.child(icon(look, &format!("remove-{key}"), "Take it out", "×").on_press(
                move |s: &mut H, _: &mut Tx| {
                    change(s, None, |setup| take_out(setup, &kind, &name));
                },
            )),
            From::General => line.child(words("from all projects".into(), text::SMALL, look.muted)).child(
                icon(look, &format!("without-{key}"), "This project does without it", "×").on_press(
                    move |s: &mut H, _: &mut Tx| {
                        change(s, home.as_deref(), |setup| {
                            let without = if kind == "command" {
                                &mut setup.without_commands
                            } else {
                                &mut setup.without_variables
                            };
                            without.insert(name.clone());
                        });
                    },
                ),
            ),
            From::Here => line,
        }
    }

    /// The general lines that this project does without, to bring them back.
    fn left_out(
        &self,
        general: fn(&Setup) -> Vec<String>,
        without: fn(&Setup) -> &BTreeSet<String>,
        kind: &'static str,
    ) -> Vec<El> {
        let look = self.look;
        let there = general(&self.s.setups().general);
        let out = self.own().map(without).into_iter().flatten().filter(|name| there.contains(name));
        let rows = out.map(|name| {
            let (home, line) = (self.home.clone(), name.clone());
            let back =
                small_button(look, &format!("back-{kind}-{name}"), "Restore").on_press(move |s: &mut H, _: &mut Tx| {
                    change(s, home.as_deref(), |setup| {
                        let without =
                            if kind == "command" { &mut setup.without_commands } else { &mut setup.without_variables };
                        without.remove(&line);
                    });
                });
            self.line(&format!("without-line-{kind}-{name}"))
                .child(words(name.clone(), text::CODE, look.muted).nowrap())
                .child(words("Not used in this project".into(), text::SMALL, look.muted))
                .child(spacer())
                .child(back)
        });
        rows.collect()
    }

    /// Says that a line is the project's own, with the way back to the general one.
    fn origin(&self, from: From, key: &str, back: impl Fn(&mut Setup) + 'static) -> Vec<El> {
        let look = self.look;
        match from {
            From::Here => Vec::new(),
            From::General => vec![words("from all projects".into(), text::SMALL, look.muted).nowrap()],
            From::Own => {
                let home = self.home.clone();
                let button = icon(look, &format!("back-{key}"), "Back to the one from all projects", "↺")
                    .on_press(move |s: &mut H, _: &mut Tx| change(s, home.as_deref(), &back));
                vec![look::badge(look, "this project"), button]
            }
        }
    }

    /// Fields for a new line, and what is wrong with what was typed.
    fn add(
        &self,
        key: &'static str,
        fields: &[(&'static str, &str, f32)],
        take: impl Fn(&mut H, Option<&str>) -> Result<(), String> + 'static,
    ) -> El {
        let look = self.look;
        let kit = look.kit();
        let names: Vec<&'static str> = fields.iter().map(|(name, ..)| *name).collect();
        let home = self.home.clone();
        let act = std::rc::Rc::new(move |s: &mut H| {
            let done = take(s, home.as_deref());
            let state = s.tools_mut();
            state.wrong = done.err().map(|problem| (key, problem));
            if state.wrong.is_none() {
                state.fields.clear(&names);
            }
        });
        let state: &State = self.s.tools();
        let inputs = fields.iter().map(|&(name, hint, grow)| {
            let act = act.clone();
            let input = TextInput::new(&state.fields.edit(name))
                .label(hint.to_owned())
                .placeholder(hint.to_owned())
                .width(None)
                .on_edit(move |s: &mut H| s.tools_mut().fields.edit_mut(name))
                .on_submit(move |s: &mut H, _: &mut Tx| act(s))
                .build(&kit)
                .key(format!("field-{name}"));
            el().grow(grow).flex_basis(0.0).min_w(0.0).child(input)
        });
        let press = act.clone();
        let button = look::button(look, &format!("add-{key}"), if key == "token" { "Use it" } else { "Add" })
            .on_press(move |s: &mut H, _: &mut Tx| press(s));
        let wrong = state.wrong.as_ref().filter(|(about, _)| *about == key);
        let wrong =
            wrong.map(|(_, problem)| words(problem.clone(), text::SMALL, look.failed).role("alert").w_full().wrap());
        let line = row().w_full().items_center().gap(space::S).pt(space::S).children(inputs).child(button);
        col().w_full().gap(space::XS).child(line).children(wrong)
    }
}

fn take_out(setup: &mut Setup, kind: &str, name: &str) {
    match kind {
        "variable" => drop(setup.variables.remove(name)),
        "secret" => drop(setup.secrets.remove(name)),
        "command" => drop(setup.commands.remove(name)),
        other => unreachable!("no line of the kind {other} is taken out"),
    }
}

/// The name of a variable, as a shell takes it.
fn named(name: &str) -> Result<String, String> {
    let fits = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if fits {
        Ok(name.to_owned())
    } else {
        Err("A variable's name has letters, digits and `_`, and doesn't begin with a digit.".into())
    }
}

/// An agent can write an `.envrc`, so everything in it that isn't plain text is shown as signs. Also says how many those were.
fn plain(text: &str) -> (String, usize) {
    let mut odd = 0;
    let mut shown = String::with_capacity(text.len());
    for sign in text.chars() {
        match sign {
            '\n' | ' '..='~' => shown.push(sign),
            '\t' => shown.push_str("    "),
            _ => {
                odd += 1;
                shown.extend(sign.escape_unicode());
            }
        }
    }
    (shown, odd)
}

pub(crate) fn section(look: &Look, title: &str, about: &str, rows: Vec<El>, add: Option<El>) -> El {
    let title = words(title.to_owned(), text::NAME, look.text).role("heading");
    let about = (!about.is_empty()).then(|| words(about.replace('`', ""), text::SMALL, look.muted).w_full().wrap());
    let head = col().w_full().gap(2.0).pb(space::S).child(title).children(about);
    let rows = rows.into_iter().flat_map(|row| [look::line_across(look), col().w_full().py(6.0).child(row)]);
    col().w_full().child(head).children(rows).children(add)
}

pub(crate) fn line(_: &Look, key: &str) -> El {
    row().key(format!("line-{key}")).w_full().min_h(size::LOW).items_center().gap(space::S)
}

pub(crate) fn words(words: String, style: rune::TextStyle, color: rune::Color) -> El {
    rune::text(words).font(style).color(color)
}

pub(crate) fn small_button(look: &Look, key: &str, says: &str) -> El {
    look::button(look, key, says).h(size::LOW).px(space::S)
}

/// A button with a sign on it.
pub(crate) fn icon(look: &Look, key: &str, says: &str, sign: &str) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(says.to_owned())
        .help(says.to_owned())
        .focusable(true)
        .ring(look)
        .size(size::LOW, size::LOW)
        .shrink_by(0.0)
        .center()
        .radius(corner::ROW)
        .hover(look.selected)
        .child(words(sign.to_owned(), text::BODY, look.muted))
}
