//! Who answers, and with what: a button with a list for each.

use look::{size, space, text};
use rune::{El, Icon, Tx, icon, row};
use rune_theme_opencode::icons;

use crate::draft::Picked;
use crate::menu::{Kind, open};
use crate::{Draft, TextBoxHost, choice, group, keyboard, pressable};

/// As much of a model's name as tells it from others. A longer one gives way before anything else does.
const NAME: f32 = 84.0;
/// Between the buttons, and between a name and its arrow.
const GAP: f32 = 2.0;

/// The shared icons have none of these.
macro_rules! signs {
    ($($name:ident $body:literal)*) => {
        $(static $name: Icon = Icon {
            name: stringify!($name),
            view: 16.0,
            body: concat!("<path d=\"", $body, "\" stroke=\"currentColor\" stroke-linecap=\"round\" \
                stroke-linejoin=\"round\"/>"),
        };)*
    };
}

signs! {
    PERSON "M8 7.5A2.6 2.6 0 1 0 8 2.3A2.6 2.6 0 0 0 8 7.5M3 13.5C3.4 10.9 5.4 9.6 8 9.6S12.6 10.9 13 13.5"
    BARS "M3.5 12.5V9.5M8 12.5V6.5M12.5 12.5V3.5"
    SHIELD "M8 1.8L13 3.7V7.6C13 10.8 10.9 13 8 14.2C5.1 13 3 10.8 3 7.6V3.7Z"
}

struct Pick {
    /// What a press opens. `None`: there is nothing to pick.
    kind: Option<Kind>,
    key: &'static str,
    /// What the button says.
    words: String,
    /// What stands behind that and is never cut off, such as that nobody chose it.
    mark: Option<&'static str>,
    /// What holds, for who can't see it on the button.
    says: String,
    help: String,
    /// What stands there without room for the words. The model always has its name.
    sign: Option<&'static Icon>,
}

impl Pick {
    /// How wide the button is with all its words.
    fn wide(&self) -> f32 {
        let words = rune::text::measure(&self.words, &[], text::SMALL, None).0.ceil();
        let least = if self.sign.is_none() { words.min(NAME) } else { words };
        let mark = self.mark.map_or(0.0, |mark| GAP + rune::text::measure(mark, &[], text::SMALL, None).0.ceil());
        let least = least + mark;
        let arrow = if self.kind.is_some() { GAP + size::ARROW } else { 0.0 };
        least + arrow + 2.0 * space::S
    }

    fn view<H: TextBoxHost>(self, s: &H, session: &str, small: bool) -> El {
        let look = s.look();
        let Pick { kind, key, words, mark, says, help, sign } = self;
        let here = session.to_owned();
        let key = format!("{key}-{here}");
        let says = format!("{help}: {says}");
        let Some(kind) = kind else {
            let name = row().key(key).h(look.icon).shrink_by(0.0).items_center().help(says);
            return match sign.filter(|_| small) {
                Some(sign) => name.w(look.icon).center().child(icon(sign, size::SIGN).color(look.muted)),
                None => name.px(space::S).child(rune::text(words).font(text::SMALL).color(look.muted).nowrap()),
            };
        };
        let expanded = s.text_box().menu.as_ref().is_some_and(|open| open.session == here && open.kind == kind);
        let button = pressable(look, &key)
            .h(look.icon)
            .fill(if expanded { look.selected } else { look.raised })
            .label(says.clone())
            .expanded(expanded)
            .on_press(move |s: &mut H, tx: &mut Tx| open(s, &here, kind.clone(), tx));
        if let Some(sign) = sign.filter(|_| small) {
            let sign = icon(sign, size::SIGN).color(look.text);
            return button.w(look.icon).shrink_by(0.0).center().help(says).child(sign);
        }
        let words = rune::text(words).font(text::SMALL).color(look.text).truncate().min_w(0.0).shrink();
        let arrow = icon(&icons::CHEVRON_DOWN, size::ARROW).color(look.muted).shrink_by(0.0);
        let mark = mark.map(|mark| {
            let words = rune::text(mark).font(text::SMALL).color(look.muted).nowrap();
            row().key(format!("{key}-mark")).shrink_by(0.0).child(words)
        });
        let button = button.px(space::S).gap(GAP).help(help).child(words).children(mark).child(arrow);
        if sign.is_some() { button.shrink_by(0.0) } else { button.min_w(0.0).shrink() }
    }
}

fn all<H: TextBoxHost>(s: &H, session: &str) -> Vec<Pick> {
    let now = choice::now(s, session);
    let agents = choice::agents(s, session);
    let agent = if choice::leads(s, session) == Some(true) {
        // Nobody else answers here.
        let who = Picked { agent: now.agent.clone(), ..Picked::default() };
        Some((None, "answers", choice::capital(&choice::words(s, session, &who))))
    } else if agents.len() > 1 {
        let name = agents.into_iter().find(|row| row.checked).map_or_else(|| "Agent".to_owned(), |row| row.title);
        Some((Some(Kind::Agent), "agent", name))
    } else {
        None
    };
    let agent = agent.map(|(kind, key, words)| {
        let says = words.clone();
        Pick { kind, key, words, mark: None, says, help: "Agent".into(), sign: Some(&PERSON) }
    });
    let (name, mark) = match choice::model_name(s, session) {
        Some((name, nobody_chose)) => (name, nobody_chose.then_some(choice::DEFAULT_MODEL)),
        None => ("Model".into(), None),
    };
    let says = mark.map_or(name.clone(), |mark| format!("{name} {mark}"));
    let help = format!("Model ({})", keyboard::MODEL.shown());
    let model = Pick { kind: Some(Kind::Model), key: "model", words: name, mark, says, help, sign: None };
    let effort = (!choice::efforts(s, session, "").is_empty()).then(|| {
        let effort = now.model.and_then(|model| model.effort);
        Pick {
            kind: Some(Kind::Effort),
            key: "effort",
            mark: None,
            // While nobody picked one, the button says what is picked there.
            words: effort.clone().unwrap_or_else(|| "Effort".into()),
            says: effort.unwrap_or_else(|| "default".into()),
            help: format!("Effort ({})", keyboard::EFFORT.shown()),
            sign: Some(&BARS),
        }
    });
    let mode = now.permissions.map(choice::mode_name);
    let permissions = Pick {
        kind: Some(Kind::Permissions),
        key: "permissions",
        mark: None,
        words: mode.unwrap_or("Permissions").to_owned(),
        says: mode.unwrap_or(choice::DEFAULT_PERMISSIONS).to_owned(),
        help: format!("Permissions: what the agent may do without asking ({})", keyboard::PERMISSIONS.shown()),
        sign: Some(&SHIELD),
    };
    agent.into_iter().chain([model]).chain(effort).chain([permissions]).collect()
}

/// Which of the buttons are only a sign, so that they fit into `room`: the last ones first, and never the model. `wide` is
/// what each needs with its words, and `sign` what one needs without. `None`: it always has its words.
fn small(wide: &[(f32, bool)], sign: f32, room: f32) -> Vec<bool> {
    let mut small = vec![false; wide.len()];
    for at in (0..wide.len()).rev() {
        let needs = wide.iter().zip(&small).map(|((words, _), small)| if *small { sign } else { *words });
        if needs.sum::<f32>() + GAP * wide.len().saturating_sub(1) as f32 <= room {
            break;
        }
        small[at] = wide[at].1;
    }
    small
}

pub fn view<H: TextBoxHost>(s: &H, draft: &Draft) -> El {
    let session = &draft.session;
    if s.only_answers(session) {
        return row().grow(1.0);
    }
    let all = all(s, session);
    let wide: Vec<(f32, bool)> = all.iter().map(|pick| (pick.wide(), pick.sign.is_some())).collect();
    // Before it was drawn once, nobody knows.
    let room = s.text_box().rooms.get(session).copied().unwrap_or(f32::INFINITY);
    let small = small(&wide, s.look().icon, room);
    let buttons = all.into_iter().zip(small).map(|(pick, small)| pick.view(s, session, small));
    let here = session.clone();
    // It takes the room that is left, however much stands in it.
    group(s.look(), format!("picked-{session}")).grow(1.0).shrink().min_w(0.0).children(buttons).on_layout_tx(
        move |s: &mut H, [_, _, width, _], tx: &mut Tx| {
            if s.text_box_mut().rooms.insert(here.clone(), width) == Some(width) {
                tx.live_only();
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_does_not_fit_becomes_a_sign_from_the_end_and_never_the_model() {
        let wide = [(60.0, true), (100.0, false), (60.0, true), (90.0, true)];
        let signs = |room: f32| small(&wide, 30.0, room).iter().map(|small| if *small { 's' } else { 'w' }).collect();
        let all: Vec<String> = [316.0, 315.0, 256.0, 255.0, 226.0, 225.0, 0.0].map(signs).into();
        assert_eq!(all, ["wwww", "wwws", "wwws", "wwss", "wwss", "swss", "swss"]);
    }
}
