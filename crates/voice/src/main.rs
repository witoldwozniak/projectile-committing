//! `voice`: listens and speaks for the window, which starts it and talks to it over its input and output.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    use std::io::{BufRead, Write, stdin, stdout};
    use std::sync::mpsc::channel;

    use voice::device::PipeWire;
    use voice::program::{Event, Places, run};
    use voice::{folders, hex};
    use voice_wire::Tell;

    // What was said would stand in a picture of the memory that the system writes when a program breaks.
    let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: it only reads the two numbers.
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) } != 0 {
        eprintln!("Core dumps can't be switched off: {}", std::io::Error::last_os_error());
    }
    let mut tell = |tell: Tell| {
        let mut out = stdout().lock();
        let line = serde_json::to_string(&tell).expect("what is told can be written");
        // When the window is gone its end of the input is closed too, and that is what stops this program.
        writeln!(out, "{line}").and_then(|()| out.flush()).ok();
    };
    let places = || -> Result<Places, String> {
        Ok(Places { models: folders::models()?, choices: folders::choices()?, hex: hex::usual_place()? })
    };
    let (send, events) = channel();
    let asks = send.clone();
    std::thread::spawn(move || {
        for line in stdin().lock().lines().map_while(Result::ok) {
            let event = match serde_json::from_str(&line) {
                Ok(ask) => Event::Ask(ask),
                // Without the line itself, which can hold what the agent wrote.
                Err(why) => Event::Unknown(why.to_string()),
            };
            if asks.send(event).is_err() {
                return;
            }
        }
        asks.send(Event::End).ok();
    });
    match places().and_then(|places| run(places, &PipeWire, send, events, &mut tell)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(why) => {
            tell(Tell::Problem { text: why });
            std::process::ExitCode::FAILURE
        }
    }
}

/// In a browser there is nothing for it to do.
#[cfg(target_arch = "wasm32")]
fn main() {}
