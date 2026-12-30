//! What the phone's browser talks to. Behind this door are agents that run commands on the user's computer, so every
//! request passes the same checks in the same order, in [`Server::answer`]:
//!
//! 1. It is meant for us (`Host`), so another website's name that points here doesn't count.
//! 2. It comes from our own page (`Origin`, `Sec-Fetch-Site`), so another website can't use the phone's cookie.
//! 3. It doesn't ask for a WebSocket. The page needs none.
//! 4. The files of the page go to anybody. Everything else needs both secrets of a paired phone, but for pairing itself.
//! 5. Until the user said on the computer that the phone is theirs, it only gets to know that.
//! 6. Only the calls in `calls.rs` go on, as new requests with nothing of the phone's in them but the call.

use std::convert::Infallible;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};
use std::time::Duration;

use http_body_util::{BodyExt as _, Full, Limited};
use hyper::body::{Body, Bytes, Frame, Incoming};
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, http};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc, oneshot};
use tracker::http::{self as line, Broken};
use types::tracker::{Access, FORMAT};

use crate::address::Addresses;
use crate::calls::{self, Care};
use crate::files;
use crate::harness::{Harness, now};
use crate::page::Page;
use crate::phones::{DAYS, Phone, Phones, Secrets, Subscription};
use crate::push::Sender;
use crate::questions::{Questions, Unanswered};

const COOKIE: &str = "projectile-phone";
const COOKIE_SECONDS: i64 = DAYS * 24 * 60 * 60;
/// What the page sends beside the cookie. A browser sends a cookie to every port of the same computer, so another program
/// there can get it. This secret is kept where only pages of the same port and name can read it.
const PAGE_SECRET: HeaderName = HeaderName::from_static("x-projectile-phone");
/// How many connections there can be at once.
const CONNECTIONS: usize = 256;
/// How long a phone can take to say what it wants.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long OpenCode or the tracker can take before the answer begins. OpenCode sets up a new worktree first, which it
/// gives ten minutes.
const UPSTREAM: Duration = Duration::from_secs(600);
/// The most that a call to us, and one that goes on, can hold.
const SMALL: usize = 16 << 10;
const LARGE: usize = 20 << 20;
/// The page is on its own: nothing from elsewhere runs in it, and no other page can hold it in a frame.
const PAGE_POLICY: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: blob:; font-src 'self' data: blob:; media-src blob:; connect-src 'self' data: blob:; \
    manifest-src 'self'; worker-src 'self' blob:; form-action 'none'; base-uri 'none'; frame-ancestors 'none'";
/// An answer is data, also when it is a file with a web page in it.
const DATA_POLICY: &str = "default-src 'none'; frame-ancestors 'none'; sandbox";

type Answer = Response<Content>;

pub struct Server {
    pub addresses: Addresses,
    pub page: Page,
    pub phones: Arc<Mutex<Phones>>,
    pub harness: Arc<Harness>,
    pub sender: Arc<Sender>,
    /// Where the tracker says how to reach it, and where the settings are.
    pub tracker: PathBuf,
    pub settings: PathBuf,
    pub questions: Arc<Questions>,
}

/// The content of an answer: whole, or in pieces as they come.
type Pieces = mpsc::Receiver<io::Result<Frame<Bytes>>>;

pub enum Content {
    Whole(Full<Bytes>),
    Pieces(Pieces),
}

impl Body for Content {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        match self.get_mut() {
            Content::Whole(whole) => Pin::new(whole).poll_frame(cx).map_err(|never| match never {}),
            Content::Pieces(pieces) => pieces.poll_recv(cx),
        }
    }
}

/// Why a request isn't answered.
#[derive(Debug)]
struct No {
    status: StatusCode,
    /// The name of the reason, in the words that OpenCode's client knows.
    tag: &'static str,
    message: String,
}

fn no(status: StatusCode, message: impl Into<String>) -> No {
    let tag = match status {
        StatusCode::UNAUTHORIZED => "UnauthorizedError",
        StatusCode::FORBIDDEN => "ForbiddenError",
        StatusCode::BAD_GATEWAY => "UnreachableError",
        _ => "InvalidRequestError",
    };
    No { status, tag, message: message.into() }
}

fn answer(status: StatusCode, mime: &str, policy: &str, content: Content) -> Answer {
    let answer = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_SECURITY_POLICY, policy)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::REFERRER_POLICY, "no-referrer")
        .header("cross-origin-resource-policy", "same-origin")
        .header("cross-origin-opener-policy", "same-origin");
    answer.body(content).expect("a type that was read from a header, or is one of ours")
}

fn data(status: StatusCode, mime: &str, content: Content) -> Answer {
    let mut answer = answer(status, mime, DATA_POLICY, content);
    answer.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    answer
}

fn said(what: &Value) -> Answer {
    data(StatusCode::OK, "application/json", Content::Whole(Full::new(what.to_string().into())))
}

impl From<No> for Answer {
    fn from(no: No) -> Answer {
        let text = json!({ "_tag": no.tag, "message": no.message }).to_string();
        data(no.status, "application/json", Content::Whole(Full::new(text.into())))
    }
}

fn text<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    // Two of them mean that somebody on the way reads another one than we do.
    let mut all = headers.get_all(name).iter();
    let first = all.next()?;
    if all.next().is_some() { None } else { first.to_str().ok() }
}

async fn whole(body: Incoming, most: usize) -> Result<Bytes, No> {
    let read = tokio::time::timeout(PATIENCE, Limited::new(body, most).collect()).await;
    let read = read.map_err(|_| no(StatusCode::REQUEST_TIMEOUT, "The request took too long."))?;
    Ok(read.map_err(|_| no(StatusCode::PAYLOAD_TOO_LARGE, "The request is too large, or broke off."))?.to_bytes())
}

async fn small<T: DeserializeOwned>(body: Incoming) -> Result<T, No> {
    let bytes = whole(body, SMALL).await?;
    serde_json::from_slice(&bytes).map_err(|_| no(StatusCode::BAD_REQUEST, "The request can't be read."))
}

#[derive(Deserialize)]
struct Pair {
    code: String,
    name: String,
}

/// The user's answer to a question of the program that delivers.
#[derive(Deserialize)]
struct Answered {
    id: String,
    answer: String,
}

/// What a phone says about one that was paired after it.
#[derive(Deserialize)]
struct Newer {
    id: String,
    stays: bool,
}

impl Server {
    fn phones(&self) -> MutexGuard<'_, Phones> {
        self.phones.lock().expect("nobody panics while holding it")
    }

    /// Answers whoever connects, until the program ends.
    pub async fn run(self: Arc<Self>, listener: TcpListener) {
        let room = Arc::new(Semaphore::new(CONNECTIONS));
        loop {
            let place = room.clone().acquire_owned().await.expect("it is never closed");
            let stream = match listener.accept().await {
                Ok((stream, _)) => stream,
                Err(problem) => {
                    // Such as too many open files, which passes.
                    eprintln!("A connection wasn't taken: {problem}");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
            };
            let server = self.clone();
            tokio::spawn(async move {
                let service = service_fn(|request| {
                    let server = server.clone();
                    async move {
                        let answer = server.answer(request).await;
                        Ok::<_, Infallible>(answer.unwrap_or_else(Answer::from))
                    }
                });
                let mut connection = hyper::server::conn::http1::Builder::new();
                connection.timer(TokioTimer::new()).header_read_timeout(PATIENCE);
                // It fails when the phone goes away, which is nothing to tell.
                connection.serve_connection(TokioIo::new(stream), service).await.ok();
                drop(place);
            });
        }
    }

    async fn answer(&self, request: Request<Incoming>) -> Result<Answer, No> {
        let headers = request.headers();
        if !text(headers, &header::HOST).is_some_and(|host| self.addresses.answers(host)) {
            return Err(no(
                StatusCode::MISDIRECTED_REQUEST,
                "This address isn't known here. Start the program with --address and the one that you open.",
            ));
        }
        let page = match headers.contains_key(header::ORIGIN) {
            true => {
                let page = text(headers, &header::ORIGIN).and_then(|origin| self.addresses.of(origin));
                Some(page.ok_or_else(|| no(StatusCode::FORBIDDEN, "Another website asks. Only our own page may."))?)
            }
            false => None,
        };
        let reads = [Method::GET, Method::HEAD].contains(request.method());
        if !reads && page.is_none() {
            return Err(no(StatusCode::FORBIDDEN, "The request doesn't say which page it comes from."));
        }
        if headers.contains_key(header::UPGRADE) {
            return Err(no(StatusCode::FORBIDDEN, "There are no WebSockets here."));
        }

        let path = self.addresses.inside(request.uri().path()).to_owned();
        if reads && let Some(file) = self.page.file(&path) {
            return Ok(self.file(file, headers));
        }
        // A browser says so by itself, and a page can't change it.
        let from = HeaderName::from_static("sec-fetch-site");
        if headers.contains_key(&from) && text(headers, &from) != Some("same-origin") {
            return Err(no(StatusCode::FORBIDDEN, "Another website asks. Only our own page may."));
        }
        let folder = page.map(|page| page.path.clone());
        let method = request.method().as_str().to_owned();
        if let ("POST", "/phone/pair", Some(folder)) = (&*method, &*path, &folder) {
            return self.pair(small(request.into_body()).await?, folder);
        }

        let phone = self.phone(headers)?;
        if (&*method, &*path) == ("GET", "/phone/state") {
            let name = phone.as_ref().map(|phone| &phone.name);
            let waits = phone.as_ref().is_some_and(|phone| !phone.mine);
            let newer: Vec<Value> = match &phone {
                Some(phone) if phone.mine => self.phones().newer(phone).into_iter().map(newer).collect(),
                _ => Vec::new(),
            };
            let push = self.sender.public_key();
            return Ok(said(&json!({ "phone": name, "waits": waits, "push": push, "newer": newer })));
        }
        let phone = phone.ok_or_else(|| no(StatusCode::UNAUTHORIZED, "This phone isn't paired."))?;
        if !phone.mine {
            return Err(no(StatusCode::FORBIDDEN, "Say on the computer that this device is yours."));
        }
        match (&*method, &*path) {
            ("GET", "/phone/settings") => {
                let settings: Option<types::Settings> = kept_settings(&self.settings)?;
                Ok(said(&serde_json::to_value(settings.unwrap_or_default()).expect("all keys are text")))
            }
            ("GET", "/phone/colors") => {
                let mut colors = files::colors(&self.settings).map_err(|problem| {
                    eprintln!("{problem} The phone gives the projects colors of its own.");
                    no(StatusCode::INTERNAL_SERVER_ERROR, "The colors of the projects can't be read on the computer.")
                })?;
                colors.retain(|folder, _| self.harness.knows(folder));
                Ok(said(&json!(colors)))
            }
            ("GET", "/phone/limits") => {
                let harness = self.harness.clone();
                let limits = tokio::task::spawn_blocking(move || harness.limits()).await.expect("it doesn't panic");
                Ok(said(&json!({ "plans": limits.plans, "problem": limits.problem })))
            }
            ("GET", "/phone/questions") => Ok(said(&json!({ "questions": self.questions.open() }))),
            ("POST", "/phone/questions") => {
                let Answered { id, answer } = small(request.into_body()).await?;
                let questions = self.questions.clone();
                let answered = tokio::task::spawn_blocking(move || questions.answer(&id, &answer)).await;
                match answered.expect("it doesn't panic") {
                    Ok(()) => Ok(said(&json!({ "open": true }))),
                    Err(Unanswered::Closed) => Ok(said(&json!({ "open": false }))),
                    Err(Unanswered::Unknown) => {
                        eprintln!("Refused: {} gave an answer that this question doesn't have.", phone.name);
                        Err(no(StatusCode::BAD_REQUEST, "This question doesn't have that answer."))
                    }
                    Err(Unanswered::Away) => {
                        let why = "The program that delivers to agents isn't running on the computer.";
                        Err(no(StatusCode::BAD_GATEWAY, why))
                    }
                }
            }
            ("PUT", "/phone/push") => {
                let push: Subscription = small(request.into_body()).await?;
                if !self.sender.takes(&push) {
                    return Err(no(StatusCode::BAD_REQUEST, "This push service isn't known here."));
                }
                kept(self.phones().subscribe(&phone, Some(push)))?;
                Ok(said(&json!({})))
            }
            ("DELETE", "/phone/push") => {
                kept(self.phones().subscribe(&phone, None))?;
                Ok(said(&json!({})))
            }
            ("POST", "/phone/newer") => {
                let Newer { id, stays } = small(request.into_body()).await?;
                let known = kept(self.phones().say_of_newer(&phone, &id, stays))?;
                if known && !stays {
                    eprintln!("{} removed a phone that was paired after it.", phone.name);
                }
                Ok(said(&json!({ "known": known })))
            }
            ("POST", "/phone/leave") => {
                kept(self.phones().remove(&phone.id).map(|_| ()))?;
                eprintln!("{} removed itself.", phone.name);
                let mut answer = said(&json!({}));
                let cookie = cookie("", &folder.expect("a POST has a page"), 0);
                answer.headers_mut().insert(header::SET_COOKIE, cookie);
                Ok(answer)
            }
            _ => self.pass_on(request, &path, phone).await,
        }
    }

    fn file(&self, file: &crate::page::File, headers: &HeaderMap) -> Answer {
        let accepted = text(headers, &header::ACCEPT_ENCODING).unwrap_or_default();
        let (bytes, packed) = file.best(accepted);
        let mut answer = answer(StatusCode::OK, file.mime, PAGE_POLICY, Content::Whole(Full::new(bytes)));
        let headers = answer.headers_mut();
        packed.map(|packed| headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static(packed)));
        headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
        // The page's worker keeps the files (`crates/phone/page/worker.js`), and asks again when there is another version.
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        answer
    }

    fn pair(&self, pair: Pair, folder: &str) -> Result<Answer, No> {
        let paired = self.phones().pair(&pair.code, &pair.name, now());
        let secrets = paired.map_err(|problem| {
            eprintln!("A phone wasn't paired: {problem}");
            no(StatusCode::CONFLICT, problem)
        })?;
        let Some(secrets) = secrets else {
            eprintln!("A phone tried to pair with a code that isn't right or no longer counts.");
            let why = "This code isn't right, or it no longer counts. Make a new one on the computer.";
            return Err(no(StatusCode::FORBIDDEN, why));
        };
        let name = self.phones().who(&secrets).expect("just paired").name.clone();
        eprintln!("{name} is paired, and waits until you say on the computer that it's yours.");
        let mut answer = said(&json!({ "phone": name, "secret": secrets.page }));
        answer.headers_mut().insert(header::SET_COOKIE, cookie(&secrets.cookie, folder, COOKIE_SECONDS));
        Ok(answer)
    }

    /// The paired phone that asks, by its cookie and the secret of its page. No other header counts.
    fn phone(&self, headers: &HeaderMap) -> Result<Option<Phone>, No> {
        let page = text(headers, &PAGE_SECRET).unwrap_or_default();
        let cookies = headers.get_all(header::COOKIE).iter().filter_map(|value| value.to_str().ok());
        let ours = cookies.flat_map(|all| all.split(';')).filter_map(|one| one.trim().split_once('='));
        // Another app on the same server can have set one of the same name.
        let secrets = ours.filter(|(name, _)| *name == COOKIE).map(|(_, secret)| secret).take(4);
        let mut phones = self.phones();
        kept(phones.end_old(now()))?;
        let mut secrets = secrets.map(|cookie| Secrets { cookie: cookie.to_owned(), page: page.to_owned() });
        Ok(secrets.find_map(|secrets| phones.who(&secrets).cloned()))
    }

    /// Sends the call to OpenCode or the tracker, and the answer back.
    async fn pass_on(&self, request: Request<Incoming>, path: &str, phone: Phone) -> Result<Answer, No> {
        let method = request.method().clone();
        // The app asks only for what it needs, so either somebody tries something, or the list is behind the app.
        let refused = || {
            eprintln!("Refused: {} asked for {method} {path}.", phone.name);
            no(StatusCode::FORBIDDEN, "The phone can't do this. Do it on the computer.")
        };
        let care = calls::opencode(method.as_str(), path);
        let to_tracker = calls::tracker(method.as_str(), path);
        if care.is_none() && !to_tracker {
            return Err(refused());
        }
        let query = request.uri().query().unwrap_or_default().to_owned();
        let headers = request.headers().clone();
        let body = whole(request.into_body(), LARGE).await?;

        if to_tracker {
            let path = if query.is_empty() { path.to_owned() } else { format!("{path}?{query}") };
            return self.ask_tracker(method, path, body, phone).await;
        }
        let (name, host, auth) = {
            // Above a project only names are shown, and only on the way up or where the settings are.
            let above = (path == "/api/fs/list").then(|| calls::listed(&query)).flatten();
            let named = match &above {
                Some(_) => {
                    let rest = query.split('&').filter(|pair| !pair.starts_with("path="));
                    calls::folders(&rest.collect::<Vec<_>>().join("&"))
                }
                None => calls::folders(&query),
            };
            let mut folders = named.ok_or_else(refused)?;
            if let Some(above) = above
                && !folders.iter().any(|folder| calls::is_above(&above, folder))
                && !self.harness.has_settings(&above)
            {
                return Err(refused());
            }
            match care {
                Some(Care::MakesSession) => folders.push(calls::folder_of_new(&body).ok_or_else(refused)?),
                Some(Care::MakesWorktree) => folders.push(calls::folder_of_worktree(&body).ok_or_else(refused)?),
                Some(Care::InFolder) if folders.is_empty() => return Err(refused()),
                Some(Care::Shows) if !calls::may_show(&body) => return Err(refused()),
                Some(Care::Brings) if !calls::brings_its_files(&body) => return Err(refused()),
                _ => {}
            }
            if !folders.iter().all(|folder| self.harness.knows(folder)) {
                let folder = folders.iter().find(|folder| !self.harness.knows(folder)).expect("one is unknown");
                eprintln!("Refused: {} asked for {method} {path} in {folder:?}.", phone.name);
                return Err(no(
                    StatusCode::FORBIDDEN,
                    "The app knows no project in this folder. Write the first message in it on the computer.",
                ));
            }
            let upstream = self.harness.upstream();
            ("OpenCode", upstream.host, upstream.auth)
        };

        let mut call = Request::builder().method(&method).uri(if query.is_empty() {
            path.to_owned()
        } else {
            format!("{path}?{query}")
        });
        call = call.header(header::HOST, &host);
        if let Some(auth) = auth {
            call = call.header(header::AUTHORIZATION, auth);
        }
        for name in [header::ACCEPT, header::CONTENT_TYPE, HeaderName::from_static("last-event-id")] {
            if let Some(value) = headers.get(&name) {
                call = call.header(name, value);
            }
        }
        let call = call.body(Full::new(body)).map_err(|_| refused())?;

        let gone = |problem: String| {
            eprintln!("{name} doesn't answer at {host}: {problem}");
            no(StatusCode::BAD_GATEWAY, format!("{name} doesn't answer on the computer."))
        };
        let answered = tokio::time::timeout(UPSTREAM, send(&host, call)).await;
        let answered = answered.map_err(|_| gone("it took too long".into()))?.map_err(gone)?;
        let status = answered.status();
        if status == StatusCode::UNAUTHORIZED {
            // The page would take this for its own sign-in.
            return Err(gone("it refused the password".into()));
        }
        if status.is_redirection() || status.is_informational() {
            return Err(gone(format!("it answered {status}")));
        }
        if let Some(
            care @ (Care::Settings | Care::Providers | Care::Integrations | Care::Plugins | Care::MakesWorktree),
        ) = care
            && status.is_success()
        {
            let list = Limited::new(answered.into_body(), LARGE).collect().await;
            let list = list.map_err(|problem| gone(problem.to_string()))?.to_bytes();
            if care == Care::MakesWorktree {
                // The session that comes next is made in there.
                let made = calls::made_worktree(&list).ok_or_else(|| gone("its answer names no folder".into()))?;
                self.harness.learn(made);
                return Ok(data(status, "application/json", Content::Whole(Full::new(list))));
            }
            if care == Care::Settings {
                self.harness.learn_settings(calls::settings_folders(&list));
            }
            let reduced = calls::reduced(care, &list).ok_or_else(|| gone("its answer isn't a list".into()))?;
            return Ok(data(status, "application/json", Content::Whole(Full::new(reduced.into()))));
        }

        let mime = text(answered.headers(), &header::CONTENT_TYPE).unwrap_or("application/octet-stream").to_owned();
        let retry = answered.headers().get(header::RETRY_AFTER).cloned();
        let pieces = Content::Pieces(self.while_paired(answered.into_body(), phone));
        let mut answer = data(status, &mime, pieces);
        retry.map(|retry| answer.headers_mut().insert(header::RETRY_AFTER, retry));
        // A server in front must not hold back a stream until it ends.
        answer.headers_mut().insert("x-accel-buffering", HeaderValue::from_static("no"));
        Ok(answer)
    }

    /// Asks the tracker with the window's token, which goes out only after the tracker has proved that it is the one.
    async fn ask_tracker(&self, method: Method, path: String, body: Bytes, phone: Phone) -> Result<Answer, No> {
        let access = self.tracker()?;
        let body = String::from_utf8(body.into()).map_err(|_| no(StatusCode::BAD_REQUEST, "This isn't text."))?;
        let reads = method == Method::GET;
        let stream = path.starts_with("/v1/changes");
        let (head, asked) = oneshot::channel();
        let (pieces, rest) = mpsc::channel(8);
        // The connection waits for each line, so it gets a thread. That ends with the next line after nobody listens any
        // more, and the tracker says something every 15 seconds.
        std::thread::spawn(move || {
            let answered = line::open(&access).and_then(|(line, health)| {
                if let Some(problem) = other_format(&health) {
                    return Ok(Err(problem));
                }
                line.call(&access.tokens.window, method.as_str(), &path, &body).map(Ok)
            });
            let answer = match answered {
                Ok(Ok(answer)) => answer,
                Ok(Err(problem)) => return head.send(Err((problem, false))).unwrap_or(()),
                Err(problem) => {
                    let midway = matches!(problem, Broken::Midway(_));
                    return head.send(Err((problem.to_string(), midway))).unwrap_or(());
                }
            };
            if head.send(Ok(answer.status)).is_err() {
                return;
            }
            for line in answer.lines() {
                let piece = line.map(|line| Frame::data(Bytes::from(line + "\n")));
                let broke = piece.is_err();
                if pieces.blocking_send(piece).is_err() || broke {
                    return;
                }
            }
        });
        let status = match asked.await.unwrap_or_else(|_| Err(("It stopped.".into(), true))) {
            // The page would take this for its own sign-in.
            Ok(401) => Err(("The part of the app that keeps tasks refused this program's password. Close the app and open it again.".to_owned(), false)),
            Ok(status) => Ok(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY)),
            Err(problem) => Err(problem),
        };
        let status = match status {
            Ok(status) => status,
            Err((problem, midway)) => {
                eprintln!("{problem}");
                // The change may have been made, and the phone tells the user that.
                let error = if midway && !reads { "unsure" } else { "unreachable" };
                let text = json!({ "error": error, "message": problem }).to_string();
                return Ok(data(StatusCode::BAD_GATEWAY, "application/json", Content::Whole(Full::new(text.into()))));
            }
        };
        if status == StatusCode::NO_CONTENT {
            return Ok(data(status, "application/json", Content::Whole(Full::default())));
        }
        let mime = if stream && status == StatusCode::OK { "text/event-stream" } else { "application/json" };
        let mut answer = data(status, mime, Content::Pieces(self.while_paired(Content::Pieces(rest), phone)));
        answer.headers_mut().insert("x-accel-buffering", HeaderValue::from_static("no"));
        Ok(answer)
    }

    /// Hands `body` on in pieces, and breaks off at once when `phone` is removed.
    fn while_paired<B>(&self, mut body: B, phone: Phone) -> Pieces
    where
        B: Body<Data = Bytes> + Send + Unpin + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>> + Send,
    {
        let (pieces, receiver) = mpsc::channel(8);
        let mut changes = self.phones().changes();
        let phones = self.phones.clone();
        tokio::spawn(async move {
            loop {
                // Looked at after the subscription was made, so a removal in between isn't missed.
                if !phones.lock().expect("nobody panics while holding it").has(&phone) {
                    return;
                }
                tokio::select! {
                    changed = changes.changed() => if changed.is_err() { return },
                    () = pieces.closed() => return,
                    frame = body.frame() => match frame {
                        Some(frame) => if pieces.send(frame.map_err(io::Error::other)).await.is_err() { return },
                        None => return,
                    },
                }
            }
        });
        receiver
    }

    /// Where the tracker is, and how to sign in. The file is read each time, because it is a new one after a restart.
    fn tracker(&self) -> Result<Access, No> {
        let missing =
            || no(StatusCode::BAD_GATEWAY, "The part of the app that keeps tasks isn't running on the computer.");
        let found = files::read(&self.tracker).map_err(|problem| {
            eprintln!("{problem}");
            missing()
        })?;
        found.ok_or_else(missing)
    }
}

fn kept<T>(done: Result<T, String>) -> Result<T, No> {
    done.map_err(|problem| {
        eprintln!("{problem}");
        no(StatusCode::INTERNAL_SERVER_ERROR, "The computer couldn't write it down.")
    })
}

fn newer(phone: &Phone) -> Value {
    json!({ "id": phone.id, "name": phone.name, "paired": phone.paired })
}

/// Why this program can't go on with a tracker that answered `health`.
fn other_format(health: &str) -> Option<String> {
    let format = serde_json::from_str::<Value>(health).unwrap_or_default()["format"].as_u64();
    let wrong = format != Some(FORMAT.into());
    wrong.then(|| {
        "The part of the app that keeps tasks is of another version than the one for phones. Close the app and open it again.".into()
    })
}

fn kept_settings(file: &std::path::Path) -> Result<Option<types::Settings>, No> {
    files::read(file).map_err(|problem| {
        eprintln!("{problem}");
        no(StatusCode::INTERNAL_SERVER_ERROR, "The settings on the computer can't be read.")
    })
}

/// `Secure` and `HttpOnly` keep the secret off the network and away from scripts, `SameSite` from other websites.
fn cookie(secret: &str, folder: &str, seconds: i64) -> HeaderValue {
    let cookie = format!("{COOKIE}={secret}; Path={folder}; Max-Age={seconds}; Secure; HttpOnly; SameSite=Strict");
    cookie.try_into().expect("a path and a secret have plain letters")
}

async fn send(host: &str, call: http::Request<Full<Bytes>>) -> Result<Response<Incoming>, String> {
    let stream = TcpStream::connect(host).await.map_err(|problem| problem.to_string())?;
    let (mut sender, connection) =
        hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.map_err(|problem| problem.to_string())?;
    // It ends when the answer was read or isn't wanted any more.
    tokio::spawn(connection);
    sender.send_request(call).await.map_err(|problem| problem.to_string())
}

/// Listens at `address`.
pub async fn listen(address: SocketAddr) -> Result<TcpListener, String> {
    TcpListener::bind(address).await.map_err(|problem| format!("{address} can't be used: {problem}"))
}
