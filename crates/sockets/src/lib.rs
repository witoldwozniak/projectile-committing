//! Sockets of the app's programs in the user's data folder. The system takes no more than 107 bytes for the path of one, and
//! the data folder alone needs half of them, so a home folder with a long path would have none. Where the path is too long, the
//! folder is opened, and the socket is reached through that: `/proc/self/fd/7/delivery.sock`. It lies in the same place, so a
//! program that finds it by its usual path does. `team/control.ts` does the same.
//!
//! Only Linux has that folder. The page for the phone and the browser has programs of the app in it that use this crate, and no
//! sockets: there it is empty.

#![cfg(unix)]

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

pub fn connect(path: &Path) -> io::Result<UnixStream> {
    reach(path, UnixStream::connect::<PathBuf>)
}

/// Listens there. What a crash left behind has to be removed before.
pub fn bind(path: &Path) -> io::Result<UnixListener> {
    reach(path, UnixListener::bind::<PathBuf>)
}

fn reach<T>(path: &Path, with: fn(PathBuf) -> io::Result<T>) -> io::Result<T> {
    match with(path.to_owned()) {
        // What it says of a path that is too long.
        Err(problem) if problem.kind() == io::ErrorKind::InvalidInput => {
            let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return Err(problem) };
            // It has to stay open until the socket is there. After that nobody needs it.
            let folder = File::open(folder)?;
            with(Path::new("/proc/self/fd").join(folder.as_raw_fd().to_string()).join(name))
        }
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Read as _, Write as _};

    use super::*;

    #[test]
    fn a_socket_has_a_place_in_a_folder_of_any_length() {
        let home = std::env::temp_dir().join(format!("sockets-{}", std::process::id()));
        for folder in [home.join("short"), home.join("long".repeat(20)).join("er".repeat(80))] {
            fs::create_dir_all(&folder).unwrap();
            let path = folder.join("a.sock");
            assert_eq!(connect(&path).unwrap_err().kind(), io::ErrorKind::NotFound);
            let listener = bind(&path).unwrap();
            assert!(path.exists(), "it lies where it was asked for");
            assert_eq!(bind(&path).unwrap_err().kind(), io::ErrorKind::AddrInUse);
            connect(&path).unwrap().write_all(b"hello").unwrap();
            let mut said = String::new();
            listener.accept().unwrap().0.read_to_string(&mut said).unwrap();
            assert_eq!(said, "hello");
            drop(listener);
            // As after a crash.
            assert_eq!(connect(&path).unwrap_err().kind(), io::ErrorKind::ConnectionRefused);
        }
        fs::remove_dir_all(home).unwrap();
    }
}
