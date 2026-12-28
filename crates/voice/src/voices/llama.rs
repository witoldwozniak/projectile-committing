//! Voices that run in `llama-server`, a program of its own from llama.cpp. It uses the graphics card through Vulkan when
//! there is one, and the processor otherwise.

use std::io::{BufRead, BufReader, Read};
use std::net::TcpListener;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;

use super::{Model, Out, exists};
use crate::store::Invented;

/// The biggest one takes half a minute to load from a slow disk.
const LOADS: Duration = Duration::from_secs(120);

pub struct Llama {
    server: Child,
    agent: ureq::Agent,
    address: String,
    key: String,
    voice: Option<String>,
    language: String,
    /// The voice that speaks, as a recording that the model made itself.
    like: Option<String>,
    rate: usize,
    /// The last lines that the server wrote, to say why it stopped.
    log: Arc<Mutex<Vec<String>>>,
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
        // Free a moment ago. If another program is quicker, the server says so and stops.
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map_err(|why| format!("There is no free port for the voice: {why}"))?
            .port();
        let key = format!("{:032x}", rand::random::<u128>());
        let mut command = Command::new(program);
        command
            .arg("--model")
            .arg(model)
            .arg("--mmproj")
            .arg(sound)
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
        let mut server = command.spawn().map_err(|why| format!("{} can't start: {why}", program.display()))?;
        let log = Arc::new(Mutex::new(Vec::new()));
        let (written, lines) = (log.clone(), BufReader::new(server.stderr.take().expect("it is a pipe")));
        std::thread::spawn(move || {
            for line in lines.lines().map_while(Result::ok) {
                let mut log = written.lock().expect("nobody panics with it");
                log.push(line);
                let old = log.len().saturating_sub(20);
                log.drain(..old);
            }
        });
        let config = ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build();
        let mut started = Llama {
            server,
            agent: config.into(),
            address: format!("http://127.0.0.1:{port}"),
            key,
            voice,
            language,
            like: None,
            rate: 0,
            log,
        };
        started.wait()?;
        if let Some(invented) = invented {
            started.invent(invented)?;
        }
        Ok(started)
    }

    fn wait(&mut self) -> Result<(), String> {
        let begin = Instant::now();
        loop {
            if let Ok(Some(status)) = self.server.try_wait() {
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

    /// This model makes up a new voice for each sentence, unless it gets a recording. So it describes one first, and
    /// speaks like that from then on. Nobody's voice is copied.
    fn invent(&mut self, invented: &Invented) -> Result<(), String> {
        let mut sound = Vec::new();
        let text = format!("({}){}", invented.voice, invented.says);
        self.ask(&text, &mut |piece| {
            sound.extend_from_slice(piece);
            true
        })?;
        self.like = Some(base64(&crate::sound::wav(&sound, self.rate)));
        Ok(())
    }

    fn ask(&mut self, text: &str, out: Out) -> Result<(), String> {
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
        let mut answer = self
            .agent
            .post(format!("{}/tts", self.address))
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Content-Type", "application/json")
            .send(ask.to_string())
            .map_err(|why| self.failed(&why.to_string()))?;
        if !answer.status().is_success() {
            let why = answer.body_mut().read_to_string().unwrap_or_default();
            return Err(self.failed(&format!("it answered {}: {why}", answer.status())));
        }
        let kind = answer.headers().get("content-type").and_then(|kind| kind.to_str().ok()).unwrap_or_default();
        let rate = kind.split(';').find_map(|part| part.trim().strip_prefix("rate="));
        self.rate = rate.and_then(|rate| rate.parse().ok()).ok_or_else(|| self.failed("it doesn't say its rate"))?;
        let mut from = answer.body_mut().as_reader();
        let (mut buffer, mut filled) = (vec![0; 1 << 14], 0);
        loop {
            let count = from.read(&mut buffer[filled..]).map_err(|why| self.failed(&why.to_string()))?;
            if count == 0 {
                return Ok(());
            }
            filled += count;
            let samples: Vec<f32> = buffer[..filled]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|two| f32::from(i16::from_le_bytes(*two)) / 32768.0)
                .collect();
            // Half a sample can be left.
            let used = samples.len() * 2;
            buffer.copy_within(used..filled, 0);
            filled -= used;
            // Whoever stops reading makes the server stop too.
            if !samples.is_empty() && !out(&samples) {
                return Ok(());
            }
        }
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

    fn speak(&mut self, text: &str, out: Out) -> Result<(), String> {
        if self.like.is_some() {
            // This model takes a remark in parentheses for a description of the voice, and doesn't say it.
            return self.ask(&without_parentheses(text), out);
        }
        self.ask(text, out)
    }
}

impl Drop for Llama {
    fn drop(&mut self) {
        self.server.kill().ok();
        self.server.wait().ok();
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
