//! Which model won how often at which kind of work. It counts what the user chose and says no more than that: it has no
//! ranking, and says when there are too few duels to mean anything.

use std::collections::{BTreeMap, BTreeSet};

use look::{corner, space, text};
use rune::{El, Tx, col, row};
use types::ModelChoice;
use types::tracker::{Author, Content, Duel, Verdict};

use crate::{DuelHost, bits, task};

/// With fewer duels than this, the table says little.
const FEW: usize = 10;
/// How wide a number and at least a name is.
const CELL: f32 = 60.0;
/// "No winner" is longer than the names of the others.
const LAST_CELL: f32 = 104.0;
const NAME: f32 = 184.0;

/// How a model did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Score {
    pub duels: usize,
    pub won: usize,
    pub tied: usize,
    /// Another one won.
    pub lost: usize,
    /// None was good enough.
    pub none: usize,
}

/// The kind of work as it is counted.
fn kind_of(duel: &Duel) -> String {
    duel.kind_of_work.trim().to_lowercase()
}

/// The models of each attempt of a duel that was decided, or `None` when one of them isn't known.
fn models<H: DuelHost>(s: &H, duel: &Duel) -> Option<Vec<ModelChoice>> {
    duel.attempts.iter().map(|id| task(s, id)?.1.model.clone()).collect()
}

fn decided<H: DuelHost>(s: &H) -> impl Iterator<Item = (&Duel, &Verdict)> {
    s.store().records.iter().filter_map(|record| match &record.content {
        Content::Duel(duel) if record.made.by == Author::User => Some((duel, duel.choice.as_ref()?)),
        _ => None,
    })
}

/// How each model did at work of the kind `kind`, or at all work, by its name. The second is how many duels aren't counted
/// because a model isn't known.
pub fn scores<H: DuelHost>(s: &H, kind: Option<&str>) -> (Vec<(ModelChoice, Score)>, usize) {
    let mut all: BTreeMap<(String, String, Option<String>), Score> = BTreeMap::new();
    let mut unknown = 0;
    for (duel, verdict) in decided(s).filter(|(duel, _)| kind.is_none_or(|kind| kind == kind_of(duel))) {
        let Some(models) = models(s, duel) else {
            unknown += 1;
            continue;
        };
        for (id, model) in duel.attempts.iter().zip(models) {
            let score = all.entry((model.id, model.provider, model.effort)).or_default();
            score.duels += 1;
            match verdict {
                Verdict::Winner(winner) if winner == id => score.won += 1,
                Verdict::Winner(_) => score.lost += 1,
                Verdict::Tie => score.tied += 1,
                Verdict::None => score.none += 1,
            }
        }
    }
    let all = all.into_iter().map(|((id, provider, effort), score)| (ModelChoice { provider, id, effort }, score));
    (all.collect(), unknown)
}

/// How `model` did in all duels, whatever its effort, for the list of models in the text box.
pub fn words<H: DuelHost>(s: &H, model: &ModelChoice) -> Option<String> {
    let same = |other: &ModelChoice| other.provider == model.provider && other.id == model.id;
    let (mut duels, mut won) = (0, 0);
    for (duel, verdict) in decided(s) {
        let Some(models) = models(s, duel) else { continue };
        let theirs: Vec<&String> =
            duel.attempts.iter().zip(&models).filter(|(_, m)| same(m)).map(|(id, _)| id).collect();
        duels += usize::from(!theirs.is_empty());
        won += usize::from(matches!(verdict, Verdict::Winner(winner) if theirs.contains(&winner)));
    }
    let few = if duels < FEW { ", which isn't much" } else { "" };
    (duels > 0).then(|| format!("won {won} of {}{few}", bits::count(duels, "duel", "duels")))
}

pub fn view<H: DuelHost>(s: &H) -> El {
    let look = s.look();
    let kinds: BTreeSet<String> = decided(s).map(|(duel, _)| kind_of(duel)).collect();
    let picked = s.duels().kind.as_ref().filter(|kind| kinds.contains(*kind));
    let (scores, unknown) = scores(s, picked.map(String::as_str));
    let duels = decided(s).filter(|(duel, _)| picked.is_none_or(|kind| *kind == kind_of(duel))).count();
    let option = |kind: Option<String>, words: String| {
        let here = kind.as_ref() == picked;
        let button = look::button(look, &format!("kind-{}", kind.as_deref().unwrap_or("")), &words).role("radio");
        let button = button.checked(here).fill(if here { look.selected } else { look.raised });
        button.on_press(move |s: &mut H, _: &mut Tx| s.duels_mut().kind = kind.clone())
    };
    let all = option(None, "All kinds of work".into());
    let options = kinds.iter().map(|kind| {
        // The user or an agent wrote it.
        let words = if kind.is_empty() { "No kind".to_owned() } else { bits::line(kind) };
        option(Some(kind.clone()), words)
    });
    let options = row().w_full().flex_wrap().gap(space::XS).role("radiogroup").child(all).children(options);
    let cell = |(at, words): (usize, String)| {
        let wide = if at == 4 { LAST_CELL } else { CELL };
        row().w(wide).shrink_by(0.0).justify_end().child(bits::body(look, words))
    };
    let line = |name: El, cells: [String; 5]| {
        // Where it is narrow, the numbers go below the name, which stays whole.
        let cells = row().shrink_by(0.0).children(cells.into_iter().enumerate().map(cell));
        let name = name.grow(1.0).flex_basis(NAME).min_w(0.0);
        row()
            .w_full()
            .min_h(look.row)
            .flex_wrap()
            .items_center()
            .justify_end()
            .px(space::S)
            .py(space::XS)
            .child(name)
            .child(cells)
    };
    let head = ["Duels", "Won", "Tied", "Lost", "No winner"].map(|words| words.to_owned());
    let head = line(bits::note(look, "Model"), head);
    let rows = scores.iter().map(|(model, score)| {
        let name = bits::model(s, model);
        let numbers = [score.duels, score.won, score.tied, score.lost, score.none];
        let said = format!(
            "{name}: {}, won {}, tied {}, lost {}, none was good enough {}",
            bits::count(score.duels, "duel", "duels"),
            score.won,
            score.tied,
            score.lost,
            score.none
        );
        line(bits::body(look, name).truncate(), numbers.map(|number| number.to_string())).role("row").label(said)
    });
    let counted = duels - unknown;
    let few = (counted < FEW).then(|| {
        let words = format!("Based on only {}.", bits::count(counted, "duel", "duels"));
        rune::text(words).font(text::SMALL).color(look.waits).wrap()
    });
    let unknown = (unknown > 0).then(|| {
        let words = bits::count(unknown, "duel isn't counted", "duels aren't counted");
        bits::note(look, format!("{words}, because it isn't known any more which models took part.")).wrap()
    });
    let about = "No winner: no attempt in the duel was good enough. A model stands here once for each effort.";
    col()
        .key("duel-table")
        .w_full()
        .gap(space::S)
        .padding(space::M)
        .radius(corner::ROW)
        .fill(look.raised)
        .child(options)
        .children(few)
        .child(col().w_full().child(head).children(rows))
        .children(unknown)
        .child(bits::note(look, about).wrap().w_full())
}
