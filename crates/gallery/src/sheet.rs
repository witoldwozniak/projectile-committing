//! The look itself: every color, corner, size and style of text in one picture.

use host::Scene;
use look::{Look, Mark, corner, size, space, text};
use rune::{Color, Cx, El, TextStyle, col, el, row};

pub fn scenes() -> Vec<Scene> {
    vec![Scene::new("look", "Colors, corners, type and the small elements", (980.0, 800.0), |look| look, sheet)]
}

fn sheet(look: &Look, _: &mut Cx<Look>) -> El {
    let words = |words: &str, style: TextStyle, color: Color| rune::text(words.to_owned()).font(style).color(color);
    let title = |title: &str| words(title, text::TITLE, look.text);
    let swatch = |(name, color): (&str, Color)| {
        let [r, g, b] = [color.r, color.g, color.b].map(srgb);
        let square = el().size(108.0, 44.0).fill(color).radius(corner::ROW).border(size::LINE, look.line);
        let name = words(name, text::SMALL, look.text);
        col().gap(space::XS).child(square).child(name).child(words(
            &format!("#{r:02X}{g:02X}{b:02X}"),
            text::SMALL,
            look.muted,
        ))
    };
    let grounds = [
        ("side", look.side),
        ("chat", look.chat),
        ("selected", look.selected),
        ("raised", look.raised),
        ("line", look.line),
        ("sunken", look.sunken),
    ];
    let inks = [
        ("text", look.text),
        ("muted", look.muted),
        ("accent", look.accent),
        ("link", look.link),
        ("waits", look.waits),
        ("done", look.done),
        ("failed", look.failed),
        ("news", look.news),
    ];
    let people = ["You", "Coordinator", "maps", "land", "night-sky", "builder", "reviewer"].map(|name| {
        let label = words(name, text::NAME, look.tint(name).name);
        col().items_center().gap(space::XS).child(look::picture(look, name, size::PICTURE)).child(label)
    });
    let icons = ["Lighthouse", "Garden", "Atlas", "Boats", "projectile-committing"]
        .map(|name| look::project(look, name, size::PROJECT));
    let styles = [
        ("TITLE", text::TITLE),
        ("HEADING", text::HEADING),
        ("NAME", text::NAME),
        ("BODY", text::BODY),
        ("PROSE", text::PROSE),
        ("SMALL", text::SMALL),
        ("BADGE", text::BADGE),
        ("CODE", text::CODE),
    ]
    .map(|(name, style)| words(&format!("{name}: the lamp is lit from dusk on"), style, look.text));
    let small = row()
        .items_center()
        .gap(space::M)
        .child(look::main(look, look::button(look, "main", "The main one")))
        .child(look::button(look, "button", "Button"))
        .child(
            look::choices(look, "choices", "A few choices")
                .child(look::choice(look, "choice-1", "This one", true))
                .child(look::choice(look, "choice-2", "Another", false)),
        )
        .child(look::icon_button(look, "icon", "Close", &rune_theme_opencode::icons::CLOSE_SMALL))
        .child(look::badge(look, "Opus"))
        .child(look::label(look, "Lighthouse"))
        .child(look::reaction(look, "👍", 1))
        .child(look::mark(look, Mark::Waits, "needs you"))
        .child(look::mark(look, Mark::Works, "working"))
        .child(look::mark(look, Mark::Done, "done"))
        .child(look::mark(look, Mark::Failed, "failed"));
    let line = |items: Vec<El>| row().gap(space::M).children(items);
    col()
        .w_full()
        .h_full()
        .fill(look.chat)
        .padding(space::XL)
        .gap(space::L)
        .child(title("Grounds"))
        .child(line(grounds.map(swatch).to_vec()))
        .child(title("Inks"))
        .child(row().gap(space::S).children(inks.map(|(name, color)| swatch((name, color)))))
        .child(title("People and projects"))
        .child(line(people.to_vec()))
        .child(line(icons.to_vec()))
        .child(title("Type"))
        .child(col().gap(space::XS).children(styles))
        .child(title("Elements"))
        .child(small)
}

/// A channel as it's written in `#RRGGBB`. Rune keeps colors in linear light.
fn srgb(light: f32) -> u8 {
    let value = if light <= 0.003_130_8 { light * 12.92 } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 };
    (value * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both buttons, one below the other from the top.
    fn buttons(look: &Look, _: &mut Cx<Look>) -> El {
        let icon = look::icon_button(look, "icon", "Close", &rune_theme_opencode::icons::CLOSE_SMALL);
        col().w_full().h_full().child(look::button(look, "button", "Button")).child(icon)
    }

    #[test]
    fn a_finger_gets_larger_buttons() {
        for look in [Look::dark(), Look::lighter()] {
            for (look, row, icon) in [(look, size::ROW, size::BUTTON), (look.for_touch(), size::TOUCH, size::TOUCH)] {
                let drawn = host::draw(look, (200.0, 200.0), buttons);
                let middle = |key: &str| drawn.find(key).unwrap().1;
                assert_eq!((middle("button"), middle("icon")), (row / 2.0, row + icon / 2.0));
            }
        }
    }
}
