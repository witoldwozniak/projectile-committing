//! Voices that run in `llama-server`, a program of its own from llama.cpp. It uses the graphics card through Vulkan when
//! there is one, and the processor otherwise.

use std::io::{BufRead, BufReader, Read};
use std::net::TcpListener;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;

use super::{Model, Out, exists};
use crate::patience::{Ended, receive};
use crate::store::Invented;

/// The biggest one takes half a minute to load from a slow disk.
const LOADS: Duration = Duration::from_secs(120);

/// Reverb stops after 20 seconds of speech, which is about 320 letters, and says that it's done. Kokoro and Reverb also
/// send nothing before all of it is ready, so short pieces are heard sooner.
const LONGEST: usize = 160;

/// Nothing comes of a text for so long only when the program hangs. Kokoro takes 8 seconds for 185 letters on 4 processor
/// cores, and VoxCPM2 as long for its first word on 2. A graphics card can take long for the first one too.
fn hangs(text: &str) -> Duration {
    Duration::from_secs_f32(30.0 + 0.3 * text.chars().count() as f32)
}

pub struct Llama {
    how: How,
    server: Server,
    voice: Option<String>,
    language: String,
    /// The voice that speaks, as a recording that the model made itself.
    like: Option<String>,
    rate: usize,
}

/// What it takes to start the program, also again.
struct How {
    program: PathBuf,
    model: PathBuf,
    sound: PathBuf,
}

/// The program while it runs.
struct Server {
    process: Child,
    agent: ureq::Agent,
    address: String,
    key: String,
    /// The last lines that it wrote, to say why it stopped.
    log: Arc<Mutex<Vec<String>>>,
}

/// What comes back for a sentence.
enum Piece {
    Rate(usize),
    Sound(Vec<u8>),
}

impl Llama {
    pub fn start(
        program: &Path,
        model: &Path,
        sound: &Path,
        voice: Option<String>,
        language: String,
        invented: Option<&Invented>,
    ) -> Result<Llama, String> {
        exists(model)?;
        exists(sound)?;
        let how = How { program: program.into(), model: model.into(), sound: sound.into() };
        let mut started = Llama { server: Server::start(&how)?, how, voice, language, like: None, rate: 0 };
        if let Some(invented) = invented {
            started.invent(invented)?;
        }
        Ok(started)
    }

    /// This model makes up a new voice for each sentence, unless it gets a recording. So it describes one first, and
    /// speaks like that from then on. Nobody's voice is copied.
    fn invent(&mut self, invented: &Invented) -> Result<(), String> {
        let mut sound = Vec::new();
        let text = format!("({}){}", invented.voice, invented.says);
        self.say(&text, &mut |piece| {
            sound.extend_from_slice(piece);
            true
        })?;
        self.like = Some(base64(&crate::sound::wav(&sound, self.rate)));
        Ok(())
    }

    /// Says it, and starts the program again if it has died or hangs. The sentence then goes on where it was.
    fn say(&mut self, text: &str, out: Out) -> Result<(), String> {
        let mut said = 0;
        if self.ask(text, &mut said, out).is_ok() {
            return Ok(());
        }
        self.server = Server::start(&self.how)?;
        self.ask(text, &mut said, out)
    }

    /// `said` counts the samples that were given to `out`. So many are left out at the beginning.
    fn ask(&mut self, text: &str, said: &mut usize, out: Out) -> Result<(), String> {
        let mut ask = json!({
            "input": text,
            "lang": self.language,
            "response_format": "pcm16",
            "stream": true,
            "seed": 1,
        });
        if let Some(voice) = &self.voice {
            ask["voice"] = json!(voice);
        }
        if let Some(like) = &self.like {
            ask["speaker_ref_b64"] = json!(like);
        }
        let request = self
            .server
            .agent
            .post(format!("{}/tts", self.server.address))
            .header("Authorization", format!("Bearer {}", self.server.key))
            .header("Content-Type", "application/json");
        let source = move |send: &dyn Fn(Piece) -> bool| speak(request, &ask.to_string(), send);
        let (mut waiting, mut known) = (Vec::new(), *said);
        let rate = &mut self.rate;
        let patience = hangs(text);
        let ended = receive(patience, source, &mut |piece| {
            match piece {
                // Whoever stops reading makes the server stop too.
                None => return Ok(out(&[])),
                Some(Piece::Rate(new)) => *rate = new,
                Some(Piece::Sound(bytes)) => waiting.extend(bytes),
            }
            let samples: Vec<f32> =
                waiting.as_chunks::<2>().0.iter().map(|two| f32::from(i16::from_le_bytes(*two)) / 32768.0).collect();
            // Half a sample can be left.
            waiting.drain(..samples.len() * 2);
            let new = &samples[known.min(samples.len())..];
            known -= samples.len() - new.len();
            *said += new.len();
            Ok(new.is_empty() || out(new))
        });
        match ended {
            Ok(Ended::Complete | Ended::Unwanted) => Ok(()),
            Ok(Ended::Silent) => {
                Err(self.server.failed(&format!("nothing came of it for {} seconds", patience.as_secs())))
            }
            Err(why) => Err(self.server.failed(&why)),
        }
    }
}

/// Asks the server for a sentence, and sends on what comes.
fn speak(
    request: ureq::RequestBuilder<ureq::typestate::WithBody>,
    ask: &str,
    send: &dyn Fn(Piece) -> bool,
) -> Result<(), String> {
    let mut answer = request.send(ask).map_err(|why| why.to_string())?;
    if !answer.status().is_success() {
        let why = answer.body_mut().read_to_string().unwrap_or_default();
        return Err(format!("it answered {}: {why}", answer.status()));
    }
    let kind = answer.headers().get("content-type").and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    let rate = kind.split(';').find_map(|part| part.trim().strip_prefix("rate="));
    let rate = rate.and_then(|rate| rate.parse().ok()).ok_or("it doesn't say its rate")?;
    let mut wanted = send(Piece::Rate(rate));
    let mut from = answer.body_mut().as_reader();
    let mut buffer = vec![0; 1 << 14];
    while wanted {
        let count = from.read(&mut buffer).map_err(|why| why.to_string())?;
        if count == 0 {
            break;
        }
        wanted = send(Piece::Sound(buffer[..count].to_vec()));
    }
    Ok(())
}

impl Server {
    fn start(how: &How) -> Result<Server, String> {
        // Free a moment ago. If another program is quicker, the server says so and stops.
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map_err(|why| format!("There is no free port for the voice: {why}"))?
            .port();
        let key = format!("{:032x}", rand::random::<u128>());
        let mut command = Command::new(&how.program);
        command
            .arg("--model")
            .arg(&how.model)
            .arg("--mmproj")
            .arg(&how.sound)
            .args(arguments(port))
            .env("LLAMA_API_KEY", &key)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // SAFETY: prctl only sets a flag of the new process and is safe to call between fork and exec.
        unsafe {
            command.pre_exec(|| {
                // It ends with this program, however that ends.
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == 0 {
                    Ok(())
                } else {
                    Err(std::io::Error::last_os_error())
                }
            });
        }
        let mut process = command.spawn().map_err(|why| format!("{} can't start: {why}", how.program.display()))?;
        let log = Arc::new(Mutex::new(Vec::new()));
        let (written, lines) = (log.clone(), BufReader::new(process.stderr.take().expect("it is a pipe")));
        std::thread::spawn(move || {
            for line in lines.lines().map_while(Result::ok) {
                let mut log = written.lock().expect("nobody panics with it");
                log.push(line);
                let old = log.len().saturating_sub(20);
                log.drain(..old);
            }
        });
        let config = ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build();
        let address = format!("http://127.0.0.1:{port}");
        let mut started = Server { process, agent: config.into(), address, key, log };
        started.wait()?;
        Ok(started)
    }

    fn wait(&mut self) -> Result<(), String> {
        let begin = Instant::now();
        loop {
            if let Ok(Some(status)) = self.process.try_wait() {
                return Err(self.failed(&format!("it stopped ({status})")));
            }
            let health = format!("{}/health", self.address);
            if self.agent.get(&health).call().is_ok_and(|answer| answer.status().is_success()) {
                return Ok(());
            }
            if begin.elapsed() > LOADS {
                return Err(self.failed("it isn't ready after two minutes"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn failed(&self, why: &str) -> String {
        let log = self.log.lock().expect("nobody panics with it");
        let last = log.iter().rev().find(|line| line.contains(" E ")).or(log.last());
        format!("The voice's program llama-server failed: {why}. {}", last.map_or("", |line| line.trim()))
    }
}

/// Only programs on this computer reach it, and only with the key. It asks nothing of the network.
fn arguments(port: u16) -> Vec<String> {
    let port = port.to_string();
    let all = ["--host", "127.0.0.1", "--port", &port, "--parallel", "1", "--offline", "--no-webui"];
    all.map(str::to_owned).into()
}

impl Model for Llama {
    fn rate(&self) -> usize {
        self.rate
    }

    fn longest(&self) -> usize {
        LONGEST
    }

    fn speak(&mut self, text: &str, out: Out) -> Result<(), String> {
        if self.like.is_some() {
            // This model takes a remark in parentheses for a description of the voice, and doesn't say it.
            return self.say(&without_parentheses(text), out);
        }
        self.say(text, out)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.process.kill().ok();
        self.process.wait().ok();
    }
}

fn without_parentheses(text: &str) -> String {
    let text: String = text.chars().map(|c| if matches!(c, '(' | ')' | '（' | '）') { ',' } else { c }).collect();
    let words = text.replace(',', ", ").replace(" ,", ",");
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    // Such as before the period that followed them.
    let words = words.replace(", .", ".").replace(",.", ".").replace(", ,", ",").replace(",,", ",");
    words.trim_start_matches([',', ' ']).to_owned()
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let bits = three.iter().fold(0_u32, |bits, byte| bits << 8 | u32::from(*byte)) << (8 * (3 - three.len()));
        for at in 0..4 {
            let letter = LETTERS[(bits >> (18 - 6 * at)) as usize & 63];
            out.push(if at <= three.len() { letter as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn nobody_else_reaches_the_server() {
        let arguments = super::arguments(5000);
        let host = arguments.iter().position(|one| one == "--host").unwrap();
        assert_eq!(arguments[host + 1], "127.0.0.1");
        assert!(arguments.contains(&"--offline".to_owned()));
    }

    #[test]
    fn a_remark_in_parentheses_is_said_and_describes_no_voice() {
        for (text, said) in [
            ("(An angry old man) Hello.", "An angry old man, Hello."),
            ("It works (mostly).", "It works, mostly."),
            ("（A child）Hi", "A child, Hi"),
            ("((x)) y", "x, y"),
        ] {
            let plain = super::without_parentheses(text);
            assert!(!plain.contains(['(', ')', '（', '）']), "{plain}");
            assert_eq!(plain, said);
        }
    }

    #[test]
    fn base64_is_as_everywhere() {
        for (plain, coded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(super::base64(plain.as_bytes()), coded);
        }
    }
}
