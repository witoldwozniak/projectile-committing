//! With the real models. They are downloaded once, 8 GB for all, to `target/voices` or where `PROJECTILE_VOICES` says.
//!
//! ```sh
//! cargo test -p voice --features models --release --test models -- --test-threads 1 --nocapture
//! ```
//!
//! With Hex running (or `VOICE_HEX` naming its `local-api.json`) it also writes down what the voices say.
#![cfg(all(feature = "models", not(target_arch = "wasm32")))]

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use voice::ears::Runtime;
use voice::hex::Hex;
use voice::store::{Catalog, Store};
use voice::talk::SPEAKS;
use voice::voices::Voice;

fn store() -> Store {
    let usual = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/voices");
    Store { root: std::env::var_os("PROJECTILE_VOICES").map_or(usual, PathBuf::from) }
}

fn install(what: &str) -> Store {
    let store = store();
    store
        .install(&Catalog::read(), &Catalog::read().pack(what).unwrap(), &AtomicBool::new(false), &mut |_, _| {})
        .unwrap();
    store
}

fn runtime() -> Runtime {
    Runtime::open(&install("listening").path(Catalog::read().program("onnxruntime"))).unwrap()
}

fn hex() -> Option<Hex> {
    std::env::var_os("VOICE_HEX").map(|file| Hex::new(file.into()))
}

fn speaks(id: &str, text: &str) -> Option<String> {
    let store = install(id);
    let runtime = runtime();
    let catalog = Catalog::read();
    let entry = catalog.voice(id).unwrap();
    let begin = Instant::now();
    let mut voice = Voice::load(entry, &catalog, &store, Some(&runtime)).unwrap();
    let loaded = begin.elapsed().as_secs_f32();
    let begin = Instant::now();
    let (mut sound, mut first) = (Vec::new(), None);
    voice
        .speak(text, &mut |piece| {
            if !piece.is_empty() {
                first.get_or_insert_with(|| begin.elapsed().as_secs_f32());
            }
            sound.extend_from_slice(piece);
            true
        })
        .unwrap();
    let (all, seconds) = (begin.elapsed().as_secs_f32(), sound.len() as f32 / SPEAKS as f32);
    println!("{id}: loaded in {loaded:.1} s, began after {:.2} s, {seconds:.1} s in {all:.1} s", first.unwrap());
    assert!((1.0..20.0).contains(&seconds), "{id} made {seconds} s");
    let loud = (sound.iter().map(|sample| sample * sample).sum::<f32>() / sound.len() as f32).sqrt();
    assert!(loud > 0.01, "{id} is silent: {loud}");
    if let Some(folder) = std::env::var_os("VOICE_OUT") {
        std::fs::write(PathBuf::from(folder).join(format!("{id}.wav")), voice::sound::wav(&sound, SPEAKS)).unwrap();
    }
    let ears: Vec<f32> = sound.as_chunks::<3>().0.iter().map(|three| three.iter().sum::<f32>() / 3.0).collect();
    let written = hex().map(|hex| hex.write(&ears, Some(&entry.language)).unwrap());
    println!("{id}: {written:?}");
    written
}

fn check(id: &str, text: &str, words: &[&str]) {
    if let Some(written) = speaks(id, text) {
        let written = written.to_lowercase();
        for word in words {
            assert!(written.contains(word), "{id} didn't say \"{word}\": {written}");
        }
    }
}

const ENGLISH: &str = "The tests pass now. Shall I open a pull request?";
const POLISH: &str = "Testy już przechodzą. Otworzyłem pull requesta i czekam 15 minut.";

#[test]
fn phonon() {
    check("phonon", ENGLISH, &["tests pass", "pull request"]);
}

#[test]
fn kokoro() {
    check("kokoro", ENGLISH, &["tests pass", "pull request"]);
}

#[test]
fn zonos() {
    check("zonos", ENGLISH, &["tests pass", "pull request"]);
}

#[test]
fn supertonic() {
    check("supertonic-f", POLISH, &["testy", "przechodzą", "otworzyłem", "minut"]);
    check("supertonic-m", POLISH, &["testy", "przechodzą", "otworzyłem", "minut"]);
}

#[test]
fn reverb() {
    check("reverb", POLISH, &["testy", "przechodzą", "otworzyłem", "minut"]);
}

#[test]
fn voxcpm2() {
    check("voxcpm2", "Testy już przechodzą.", &["testy", "przechodzą"]);
}
