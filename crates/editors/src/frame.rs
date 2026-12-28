//! What all editors have in common: [`File`], one open file from reading to saving, and what is drawn around the editor.

use base64::Engine;
use look::{space, text};
use rune::{El, Tx, col, row};
use types::{Command, Refusal, Ticket, Update};

use crate::{Editor, EditorsHost};

/// Typing is saved once it rested this long, in seconds.
const REST: f64 = 0.8;

/// One file that is open in an editor. It holds two versions of the text: the one on disk, as far as is known, and the
/// one the user sees. When they differ, the user's is saved. When the one on disk changes, both are brought together.
pub struct File {
    editor: &'static dyn Editor,
    pub directory: String,
    pub path: String,
    stands: Stands,
    /// The text and the version on disk, as far as is known. The version is `None` when there is no file yet.
    base: (String, Option<String>),
    mine: String,
    /// Grows whenever [`Self::text`] changes by something other than [`Self::change`].
    turn: u64,
    /// What a view that is behind was last given, by turn. The newest one is [`Self::mine`].
    given: Vec<(u64, String)>,
    /// When the user last changed something that isn't saved.
    changed: Option<f64>,
    asked: Option<Asked>,
    /// It may have changed on disk.
    stale: bool,
    watched: bool,
    watch: Option<Ticket>,
    /// Why others' changes aren't noticed before the next save.
    blind: Option<String>,
    closing: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stands {
    /// It isn't here yet.
    Reads,
    /// It can't be opened, and why.
    Shut(String),
    /// It can be changed.
    Open,
    /// It can be changed, and isn't saved until the user tries again or changes more.
    Unsaved(String),
    /// Somebody else changed the same, or made something of it that the editor can't open. The user picks with
    /// [`File::keep`], and nothing is saved until then.
    Torn { why: String, theirs: String, version: String },
}

/// What the user picks when a file is [`Stands::Torn`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Mine,
    Theirs,
}

/// What went out and has no answer yet.
enum Asked {
    Read(Option<Ticket>),
    Write(Option<Ticket>, String),
}

impl Asked {
    fn is(&self, answered: Ticket) -> bool {
        let (Asked::Read(ticket) | Asked::Write(ticket, _)) = self;
        *ticket == Some(answered)
    }
}

impl File {
    pub(crate) fn open(editor: &'static dyn Editor, directory: &str, path: &str) -> File {
        File {
            editor,
            directory: directory.to_owned(),
            path: path.to_owned(),
            stands: Stands::Reads,
            base: (String::new(), None),
            mine: String::new(),
            turn: 0,
            given: Vec::new(),
            changed: None,
            asked: None,
            stale: true,
            watched: false,
            watch: None,
            blind: None,
            closing: false,
        }
    }

    /// A new file, which is written at once. If there is one already, the answer says so, and that one is read.
    pub(crate) fn create(editor: &'static dyn Editor, directory: &str, path: &str) -> File {
        let mut file = File::open(editor, directory, path);
        file.stale = false;
        file.mine = editor.blank();
        file
    }

    pub fn editor(&self) -> &'static dyn Editor {
        self.editor
    }

    pub fn stands(&self) -> &Stands {
        &self.stands
    }

    /// What the user sees. Empty until the file is here.
    pub fn text(&self) -> &str {
        &self.mine
    }

    /// Grows whenever [`Self::text`] changes by something other than [`Self::change`]. A view that has text of its own
    /// takes it again then.
    pub fn turn(&self) -> u64 {
        self.turn
    }

    /// Whether all that the user did is on disk.
    pub fn is_saved(&self) -> bool {
        self.stands != Stands::Reads && self.mine == self.base.0 && self.base.1.is_some()
    }

    /// Whether the user has it in front of them.
    pub fn is_open(&self) -> bool {
        matches!(self.stands, Stands::Open | Stands::Unsaved(_) | Stands::Torn { .. })
    }

    /// The user made `text` out of what [`Self::text`] was at `turn`. If somebody else's change came in since, both are
    /// brought together.
    pub fn change(&mut self, text: String, turn: u64, now: f64) {
        if let (Stands::Shut(why), (theirs, Some(version))) = (&self.stands, &self.base) {
            // A page sent it off just before somebody else made something of the file that can't be opened.
            self.stands = Stands::Torn { why: why.clone(), theirs: theirs.clone(), version: version.clone() };
            self.given.clear();
            self.mine = text;
            self.turn += 1;
            return;
        }
        assert!(self.is_open(), "{} was changed before it was open", self.path);
        assert!(turn <= self.turn, "a turn that wasn't yet");
        let from = self.given.iter().position(|(given, _)| *given == turn);
        self.given.drain(..from.unwrap_or(self.given.len()));
        if let Some((_, from)) = self.given.first() {
            // The view is behind what is here now.
            if *from == text {
                return;
            }
            match self.editor.merge(from, &text, &self.mine) {
                Ok(both) => {
                    self.given[0].1 = text;
                    self.give(both);
                    self.touched(now);
                }
                Err(why) => {
                    self.given.clear();
                    self.turn += 1;
                    self.mine = text;
                    let (theirs, version) = self.base.clone();
                    let version = version.expect("only a file on disk can have moved ahead of the view");
                    self.stands = Stands::Torn { why, theirs, version };
                }
            }
            return;
        }
        if text != self.mine {
            self.mine = text;
            self.touched(now);
        }
    }

    fn touched(&mut self, now: f64) {
        self.changed = Some(now);
        if let Stands::Unsaved(_) = self.stands {
            self.stands = Stands::Open;
        }
    }

    /// Replaces what the user sees.
    fn give(&mut self, text: String) {
        if text != self.mine {
            let before = std::mem::replace(&mut self.mine, text);
            self.given.push((self.turn, before));
            self.turn += 1;
        }
    }

    /// Saves without waiting for a pause, also what didn't save before.
    pub fn save(&mut self) {
        if let Stands::Unsaved(_) = self.stands {
            self.stands = Stands::Open;
        }
        self.changed = None;
    }

    /// Ends [`Stands::Torn`].
    pub fn keep(&mut self, keep: Keep) {
        let Stands::Torn { theirs, version, .. } = std::mem::replace(&mut self.stands, Stands::Open) else {
            panic!("{} has nothing to pick from", self.path)
        };
        if keep == Keep::Theirs {
            if let Err(why) = self.editor.check(&theirs) {
                self.stands = Stands::Shut(why);
            }
            self.give(theirs.clone());
        }
        self.base = (theirs, Some(version));
        self.changed = None;
    }

    /// Only a page can fail to start.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn shut(&mut self, why: String) {
        self.stands = Stands::Shut(why);
    }

    pub(crate) fn keep_open(&mut self) {
        self.closing = false;
    }

    /// Saves what isn't, and then is [`Self::is_closed`]. `Err` says why it has to stay.
    pub(crate) fn close(&mut self) -> Result<(), String> {
        match &self.stands {
            Stands::Torn { why, .. } => Err(why.clone()),
            Stands::Unsaved(why) => Err(format!("{} isn't saved: {why}", self.path)),
            _ => {
                self.save();
                self.closing = true;
                Ok(())
            }
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        let writes = matches!(self.asked, Some(Asked::Write(..)));
        let is_new = self.stands == Stands::Reads && !self.stale && self.asked.is_none();
        self.closing && !writes && !is_new && self.mine == self.base.0
    }

    /// Why a file that was closed has to be shown again. Says it once.
    pub(crate) fn comes_back(&mut self) -> Option<String> {
        let (Stands::Torn { why, .. } | Stands::Unsaved(why)) = &self.stands else { return None };
        std::mem::take(&mut self.closing).then(|| why.clone())
    }

    /// When [`Self::next`] has something to save.
    pub(crate) fn due(&self) -> Option<f64> {
        let waits = self.asked.is_none() && !self.is_saved() && self.stands == Stands::Open;
        self.changed.filter(|_| waits).map(|changed| changed + REST)
    }

    /// What is to be asked for now. Goes out before the next call of this, and [`Self::sent`] is told.
    pub(crate) fn next(&mut self, now: f64) -> Option<Command> {
        let (directory, path) = (self.directory.clone(), self.path.clone());
        // Watching starts first, so that no change falls between the two.
        if !std::mem::replace(&mut self.watched, true) {
            return Some(Command::Watch { directory, path });
        }
        if self.asked.is_some() {
            return None;
        }
        if std::mem::take(&mut self.stale) {
            self.asked = Some(Asked::Read(None));
            return Some(Command::Read { directory, path });
        }
        let is_new = self.stands == Stands::Reads && self.base.1.is_none();
        let rested = self.closing || self.changed.is_none_or(|changed| now >= changed + REST);
        let writes = is_new || self.stands == Stands::Open && !self.is_saved() && rested;
        writes.then(|| {
            self.changed = None;
            self.asked = Some(Asked::Write(None, self.mine.clone()));
            Command::Write { directory, path, text: self.mine.clone(), from: self.base.1.clone() }
        })
    }

    pub(crate) fn sent(&mut self, command: &Command, ticket: Ticket) {
        match (command, &mut self.asked) {
            (Command::Watch { .. }, _) => self.watch = Some(ticket),
            (Command::Read { .. }, Some(Asked::Read(place))) => *place = Some(ticket),
            (Command::Write { .. }, Some(Asked::Write(place, _))) => *place = Some(ticket),
            _ => unreachable!("{command:?} isn't from this file"),
        }
    }

    pub(crate) fn hear(&mut self, update: &Update) {
        match update {
            Update::FileChanged { directory, path } => {
                self.stale |= *directory == self.directory && *path == self.path;
            }
            // Changes may have been missed.
            Update::Connected => (self.stale, self.watched) = (self.stale || self.stands != Stands::Reads, false),
            Update::File { ticket, file, version } if self.answers(*ticket) => {
                self.asked = None;
                let data = file.data.as_deref().ok_or("its content didn't arrive".to_owned());
                let bytes = data.and_then(|data| {
                    base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .map_err(|odd| format!("it arrived broken: {odd}"))
                });
                match bytes.and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it isn't text".to_owned())) {
                    Ok(text) => self.arrived(text, version.clone()),
                    Err(why) => self.failed(why),
                }
            }
            Update::Written { ticket, version } if self.answers(*ticket) => {
                let Some(Asked::Write(_, text)) = self.asked.take() else { unreachable!("a read was written") };
                self.base = (text, Some(version.clone()));
                if self.stands == Stands::Reads {
                    self.stands = Stands::Open;
                }
            }
            Update::Refused { ticket, why } if self.watch == Some(*ticket) => {
                self.watch = None;
                self.blind = Some(why.words().to_owned());
            }
            Update::Refused { ticket, why } if self.answers(*ticket) => {
                match (self.asked.take(), why) {
                    // Whether it was written shows when it is read.
                    (Some(Asked::Write(..)), Refusal::Changed(_) | Refusal::Unsure(_)) => self.stale = true,
                    (_, why) => self.failed(why.words().to_owned()),
                }
            }
            _ => {}
        }
    }

    fn answers(&self, ticket: Ticket) -> bool {
        self.asked.as_ref().is_some_and(|asked| asked.is(ticket))
    }

    fn failed(&mut self, why: String) {
        match self.stands {
            Stands::Reads | Stands::Shut(_) => self.stands = Stands::Shut(why),
            _ => {
                // It may be gone. If it isn't, writing it as a new one is refused, and it is read again.
                self.base.1 = None;
                self.stands = Stands::Unsaved(why);
            }
        }
    }

    /// The file on disk is `theirs`.
    fn arrived(&mut self, theirs: String, version: String) {
        let checked = self.editor.check(&theirs);
        let untouched = matches!(self.stands, Stands::Reads | Stands::Shut(_)) || self.mine == self.base.0;
        if untouched || self.mine == theirs {
            self.stands = checked.map_or_else(Stands::Shut, |()| Stands::Open);
            self.give(theirs.clone());
            self.base = (theirs, Some(version));
            return;
        }
        if self.base.0 == theirs {
            self.base.1 = Some(version);
            if let Stands::Torn { .. } = self.stands {
                self.stands = Stands::Open;
            }
            return;
        }
        let merged = checked.and_then(|()| self.editor.merge(&self.base.0, &self.mine, &theirs));
        match merged {
            Ok(both) => {
                self.stands = Stands::Open;
                self.give(both);
                self.base = (theirs, Some(version));
            }
            Err(why) => self.stands = Stands::Torn { why, theirs, version },
        }
    }
}

/// What stands above the editor, and in its place when the file isn't open.
pub(crate) fn view<H: EditorsHost>(s: &H, file: &File, editor: impl FnOnce(&H) -> El) -> El {
    let look = s.look();
    let key = |what: &str| format!("{what}-{}/{}", file.directory, file.path);
    let all = col().key(key("editor")).w_full().h_full().fill(look.chat);
    let instead = |words: String| {
        let words = rune::text(words).font(text::BODY).color(look.muted);
        col().w_full().h_full().center().padding(space::XL).child(words)
    };
    let button = |what: &str, words: &str, act: fn(&mut File)| {
        let (directory, path) = (file.directory.clone(), file.path.clone());
        look::button(look, &key(what), words).fill(look.selected).on_press(move |s: &mut H, tx: &mut Tx| {
            s.editors_mut().file_mut(&directory, &path).into_iter().for_each(act);
            crate::poll(s, tx);
        })
    };
    let bar = |what: &str, words: String, buttons: Vec<El>| {
        let words = col().grow(1.0).min_w(0.0).child(rune::text(words).font(text::BODY).color(look.text));
        let bar = row().w_full().items_center().gap(space::S).px(space::L).py(space::S).fill(look.raised);
        let bar = bar.role("alert").child(words).children(buttons);
        col().key(key(what)).w_full().shrink_by(0.0).child(bar).child(look::line_across(look))
    };
    let above = match file.stands() {
        Stands::Reads => return all.child(instead(format!("Reading {}…", file.path))),
        Stands::Shut(why) => return all.child(instead(format!("{} can't be opened here: {why}", file.path))),
        Stands::Open => None,
        Stands::Unsaved(why) => {
            Some(bar("unsaved", format!("Not saved: {why}"), vec![button("again", "Try again", File::save)]))
        }
        Stands::Torn { why, .. } => {
            let mine = button("mine", "Keep mine", |file| file.keep(Keep::Mine));
            let theirs = button("theirs", "Take theirs", |file| file.keep(Keep::Theirs));
            Some(bar("torn", why.clone(), vec![mine, theirs]))
        }
    };
    let blind = file.blind.as_ref().map(|why| {
        bar("blind", format!("What others change in this file shows only after the next save: {why}"), Vec::new())
    });
    let editor = col().key(key("content")).w_full().grow(1.0).min_h(0.0).child(editor(s));
    all.children(blind).children(above).child(editor)
}

#[cfg(test)]
mod tests {
    use types::Attachment;

    use super::*;
    use crate::docs::Docs;

    /// A file on a disk that somebody else writes to as well, and what is on its way there.
    struct Disk {
        file: File,
        text: Option<String>,
        tickets: u64,
        now: f64,
    }

    impl Disk {
        fn new(text: Option<&str>) -> Disk {
            let file = File::open(&Docs, "/work", "a.md");
            Disk { file, text: text.map(str::to_owned), tickets: 0, now: 0.0 }
        }

        fn version(&self) -> Option<String> {
            self.text.as_ref().map(|text| format!("v:{text}"))
        }

        /// What the file asks for next, with its ticket.
        fn ask(&mut self) -> Option<(Command, Ticket)> {
            let command = self.file.next(self.now)?;
            self.tickets += 1;
            self.file.sent(&command, Ticket(self.tickets));
            Some((command, Ticket(self.tickets)))
        }

        /// Does as the adapter promises in `types::Command`.
        fn answer(&mut self, (command, ticket): (Command, Ticket)) {
            let refused = |why| Update::Refused { ticket, why };
            let update = match command {
                Command::Watch { .. } => return,
                Command::Read { .. } => match (&self.text, self.version()) {
                    (Some(text), Some(version)) => {
                        let data = base64::engine::general_purpose::STANDARD.encode(text);
                        let file = Attachment { name: "a.md".into(), mime: "text/markdown".into(), data: Some(data) };
                        Update::File { ticket, file, version }
                    }
                    _ => refused(Refusal::Failed("there is no such file".into())),
                },
                Command::Write { from, .. } if from != self.version() => refused(Refusal::Changed("changed".into())),
                Command::Write { text, .. } => {
                    self.text = Some(text);
                    Update::Written { ticket, version: self.version().unwrap() }
                }
                other => panic!("not for a file: {other:?}"),
            };
            self.file.hear(&update);
        }

        fn run(&mut self) {
            while let Some(asked) = self.ask() {
                self.answer(asked);
            }
        }

        fn rest(&mut self) {
            self.now += REST;
            self.run();
        }

        fn others(&mut self, text: &str) {
            self.text = Some(text.to_owned());
            self.file.hear(&Update::FileChanged { directory: "/work".into(), path: "a.md".into() });
        }

        fn typed(&mut self, text: &str) {
            let turn = self.file.turn();
            self.file.change(text.to_owned(), turn, self.now);
        }

        fn both(&self) -> (&str, &str) {
            (self.file.text(), self.text.as_deref().unwrap())
        }
    }

    const TEXT: &str = "one\n\ntwo\n\nthree\n";

    fn opened() -> Disk {
        let mut disk = Disk::new(Some(TEXT));
        disk.run();
        assert_eq!((disk.file.stands(), disk.file.text()), (&Stands::Open, TEXT));
        disk
    }

    #[test]
    fn typing_is_saved_when_it_rests() {
        let mut disk = opened();
        disk.typed("ONE\n");
        disk.run();
        assert_eq!(disk.both(), ("ONE\n", TEXT), "not while typing");
        assert_eq!(disk.file.due(), Some(REST));
        disk.rest();
        assert_eq!(disk.both(), ("ONE\n", "ONE\n"));
        assert!(disk.file.is_saved());
    }

    #[test]
    fn what_is_typed_while_it_saves_is_saved_next() {
        let mut disk = opened();
        disk.typed("a\n");
        disk.now += REST;
        let write = disk.ask().unwrap();
        disk.typed("ab\n");
        disk.answer(write);
        assert_eq!(disk.both(), ("ab\n", "a\n"));
        assert!(!disk.file.is_saved());
        disk.rest();
        assert_eq!(disk.both(), ("ab\n", "ab\n"));
    }

    #[test]
    fn a_change_by_somebody_else_shows() {
        let mut disk = opened();
        disk.others("new\n");
        disk.run();
        assert_eq!((disk.file.text(), disk.file.turn()), ("new\n", 2));
    }

    /// Whichever of the two comes first, and whether or not the window heard of it.
    #[test]
    fn two_changes_at_once_are_both_kept() {
        let (mine, theirs) = (TEXT.replace("one", "ONE"), TEXT.replace("three", "THREE"));
        let wanted = "ONE\n\ntwo\n\nTHREE\n";
        let mut heard = opened();
        heard.typed(&mine);
        heard.others(&theirs);
        heard.rest();
        assert_eq!(heard.both(), (wanted, wanted));

        let mut refused = opened();
        refused.typed(&mine);
        refused.text = Some(theirs);
        refused.rest();
        assert_eq!(refused.both(), (wanted, wanted));
    }

    #[test]
    fn the_same_lines_are_asked_about_and_nothing_is_written_meanwhile() {
        for (keep, wanted) in [(Keep::Mine, "MINE\n\ntwo\n\nthree\n!"), (Keep::Theirs, "THEIRS\n\ntwo\n\nthree\n")] {
            let mut disk = opened();
            disk.typed(&TEXT.replace("one", "MINE"));
            disk.others(&TEXT.replace("one", "THEIRS"));
            disk.rest();
            assert!(matches!(disk.file.stands(), Stands::Torn { .. }));
            disk.typed(&(TEXT.replace("one", "MINE") + "!"));
            disk.rest();
            assert_eq!(disk.text.as_deref().unwrap(), TEXT.replace("one", "THEIRS"));
            assert!(disk.file.close().is_err());
            disk.file.keep(keep);
            disk.rest();
            assert_eq!(disk.both(), (wanted, wanted));
        }
    }

    /// A web page hears of a change later than it happens.
    #[test]
    fn a_view_that_is_behind_loses_nothing() {
        let mut disk = opened();
        let behind = disk.file.turn();
        disk.others(&TEXT.replace("three", "THREE"));
        disk.run();
        disk.file.change(TEXT.replace("one", "O"), behind, disk.now);
        disk.file.change(TEXT.replace("one", "ONE"), behind, disk.now);
        assert_eq!(disk.file.text(), "ONE\n\ntwo\n\nTHREE\n");
        disk.rest();
        assert_eq!(disk.both().1, "ONE\n\ntwo\n\nTHREE\n");
        disk.others("all new\n");
        disk.run();
        disk.file.change("mine\n".into(), behind, disk.now);
        assert!(matches!(disk.file.stands(), Stands::Torn { theirs, .. } if theirs == "all new\n"));
        assert_eq!(disk.file.text(), "mine\n");
    }

    #[test]
    fn an_answer_that_was_lost_is_looked_up() {
        let mut disk = opened();
        disk.typed("new\n");
        disk.now += REST;
        let (command, ticket) = disk.ask().unwrap();
        disk.text = Some("new\n".into());
        disk.file.hear(&Update::Refused { ticket, why: Refusal::Unsure("the connection broke".into()) });
        assert!(matches!(command, Command::Write { .. }));
        disk.run();
        assert!(disk.file.is_saved());
    }

    #[test]
    fn a_failure_is_said_and_closing_waits() {
        let mut disk = opened();
        disk.typed("new\n");
        assert_eq!(disk.file.close(), Ok(()));
        assert!(!disk.file.is_closed());
        let (_, ticket) = disk.ask().expect("closing doesn't wait for a pause");
        disk.file.hear(&Update::Refused { ticket, why: Refusal::Failed("the disk is full".into()) });
        assert_eq!(disk.file.comes_back().as_deref(), Some("the disk is full"));
        assert_eq!(disk.file.comes_back(), None);
        assert!(disk.file.close().is_err() && !disk.file.is_closed());
        assert!(disk.ask().is_none(), "it doesn't try again and again");
        disk.file.save();
        assert_eq!(disk.file.close(), Ok(()));
        disk.run();
        assert!(disk.file.is_closed());
        assert_eq!(disk.both().1, "new\n");
    }

    #[test]
    fn a_new_file_never_replaces_one() {
        for (there, wanted) in [(None, Docs.blank()), (Some(TEXT), TEXT.to_owned())] {
            let mut disk = Disk::new(there);
            disk.file = File::create(&Docs, "/work", "a.md");
            disk.run();
            assert_eq!(disk.both(), (&*wanted, &*wanted));
            assert_eq!(disk.file.stands(), &Stands::Open);
        }
    }

    #[test]
    fn a_file_that_was_deleted_comes_back_when_the_user_wants() {
        let mut disk = opened();
        disk.others("");
        disk.text = None;
        disk.run();
        assert!(matches!(disk.file.stands(), Stands::Unsaved(_)));
        assert_eq!(disk.file.text(), TEXT);
        disk.file.save();
        disk.run();
        assert_eq!(disk.both().1, TEXT);
    }

    #[test]
    fn a_missing_file_and_one_that_is_no_text_stay_shut() {
        let mut disk = Disk::new(None);
        disk.run();
        assert_eq!(disk.file.stands(), &Stands::Shut("there is no such file".into()));
        let mut disk = Disk::new(Some(""));
        disk.ask();
        let (_, ticket) = disk.ask().unwrap();
        let file = Attachment { data: Some("//8=".into()), ..Attachment::default() };
        disk.file.hear(&Update::File { ticket, file, version: "1".into() });
        assert_eq!(disk.file.stands(), &Stands::Shut("it isn't text".into()));
        assert!(disk.ask().is_none());
    }
}
