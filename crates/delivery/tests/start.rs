//! The program itself, when it can't start.

use std::fs;
use std::process::Command;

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
