//! Memory that the window is done with goes back to the computer.
//!
//! On Linux with glibc each thread takes from a heap of its own, of which there are up to eight for each core. The more a
//! thread once gave back in one piece, the more glibc keeps at the end of every heap, up to 64 MB, and even Rune's
//! `malloc_trim` at rest leaves that end alone. The large changes of a project are read again after every file that is made,
//! on another thread each time, so the window grew by up to 10 MB with each new whiteboard. A limit that is set stays.
//!
//! The limits are the whole program's, and the last one to set them wins. So nothing else in it may call `mallopt`.

/// What is at least this large is taken from the computer by itself and goes back at once, and no heap keeps more at its end.
///
/// 1 MiB: the answers and lists that made the window grow have 2 MB and more, and what is made all the time, such as words
/// and rows, is far smaller and stays quick. With 32 heaps on four cores, the ends are 32 MB at most. Drawing a page of the
/// browser, whose pictures are larger than this, took as long as before.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const LARGE: libc::c_int = 1024 * 1024;

/// Sets the limits for the whole program.
pub fn goes_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    for limit in [libc::M_MMAP_THRESHOLD, libc::M_TRIM_THRESHOLD] {
        // SAFETY: it only sets a number, and holds glibc's own lock for that.
        assert_eq!(unsafe { libc::mallopt(limit, LARGE) }, 1, "glibc takes a limit of this size");
    }
}

#[cfg(all(test, target_os = "linux", target_env = "gnu"))]
mod tests {
    use std::sync::Barrier;

    const MB: usize = 1024 * 1024;

    /// How many bytes all heaps have, used or not.
    fn heaps() -> usize {
        // SAFETY: it only counts.
        unsafe { libc::mallinfo2() }.arena
    }

    #[test]
    fn what_threads_are_done_with_stays_in_no_heap() {
        super::goes_back();
        let before = heaps();
        let all_there = Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    // The first one raises what glibc keeps, unless the limit is set.
                    drop(std::hint::black_box(vec![1_u8; 30 * MB]));
                    // All at once, so that each thread has a heap of its own.
                    all_there.wait();
                    let large = std::hint::black_box(vec![1_u8; 20 * MB]);
                    let small: Vec<_> = (0..200).map(|_| std::hint::black_box(vec![1_u8; MB / 10])).collect();
                    all_there.wait();
                    drop((large, small));
                });
            }
        });
        let kept = heaps().saturating_sub(before) / MB;
        assert!(kept < 80, "{kept} MB of 320 stay");
    }
}
