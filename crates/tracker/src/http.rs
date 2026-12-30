//! As much HTTP as the tracker needs, which is always on this computer: one call for each connection, after the tracker has
//! proved that it is the one, and an answer that is read as it comes. An idle limit for each read is what the libraries at
//! hand don't offer for a stream of events.
//!
//! It is the only code that sends a token to the tracker. Whoever calls names the token, and it goes out only on a
//! connection that [`open`] gave back:
//!
//! ```no_run
//! # fn list(access: &types::tracker::Access) -> Result<(), tracker::http::Broken> {
//! let (line, _health) = tracker::http::open(access)?;
//! let answer = line.call(&access.tokens.delivery, "GET", "/v1/records", "")?;
//! # Ok(())
//! # }
//! ```

use std::fmt;
use std::io::{self, BufRead as _, BufReader, Read, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use ring::hmac;
use ring::rand::{SecureRandom as _, SystemRandom};
use types::tracker::Access;

/// What the tracker calls itself in `GET /v1/health`.
const PROGRAM: &str = "projectile-committing-tracker";
/// Nobody answers for this long when the tracker is gone. On `/v1/changes` it says something every 15 seconds.
const SILENCE: Duration = Duration::from_secs(30);
const CONNECT: Duration = Duration::from_secs(2);
/// How long the whole answer with the proof may take, from the first byte of its head to the last of its body.
const ANSWER: Duration = Duration::from_secs(5);
/// The least that a `proof` has to have: 128 random bits. With less, a stranger could work out the answer too.
const LEAST_PROOF: usize = 22;
/// How long that answer may be, with its head.
const LONGEST_HEALTH: u64 = 10_000;

#[derive(Debug)]
pub enum Broken {
    /// Somebody is at the address, but it isn't the tracker. It got no token, and nothing else.
    Stranger {
        /// It says that it is the tracker, and gives no proof at all, as one from before the proof would.
        older: bool,
    },
    /// Nobody is at the address, so nothing was sent.
    Nobody(io::Error),
    /// It broke later: the call may have arrived.
    Midway(io::Error),
    /// The tracker is there and answered, but with a server error of its own, such as when the disk is full. It carries
    /// the tracker's own words. No token was sent.
    NotWorking(String),
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Broken::Stranger { older } => {
                f.write_str(
                    "Another program answers in place of the part of the app that keeps tasks. It was sent nothing.",
                )?;
                if *older {
                    f.write_str(" It may be from an older version of the app. Close the app and open it again.")?;
                }
                Ok(())
            }
            Broken::Nobody(e) => write!(f, "The part of the app that keeps tasks can't be reached: {e}."),
            Broken::Midway(e) => write!(f, "The connection to the part of the app that keeps tasks broke: {e}."),
            Broken::NotWorking(why) => write!(f, "The part of the app that keeps tasks doesn't work right now. {why}"),
        }
    }
}

impl std::error::Error for Broken {}

/// What the tracker answered. A status that isn't a success is an answer too.
pub struct Answer {
    pub status: u16,
    body: Body,
}

struct Body {
    from: BufReader<Guarded>,
    left: Left,
}

/// A connection that may be a stranger's. Until the tracker has proved itself, it can neither send without an end nor take
/// for ever.
struct Guarded {
    stream: TcpStream,
    /// How much may still come, and until when. `None` once the tracker has proved itself.
    limit: Option<(u64, Instant)>,
}

impl Read for Guarded {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let Some((left, until)) = &mut self.limit else { return self.stream.read(into) };
        if *left == 0 {
            return Err(wrong("the answer is too long".into()));
        }
        let time = until.saturating_duration_since(Instant::now());
        if time.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the answer took too long"));
        }
        self.stream.set_read_timeout(Some(time))?;
        let most = into.len().min(*left as usize);
        let read = self.stream.read(&mut into[..most])?;
        *left -= read as u64;
        Ok(read)
    }
}

/// How much of the body is still to come.
enum Left {
    Bytes(u64),
    /// In this chunk. Another one follows.
    Chunk(u64),
    /// Until the connection ends.
    All,
}

/// A connection to the tracker, which has proved that it is the one. It takes one more call.
pub struct Line {
    from: BufReader<Guarded>,
    address: SocketAddr,
}

/// Connects, and lets the tracker prove that it is the one. Another program can take the port of a tracker that crashed,
/// so nobody gets a token before that, and the proof counts for this connection only. Gives back what
/// `GET /v1/health` answered too.
pub fn open(access: &Access) -> Result<(Line, String), Broken> {
    let address = access.url.strip_prefix("http://").and_then(|address| address.parse::<SocketAddr>().ok());
    let address = address.ok_or_else(|| Broken::Nobody(wrong(format!("{} is no address of a tracker", access.url))))?;
    if access.proof.len() < LEAST_PROOF {
        return Err(Broken::Nobody(wrong("the proof in tracker.json is missing or too short".into())));
    }
    let stream = TcpStream::connect_timeout(&address, CONNECT).map_err(Broken::Nobody)?;
    let mut challenge = [0; 32];
    SystemRandom::new().fill(&mut challenge).expect("the system has random numbers");
    let challenge: String = challenge.iter().map(|byte| format!("{byte:02x}")).collect();
    // Whatever breaks until here has changed nothing.
    let (from, status, health) = ask(stream, &address, &challenge).map_err(|e| match e.kind() {
        io::ErrorKind::InvalidData => Broken::Stranger { older: false },
        _ => Broken::Nobody(e),
    })?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, access.proof.as_bytes());
    let proven = status == 200
        && proof(&health).is_some_and(|proof| {
            hmac::verify(&key, format!("{}:{challenge}", address.port()).as_bytes(), &proof).is_ok()
        });
    if !proven {
        // The tracker that can't read its records answers `GET /v1/health` with a server error in its own words (the disk
        // is full, say). That is the tracker not working, not a stranger. No token is sent either way.
        if (500..600).contains(&status)
            && let Some(why) = problem_message(&health)
        {
            return Err(Broken::NotWorking(why));
        }
        let said: serde_json::Value = serde_json::from_str(&health).unwrap_or_default();
        return Err(Broken::Stranger { older: said["program"] == PROGRAM && said["proof"].is_null() });
    }
    Ok((Line { from, address }, health))
}

/// Asks for the proof, and leaves the connection open for one more call.
fn ask(stream: TcpStream, address: &SocketAddr, challenge: &str) -> io::Result<(BufReader<Guarded>, u16, String)> {
    stream.set_write_timeout(Some(SILENCE))?;
    let request = format!("GET /v1/health?challenge={challenge} HTTP/1.1\r\nhost: {address}\r\n\r\n");
    let guarded = Guarded { stream, limit: Some((LONGEST_HEALTH, Instant::now() + ANSWER)) };
    let mut answer = send(BufReader::new(guarded), &request)?;
    // One without an end would never leave the connection to the next call.
    if !matches!(answer.body.left, Left::Bytes(0..=LONGEST_HEALTH)) {
        return Ok((answer.body.from, 0, String::new()));
    }
    let mut health = String::new();
    answer.body.read_to_string(&mut health)?;
    Ok((answer.body.from, answer.status, health))
}

/// The message of a server-error answer that is shaped like the tracker's own (`error` and `message`), so a 5xx from the
/// real tracker reads as the tracker not working rather than as a stranger. A stranger that answers in another shape, or
/// none, isn't taken for the tracker.
fn problem_message(health: &str) -> Option<String> {
    let said: serde_json::Value = serde_json::from_str(health).ok()?;
    let message = said["message"].as_str().filter(|message| !message.is_empty())?;
    said["error"].as_str()?;
    Some(message.to_owned())
}

/// The proof in an answer, as bytes.
fn proof(health: &str) -> Option<Vec<u8>> {
    let health: serde_json::Value = serde_json::from_str(health).ok()?;
    let proof = health["proof"].as_str()?.as_bytes().chunks(2);
    proof.map(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()).collect()
}

impl Line {
    /// Sends the call that this connection was opened for, signed in with `token`. `body` is JSON, or empty.
    ///
    /// A method, path or token with a space, a line break or anything else that isn't a visible ASCII character is
    /// refused, and nothing is sent: it could add a header or a second call. Ids can be from agents.
    pub fn call(self, token: &str, method: &str, path: &str, body: &str) -> Result<Answer, Broken> {
        for (what, text) in [("method", method), ("path", path), ("token", token)] {
            if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_graphic()) {
                return Err(Broken::Nobody(wrong(format!("this can't be sent as a {what}: {:?}", hidden(what, text)))));
            }
        }
        let Line { mut from, address } = self;
        from.get_mut().limit = None;
        from.get_ref().stream.set_read_timeout(Some(SILENCE)).map_err(Broken::Nobody)?;
        let request = format!(
            "{method} {path} HTTP/1.1\r\nhost: {address}\r\nauthorization: Bearer {token}\r\nconnection: close\r\n\
             content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        );
        send(from, &request).map_err(Broken::Midway)
    }
}

fn send(mut from: BufReader<Guarded>, request: &str) -> io::Result<Answer> {
    from.get_mut().stream.write_all(request.as_bytes())?;
    let first = line(&mut from)?;
    let status = first.split(' ').nth(1).and_then(|status| status.parse().ok());
    let status = status.ok_or_else(|| wrong(format!("not an answer of the tracker: {first}")))?;
    let mut left = Left::All;
    loop {
        let header = line(&mut from)?;
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':').ok_or_else(|| wrong(format!("not a header: {header}")))?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            left = Left::Bytes(value.parse().map_err(|_| wrong(format!("not a length: {value}")))?);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            if !value.eq_ignore_ascii_case("chunked") {
                return Err(wrong(format!("an answer in {value}, which nobody asked for")));
            }
            left = Left::Chunk(0);
        }
    }
    if status == 204 {
        left = Left::Bytes(0);
    }
    Ok(Answer { status, body: Body { from, left } })
}

/// A token never stands in a message.
fn hidden<'a>(what: &str, text: &'a str) -> &'a str {
    if what == "token" { "…" } else { text }
}

fn wrong(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// A line without its end. One that ends early is an error.
fn line(from: &mut BufReader<Guarded>) -> io::Result<String> {
    let mut line = String::new();
    from.read_line(&mut line)?;
    let line = line.strip_suffix('\n').ok_or(io::ErrorKind::UnexpectedEof)?;
    Ok(line.strip_suffix('\r').unwrap_or(line).to_owned())
}

impl Answer {
    pub fn text(mut self) -> io::Result<String> {
        let mut text = String::new();
        self.body.read_to_string(&mut text)?;
        Ok(text)
    }

    /// Line by line as they come. When nothing comes for 30 seconds, the last one is an error.
    pub fn lines(self) -> io::Lines<impl io::BufRead> {
        BufReader::new(self.body).lines()
    }
}

impl Read for Body {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if into.is_empty() {
            return Ok(0);
        }
        if let Left::Chunk(0) = self.left {
            let size = line(&mut self.from)?;
            let size = size.split(';').next().unwrap_or_default();
            let size = u64::from_str_radix(size.trim(), 16).map_err(|_| wrong(format!("not a size: {size}")))?;
            self.left = if size == 0 { Left::Bytes(0) } else { Left::Chunk(size) };
        }
        let most = match self.left {
            Left::Bytes(0) => return Ok(0),
            Left::Bytes(left) | Left::Chunk(left) => left.min(into.len() as u64) as usize,
            Left::All => into.len(),
        };
        let read = self.from.read(&mut into[..most])?;
        match &mut self.left {
            Left::All => return Ok(read),
            Left::Bytes(_) | Left::Chunk(_) if read == 0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            Left::Bytes(left) => *left -= read as u64,
            Left::Chunk(left) => {
                *left -= read as u64;
                if *left == 0 {
                    line(&mut self.from)?;
                }
            }
        }
        Ok(read)
    }
}
