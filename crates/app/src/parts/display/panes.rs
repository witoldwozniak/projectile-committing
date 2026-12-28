//! Draws the canvas: the files that the agent shows, side by side.

use display::{Along, Ask, Missing, Pane, Part};
use opencode_feature_files::image::is_svg;
use opencode_feature_files::markdown::{is_markdown, shows_rendered};
use opencode_feature_files::{SessionFiles, toggle_rendered, viewer};
use opencode_ui::palette::Pal;
use opencode_ui::palette::kit;
use opencode_ui::style::{HEADER_H, UI, UI_MED};
use rune::memo::layout_size;
use rune::{El, Tx, col, icon, row, spacer, text};
use rune_kit::{MinApplies, SplitAxis, SplitPane};
use rune_theme_opencode::icons;

use crate::app::App;
use crate::view::{button, icon_button};

/// The smallest a pane gets.
const PANE: (f32, f32) = (200.0, 120.0);
const DIVIDER: f32 = 1.0;

pub fn view(s: &App, p: &Pal) -> El {
    let session = s.here();
    let canvases = &s.display.state.canvases;
    let content = match (canvases.get(session), canvases.missing(session)) {
        (_, Some(Missing::NoPlugin)) => notice(
            p,
            "This server has no canvas",
            "Agents show files here with a plugin for OpenCode. README.md of this app says how to add it.",
        ),
        (None, Some(Missing::Failed(why))) => notice(p, "The canvas didn't load", why).child(button(
            p,
            "retry-canvas",
            "Try again",
            |s: &mut App, _: &mut Tx| super::read_canvas(s),
        )),
        (None, None) => col(),
        (Some(canvas), _) => match &canvas.root {
            Some(root) => col().child(tree(s, p, session, root)),
            None => notice(p, "Nothing here yet", "The agent shows documents, code and pictures here while you talk."),
        },
    };
    content.key("canvas").role("region").label("Canvas").w_full().h_full()
}

fn notice(p: &Pal, title: &str, words: &str) -> El {
    col()
        .center()
        .gap(8.0)
        .px(32.0)
        .child(text(title.to_owned()).font(UI_MED).color(p.muted))
        .child(text(words.to_owned()).font(UI).color(p.faint).wrap().max_w(360.0))
}

/// Where something stands on the canvas: from the left, from the top, how wide, how high.
type Area = [f32; 4];

/// The panes stand beside each other in one parent, and the dividers lie above them. Panes inside the parts of a split
/// would get a new parent when the agent splits the canvas, and lose the place that the person scrolled to.
fn tree(s: &App, p: &Pal, session: &str, root: &Part) -> El {
    let key = format!("canvas-panes-{session}");
    let base = col().key(key.clone()).w_full().h_full();
    // Known once the canvas was laid out, right after it's drawn first.
    let Some([width, height]) = layout_size(&key) else { return base };
    let mut panes = Vec::new();
    let dividers = part(s, p, session, root, [0.0, 0.0, width, height], &mut panes);
    base.children(panes).child(dividers.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
}

/// Puts the panes of `part` in `panes`, and returns its dividers.
fn part(s: &App, p: &Pal, session: &str, part: &Part, area: Area, panes: &mut Vec<El>) -> El {
    let split = match part {
        Part::Pane(pane) => {
            let [x, y, width, height] = area;
            panes.push(view_pane(s, p, session, pane).pin(Some(x), Some(y), None, None).w(width).h(height));
            return col();
        }
        Part::Split(split) => split,
    };
    let (axis, smallest) = match split.along {
        Along::Row => (SplitAxis::Horizontal, PANE.0),
        Along::Column => (SplitAxis::Vertical, PANE.1),
    };
    let ratio = s.display.state.canvases.ratio(session, split);
    let (ratio, first, second) = share(area, split.along, ratio, smallest);
    let first = self::part(s, p, session, &split.first, first, panes);
    let second = self::part(s, p, session, &split.second, second, panes);
    let (id, middle) = (split.id.clone(), split.id.clone());
    SplitPane::new(axis, ratio, first, second)
        .key(format!("split-{session}-{}", split.id))
        .min_sizes(smallest, smallest)
        .min_applies(MinApplies::Changes)
        .divider_width(DIVIDER)
        .tab_stop(true)
        .divider_color(p.border_muted)
        .on_change_tx(move |s: &mut App, ratio, tx| super::move_divider(s, &id, ratio, tx))
        .on_double_press_tx(move |s: &mut App, tx| super::move_divider(s, &middle, 0.5, tx))
        .build(&kit(p))
}

/// Splits `area` with a divider between both parts. Neither gets smaller than `smallest`, and both get half where that
/// doesn't fit. Returns the first part's share too.
fn share([x, y, width, height]: Area, along: Along, ratio: f32, smallest: f32) -> (f32, Area, Area) {
    let length = match along {
        Along::Row => width,
        Along::Column => height,
    };
    let length = (length - DIVIDER).max(0.0);
    let ratio = if length > 2.0 * smallest { ratio.clamp(smallest / length, 1.0 - smallest / length) } else { 0.5 };
    let first = length * ratio;
    let (second, rest) = (first + DIVIDER, length - first);
    match along {
        Along::Row => (ratio, [x, y, first, height], [x + second, y, rest, height]),
        Along::Column => (ratio, [x, y, width, first], [x, y + second, width, rest]),
    }
}

/// Whether `file` is text that the viewer can show formatted: Markdown, a drawing, a web page or a table.
fn has_source(files: &SessionFiles, file: &str) -> bool {
    let (table, page, set_aside) = files.preview_cache_state(file);
    is_markdown(file) || is_svg(file) || table || page || set_aside
}

fn view_pane(s: &App, p: &Pal, session: &str, pane: &Pane) -> El {
    let files = s.display.files.pane.session_or_empty(session);
    let (folder, name) = pane.file.rsplit_once('/').unwrap_or(("", &pane.file));
    let source = has_source(files, &pane.file).then(|| {
        let rendered = shows_rendered(files, &pane.file);
        let (label, glyph) =
            if rendered { ("Show the source", &icons::CODE) } else { ("Show it formatted", &icons::EYE) };
        let (session, file) = (session.to_owned(), pane.file.clone());
        icon_button(p, &format!("source-{}", pane.id), label, glyph)
            .on_press(move |s: &mut App, tx: &mut Tx| toggle_rendered(s, &session, &file, tx))
    });
    let id = pane.id.clone();
    let close = icon_button(p, &format!("close-{}", pane.id), &format!("Close {name}"), &icons::CLOSE_SMALL).on_press(
        move |s: &mut App, _: &mut Tx| {
            let session = s.here().to_owned();
            super::ask(s, &session, Ask::Close { pane: id.clone() });
        },
    );
    let heading = row()
        .w_full()
        .h(HEADER_H)
        .shrink()
        .items_center()
        .gap(8.0)
        .pl(16.0)
        .pr(8.0)
        .child(icon(&icons::FILE_DOCUMENT, 16.0).color(p.icon_muted))
        .child(text(name.to_owned()).font(UI_MED).color(p.text).nowrap())
        .child(text(folder.to_owned()).font(UI).color(p.faint).truncate().shrink().min_w(0.0))
        .child(spacer())
        .children(source)
        .child(close);
    let content = viewer::view(s, p, session, files, &pane.file, false, None);
    col()
        .key(format!("pane-{session}-{}", pane.id))
        .role("region")
        .label(pane.file.clone())
        .child(heading)
        .child(col().w_full().grow(1.0).min_h(0.0).child(content))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_parts_and_the_divider_fill_the_area() {
        for along in [Along::Row, Along::Column] {
            for size in [0.0, 1.0, 150.0, 401.0, 402.0, 900.0] {
                for ratio in [0.05, 0.3, 0.5, 0.95] {
                    let (share, first, second) = share([10.0, 20.0, size, size], along, ratio, 200.0);
                    let (at, long, across) = match along {
                        Along::Row => (0, 2, 3),
                        Along::Column => (1, 3, 2),
                    };
                    assert_eq!((first[across], second[across]), (size, size));
                    assert_eq!(first[at], [10.0, 20.0][at]);
                    assert_eq!(second[at], first[at] + first[long] + DIVIDER);
                    let whole = first[long] + DIVIDER + second[long];
                    assert!((whole - size.max(DIVIDER)).abs() < 0.01, "{size}: {first:?} {second:?}");
                    let smallest = if size > 2.0 * 200.0 + DIVIDER { 200.0 } else { (size - DIVIDER).max(0.0) / 2.0 };
                    assert!(first[long] >= smallest - 0.01 && second[long] >= smallest - 0.01);
                    assert!((0.0..=1.0).contains(&share));
                }
            }
        }
    }
}
