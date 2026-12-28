//! Comments on lines of a file or of a change. Each goes into the text box, which sends all of them as one message.

use host::Insert;
use look::{Look, size, space, text};
use rune::{El, KeyEvent, TextEdit, Tx, row};
use rune_kit::TextArea;

use crate::DisplayHost;

/// A comment that the user writes.
pub struct Writing {
    pub session: String,
    pub path: String,
    pub lines: (u32, u32),
    words: TextEdit,
}

/// Begins a comment on `lines`. One that has no words yet moves there.
pub fn begin<H: DisplayHost>(s: &mut H, session: &str, path: &str, lines: (u32, u32), tx: &mut Tx) {
    let lines = (lines.0.min(lines.1), lines.0.max(lines.1));
    let comment = &mut s.display_mut().comment;
    let words = match comment.take() {
        Some(before) if before.session == session => before.words,
        _ => TextEdit::default(),
    };
    *comment = Some(Writing { session: session.to_owned(), path: path.to_owned(), lines, words });
    tx.focus_next_in("comment-words", false);
}

/// Puts the comment into the text box of its session.
fn add<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    let Some(Writing { session, path, lines, words }) = s.display_mut().comment.take() else { return };
    let text = words.text.trim().to_owned();
    if !text.is_empty() {
        s.insert(&session, Insert::Comment { path, lines, text }, tx);
    }
}

/// Where the user writes the comment on something in `path`, when there is one.
pub fn bar<H: DisplayHost>(s: &H, session: &str, path: Option<&str>) -> Option<El> {
    let look: &Look = s.look();
    let comment = s.display().comment.as_ref()?;
    if comment.session != session || path.is_some_and(|path| path != comment.path) {
        return None;
    }
    let (first, last) = comment.lines;
    let name = comment.path.rsplit('/').next().unwrap_or(&comment.path);
    let about =
        if first == last { format!("{name}, line {first}") } else { format!("{name}, lines {first} to {last}") };
    let words = TextArea::new(&comment.words)
        .label("Comment")
        .rows(2)
        .placeholder("Comment for the agent")
        .on_edit(|s: &mut H| match &mut s.display_mut().comment {
            Some(comment) => &mut comment.words,
            None => unreachable!("the field is there only with a comment"),
        })
        .on_submit(|s: &mut H, tx: &mut Tx| add(s, tx))
        .on_key(|s: &mut H, ev: &KeyEvent, _: &mut Tx| {
            ev.key == rune::Key::Escape && s.display_mut().comment.take().is_some()
        })
        .build(&look.kit())
        .key("comment-words")
        .w_full();
    let button = look::button(look, "comment-add", "Add to message").fill(look.accent);
    let buttons = row()
        .w_full()
        .items_center()
        .gap(space::S)
        .child(rune::text(about).font(text::SMALL).color(look.muted).truncate().grow(1.0).min_w(0.0))
        .child(
            look::button(look, "comment-leave", "Cancel")
                .on_press(|s: &mut H, _: &mut Tx| s.display_mut().comment = None),
        )
        .child(button.on_press(|s: &mut H, tx: &mut Tx| add(s, tx)));
    let bar = rune::col().w_full().shrink_by(0.0).padding(space::S).gap(space::S).fill(look.side);
    let bar = bar.border(size::LINE, look.line).child(buttons).child(words);
    Some(bar.key("comment"))
}
