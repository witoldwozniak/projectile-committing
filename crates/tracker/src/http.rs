//! As much HTTP as the tracker needs, which is always on this computer: one call for each connection, and an answer that
//! is read as it comes. An idle limit for each read is what the libraries at hand don't offer for a stream of events.

use std::io::{self, BufRead as _, BufReader, Read, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// Nobody answers for this long when the tracker is gone. On `/v1/changes` it says something every 15 seconds.
const SILENCE: Duration = Duration::from_secs(30);
const CONNECT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub enum Broken {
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

/// Sends one call. `url` is the tracker's address, as it stands in `tracker.json`.
pub fn call(url: &str, token: &str, method: &str, path: &str, body: &str) -> Result<Answer, Broken> {
    let address = url.strip_prefix("http://").and_then(|address| address.parse::<SocketAddr>().ok());
    let address = address.ok_or_else(|| Broken::Nobody(wrong(format!("{url} is no address of a tracker"))))?;
    let stream = TcpStream::connect_timeout(&address, CONNECT).map_err(Broken::Nobody)?;
    let request = format!(
        "{method} {path} HTTP/1.1\r\nhost: {address}\r\nauthorization: Bearer {token}\r\nconnection: close\r\n\
         content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    send(stream, &request).map_err(Broken::Midway)
}

fn send(mut stream: TcpStream, request: &str) -> io::Result<Answer> {
    stream.set_read_timeout(Some(SILENCE))?;
    stream.set_write_timeout(Some(SILENCE))?;
    stream.write_all(request.as_bytes())?;
    let mut from = BufReader::new(stream);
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
