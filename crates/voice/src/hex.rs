//! Hex writes down what was said. It runs beside this program, says in a file where it listens, and gets a recording
//! once the user has finished (`docs/specs/local-transcription-service.md` in its repository).

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;

use crate::sound::wav;
use crate::talk::HEARS;

const NOT_RUNNING: &str = "Hex isn't running, and it writes down what you say. Start it and try again.";

pub struct Hex {
    /// Where Hex says how to reach it. It writes the file anew each time it starts.
    file: PathBuf,
    agent: ureq::Agent,
}

#[derive(Deserialize)]
struct Place {
    port: u16,
    token: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    id: String,
    installed: bool,
    verified: bool,
    languages: Vec<String>,
    supports_language_detection: bool,
}

#[derive(Deserialize)]
struct Written {
    transcript: String,
}

#[derive(Deserialize)]
struct Refused {
    code: String,
}

impl Hex {
    pub fn new(file: PathBuf) -> Hex {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .proxy(None)
            // One that Hex has closed meanwhile would fail, and with it what the user has just said.
            .max_idle_connections(0)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(130)))
            .build();
        Hex { file, agent: config.into() }
    }

    /// Whether it could write something down now, and why not.
    pub fn check(&self, language: Option<&str>) -> Result<(), String> {
        self.model(&self.place()?, language).map(|_| ())
    }

    /// Loads the model, which takes Hex seconds the first time. If that fails, the first turn says so.
    pub fn warm_up(&self, language: Option<&str>) {
        let Ok(place) = self.place() else { return };
        let Ok(model) = self.model(&place, language) else { return };
        let path = format!("models/{}/prepare?language={}", model.id, language.unwrap_or("en"));
        let asked = self
            .agent
            .post(format!("http://127.0.0.1:{}/{path}", place.port))
            .header("Authorization", format!("Bearer {}", place.token))
            .send_empty();
        // It is ready once Hex has nothing more to tell about it.
        asked.ok().and_then(|mut answer| answer.body_mut().read_to_string().ok());
    }

    pub fn write(&self, sound: &[f32], language: Option<&str>) -> Result<String, String> {
        let place = self.place()?;
        let model = self.model(&place, language)?;
        let language = language.unwrap_or(if model.supports_language_detection { "auto" } else { "en" });
        let path = format!("transcriptions?model={}&language={language}", model.id);
        let mut answer = self
            .agent
            .post(format!("http://127.0.0.1:{}/{path}", place.port))
            .header("Authorization", format!("Bearer {}", place.token))
            .header("Content-Type", "audio/wav")
            .send(&wav(sound, HEARS)[..])
            .map_err(|_| NOT_RUNNING)?;
        let text = answer.body_mut().read_to_string().map_err(|_| NOT_RUNNING)?;
        if !answer.status().is_success() {
            let code =
                serde_json::from_str::<Refused>(&text).map_or(answer.status().to_string(), |refused| refused.code);
            return Err(format!("Hex couldn't write down what you said ({code})"));
        }
        let written: Written =
            serde_json::from_str(&text).map_err(|why| format!("Hex said something unknown: {why}"))?;
        Ok(written.transcript)
    }

    fn place(&self) -> Result<Place, String> {
        let text = fs::read(&self.file).map_err(|_| NOT_RUNNING)?;
        serde_json::from_slice(&text).map_err(|why| format!("{} can't be read: {why}", self.file.display()))
    }

    /// One that is there and knows the language.
    fn model(&self, place: &Place, language: Option<&str>) -> Result<Model, String> {
        let mut answer = self
            .agent
            .get(format!("http://127.0.0.1:{}/models?language={}", place.port, language.unwrap_or("en")))
            .header("Authorization", format!("Bearer {}", place.token))
            .call()
            .map_err(|_| NOT_RUNNING)?;
        let text = answer.body_mut().read_to_string().map_err(|_| NOT_RUNNING)?;
        if !answer.status().is_success() {
            return Err(format!("Hex refused to say which models it has ({})", answer.status()));
        }
        let models: Vec<Model> =
            serde_json::from_str(&text).map_err(|why| format!("Hex said something unknown: {why}"))?;
        choose(models, language).ok_or_else(|| match language {
            Some("pl") => "Hex has no model for Polish. Download one in Hex, such as Parakeet v3.".into(),
            Some(language) => format!("Hex has no model for the language \"{language}\". Download one in Hex."),
            None => "Hex has no model yet. Download one in Hex, such as Parakeet v3.".into(),
        })
    }
}

fn choose(models: Vec<Model>, language: Option<&str>) -> Option<Model> {
    let mut ready: Vec<Model> = models.into_iter().filter(|model| model.installed && model.verified).collect();
    if let Some(language) = language {
        ready.retain(|model| model.languages.iter().any(|known| known.split('-').next() == Some(language)));
    }
    // Without a language, one that finds it out. Parakeet answers quickest.
    ready
        .into_iter()
        .max_by_key(|model| (language.is_none() && model.supports_language_detection, model.id.starts_with("parakeet")))
}

/// The file in Hex's own folder.
pub fn usual_place() -> Result<PathBuf, String> {
    if let Some(folder) = std::env::var_os("HEX_APPLICATION_SUPPORT_DIR") {
        return Ok(PathBuf::from(folder).join("local-api.json"));
    }
    Ok(crate::folders::data()?.join("hex/local-api.json"))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    const MODELS: &str = r#"[
        {"id":"parakeet_v2","installed":true,"verified":true,"languages":["en"],"supportsLanguageDetection":false,"name":"x"},
        {"id":"parakeet_v3","installed":true,"verified":true,"languages":["en","pl"],"supportsLanguageDetection":true},
        {"id":"other","installed":false,"verified":false,"languages":["en","pl","de"],"supportsLanguageDetection":true}]"#;

    /// A Hex that answers these, one after the other, and gives back what it was asked.
    fn stand_in(answers: Vec<(&'static str, &'static str)>) -> (Hex, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let file = std::env::temp_dir().join(format!("voice-hex-{port}.json"));
        fs::write(&file, format!(r#"{{"port":{port},"token":"secret","pid":1}}"#)).unwrap();
        let asked = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for (status, body) in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut all = Vec::new();
                let mut buffer = [0; 4096];
                loop {
                    let count = stream.read(&mut buffer).unwrap();
                    all.extend(&buffer[..count]);
                    let text = String::from_utf8_lossy(&all).to_lowercase();
                    let Some(end) = text.find("\r\n\r\n") else { continue };
                    let length = text
                        .split("content-length: ")
                        .nth(1)
                        .map_or(0, |rest| rest.split('\r').next().unwrap().parse::<usize>().unwrap());
                    if String::from_utf8_lossy(&all[..end]).len() + 4 + length <= all.len() {
                        break;
                    }
                }
                asked.push(String::from_utf8_lossy(&all).into_owned());
                let length = body.len();
                write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}")
                    .unwrap();
            }
            asked
        });
        (Hex::new(file), asked)
    }

    #[test]
    fn a_recording_goes_to_a_model_that_knows_the_language() {
        let (hex, asked) =
            stand_in(vec![("200 OK", MODELS), ("200 OK", r#"{"transcript":"Dzień dobry.","durationMs":5}"#)]);
        assert_eq!(hex.write(&[0.0; 160], Some("pl")).unwrap(), "Dzień dobry.");
        let asked = asked.join().unwrap();
        assert!(asked[1].starts_with("POST /transcriptions?model=parakeet_v3&language=pl"), "{}", asked[1]);
        assert!(asked[1].to_lowercase().contains("authorization: bearer secret") && asked[1].contains("RIFF"));
    }

    #[test]
    fn what_is_missing_is_said() {
        let missing = Hex::new("/nowhere/local-api.json".into());
        assert_eq!(missing.check(None).unwrap_err(), NOT_RUNNING);
        let (hex, _) = stand_in(vec![("200 OK", MODELS)]);
        assert!(hex.check(Some("de")).unwrap_err().contains("no model for the language"));
        let (hex, _) = stand_in(vec![("200 OK", MODELS), ("500 Oh", r#"{"code":"transcription-failed"}"#)]);
        assert!(hex.write(&[0.0; 160], None).unwrap_err().contains("transcription-failed"));
    }
}
