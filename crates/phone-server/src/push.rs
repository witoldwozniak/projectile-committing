//! Sends a notification to a phone through the push service of its maker: Web Push, with the content encrypted for the
//! phone (RFC 8291) and signed with this computer's key (RFC 8292). The service sees when something comes and how long it
//! is, not what it says.

use std::path::Path;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::hkdf::{HKDF_SHA256, KeyType, Salt};
use ring::rand::{SecureRandom as _, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _};
use serde_json::json;
use types::Time;

use crate::files;
use crate::phones::Subscription;

/// The services of Apple, Google, Mozilla and Microsoft. One that starts with a dot stands for all under it. Nothing is sent anywhere else, so a phone can't make this
/// computer call other addresses.
const SERVICES: &[&str] =
    &[".push.apple.com", "fcm.googleapis.com", ".push.services.mozilla.com", ".notify.windows.com"];
/// Who to tell when something is wrong with the messages. The services ask for it.
const CONTACT: &str = "https://github.com/witoldwozniak/projectile-committing";
/// How long the service keeps a message for a phone that is off, in seconds.
const KEEP: u32 = 12 * 60 * 60;
/// The most that every service takes, with some room for what the encryption adds.
const LONGEST: usize = 3000;

pub struct Sender {
    key: EcdsaKeyPair,
    /// A service beside [`SERVICES`], for tests.
    other: Option<String>,
    agent: ureq::Agent,
}

/// Why a message didn't get to the service.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// The phone doesn't take any more: the app was deleted, or notifications were turned off.
    Gone,
    Other(String),
}

struct Length(usize);

impl KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

/// HKDF with SHA-256, for lengths that fit one block.
fn derive<const N: usize>(salt: &[u8], secret: &[u8], info: &[&[u8]]) -> [u8; N] {
    let mut out = [0; N];
    let key = Salt::new(HKDF_SHA256, salt).extract(secret);
    let filled = key.expand(info, Length(N)).and_then(|okm| okm.fill(&mut out));
    filled.expect("the length is allowed");
    out
}

fn origin(address: &str) -> Option<&str> {
    let start = address.find("://")? + 3;
    let end = address[start..].find(['/', '?', '#']).map_or(address.len(), |end| start + end);
    Some(&address[..end])
}

impl Sender {
    /// Reads this computer's key from `folder`, or makes one. The phones know it, so it has to stay the same.
    pub fn new(folder: &Path, other: Option<String>) -> Result<Sender, String> {
        let file = folder.join("phone-push-key.json");
        let text = match files::read::<String>(&file)? {
            Some(text) => text,
            None => {
                let made = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new());
                let text = URL_SAFE_NO_PAD.encode(made.expect("the system has random numbers"));
                files::write(&file, &text)?;
                text
            }
        };
        let broken = || format!("{} isn't a key.", file.display());
        let bytes = URL_SAFE_NO_PAD.decode(text).map_err(|_| broken())?;
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &bytes, &SystemRandom::new());
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .max_redirects(0)
            .http_status_as_error(false)
            .build();
        Ok(Sender { key: key.map_err(|_| broken())?, other, agent: agent.into() })
    }

    /// What a phone needs to know to take messages from this computer.
    pub fn public_key(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.key.public_key())
    }

    /// Whether messages for `phone` can be sent: to a service that is known, with keys that are some.
    pub fn takes(&self, phone: &Subscription) -> bool {
        self.knows(&phone.endpoint) && self.encrypted(phone, b"").is_some()
    }

    fn knows(&self, endpoint: &str) -> bool {
        let Some(origin) = origin(endpoint) else { return false };
        if self.other.as_deref() == Some(origin) {
            return true;
        }
        let Some(host) = origin.strip_prefix("https://") else { return false };
        let plain = host.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-".contains(&byte));
        plain && SERVICES.iter().any(|service| host == *service || service.starts_with('.') && host.ends_with(service))
    }

    fn encrypted(&self, phone: &Subscription, text: &[u8]) -> Option<Vec<u8>> {
        let theirs = URL_SAFE_NO_PAD.decode(phone.p256dh.trim_end_matches('=')).ok()?;
        let auth = URL_SAFE_NO_PAD.decode(phone.auth.trim_end_matches('=')).ok()?;
        if auth.len() != 16 {
            return None;
        }
        let random = SystemRandom::new();
        let mine = EphemeralPrivateKey::generate(&ECDH_P256, &random).expect("the system has random numbers");
        let ours = mine.compute_public_key().expect("a new key has a public half");
        let secret: [u8; 32] = agree_ephemeral(mine, &UnparsedPublicKey::new(&ECDH_P256, &theirs), |shared| {
            derive(&auth, shared, &[b"WebPush: info\0", &theirs, ours.as_ref()])
        })
        .ok()?;
        let mut salt = [0; 16];
        random.fill(&mut salt).expect("the system has random numbers");
        let key: [u8; 16] = derive(&salt, &secret, &[b"Content-Encoding: aes128gcm\0"]);
        let nonce: [u8; 12] = derive(&salt, &secret, &[b"Content-Encoding: nonce\0"]);
        // The 2 says that this is the last piece.
        let mut sealed = [text, &[2]].concat();
        let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).expect("16 bytes"));
        let nonce = Nonce::assume_unique_for_key(nonce);
        key.seal_in_place_append_tag(nonce, Aad::empty(), &mut sealed).expect("it is short");
        let size = 4096_u32.to_be_bytes();
        Some([&salt[..], &size, &[ours.as_ref().len() as u8], ours.as_ref(), &sealed].concat())
    }

    fn signature(&self, endpoint: &str, now: Time) -> String {
        let part = |value: serde_json::Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let until = now / 1000 + i64::from(KEEP);
        let claims = json!({ "aud": origin(endpoint), "exp": until, "sub": CONTACT });
        let signed = format!("{}.{}", part(json!({ "typ": "JWT", "alg": "ES256" })), part(claims));
        let signature = self.key.sign(&SystemRandom::new(), signed.as_bytes()).expect("the system has random numbers");
        format!("vapid t={signed}.{}, k={}", URL_SAFE_NO_PAD.encode(signature), self.public_key())
    }

    /// Sends `text`. One with the same `topic` takes the place of an older one that the phone hasn't got yet.
    pub fn send(&self, phone: &Subscription, topic: &str, text: &str, now: Time) -> Result<(), Failure> {
        let odd = || Failure::Other("The phone's address for notifications isn't one of a known service.".into());
        assert!(text.len() <= LONGEST, "a notification of {} bytes", text.len());
        if !self.knows(&phone.endpoint) {
            return Err(odd());
        }
        let body = self.encrypted(phone, text.as_bytes()).ok_or_else(odd)?;
        let sent = self
            .agent
            .post(&phone.endpoint)
            .header("authorization", self.signature(&phone.endpoint, now))
            .header("content-encoding", "aes128gcm")
            .header("content-type", "application/octet-stream")
            .header("ttl", KEEP.to_string())
            .header("urgency", "high")
            .header("topic", topic)
            .send(&body[..]);
        match sent.map(|answer| answer.status().as_u16()) {
            Ok(200..=299) => Ok(()),
            Ok(404 | 410) => Err(Failure::Gone),
            Ok(status) => Err(Failure::Other(format!("The push service answered {status}."))),
            Err(problem) => Err(Failure::Other(format!("The push service can't be reached: {problem}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phones::tests::Folder;

    fn phone(endpoint: &str) -> Subscription {
        // The example of RFC 8291.
        Subscription {
            endpoint: endpoint.into(),
            p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
        }
    }

    /// The numbers in the appendix of RFC 8291.
    #[test]
    fn keys_are_derived_as_the_standard_says() {
        let bytes = |text: &str| URL_SAFE_NO_PAD.decode(text).unwrap();
        let theirs = bytes(&phone("").p256dh);
        let ours = bytes("BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8");
        let shared = bytes("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");
        let secret: [u8; 32] = derive(&bytes("BTBZMqHH6r4Tts7J_aSIgg"), &shared, &[b"WebPush: info\0", &theirs, &ours]);
        assert_eq!(URL_SAFE_NO_PAD.encode(secret), "S4lYMb_L0FxCeq0WhDx813KgSYqU26kOyzWUdsXYyrg");
        let salt = bytes("DGv6ra1nlYgDCS1FRnbzlw");
        let key: [u8; 16] = derive(&salt, &secret, &[b"Content-Encoding: aes128gcm\0"]);
        assert_eq!(URL_SAFE_NO_PAD.encode(key), "oIhVW04MRdy2XN9CiKLxTg");
        let nonce: [u8; 12] = derive(&salt, &secret, &[b"Content-Encoding: nonce\0"]);
        assert_eq!(URL_SAFE_NO_PAD.encode(nonce), "4h_95klXJ5E_qnoN");
    }

    #[test]
    fn only_known_services_are_called() {
        let folder = Folder::new();
        let sender = Sender::new(&folder.0, Some("http://127.0.0.1:9".into())).unwrap();
        for known in [
            "https://web.push.apple.com/abc",
            "https://fcm.googleapis.com/fcm/send/a:b",
            "https://updates.push.services.mozilla.com/wpush/v2/a",
            "http://127.0.0.1:9/a",
        ] {
            assert!(sender.takes(&phone(known)), "{known}");
        }
        for other in [
            "http://web.push.apple.com/abc",
            "https://example.com/a",
            "https://storage.googleapis.com/a",
            "https://example.com/.push.apple.com",
            "https://example.com?.push.apple.com",
            "https://me@web.push.apple.com/",
            "https://127.0.0.1:4096#.push.apple.com",
            "https://web.push.apple.com:8443/",
            "http://127.0.0.1:4096/",
            "",
        ] {
            assert!(!sender.takes(&phone(other)), "{other}");
        }
        let mut odd = phone("https://web.push.apple.com/abc");
        odd.p256dh = "AAAA".into();
        assert!(!sender.takes(&odd));
    }

    #[test]
    fn the_key_stays_the_same() {
        let folder = Folder::new();
        let key = || Sender::new(&folder.0, None).unwrap().public_key();
        assert_eq!(key(), key());
    }
}
