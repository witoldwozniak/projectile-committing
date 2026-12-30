//! A program that the window starts beside itself and talks with over its input and output, one line of JSON each way
//! (`format/README.md`). It listens nowhere, so nobody but the window can ask it for anything, and no agent has a tool for it.
//! The team says how it is started, in a variable.

use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use rune::Waker;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// What a program is called in words for the person, and where the team says how to start it.
#[derive(Clone, Copy)]
pub struct Named {
    /// Such as "What looks at this computer".
    pub what: &'static str,
    /// Holds the command as a list of words in JSON.
    pub variable: &'static str,
    /// What to do when it has ended.
    pub again: &'static str,
}

/// The program while it runs. When this is dropped its input ends, and it ends by itself after what it is at.
pub struct Program<T> {
    named: Named,
    input: ChildStdin,
    tells: Receiver<Result<T, String>>,
}

impl Named {
    /// How to start it. `None`: the team said nothing.
    pub fn command(self) -> Option<String> {
        std::env::var(self.variable).ok().filter(|command| !command.is_empty())
    }
}

impl<T: DeserializeOwned + Send + 'static> Program<T> {
    pub fn start(named: Named, command: &str, waker: Waker) -> Result<Program<T>, String> {
        let Named { what, variable, again } = named;
        let words: Vec<String> =
            serde_json::from_str(command).map_err(|why| format!("{variable} can't be read: {why}"))?;
        let (program, args) = words.split_first().ok_or_else(|| format!("{variable} is empty."))?;
        let mut child = Command::new(program)
            .args(args)
            // Bun would run what the settings in this folder name, and that can be anybody's project.
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|why| format!("{what} couldn't start ({program}): {why}"))?;
        let input = child.stdin.take().expect("its input is a pipe");
        let output = child.stdout.take().expect("its output is a pipe");
        let (send, tells) = channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                // The line itself is never repeated.
                let tell = line.map_err(|why| why.to_string());
                let tell =
                    tell.and_then(|line| serde_json::from_str(&line).map_err(|_| "a line that isn't known".into()));
                // Once the window is closed nobody hears it. It is still read to the end: a program that can't write any more
                // ends, and this one can be in the middle of an installation.
                if send.send(tell.map_err(|why: String| format!("{what} said {why}."))).is_ok() {
                    waker();
                }
            }
            let ended = child.wait().map_or_else(|why| why.to_string(), |status| status.to_string());
            send.send(Err(format!("{what} has ended ({ended}). {again}"))).ok();
            waker();
        });
        Ok(Program { named, input, tells })
    }

    pub fn ask(&mut self, ask: &impl Serialize) -> Result<(), String> {
        let mut line = serde_json::to_string(ask).expect("what is asked can be written");
        line.push('\n');
        let sent = self.input.write_all(line.as_bytes());
        sent.map_err(|why| format!("{} has ended: {why}.", self.named.what))
    }

    /// What it said next. `None`: nothing new. After an error it says nothing any more.
    pub fn heard(&self) -> Option<Result<T, String>> {
        match self.tells.try_recv() {
            Ok(tell) => Some(tell),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(format!("{} has ended.", self.named.what))),
        }
    }
}
