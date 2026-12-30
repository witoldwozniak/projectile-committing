//! Long tables. Rune draws the first rows of one and says how many more there are, unless only what is in sight is drawn.

use rune_kit::markdown::{Block, parse_cached};

/// How many cells of a table Rune draws otherwise.
const CELLS: usize = 4096;
/// With fewer rows than this, Rune draws all of a table at once in either way.
const ROWS: usize = 32;

/// Whether some table in `source` would lose its last rows.
pub(crate) fn is_cut(source: &str) -> bool {
    // Most messages have no table, or a short one.
    source.contains('|') && source.lines().count() > ROWS && parse_cached(source).iter().any(is_long)
}

fn is_long(block: &Block) -> bool {
    match block {
        Block::Table(table) => table.rows.len() > ROWS && table.rows.len() * table.head.len() > CELLS,
        Block::List { items, .. } => items.iter().flatten().any(is_long),
        Block::Quote(blocks) => blocks.iter().any(is_long),
        _ => false,
    }
}
