//! The program itself, when it can't start.

use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn a_start_that_fails_leaves_the_sign_in_and_starts_no_tracker() {
    for broken in ["delivery.json", "delivery.sock"] {
        let home = std::env::temp_dir().join(format!("delivery-start-{}-{broken}", std::process::id()));
        let data = home.join(".local/share/projectile-committing");
        fs::create_dir_all(&data).unwrap();
        let access = r#"{"url": "http://127.0.0.1:1", "tokens": {"window": "a", "agents": "b", "delivery": "c"}}"#;
        fs::write(data.join("tracker.json"), access).unwrap();
        // A folder can be neither read as the memory nor opened as the socket.
        fs::create_dir(data.join(broken)).unwrap();
        let done = Command::new(env!("CARGO_BIN_EXE_projectile-committing-delivery"))
            .env_clear()
            .env("HOME", &home)
            .env("PROJECTILE_COMMITTING_TRACKER", "/nowhere/tracker")
            .output()
            .unwrap();
        let said = String::from_utf8(done.stderr).unwrap();
        assert!(!done.status.success() && said.contains(broken), "{said}");
        assert_eq!(fs::read_to_string(data.join("tracker.json")).unwrap(), access, "{said}");
        assert!(!said.contains("/nowhere/tracker"), "{said}");
        fs::remove_dir_all(home).unwrap();
    }
}

/// Without it nothing gets to an agent, and the tracker doesn't run either.
#[test]
fn damaged_files_keep_it_from_nothing() {
    let home = std::env::temp_dir().join(format!("delivery-damaged-{}", std::process::id()));
    let data = home.join(".local/share/projectile-committing");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(home.join(".config/projectile-committing")).unwrap();
    fs::write(data.join("delivery.json"), "{\"seen\": 7, \"wai").unwrap();
    fs::write(home.join(".config/projectile-committing/settings.json"), "{").unwrap();
    let mut program = Command::new(env!("CARGO_BIN_EXE_projectile-committing-delivery"));
    program.env_clear().env("HOME", &home).env("PROJECTILE_COMMITTING_TRACKER", "/nowhere/tracker");
    let mut program = program.stderr(std::process::Stdio::null()).spawn().unwrap();
    let start = Instant::now();
    // The lines of what is wrong, as a window reads them.
    let mut said = String::new();
    while !(said.contains("were damaged") && said.contains("settings.json has a mistake")) {
        assert!(start.elapsed() < Duration::from_secs(20) && program.try_wait().unwrap().is_none(), "{said}");
        let Ok(window) = std::os::unix::net::UnixStream::connect(data.join("delivery.sock")) else {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        window.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        said = std::io::BufRead::lines(std::io::BufReader::new(window)).map_while(Result::ok).collect();
    }
    program.kill().unwrap();
    program.wait().unwrap();
    fs::remove_dir_all(home).unwrap();
}

/// Runs the program in a home of its own, started by a shell that is its team.
#[test]
fn it_ends_when_the_team_is_killed() {
    let home = std::env::temp_dir().join(format!("delivery-team-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    let program = env!("CARGO_BIN_EXE_projectile-committing-delivery");
    let mut shell = Command::new("/bin/sh");
    shell.env_clear().env("HOME", &home).env("PROJECTILE_COMMITTING_TRACKER", "/nowhere/tracker");
    let script = format!("PROJECTILE_COMMITTING_TEAM=$$ '{program}' 2> '{}' & wait", home.join("log").display());
    let mut team = shell.args(["-c", &script]).spawn().unwrap();
    let socket = home.join(".local/share/projectile-committing/delivery.sock");
    let listens = || std::os::unix::net::UnixStream::connect(&socket).is_ok();
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() {
            let log = fs::read_to_string(home.join("log")).unwrap_or_default();
            assert!(start.elapsed() < Duration::from_secs(20), "waited too long for {what}: {log}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    until("the start", &listens);
    // As the system does it, without a word to the program.
    team.kill().unwrap();
    team.wait().unwrap();
    until("the end", &|| !listens());

    let late = Command::new(program).env("HOME", &home).env("PROJECTILE_COMMITTING_TEAM", "1").output().unwrap();
    let said = String::from_utf8(late.stderr).unwrap();
    assert!(!late.status.success() && said.contains("is gone"), "{said}");
    fs::remove_dir_all(home).unwrap();
}

/// It holds the server's password. Whoever may read everything still can, so as that user this shows nothing.
#[test]
fn no_other_program_of_the_user_can_look_into_it() {
    let home = std::env::temp_dir().join(format!("delivery-closed-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    let mut program = Command::new(env!("CARGO_BIN_EXE_projectile-committing-delivery"));
    program.env_clear().env("HOME", &home).env("PROJECTILE_COMMITTING_TRACKER", "/nowhere/tracker");
    let mut program = program.stderr(std::process::Stdio::null()).spawn().unwrap();
    let (socket, start) = (home.join(".local/share/projectile-committing/delivery.sock"), Instant::now());
    while std::os::unix::net::UnixStream::connect(&socket).is_err() {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long for the start");
        std::thread::sleep(Duration::from_millis(20));
    }
    let open: Vec<_> = ["environ", "mem"]
        .into_iter()
        .filter(|what| fs::File::open(format!("/proc/{}/{what}", program.id())).is_ok())
        .collect();
    program.kill().unwrap();
    program.wait().unwrap();
    fs::remove_dir_all(home).unwrap();
    // SAFETY: it only says who runs this.
    if unsafe { libc::getuid() } != 0 {
        assert!(open.is_empty(), "{open:?} can be read");
    }
}
