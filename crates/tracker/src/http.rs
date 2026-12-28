//! As much HTTP as the tracker needs, which is always on this computer: one call for each connection after the tracker has
//! proved that it is the one, and an answer that
//! is read as it comes. An idle limit for each read is what the libraries at hand don't offer for a stream of events.

use std::io::{self, BufRead as _, BufReader, Read, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use ring::hmac;
use ring::rand::{SecureRandom as _, SystemRandom};
use types::tracker::Access;

/// Nobody answers for this long when the tracker is gone. On `/v1/changes` it says something every 15 seconds.
const SILENCE: Duration = Duration::from_secs(30);
const CONNECT: Duration = Duration::from_secs(2);
/// How long the proof may take.
const ANSWER: Duration = Duration::from_secs(5);
/// The longest answer with a proof that is read.
const LONGEST_HEALTH: u64 = 10_000;

#[derive(Debug)]
pub enum Broken {
    /// Somebody is at the address, but it isn't the tracker. It got no token, and nothing else.
    Stranger,
    /// Nobody is at the address, so nothing was sent.
    Nobody(io::Error),
    /// It broke later: the call may have arrived.
    Midway(io::Error),
}

pub struct Answer {
    pub status: u16,
    body: Body,
}

struct Body {
    from: BufReader<TcpStream>,
    left: Left,
}

/// How much of the body is still to come.
enum Left {
    Bytes(u64),
    /// In this chunk. Another one follows.
    Chunk(u64),
    /// Until the connection ends.
    All,
}

/// A connection to the tracker, which has proved that it is the one. Each takes one more call.
pub struct Line<'a> {
    from: BufReader<TcpStream>,
    address: SocketAddr,
    token: &'a str,
}

/// Connects, and lets the tracker prove that it is the one. Another program can take the port of a tracker that crashed,
/// so nobody gets a token before that, and the proof counts for this connection only. Gives back what
/// `GET /v1/health` answered too.
pub fn open(access: &Access) -> Result<(Line<'_>, String), Broken> {
    let address = access.url.strip_prefix("http://").and_then(|address| address.parse::<SocketAddr>().ok());
    let address = address.ok_or_else(|| Broken::Nobody(wrong(format!("{} is no address of a tracker", access.url))))?;
    let stream = TcpStream::connect_timeout(&address, CONNECT).map_err(Broken::Nobody)?;
    let mut challenge = [0; 32];
    SystemRandom::new().fill(&mut challenge).expect("the system has random numbers");
    let challenge: String = challenge.iter().map(|byte| format!("{byte:02x}")).collect();
    // Whatever breaks until here has changed nothing.
    let (from, status, health) = ask(stream, &address, &challenge).map_err(Broken::Nobody)?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, access.proof.as_bytes());
    let proven = status == 200
        && proof(&health).is_some_and(|proof| {
            hmac::verify(&key, format!("{}:{challenge}", address.port()).as_bytes(), &proof).is_ok()
        });
    if !proven {
        return Err(Broken::Stranger);
    }
    Ok((Line { from, address, token: &access.tokens.window }, health))
}

/// Asks for the proof, and leaves the connection open for one more call.
fn ask(stream: TcpStream, address: &SocketAddr, challenge: &str) -> io::Result<(BufReader<TcpStream>, u16, String)> {
    stream.set_read_timeout(Some(ANSWER))?;
    stream.set_write_timeout(Some(SILENCE))?;
    let request = format!("GET /v1/health?challenge={challenge} HTTP/1.1\r\nhost: {address}\r\n\r\n");
    let mut answer = send(BufReader::new(stream), &request)?;
    // One without an end would never leave the connection to the next call.
    if !matches!(answer.body.left, Left::Bytes(0..=LONGEST_HEALTH)) {
        return Ok((answer.body.from, 0, String::new()));
    }
    let mut health = String::new();
    answer.body.read_to_string(&mut health)?;
    Ok((answer.body.from, answer.status, health))
}

/// The proof in an answer, as bytes.
fn proof(health: &str) -> Option<Vec<u8>> {
    let health: serde_json::Value = serde_json::from_str(health).ok()?;
    let proof = health["proof"].as_str()?.as_bytes().chunks(2);
    proof.map(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()).collect()
}

impl Line<'_> {
    /// Sends the call that this connection was opened for.
    pub fn call(self, method: &str, path: &str, body: &str) -> Result<Answer, Broken> {
        let Line { from, address, token } = self;
        from.get_ref().set_read_timeout(Some(SILENCE)).map_err(Broken::Nobody)?;
        let request = format!(
            "{method} {path} HTTP/1.1\r\nhost: {address}\r\nauthorization: Bearer {token}\r\nconnection: close\r\n\
             content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        );
        send(from, &request).map_err(Broken::Midway)
    }
}

fn send(mut from: BufReader<TcpStream>, request: &str) -> io::Result<Answer> {
    from.get_mut().write_all(request.as_bytes())?;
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

fn wrong(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// A line without its end. One that ends early is an error.
fn line(from: &mut BufReader<TcpStream>) -> io::Result<String> {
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
