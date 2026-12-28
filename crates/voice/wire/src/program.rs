use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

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
        input.write_all(line.as_bytes()).map_err(|why| format!("Voice has stopped: {why}"))
    }

    /// What it said since the last time, or how it ended.
    pub fn hear(&mut self) -> Result<Vec<Tell>, String> {
        let tells: Vec<Tell> = self.tells.try_iter().collect();
        if tells.is_empty()
            && let Ok(Some(status)) = self.child.try_wait()
        {
            return Err(format!("Voice has stopped by itself ({status})"));
        }
        Ok(tells)
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        // The end of its input is what tells it to stop.
        self.input.take();
        thread::sleep(std::time::Duration::from_millis(50));
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            // It ends its own programs when it is told to stop. One that hangs is killed, and theirs end with it.
            self.child.kill().ok();
            self.child.wait().ok();
        }
    }
}
