//! Plain HTTP to a program on this computer: one call for each connection, and answers that don't end, as the tracker's
//! changes.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// How long to wait for a connection.
const CONNECT: Duration = Duration::from_secs(5);

/// Why there is no answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Broken {
    /// Nothing was sent.
    Unreached(String),
    /// It broke after that, so what was asked for may have been done.
    Lost(String),
}

impl Broken {
    pub fn words(&self) -> &str {
        match self {
            Broken::Unreached(why) | Broken::Lost(why) => why,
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
    exchange(call, host, stream).map_err(|problem| Broken::Lost(format!("{host} didn't answer: {problem}")))
}

fn exchange(call: &Call, host: &str, mut stream: TcpStream) -> io::Result<Answer> {
    stream.set_read_timeout(Some(call.silence))?;
    stream.set_write_timeout(Some(call.silence))?;
    let Call { method, path, sign_in, .. } = call;
    let mut request = format!("{method} {path} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\n");
    request += &format!("authorization: {sign_in}\r\naccept: application/json, text/event-stream\r\n");
    if let Some(body) = call.body {
        request += &format!("content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len());
    } else {
        request += "\r\n";
    }
    stream.write_all(request.as_bytes())?;

    let mut stream = BufReader::new(stream);
    let first = line(&mut stream)?;
    let status = first.split(' ').nth(1).and_then(|status| status.parse().ok());
    let status = status.ok_or_else(|| wrong(format!("{first:?} isn't an answer")))?;
    let mut left = Left::ToTheEnd;
    loop {
        let line = line(&mut stream)?;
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
    Ok(Answer { status, body: BufReader::new(Body { stream, left }) })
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
        let got = send(&Call { method: "PUT", base: &base, path: "/a", sign_in: "Bearer t", body, silence });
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
        let got = send(&Call { method: "GET", base: &base, path: "/", sign_in: "", body: None, silence });
        assert!(matches!(got, Err(Broken::Unreached(_))));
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
