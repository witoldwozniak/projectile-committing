//! The only way out of a web page of the project: a small proxy on this computer, one for each page. The browser sends
//! everything there that the page asks for, whatever it is and wherever it leads, also to this computer itself
//! (`crates/display/README.md`, "The browser"). The gate hands out files of the project, and sends nothing on.
//!
//! Other programs on this computer can reach it too, and so can other pages. They don't have its password.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use rune::Waker;
use types::Attachment;

use crate::kind;

/// Where the files of the project are for the page. No server can have this name (RFC 2606).
const HOST: &str = "project.invalid";
const USER: &str = "page";
pub const REALM: &str = "projectile-committing";

/// More at once than a browser opens to one proxy (32).
const CONNECTIONS: usize = 40;
/// How large a request's head can be, and how much is read of what a page sends along before it is told no.
const HEAD: u64 = 64 * 1024;
const BODY: u64 = 1024 * 1024;
const REQUEST: Duration = Duration::from_secs(10);
/// How long a file can take to come from the harness.
const FILE: Duration = Duration::from_secs(60);

/// What a page may do. The browser looks up the names of WebRTC's servers around the proxy, whatever it is told, and a name can
/// have anything in it that a script has read. So a page never has both, scripts and files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum May {
    /// It gets the files of the project that it asks for, and no script runs.
    HaveFiles,
    /// It runs its scripts, and has nothing but itself.
    RunScripts,
}

impl May {
    /// The proxy is what keeps the page in. This says so once more to the browser, so that it mostly doesn't even ask. A frame
    /// or a page that has no address of its own gets the policy of the one that made it.
    fn policy(self) -> &'static str {
        match self {
            May::HaveFiles => {
                "default-src 'self' data:; style-src 'self' 'unsafe-inline' data:; script-src 'none'; object-src 'none'; \
                 frame-src 'self'; base-uri 'self'; form-action 'none'; sandbox allow-same-origin"
            }
            May::RunScripts => {
                "default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; base-uri 'self'; form-action 'none'"
            }
        }
    }
}

/// What a page asks for.
pub enum Asks {
    /// A file, by its path in the project. Dropping the sender says that there is none.
    File(String, Sender<Content>),
    /// Something from a server with this name. It was refused.
    Out(String),
    /// Nothing, because this computer started no thread to answer it. This says why.
    Unanswered(String),
}

pub enum Content {
    Text(String),
    Base64(String),
}

pub struct Gate {
    pub may: May,
    address: SocketAddr,
    password: String,
    asks: Receiver<Asks>,
    open: Arc<AtomicBool>,
}

/// What each connection needs.
#[derive(Clone)]
struct Door {
    /// The header that a request needs to get in.
    pass: String,
    may: May,
    tell: Sender<Asks>,
    waker: Waker,
    connections: Arc<AtomicUsize>,
}

impl Gate {
    /// It fails when the computer gives it no port or no thread.
    pub fn new(may: May, waker: Waker) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let mut random = [0; 32];
        getrandom::fill(&mut random).map_err(|why| std::io::Error::other(why.to_string()))?;
        let password: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let pass = format!("Basic {}", kind::base64(format!("{USER}:{password}").as_bytes()));
        let (tell, asks) = channel();
        let open = Arc::new(AtomicBool::new(true));
        let door = Door { pass, may, tell, waker, connections: Arc::default() };
        let is_open = open.clone();
        std::thread::Builder::new().name("display-gate".to_owned()).spawn(move || {
            for stream in listener.incoming() {
                if !is_open.load(Ordering::Acquire) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                if door.connections.fetch_add(1, Ordering::AcqRel) >= CONNECTIONS {
                    door.connections.fetch_sub(1, Ordering::AcqRel);
                    continue;
                }
                let own = door.clone();
                let answers = move || {
                    // The browser goes away in the middle whenever it likes.
                    let _ = answer(&own, stream);
                    own.connections.fetch_sub(1, Ordering::AcqRel);
                };
                let started = std::thread::Builder::new().name("display-page".to_owned()).spawn(answers);
                if let Err(why) = started {
                    door.unanswered(&why);
                }
            }
        })?;
        Ok(Self { may, address, password, asks, open })
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    pub fn user(&self) -> String {
        USER.to_owned()
    }

    pub fn password(&self) -> String {
        self.password.clone()
    }

    /// What was asked for since the last time.
    pub fn asks(&self) -> impl Iterator<Item = Asks> {
        self.asks.try_iter()
    }
}

impl Door {
    /// No thread started for a connection, so it was closed.
    fn unanswered(&self, why: &std::io::Error) {
        self.connections.fetch_sub(1, Ordering::AcqRel);
        // When the page is gone, nobody needs to know.
        let _ = self.tell.send(Asks::Unanswered(why.to_string()));
        (self.waker)();
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.open.store(false, Ordering::Release);
        // It waits for a connection, and sees then that it's closed.
        let _ = TcpStream::connect(self.address);
    }
}

/// The address of a file of the project for its page.
pub fn address(path: &str) -> String {
    let mut address = format!("http://{HOST}/");
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => address.push(byte.into()),
            _ => address.push_str(&format!("%{byte:02X}")),
        }
    }
    address
}

/// A part of an address without its `%`. `None`: it isn't text.
pub fn decoded(part: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut rest = part.bytes();
    while let Some(byte) = rest.next() {
        if byte == b'%' {
            let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
            let (high, low) = (digit(rest.next())?, digit(rest.next())?);
            bytes.push(u8::try_from(high * 16 + low).expect("two digits make a byte"));
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

/// The file that a path of an address names. `None`: it names none, whatever it tries.
fn file(path: &str) -> Option<String> {
    let path = path.split(['?', '#']).next()?.strip_prefix('/')?;
    let mut file = decoded(path)?;
    if file.is_empty() || file.ends_with('/') {
        file.push_str("index.html");
    }
    let plain = !file.contains('\\') && !file.contains(char::is_control);
    (plain && file.split('/').all(|part| !matches!(part, "" | "." | ".."))).then_some(file)
}

/// What a file is for the browser, by the end of its name. It believes this and doesn't look into the file.
fn mime(path: &str, content: &[u8]) -> &'static str {
    let end = path.rsplit('/').next().and_then(|name| name.rsplit_once('.')).map(|(_, end)| end.to_lowercase());
    match end.as_deref().unwrap_or_default() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        _ if std::str::from_utf8(content).is_ok() => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Reads one request and answers it.
fn answer(door: &Door, stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(REQUEST))?;
    stream.set_write_timeout(Some(REQUEST))?;
    let mut request = BufReader::new(stream);
    let mut head = Vec::new();
    let mut limited = (&mut request).take(HEAD);
    while limited.read_until(b'\n', &mut head)? > 0 && !head.ends_with(b"\r\n\r\n") {}
    let whole = head.ends_with(b"\r\n\r\n");
    let head = String::from_utf8_lossy(&head).into_owned();
    let mut lines = head.lines();
    let headers = lines.clone().skip(1).filter_map(|line| line.split_once(':'));
    let header = |name: &str| {
        headers.clone().find(|(one, _)| one.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim().to_owned())
    };
    let mut words = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    if !whole {
        return say(&mut request, "400 Bad Request", "", b"");
    }
    if header("proxy-authorization").as_deref() != Some(&*door.pass) {
        let asks = format!("proxy-authenticate: Basic realm=\"{REALM}\"\r\n");
        return say(&mut request, "407 Proxy Authentication Required", &asks, b"");
    }
    let tell = |asks| {
        // Without a receiver the page is closed.
        if door.tell.send(asks).is_ok() {
            (door.waker)();
        }
    };
    if method == "CONNECT" {
        let host = target.rsplit_once(':').map_or(target, |(host, _)| host);
        // The browser tries every page with encryption first.
        if host != HOST {
            tell(Asks::Out(host.to_owned()));
        }
        return say(&mut request, "403 Forbidden", "", b"");
    }
    let place = target.split_once("://").map_or("", |(_, rest)| rest);
    let (host, path) = place.split_at(place.find('/').unwrap_or(place.len()));
    let length = header("content-length").and_then(|length| length.parse().ok()).unwrap_or(0_u64);
    std::io::copy(&mut (&mut request).take(length.min(BODY)), &mut std::io::sink())?;
    if host != HOST || !matches!(method, "GET" | "HEAD") {
        if host != HOST {
            tell(Asks::Out(host.to_owned()));
        }
        // With this answer a page that wanted to go elsewhere stays where it is.
        return say(&mut request, "204 No Content", "", b"");
    }
    let content = file(path).and_then(|file| {
        let (reply, content) = channel();
        tell(Asks::File(file.clone(), reply));
        let content = match content.recv_timeout(FILE).ok()? {
            Content::Text(text) => text.into_bytes(),
            Content::Base64(data) => kind::bytes(&Attachment { data: Some(data), ..Attachment::default() })?,
        };
        Some((mime(&file, &content), content))
    });
    let Some((mime, content)) = content else {
        // A page that isn't there leaves the one before it in its place.
        let to_page = header("accept").is_some_and(|accept| accept.contains("text/html"));
        return say(&mut request, if to_page { "204 No Content" } else { "404 Not Found" }, "", b"");
    };
    let mut headers = format!("content-type: {mime}\r\ncontent-security-policy: {}\r\n", door.may.policy());
    headers
        .push_str("x-content-type-options: nosniff\r\nreferrer-policy: no-referrer\r\nx-dns-prefetch-control: off\r\n");
    if method == "HEAD" {
        return say(&mut request, "200 OK", &headers, b"");
    }
    say(&mut request, "200 OK", &headers, &content)
}

fn say(request: &mut BufReader<TcpStream>, status: &str, headers: &str, content: &[u8]) -> std::io::Result<()> {
    let stream = request.get_mut();
    let length = content.len();
    let ends = "cache-control: no-store\r\nconnection: close";
    write!(stream, "HTTP/1.1 {status}\r\n{headers}content-length: {length}\r\n{ends}\r\n\r\n")?;
    stream.write_all(content)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> Gate {
        Gate::new(May::HaveFiles, Arc::new(|| {})).unwrap()
    }

    #[test]
    fn a_connection_without_a_thread_is_told_and_takes_no_place() {
        let (tell, asks) = channel();
        let connections = Arc::new(AtomicUsize::new(1));
        let door = Door {
            pass: String::new(),
            may: May::HaveFiles,
            tell,
            waker: Arc::new(|| {}),
            connections: connections.clone(),
        };
        door.unanswered(&std::io::Error::other("no more threads"));
        assert_eq!(connections.load(Ordering::Acquire), 0);
        assert!(matches!(asks.try_recv(), Ok(Asks::Unanswered(why)) if why == "no more threads"));
        drop(asks);
        connections.store(1, Ordering::Release);
        door.unanswered(&std::io::Error::other("the page is gone"));
    }

    /// What the gate at `address` answers to `request`, which comes with `password`.
    fn ask(address: SocketAddr, request: &str, password: Option<&str>) -> String {
        let mut stream = TcpStream::connect(address).unwrap();
        let word = |password| kind::base64(format!("{USER}:{password}").as_bytes());
        let pass = password.map(|password| format!("Proxy-Authorization: Basic {}\r\n", word(password)));
        let pass = pass.unwrap_or_default();
        write!(stream, "{request} HTTP/1.1\r\n{pass}\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn a_page_gets_its_files_and_nothing_else_answers() {
        let gate = gate();
        let (address, password) = (gate.address, Some(&*gate.password));
        std::thread::scope(|scope| {
            let page = scope.spawn(move || ask(address, "GET http://project.invalid/docs/a%20b.css?new#1", password));
            let Asks::File(path, reply) = gate.asks.recv().unwrap() else { panic!("it asked for a file") };
            assert_eq!(path, "docs/a b.css");
            reply.send(Content::Base64(kind::base64(b"p {}"))).unwrap();
            let answer = page.join().unwrap();
            assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("\r\n\r\np {}"), "{answer}");
            assert!(answer.contains("content-type: text/css") && answer.contains("default-src 'self'"), "{answer}");

            let page = scope.spawn(move || ask(address, "GET http://project.invalid/gone.js", password));
            drop(gate.asks.recv().unwrap());
            assert!(page.join().unwrap().starts_with("HTTP/1.1 404"));
            let to = "GET http://project.invalid/gone.html HTTP/1.1\r\nAccept: text/html,*/*\r\nX:";
            let page = scope.spawn(move || ask(address, to, password));
            drop(gate.asks.recv().unwrap());
            assert!(page.join().unwrap().starts_with("HTTP/1.1 204"), "the page stays");
        });
        for (request, answers) in [
            ("GET http://example.org/?secret", "HTTP/1.1 204"),
            ("POST http://127.0.0.1:4000/", "HTTP/1.1 204"),
            ("CONNECT example.org:443", "HTTP/1.1 403"),
            ("CONNECT localhost:4000", "HTTP/1.1 403"),
        ] {
            let answer = ask(address, request, password);
            assert!(answer.starts_with(answers), "{request}: {answer}");
            assert!(matches!(gate.asks().next(), Some(Asks::Out(_))), "{request} is told");
        }
        assert!(ask(address, "POST http://project.invalid/docs/page.html", password).starts_with("HTTP/1.1 204"));
        assert!(gate.asks().next().is_none());
    }

    #[test]
    fn nobody_gets_in_without_the_password() {
        let gate = gate();
        for request in ["GET http://project.invalid/docs/page.html", "CONNECT example.org:443", "GET /docs/page.html"] {
            for password in [None, Some(""), Some("lamp"), Some(&gate.password[1..])] {
                let answer = ask(gate.address, request, password);
                assert!(answer.starts_with("HTTP/1.1 407") && !answer.contains(&gate.password), "{request}: {answer}");
            }
        }
        assert!(gate.asks().next().is_none(), "nothing was even asked for");
        assert_ne!(gate.password, self::gate().password);
    }

    #[test]
    fn a_page_with_files_runs_no_script() {
        let (files, scripts) = (May::HaveFiles.policy(), May::RunScripts.policy());
        assert!(files.contains("script-src 'none'") && files.contains("sandbox") && !files.contains("allow-scripts"));
        assert!(scripts.contains("'unsafe-inline'") && !scripts.contains("sandbox"));
        assert!(!format!("{files}{scripts}").contains("http"), "neither names a server");
    }

    #[test]
    fn it_ends_with_its_page() {
        let gate = gate();
        let address = gate.address;
        drop(gate);
        let start = std::time::Instant::now();
        while TcpStream::connect(address).is_ok() {
            assert!(start.elapsed() < Duration::from_secs(5), "it still listens");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn an_address_names_a_file_in_the_project_or_none() {
        for path in ["docs/page.html", "docs/Żuraw i 100%?#.html", "a//b"] {
            let address = address(path);
            let named = file(address.strip_prefix("http://project.invalid").unwrap());
            assert_eq!(named.as_deref(), (!path.contains("//")).then_some(path), "{address}");
        }
        assert_eq!(file("/").as_deref(), Some("index.html"));
        assert_eq!(file("/docs/?a=/../b").as_deref(), Some("docs/index.html"));
        for path in [
            "",
            "docs",
            "/../a",
            "/a/%2e%2e/b",
            "/a/..%2Fb",
            "/a%5C..%5Cb",
            "/a%00",
            "/%ff",
            "/%4",
            "/%zz",
            "//a",
            "/./a",
        ] {
            assert_eq!(file(path), None, "{path}");
        }
    }
}
