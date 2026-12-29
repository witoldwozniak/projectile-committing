use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::Duration;

use crate::{Ask, Tell};

/// The program `voice`, running beside the window. It stops when this is dropped.
pub struct Program {
    child: Child,
    input: Option<ChildStdin>,
    tells: Receiver<Tell>,
}

impl Program {
    /// `wake` is called from another thread whenever there is something to [`hear`](Self::hear).
    pub fn start(program: &Path, wake: impl Fn() + Send + 'static) -> Result<Program, String> {
        let mut child = Command::new(program)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|why| format!("Voice couldn't start ({}): {why}", program.display()))?;
        let input = child.stdin.take();
        let output = child.stdout.take().expect("its output is a pipe");
        let (send, tells) = channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let tell = match line {
                    Ok(line) => serde_json::from_str(&line)
                        .unwrap_or_else(|why| Tell::Problem { text: format!("Voice said something unknown: {why}") }),
                    Err(why) => Tell::Problem { text: format!("Voice can't be understood: {why}") },
                };
                if send.send(tell).is_err() {
                    return;
                }
                wake();
            }
            drop(send);
            wake();
        });
        Ok(Program { child, input, tells })
    }

    pub fn ask(&mut self, ask: &Ask) -> Result<(), String> {
        let mut line = serde_json::to_string(ask).expect("what is asked can be written");
        line.push('\n');
        let input = self.input.as_mut().expect("the input is open until this is dropped");
        input.write_all(line.as_bytes()).map_err(|why| format!("Voice has stopped: {why}."))
    }

    /// What it said since the last time, or how it ended. After its last words that takes another call.
    pub fn hear(&mut self) -> Result<Vec<Tell>, String> {
        let mut tells = Vec::new();
        loop {
            match self.tells.try_recv() {
                Ok(tell) => tells.push(tell),
                Err(TryRecvError::Disconnected) if tells.is_empty() => return Err(self.ended()),
                Err(_) => return Ok(tells),
            }
        }
    }

    /// It says nothing more, and nobody is told again. A moment later the system knows how it ended. One that still runs then
    /// is of no use, and may have the microphone open.
    fn ended(&mut self) -> String {
        for _ in 0..20 {
            if let Ok(Some(status)) = self.child.try_wait() {
                return format!("Voice has stopped by itself ({status}).");
            }
            thread::sleep(Duration::from_millis(5));
        }
        self.child.kill().ok();
        self.child.wait().ok();
        "Voice said nothing more, so it was stopped.".into()
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // The end of its input is what tells it to stop.
        self.input.take();
        thread::sleep(Duration::from_millis(50));
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            // It ends its own programs when it is told to stop. One that hangs is killed, and theirs end with it.
            self.child.kill().ok();
            self.child.wait().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Instant;

    use super::*;

    /// The window looks only when it is woken.
    fn runs(name: &str, script: &str) -> (Vec<Tell>, String) {
        let file = std::env::temp_dir().join(format!("voice-wire-{}-{name}", std::process::id()));
        // Another program writes the file that is run. While this one had it open for writing, the test beside this one could
        // hand that on to what it starts, and the system runs no file that is being written.
        let source = file.with_extension("source");
        std::fs::write(&source, format!("#!/bin/sh\n{script}\n")).unwrap();
        assert!(Command::new("install").args(["-m", "755"]).args([&source, &file]).status().unwrap().success());
        std::fs::remove_file(&source).unwrap();
        let (wake, woken) = channel();
        let mut program = Program::start(&file, move || wake.send(()).unwrap()).unwrap();
        let mut told = Vec::new();
        loop {
            woken.recv_timeout(Duration::from_secs(10)).expect("the window is woken for the end too");
            loop {
                match program.hear() {
                    Ok(tells) if tells.is_empty() => break,
                    Ok(tells) => told.extend(tells),
                    Err(why) => {
                        std::fs::remove_file(&file).unwrap();
                        return (told, why);
                    }
                }
            }
        }
    }

    #[test]
    fn the_end_is_heard_after_the_last_words() {
        let (told, why) = runs("ends", r#"echo '{"tell":"microphone","open":true}'; exit 3"#);
        assert_eq!(told, [Tell::Microphone { open: true }]);
        assert!(why.contains("exit status: 3"), "{why}");
    }

    #[test]
    fn one_that_says_nothing_more_and_does_not_end_is_stopped() {
        let start = Instant::now();
        let (told, why) = runs("hangs", "exec >&-; exec sleep 60");
        assert!(told.is_empty() && why.contains("was stopped"), "{why}");
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
