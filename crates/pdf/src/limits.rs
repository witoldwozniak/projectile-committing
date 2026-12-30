//! What a document may take. A larger one is ordinary now and then, so these are far above what any of them needed.

use std::time::Duration;

/// The memory of the process, in bytes. On Linux only. The tests fill less, because they wait less.
#[cfg(target_os = "linux")]
pub const MEMORY: u64 = if cfg!(test) { 600 << 20 } else { 1_500 << 20 };
/// So much text is copied at once, in bytes: what Rune hands over to another program, which gets nothing of a larger one.
pub const COPY: usize = if cfg!(test) { 1 << 20 } else { 32 << 20 };
/// For opening a file. The tests don't wait that long.
pub const OPEN: Duration = Duration::from_secs(if cfg!(test) { 8 } else { 20 });
/// For one thing on one page: to draw a tile, read its links, or search it.
pub const PAGE: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 10 });
