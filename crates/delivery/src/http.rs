//! Plain HTTP to a program on this computer: one call for each connection, and answers that don't end, as the tracker's
//! changes. The tracker has to prove first that it is the one: format/README.md, "Finding it and signing in".

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use ring::hmac;

/// The longest answer with a proof that is read, with its head. Until it is checked it comes from a stranger.
const HEALTH: usize = 10_000;
/// How long all of that answer may take.
const PROOF: Duration = Duration::from_secs(5);
/// How long to wait for a connection.
const CONNECT: Duration = Duration::from_secs(5);

/// Why there is no answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Broken {
    /// Nothing was sent.
    Unreached(String),
    /// Somebody else is at the address. They weren't sent the call, and no sign-in.
    Stranger(String),
    /// It broke after that, so what was asked for may have been done.
    Lost(String),
}

impl Broken {
    pub fn words(&self) -> &str {
        match self {
            Broken::Unreached(why) | Broken::Stranger(why) | Broken::Lost(why) => why,
        }
    }
}

pub struct Call<'a> {
    pub method: &'a str,
    /// `http://` with a host and a port.
    pub base: &'a str,
    /// From the first `/` on.
    pub path: &'a str,
    /// The whole value of the header `Authorization`.
    pub sign_in: &'a str,
    /// The secret with which the other end has to prove who it is before it gets anything of this. The proof counts for one
    /// connection, so the call follows on the same one. `None` for a program that can't do that.
    pub proof: Option<&'a str>,
    /// JSON.
    pub body: Option<&'a str>,
    /// The longest silence. Reading fails after it.
    pub silence: Duration,
}

pub struct Answer {
    pub status: u16,
    pub body: BufReader<Body>,
}

impl Answer {
    pub fn text(mut self) -> Result<String, Broken> {
        let mut text = String::new();
        let read = self.body.read_to_string(&mut text);
        read.map(|_| text).map_err(|problem| Broken::Lost(problem.to_string()))
    }
}

pub fn send(call: &Call) -> Result<Answer, Broken> {
    let host = call.base.strip_prefix("http://").map(|host| host.trim_end_matches('/'));
    let Some(host) = host else { return Err(Broken::Unreached(format!("{} isn't a http:// address", call.base))) };
    let unreached = |problem: io::Error| Broken::Unreached(format!("nobody answers at {host}: {problem}"));
    let mut found = host.to_socket_addrs().map_err(unreached)?;
    let address = found.next().ok_or_else(|| Broken::Unreached(format!("{host} has no address")))?;
    let stream = TcpStream::connect_timeout(&address, CONNECT).map_err(unreached)?;
    if let Some(proof) = call.proof
        && !proves(&stream, host, address.port(), proof, PROOF).map_err(unreached)?
    {
        return Err(Broken::Stranger(format!("another program is at {host}, so it isn't sent anything")));
    }
    exchange(call, host, BufReader::new(stream))
        .map_err(|problem| Broken::Lost(format!("{host} didn't answer: {problem}")))
}

/// Whether the other end knows `proof`, which is never sent. The connection can take a call after that. The whole answer has
/// to come within `time`, and has one limit for its length, whatever it looks like.
fn proves(mut stream: &TcpStream, host: &str, port: u16, proof: &str, time: Duration) -> io::Result<bool> {
    let end = Instant::now() + time;
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|problem| io::Error::other(problem.to_string()))?;
    let challenge = hex(&random);
    stream.set_write_timeout(Some(time))?;
    let request = format!("GET /v1/health?challenge={challenge} HTTP/1.1\r\nhost: {host}\r\n\r\n");
    stream.write_all(request.as_bytes())?;
    let mut answer = Vec::new();
    let mut some = [0; 1024];
    loop {
        match health(&answer) {
            Health::Whole(health) => return Ok(is_proof(&health, port, &challenge, proof)),
            Health::Wrong => return Ok(false),
            Health::Unfinished if answer.len() >= HEALTH => return Ok(false),
            Health::Unfinished => {}
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        let most = some.len().min(HEALTH - answer.len());
        match stream.read(&mut some[..most])? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            read => answer.extend(&some[..read]),
        }
    }
}

enum Health {
    Unfinished,
    /// It can't become an answer with a proof any more.
    Wrong,
    /// The proof in it.
    Whole(String),
}

fn health(answer: &[u8]) -> Health {
    let Some(end) = answer.windows(4).position(|four| four == b"\r\n\r\n") else { return Health::Unfinished };
    let Ok((status, Left::Bytes(length))) = head(&mut &answer[..end + 4]) else { return Health::Wrong };
    let body = &answer[end + 4..];
    let length = usize::try_from(length).unwrap_or(usize::MAX);
    // More than it said would be taken for the answer to the call.
    if status != 200 || length > HEALTH || body.len() > length {
        return Health::Wrong;
    }
    if body.len() < length {
        return Health::Unfinished;
    }
    let health: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    health["proof"].as_str().map_or(Health::Wrong, |proof| Health::Whole(proof.to_owned()))
}

/// Whether `answer` proves that who sent it knows `proof`. With the port in it, a stranger can't have a tracker at another
/// port answer.
fn is_proof(answer: &str, port: u16, challenge: &str, proof: &str) -> bool {
    let key = hmac::Key::new(hmac::HMAC_SHA256, proof.as_bytes());
    let digit = |digit: u8| char::from(digit).to_digit(16);
    let bytes = answer.as_bytes().chunks(2).map(|two| match two {
        [a, b] => u8::try_from(digit(*a)? * 16 + digit(*b)?).ok(),
        _ => None,
    });
    let bytes: Option<Vec<u8>> = bytes.collect();
    bytes.is_some_and(|bytes| hmac::verify(&key, format!("{port}:{challenge}").as_bytes(), &bytes).is_ok())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn exchange(call: &Call, host: &str, mut stream: BufReader<TcpStream>) -> io::Result<Answer> {
    stream.get_ref().set_read_timeout(Some(call.silence))?;
    stream.get_ref().set_write_timeout(Some(call.silence))?;
    let Call { method, path, sign_in, .. } = call;
    let mut request = format!("{method} {path} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\n");
    request += &format!("authorization: {sign_in}\r\naccept: application/json, text/event-stream\r\n");
    if let Some(body) = call.body {
        request += &format!("content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len());
    } else {
        request += "\r\n";
    }
    stream.get_mut().write_all(request.as_bytes())?;
    let (status, left) = head(&mut stream)?;
    Ok(Answer { status, body: BufReader::new(Body { stream, left }) })
}

/// The status of an answer, and how much follows.
fn head(stream: &mut impl BufRead) -> io::Result<(u16, Left)> {
    let first = line(stream)?;
    let status = first.split(' ').nth(1).and_then(|status| status.parse().ok());
    let status = status.ok_or_else(|| wrong(format!("{first:?} isn't an answer")))?;
    let mut left = Left::ToTheEnd;
    loop {
        let line = line(stream)?;
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').ok_or_else(|| wrong(format!("{line:?} isn't a header")))?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("transfer-encoding") && value.eq_ignore_ascii_case("chunked") {
            left = Left::Chunk { left: 0, first: true };
        } else if name.eq_ignore_ascii_case("content-length") && !matches!(left, Left::Chunk { .. }) {
            left = Left::Bytes(value.parse().map_err(|_| wrong(format!("{value:?} isn't a length")))?);
        }
    }
    if status == 204 {
        left = Left::Bytes(0);
    }
    Ok((status, left))
}

fn wrong(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn line(from: &mut impl BufRead) -> io::Result<String> {
    let mut line = String::new();
    if from.read_line(&mut line)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

/// What an answer says, as it comes in.
pub struct Body {
    stream: BufReader<TcpStream>,
    left: Left,
}

enum Left {
    Bytes(u64),
    Chunk {
        left: u64,
        first: bool,
    },
    /// The end of the connection is the end of the answer.
    ToTheEnd,
}

impl Read for Body {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if let Left::Chunk { left: left @ 0, first } = &mut self.left {
            if !*first {
                line(&mut self.stream)?;
            }
            *first = false;
            let size = line(&mut self.stream)?;
            let size = size.split(';').next().unwrap_or_default().trim();
            *left = u64::from_str_radix(size, 16).map_err(|_| wrong(format!("{size:?} isn't the size of a chunk")))?;
            if *left == 0 {
                self.left = Left::Bytes(0);
            }
        }
        let left = match &mut self.left {
            Left::ToTheEnd => return self.stream.read(into),
            Left::Bytes(left) | Left::Chunk { left, .. } => left,
        };
        let most = into.len().min(usize::try_from(*left).unwrap_or(usize::MAX));
        if most == 0 {
            return Ok(0);
        }
        let read = self.stream.read(&mut into[..most])?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        *left -= read as u64;
        Ok(read)
    }
}

/// The `data` of the next event of a stream of them. `None` at its end.
pub fn event(from: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut data: Option<String> = None;
    loop {
        let mut line = String::new();
        if from.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            if data.is_some() {
                return Ok(data);
            }
        } else if let Some(more) = line.strip_prefix("data:") {
            let more = more.strip_prefix(' ').unwrap_or(more);
            match &mut data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(more);
                }
                None => data = Some(more.to_owned()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Answers one call with `answer`, and returns what came back and what was asked.
    fn exchange(answer: &'static str, body: Option<&str>) -> (Result<(u16, String), Broken>, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
            let mut asked = Vec::new();
            stream.read_to_end(&mut asked).ok();
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8(asked).unwrap()
        });
        let silence = Duration::from_secs(5);
        let got =
            send(&Call { method: "PUT", base: &base, path: "/a", sign_in: "Bearer t", proof: None, body, silence });
        let got = got.and_then(|answer| Ok((answer.status, answer.text()?)));
        (got, server.join().unwrap())
    }

    #[test]
    fn an_answer_is_read_whole_however_it_comes() {
        let (got, asked) = exchange("HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhelloXX", Some("{}"));
        assert_eq!(got, Ok((200, "hello".into())));
        assert!(asked.starts_with("PUT /a HTTP/1.1\r\n"), "{asked}");
        assert!(asked.contains("authorization: Bearer t\r\n") && asked.ends_with("content-length: 2\r\n\r\n{}"));
        let chunked = "HTTP/1.1 409 No\r\ntransfer-encoding: chunked\r\n\r\n3\r\nhel\r\n2;x=y\r\nlo\r\n0\r\n\r\n";
        assert_eq!(exchange(chunked, None).0, Ok((409, "hello".into())));
        assert_eq!(exchange("HTTP/1.1 200 OK\r\n\r\nto the end", None).0, Ok((200, "to the end".into())));
        assert_eq!(exchange("HTTP/1.1 204 No Content\r\n\r\n", None).0, Ok((204, String::new())));
    }

    #[test]
    fn an_answer_that_was_cut_off_is_not_taken_for_a_whole_one() {
        for cut in [
            "",
            "HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nhello",
            "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n5\r\nhello\r\n",
        ] {
            assert!(matches!(exchange(cut, None).0, Err(Broken::Lost(_))), "{cut:?}");
        }
    }

    #[test]
    fn nobody_there_means_that_nothing_was_sent() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");
        let silence = Duration::from_secs(1);
        let got = send(&Call { method: "GET", base: &base, path: "/", sign_in: "", proof: None, body: None, silence });
        assert!(matches!(got, Err(Broken::Unreached(_))));
    }

    #[test]
    fn a_proof_is_the_one_in_the_format_and_no_other() {
        let example: serde_json::Value =
            serde_json::from_str(include_str!("../../../format/tracker/health-proof.json")).unwrap();
        let challenge = example["request"]["path"].as_str().unwrap().split('=').nth(1).unwrap();
        let answer = example["response"]["body"]["proof"].as_str().unwrap();
        assert!(is_proof(answer, 4098, challenge, "proof-of-the-tracker"));
        // Of a tracker elsewhere, to another challenge, with another secret, and none at all.
        assert!(!is_proof(answer, 4099, challenge, "proof-of-the-tracker"));
        assert!(!is_proof(answer, 4098, "00", "proof-of-the-tracker"));
        assert!(!is_proof(answer, 4098, challenge, "another"));
        for wrong in ["", &answer[1..], &answer[..62], "zz", "+1", "żó"] {
            assert!(!is_proof(wrong, 4098, challenge, "proof-of-the-tracker"), "{wrong}");
        }
    }

    /// Whoever took the tracker's address after a crash sees a challenge, and nothing else.
    #[test]
    fn a_stranger_gets_no_sign_in() {
        let long = "HTTP/1.1 200 OK\r\ncontent-length: 99999999\r\n\r\n{}".to_owned();
        let endless = "HTTP/1.1 200 OK\r\n\r\n{}".to_owned();
        let proof = "0".repeat(64);
        let wrong = format!("HTTP/1.1 200 OK\r\ncontent-length: 76\r\n\r\n{{\"proof\": \"{proof}\"}}");
        for answer in [long, endless, wrong, "HTTP/1.1 404 No\r\ncontent-length: 0\r\n\r\n".into()] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let stranger = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream.write_all(answer.as_bytes()).unwrap();
                let mut heard = String::new();
                // It ends when the other side hangs up, maybe not politely.
                stream.read_to_string(&mut heard).ok();
                heard
            });
            let (sign_in, proof, silence) = ("Bearer secret", Some("of the tracker"), Duration::from_secs(5));
            let got =
                send(&Call { method: "PUT", base: &base, path: "/a", sign_in, proof, body: Some("words"), silence });
            assert!(matches!(got.map(|answer| answer.status), Err(Broken::Stranger(_))));
            let heard = stranger.join().unwrap();
            assert!(!["secret", "PUT", "words", "of the tracker"].iter().any(|word| heard.contains(word)), "{heard}");
        }
    }

    /// What `proves` says of somebody who answers with `answer`, and how long that took.
    fn meet(time: Duration, answer: impl FnOnce(TcpStream) + Send + 'static) -> (io::Result<bool>, Duration) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || answer(listener.accept().unwrap().0));
        let start = Instant::now();
        let stream = TcpStream::connect(address).unwrap();
        (proves(&stream, "127.0.0.1", address.port(), "secret", time), start.elapsed())
    }

    #[test]
    fn a_stranger_can_neither_fill_the_memory_nor_keep_the_program_waiting() {
        // A head that never ends. It is over long before its time, because it is too long.
        let (proven, took) =
            meet(Duration::from_secs(60), |mut stream| while stream.write_all(&[b'x'; 4096]).is_ok() {});
        assert!(matches!(proven, Ok(false)) && took < Duration::from_secs(30), "{proven:?} after {took:?}");
        // A byte now and then: each comes in time, and all of them don't.
        let drip = |mut stream: TcpStream| {
            while stream.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        let (proven, took) = meet(Duration::from_millis(400), drip);
        assert!(proven.is_err() && took < Duration::from_secs(5), "{proven:?} after {took:?}");
    }

    #[test]
    fn events_come_out_one_by_one_without_the_comments() {
        let mut text =
            "id: 1\nevent: change\ndata: {\"a\":\ndata: 1}\n\n: still here\n\ndata:x\n\ndata: cut off".as_bytes();
        assert_eq!(event(&mut text).unwrap().as_deref(), Some("{\"a\":\n1}"));
        assert_eq!(event(&mut text).unwrap().as_deref(), Some("x"));
        assert_eq!(event(&mut text).unwrap(), None);
    }
}
