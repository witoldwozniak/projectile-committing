//! What each live test has for itself.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// A new folder that no other test has. A test that took another's would delete it when it ends.
pub fn own_folder() -> PathBuf {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let program = std::process::id();
    loop {
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("projectile-live-{program}-{count}"));
        match std::fs::create_dir(&folder) {
            Ok(()) => return folder,
            // An earlier program with the same number left it.
            Err(problem) if problem.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(problem) => panic!("no folder {}: {problem}", folder.display()),
        }
    }
}

/// A port that no other test of this program gets, also while the server of the one that has it is stopped. It is below
/// those that Linux gives to outgoing connections, because any connection may get one of them at any moment
/// (`team/test-port.ts`).
pub fn free_port() -> u16 {
    const LOWEST: u16 = 10_000;
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let range = std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range").expect("the ports of Linux");
    let taken: u16 = range.split_whitespace().next().and_then(|port| port.parse().ok()).expect("a number");
    let count = u32::from(taken.checked_sub(LOWEST).filter(|count| *count > 0).expect("ports that are left for tests"));
    // Programs that run at the same time begin at different ones.
    let first = std::process::id().wrapping_mul(97);
    for _ in 0..count {
        let next = first.wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed)) % count;
        let port = LOWEST + u16::try_from(next).expect("less than a port");
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
    panic!("no free port was found")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As many as a run of all live tests takes, and more. Random free ports came twice.
    #[test]
    fn no_two_tests_get_the_same_folder_or_port() {
        let all: Vec<(PathBuf, u16)> = std::thread::scope(|scope| {
            let some = || (0..200).map(|_| (own_folder(), free_port())).collect::<Vec<_>>();
            let threads: Vec<_> = (0..8).map(|_| scope.spawn(some)).collect();
            threads.into_iter().flat_map(|thread| thread.join().unwrap()).collect()
        });
        all.iter().for_each(|(folder, _)| std::fs::remove_dir(folder).unwrap());
        let folders: std::collections::HashSet<_> = all.iter().map(|(folder, _)| folder).collect();
        let ports: std::collections::HashSet<_> = all.iter().map(|(_, port)| port).collect();
        assert_eq!((folders.len(), ports.len()), (all.len(), all.len()));
    }
}
