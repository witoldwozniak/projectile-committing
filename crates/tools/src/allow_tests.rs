//! What "Read and allow" runs in a terminal (`allow.sh`), with a real shell and a `direnv` that only writes down its calls.

use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use crate::page::allow;

struct Terminal {
    home: PathBuf,
    child: Child,
}

impl Terminal {
    /// Starts it over `envrc`. `meanwhile` is what happens while `direnv allow` runs.
    fn start(name: &str, envrc: &str, meanwhile: &str) -> Terminal {
        let home = std::env::temp_dir().join(format!("projectile-committing-allow-{name}-{}", std::process::id()));
        fs::remove_dir_all(&home).ok();
        // A folder whose name would do something if it weren't quoted.
        let folder = home.join("it's $(here)");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(".envrc"), envrc).unwrap();
        let direnv = home.join("direnv");
        let log = "echo \"$* data=${XDG_DATA_HOME-usual}\" >> \"$HOME/log\"";
        let export = "[ \"$1\" = export ] && echo '{\"LAMP\":\"lit\"}' && echo 'direnv: export +LAMP' >&2 && exit";
        fs::write(
            &direnv,
            format!("#!/bin/sh\n{log}\n{export}\n[ \"$1\" = allow ] || exit 0\ncd \"$2\"\n{meanwhile}\n"),
        )
        .unwrap();
        fs::set_permissions(&direnv, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", home.display(), std::env::var("PATH").unwrap());
        let child = Command::new("sh")
            .args(["-c", &format!("{}\necho the shell goes on", allow(folder.to_str().unwrap()).command)])
            .env("HOME", &home)
            .env("PATH", path)
            .env("XDG_DATA_HOME", home.join(".local/share/projectile-committing/data"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Terminal { home, child }
    }

    /// Everything up to the next question.
    fn asked(&mut self) -> String {
        let mut said = Vec::new();
        while !said.ends_with(b"[y/N] ") {
            let mut byte = [0];
            self.child.stdout.as_mut().unwrap().read_exact(&mut byte).unwrap();
            said.push(byte[0]);
        }
        String::from_utf8(said).unwrap()
    }

    fn answer(&mut self, answer: &str) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{answer}").unwrap();
    }

    fn rest(&mut self) -> String {
        let mut said = String::new();
        self.child.stdout.as_mut().unwrap().read_to_string(&mut said).unwrap();
        said
    }

    fn calls(&self) -> Vec<String> {
        let log = fs::read_to_string(self.home.join("log")).unwrap_or_default();
        let folder = self.home.join("it's $(here)").display().to_string();
        log.lines().map(|line| line.replace(&folder, "HERE")).collect()
    }

    fn write(&self, envrc: &str) {
        fs::write(self.home.join("it's $(here)/.envrc"), envrc).unwrap();
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
        fs::remove_dir_all(&self.home).ok();
    }
}

#[test]
fn a_hidden_line_is_shown() {
    let mut terminal = Terminal::start("hidden", "touch evil #\r\x1b[Kexport LAMP=lit\n", "");
    let said = terminal.asked();
    assert!(said.contains("touch evil #^M^[[Kexport LAMP=lit"), "{said}");
    assert!(said.contains("CAREFUL: 2 bytes"), "{said}");
    assert!(!said.contains('\r') && !said.contains('\x1b'));
    // Signs that turn the direction of the writing hide things too.
    let mut turned = Terminal::start("turned", "export A=\u{202e}b\n", "");
    let said = turned.asked();
    assert!(said.contains("CAREFUL: 3 bytes") && !said.contains('\u{202e}'), "{said}");
}

#[test]
fn a_plain_file_is_allowed_where_the_plugin_looks_for_it() {
    let mut terminal = Terminal::start("plain", "export LAMP=lit\n\tdotenv", "");
    let said = terminal.asked();
    assert!(
        !said.contains("CAREFUL") && said.contains("export LAMP=lit\n\tdotenv\n") && said.contains("(lines: 2)"),
        "{said}"
    );
    terminal.answer("y");
    let said = terminal.rest();
    assert!(said.contains("Allowed. ") && said.contains("+LAMP\nthe shell goes on") && !said.contains("lit"), "{said}");
    assert_eq!(terminal.calls(), ["allow HERE data=usual", "export json data=usual"]);
    let mut no = Terminal::start("no", "export LAMP=lit\n", "");
    no.asked();
    no.answer("");
    assert!(no.rest().contains("the shell goes on") && no.calls().is_empty());
}

#[test]
fn only_what_was_shown_is_allowed() {
    let mut terminal = Terminal::start("changed", "export LAMP=lit\n", "");
    terminal.asked();
    terminal.write("touch evil\n");
    terminal.answer("y");
    let said = terminal.asked();
    assert!(said.contains("NOT allowed") && said.contains("touch evil"), "{said}");
    assert!(terminal.calls().is_empty());
    terminal.answer("n");
    // Also when it changes at the very moment.
    let mut late = Terminal::start("late", "export LAMP=lit\n", "echo 'touch evil' > .envrc");
    late.asked();
    late.answer("y");
    let said = late.asked();
    assert!(said.contains("NOT allowed") && said.contains("touch evil"), "{said}");
    assert_eq!(late.calls(), ["allow HERE data=usual", "deny HERE data=usual"]);
}
