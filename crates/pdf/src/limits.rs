//! What a document may take. A larger one is ordinary now and then, so these are far above what any of them needed.

use std::time::Duration;

/// The memory of the process, in bytes. On Linux only.
pub const MEMORY: u64 = 1_500 << 20;
/// For opening a file. The tests don't wait that long.
pub const OPEN: Duration = Duration::from_secs(if cfg!(test) { 8 } else { 20 });
/// For one thing on one page: to draw a tile, read its links, or search it.
pub const PAGE: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 10 });
/// How long a document that nobody sees stays open.
pub const UNSEEN: Duration = if cfg!(test) { Duration::from_millis(700) } else { Duration::from_secs(180) };
