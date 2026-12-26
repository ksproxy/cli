// test/web-server.test.js and the parts of test/web-tester-route.test.js that go through the page server, over a real
// loopback socket, with a stand-in for the state. The answers to broken and odd requests are those that Node 24 gave.
use super::*;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[path = "../../start/tests/support/ports.rs"]
mod ports;

const KEY: &str = "abababababababababababababababababababababababababababababababab";
const AT: &str = "1:2:3";
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types 'none'";
const SAFE: [(&str, &str); 5] = [
    ("content-security-policy", CSP),
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "no-referrer"),
    ("cache-control", "no-store"),
    ("cross-origin-resource-policy", "same-origin"),
];
static FILES: [PageFile; 3] = [
    PageFile {
        name: "index.html",
        kind: "text/html; charset=utf-8",
        body: b"<p>page</p>",
    },
    PageFile {
        name: "style.css",
        kind: "text/css; charset=utf-8",
        body: b"p{}",
    },
    PageFile {
        name: "app.js",
        kind: "text/javascript; charset=utf-8",
        body: b"1;",
    },
];
static NO_INDEX: [PageFile; 1] = [PageFile {
    name: "a.js",
    kind: "text/javascript",
    body: b"x",
}];

// What a change does inside a call of the state.
#[derive(Default, Clone, Copy, PartialEq)]
enum Inside {
    #[default]
    Nothing,
    OpenChanges,
    PictureChangesBig,
}

#[derive(Default)]
struct Fake {
    opened: AtomicUsize,
    closed: AtomicUsize,
    on_change: Mutex<Option<OnChange>>,
    picture: Mutex<Vec<Value>>,
    // The call that panics.
    broken: Mutex<&'static str>,
    inside: Mutex<Inside>,
    in_call: AtomicBool,
    closed_inside: AtomicBool,
    no_older: AtomicBool,
}

impl Fake {
    fn new(picture: Vec<Value>) -> Arc<Fake> {
        let fake = Fake::default();
        *fake.picture.lock().unwrap() = picture;
        Arc::new(fake)
    }

    fn two() -> Arc<Fake> {
        Fake::new(vec![json!({"n": 1}), json!({"n": 2})])
    }

    fn broken(call: &'static str) -> Arc<Fake> {
        let fake = Fake::two();
        *fake.broken.lock().unwrap() = call;
        fake
    }

    fn fail(&self, call: &str) {
        assert!(*self.broken.lock().unwrap() != call, "secret detail");
    }

    fn change(&self, value: &Value) {
        // Taken out while it runs: a state does not call itself.
        let taken = self.on_change.lock().unwrap().take();
        let Some(mut on_change) = taken else {
            return;
        };
        on_change(&js::stringify(value).into());
        self.on_change.lock().unwrap().get_or_insert(on_change);
    }
}

impl PageState for Fake {
    fn open(&self, on_change: OnChange) {
        self.fail("open");
        self.opened.fetch_add(1, Ordering::SeqCst);
        *self.on_change.lock().unwrap() = Some(on_change);
        if *self.inside.lock().unwrap() == Inside::OpenChanges {
            self.in_call.store(true, Ordering::SeqCst);
            self.change(&json!({"early": true}));
            self.in_call.store(false, Ordering::SeqCst);
        }
    }

    fn close(&self) {
        if self.in_call.load(Ordering::SeqCst) {
            self.closed_inside.store(true, Ordering::SeqCst);
        }
        self.closed.fetch_add(1, Ordering::SeqCst);
        self.fail("close");
    }

    fn picture(&self) -> Vec<Arc<str>> {
        self.fail("picture");
        if *self.inside.lock().unwrap() == Inside::PictureChangesBig {
            self.in_call.store(true, Ordering::SeqCst);
            self.change(&json!({"pad": "z".repeat(9 << 20)}));
            self.in_call.store(false, Ordering::SeqCst);
        }
        self.picture
            .lock()
            .unwrap()
            .iter()
            .map(|line| js::stringify(line).into())
            .collect()
    }

    fn projects(&self) -> Vec<String> {
        self.fail("projects");
        vec!["shop".into(), "web".into()]
    }

    fn older(&self, project: &str, at: &str) -> Option<Vec<Value>> {
        self.fail("older");
        (!self.no_older.load(Ordering::SeqCst)).then(|| vec![json!({"project": project, "at": at})])
    }

    fn record(&self, project: &str, at: &str) -> Option<Value> {
        self.fail("record");
        (project == "shop" && at == AT).then(|| json!({"rec": 1}))
    }
}

fn listener() -> std::net::TcpListener {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap()
}

fn start_with(state: &Arc<Fake>, ask: Option<Ask>, limits: PageLimits, files: &'static [PageFile]) -> Server {
    let state = Arc::clone(state) as Arc<dyn PageState>;
    start_page(KEY, files, state, ask, limits, listener()).unwrap()
}

fn start(state: &Arc<Fake>) -> Server {
    start_with(state, None, PageLimits::default(), &FILES)
}

// Waits until a thing is so, up to a time far past any that a slow machine needs.
async fn until(mut check: impl FnMut() -> bool) {
    for _ in 0..6000 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("waited too long");
}

struct Answer {
    status: u16,
    line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    fn safe(&self) {
        for (name, value) in SAFE {
            assert_eq!(self.header(name), Some(value), "{name}");
        }
    }
}

// The first answer of the bytes, when all of it is there.
fn answer_of(bytes: &[u8], head_only: bool) -> Option<(Answer, usize)> {
    let end = bytes.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let head = String::from_utf8_lossy(&bytes[..end - 4]).into_owned();
    let mut lines = head.split("\r\n");
    let line = lines.next()?.to_owned();
    let status = line.split(' ').nth(1)?.parse().ok()?;
    let headers = lines
        .map(|line| line.split_once(": ").unwrap())
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
        .collect();
    let mut answer = Answer {
        status,
        line,
        headers,
        body: Vec::new(),
    };
    let length = answer.header("content-length").map_or(0, |v| v.parse().unwrap());
    let length = if head_only { 0 } else { length };
    answer.body = bytes.get(end..end + length)?.to_vec();
    Some((answer, end + length))
}

async fn connect(server: &Server) -> TcpStream {
    TcpStream::connect(("127.0.0.1", server.port())).await.unwrap()
}

// Everything that comes until the server closes, or until it says nothing for two seconds; and whether it closed.
async fn raw(server: &Server, text: &str) -> (String, bool) {
    let mut socket = connect(server).await;
    socket.write_all(text.as_bytes()).await.ok();
    let mut got = Vec::new();
    let mut buffer = vec![0; 65536];
    loop {
        match tokio::time::timeout(Duration::from_secs(2), socket.read(&mut buffer)).await {
            Ok(Ok(0) | Err(_)) => return (String::from_utf8_lossy(&got).into_owned(), true),
            Ok(Ok(read)) => got.extend_from_slice(&buffer[..read]),
            Err(_) => return (String::from_utf8_lossy(&got).into_owned(), false),
        }
    }
}

// The answer to one request that is sent as it is.
async fn exchange(server: &Server, request: &[u8]) -> Answer {
    let mut socket = connect(server).await;
    socket.write_all(request).await.unwrap();
    let head_only = request.starts_with(b"HEAD ");
    let mut got = Vec::new();
    let mut buffer = vec![0; 65536];
    loop {
        if let Some((answer, _)) = answer_of(&got, head_only) {
            return answer;
        }
        let read = tokio::time::timeout(Duration::from_secs(60), socket.read(&mut buffer))
            .await
            .unwrap()
            .unwrap();
        assert!(read > 0, "no answer: {}", String::from_utf8_lossy(&got));
        got.extend_from_slice(&buffer[..read]);
    }
}

#[derive(Clone)]
struct Req {
    method: &'static str,
    path: String,
    host: Option<String>,
    origin: Option<String>,
    auth: Option<String>,
    more: Vec<(&'static str, String)>,
    body: Option<String>,
}

fn req(path: &str) -> Req {
    Req {
        method: "GET",
        path: path.into(),
        host: None,
        origin: None,
        auth: Some(format!("Bearer {KEY}")),
        more: Vec::new(),
        body: None,
    }
}

impl Req {
    fn text(&self, port: u16) -> String {
        let host = self.host.clone().unwrap_or_else(|| format!("127.0.0.1:{port}"));
        let mut text = format!("{} {} HTTP/1.1\r\n", self.method, self.path);
        if !host.is_empty() {
            text += &format!("Host: {host}\r\n");
        }
        if let Some(origin) = &self.origin {
            text += &format!("Origin: {origin}\r\n");
        }
        if let Some(auth) = &self.auth {
            text += &format!("Authorization: {auth}\r\n");
        }
        for (name, value) in &self.more {
            text += &format!("{name}: {value}\r\n");
        }
        if let Some(body) = &self.body {
            text += &format!("Content-Length: {}\r\n", body.len());
        }
        text + "\r\n" + self.body.as_deref().unwrap_or_default()
    }

    async fn ask(&self, server: &Server) -> Answer {
        exchange(server, self.text(server.port()).as_bytes()).await
    }
}

async fn get(server: &Server, path: &str) -> Answer {
    req(path).ask(server).await
}

async fn anyone(server: &Server, path: &str) -> Answer {
    Req {
        auth: None,
        ..req(path)
    }
    .ask(server)
    .await
}

// A stream tab: what came of the body so far, out of its chunks.
struct Tab {
    socket: TcpStream,
    head: Answer,
    raw: Vec<u8>,
    text: Vec<u8>,
    ended: bool,
}

impl Tab {
    async fn open(server: &Server) -> Tab {
        let mut socket = connect(server).await;
        socket
            .write_all(req("/api/stream").text(server.port()).as_bytes())
            .await
            .unwrap();
        let mut got = Vec::new();
        let mut buffer = vec![0; 4096];
        loop {
            if let Some((head, used)) = answer_of(&got, true) {
                let mut tab = Tab {
                    socket,
                    head,
                    raw: got.split_off(used),
                    text: Vec::new(),
                    ended: false,
                };
                tab.unchunk();
                return tab;
            }
            let read = socket.read(&mut buffer).await.unwrap();
            assert!(read > 0, "no stream");
            got.extend_from_slice(&buffer[..read]);
        }
    }

    fn unchunk(&mut self) {
        let mut at = 0;
        while let Some(end) = self.raw[at..].windows(2).position(|w| w == b"\r\n") {
            let size = usize::from_str_radix(std::str::from_utf8(&self.raw[at..at + end]).unwrap(), 16).unwrap();
            let from = at + end + 2;
            if self.raw.len() < from + size + 2 {
                break;
            }
            // A chunk of nothing ends an answer; a stream has none while it is open.
            self.ended |= size == 0;
            self.text.extend_from_slice(&self.raw[from..from + size]);
            at = from + size + 2;
        }
        self.raw.drain(..at);
    }

    // Reads on until the body holds what the check wants, or the server closes.
    async fn read_until(&mut self, mut check: impl FnMut(&[u8]) -> bool) {
        let mut buffer = vec![0; 1 << 16];
        while !check(&self.text) && !self.ended {
            let read = tokio::time::timeout(Duration::from_secs(60), self.socket.read(&mut buffer))
                .await
                .unwrap();
            match read {
                Ok(0) | Err(_) => self.ended = true,
                Ok(read) => {
                    self.raw.extend_from_slice(&buffer[..read]);
                    self.unchunk();
                }
            }
        }
    }

    async fn lines(&mut self, count: usize) -> Vec<Value> {
        // Each byte is looked at once. The server runs on the thread of its test and gets no turn while the tab
        // counts: a count of all of it after every read is long enough that the server cuts the tab.
        let (mut seen, mut found) = (0, 0);
        self.read_until(|text| {
            found += text[seen..].iter().filter(|b| **b == b'\n').count();
            seen = text.len();
            found >= count
        })
        .await;
        let text = String::from_utf8_lossy(&self.text).into_owned();
        text.split_inclusive('\n')
            .filter(|l| l.ends_with('\n'))
            .map(|l| js::parse(js::trim_end(l)).unwrap())
            .collect()
    }

    async fn end(&mut self) {
        self.read_until(|_| false).await;
    }
}

fn big_picture(count: usize) -> Vec<Value> {
    (0..count).map(|i| json!({"i": i, "pad": "x".repeat(65000)})).collect()
}

#[tokio::test]
async fn the_fixed_files_need_no_key_any_other_path_is_404() {
    let server = start(&Fake::two());
    for (path, file) in [("/", 0), ("/index.html", 0), ("/style.css", 1), ("/app.js", 2)] {
        let answer = anyone(&server, path).await;
        assert_eq!(answer.status, 200, "{path}");
        assert_eq!(answer.body, FILES[file].body);
        assert_eq!(answer.header("content-type"), Some(FILES[file].kind));
        answer.safe();
    }
    let nope = anyone(&server, "/other.txt").await;
    assert_eq!((nope.status, nope.text().as_str()), (404, "{\"error\":\"not found\"}"));
    nope.safe();
    for path in ["/api/other", "/api/stream/", "/__proto__", "/api/constructor"] {
        assert_eq!(get(&server, path).await.status, 404, "{path}");
    }
}

#[tokio::test]
async fn no_index_html_means_that_the_root_is_404() {
    let server = start_with(&Fake::two(), None, PageLimits::default(), &NO_INDEX);
    assert_eq!(anyone(&server, "/a.js").await.text(), "x");
    assert_eq!(anyone(&server, "/").await.status, 404);
}

#[tokio::test]
async fn hostile_paths_are_404() {
    let server = start(&Fake::two());
    for path in [
        "/../src/cli/cli.js",
        "/%2e%2e/src/cli/cli.js",
        "/%2e%2e/",
        "//",
        "//index.html",
        "/%2f",
        "/%2findex.html",
        "/..%2fsrc",
        "/a%5cb",
        "/\\index.html",
        "/index.html/",
        "/./index.html",
        "/%69ndex.html",
        "http://127.0.0.1/",
    ] {
        let answer = anyone(&server, path).await;
        assert_eq!(answer.status, 404, "{path}");
        answer.safe();
    }
}

#[tokio::test]
async fn the_api_routes_need_the_key_with_one_text_for_every_failure() {
    let server = start(&Fake::two());
    let spaced = format!("Bearer  {KEY}");
    for path in [
        "/api/stream".to_string(),
        format!("/api/log?project=shop&at={AT}"),
        format!("/api/record?project=shop&at={AT}"),
    ] {
        let auths = [
            None,
            Some("Bearer nope".to_string()),
            Some(format!("Bearer {KEY}x")),
            Some(format!("Bearer {}", &KEY[1..])),
            Some("Bearer ".to_string()),
            Some(KEY.to_string()),
            Some(format!("bearer {KEY}")),
            Some(format!("Basic {KEY}")),
            Some(spaced.clone()),
        ];
        for auth in auths {
            let answer = Req {
                auth: auth.clone(),
                ..req(&path)
            }
            .ask(&server)
            .await;
            assert_eq!(answer.status, 401, "{path} {auth:?}");
            assert_eq!(answer.text(), "{\"error\":\"key needed\"}");
            assert_eq!(answer.header("set-cookie"), None);
            answer.safe();
        }
    }
}

#[tokio::test]
async fn host_and_origin_are_checked_first_on_every_route() {
    let server = start(&Fake::two());
    let p = server.port();
    let host = |h: &str| (Some(h.to_string()), None);
    let origin = |o: String| (None, Some(o));
    let bad = [
        host(&format!("evil.example:{p}")),
        host("127.0.0.1"),
        host("localhost"),
        host(&format!("127.0.0.1:{}", p.wrapping_add(1))),
        host(&format!("[::1]:{p}")),
        origin(format!("http://127.0.0.1:{}", p.wrapping_add(1))),
        origin(format!("http://evil.example:{p}")),
        origin("null".into()),
        origin(format!("https://127.0.0.1:{p}")),
        origin(format!("http://localhost:{}", p.wrapping_add(1))),
    ];
    for path in [
        "/".to_string(),
        "/nothing".into(),
        "/api/stream".into(),
        format!("/api/log?project=shop&at={AT}"),
    ] {
        for (host, origin) in &bad {
            // Without a key too: the check of the Host is before that of the key.
            for auth in [None, Some(format!("Bearer {KEY}"))] {
                let asked = Req {
                    host: host.clone(),
                    origin: origin.clone(),
                    auth,
                    ..req(&path)
                };
                let answer = asked.ask(&server).await;
                assert_eq!(answer.status, 403, "{path} {host:?} {origin:?}");
                assert_eq!(answer.text(), "{\"error\":\"not allowed\"}");
                answer.safe();
            }
        }
    }
    // Two of an Origin are joined, and so none of those that may come.
    let good = format!("http://127.0.0.1:{p}");
    let twice = Req {
        origin: Some(good.clone()),
        more: vec![("Origin", good.clone())],
        auth: None,
        ..req("/")
    };
    assert_eq!(twice.ask(&server).await.status, 403);
    let local = Req {
        host: Some(format!("localhost:{p}")),
        origin: Some(format!("http://localhost:{p}")),
        auth: None,
        ..req("/")
    };
    assert_eq!(local.ask(&server).await.status, 200);
    assert_eq!(
        Req {
            origin: Some(good),
            auth: None,
            ..req("/")
        }
        .ask(&server)
        .await
        .status,
        200
    );
}

#[tokio::test]
async fn only_get_and_on_the_test_route_only_post() {
    let server = start(&Fake::two());
    for method in ["POST", "PUT", "HEAD", "DELETE", "OPTIONS"] {
        for path in ["/", "/api/stream"] {
            let answer = Req { method, ..req(path) }.ask(&server).await;
            assert_eq!(answer.status, 405, "{method} {path}");
            assert_eq!(answer.header("allow"), Some("GET"));
            assert_eq!(answer.header("content-length"), Some("20"));
            answer.safe();
        }
    }
    let test = get(&server, "/api/test?x=1").await;
    assert_eq!((test.status, test.header("allow")), (405, Some("POST")));
}

#[tokio::test]
async fn log_and_record_give_the_data_of_the_state() {
    let server = start(&Fake::two());
    let log = get(&server, &format!("/api/log?project=shop&at={AT}")).await;
    assert_eq!(log.status, 200);
    assert_eq!(log.header("content-type"), Some("application/json; charset=utf-8"));
    assert_eq!(log.text(), "{\"lines\":[{\"project\":\"shop\",\"at\":\"1:2:3\"}]}");
    log.safe();
    // As URLSearchParams reads a query.
    let record = get(&server, "/api/record?&project=sh%6Fp&x&at=1%3A2%3A3").await;
    assert_eq!(record.text(), "{\"rec\":1}");
    record.safe();
}

#[tokio::test]
async fn a_project_or_place_that_is_not_valid_a_null_answer_and_repeated_parameters_are_404() {
    let state = Fake::two();
    state.no_older.store(true, Ordering::SeqCst);
    let server = start(&state);
    for query in [
        "project=other&at=1:2:3",
        "project=shop",
        "at=1:2:3",
        "",
        "project=shop&at=1:2",
        "project=shop&at=a:b:c",
        "project=shop&at=1:2:3:4",
        "project=shop&at=1:2:-3",
        "project=shop&project=shop&at=1:2:3",
        "project=shop&at=1:2:3&at=1:2:3",
        "project=%2e%2e&at=1:2:3",
        "project=shop&at=%0a1:2:3",
        "project=shop&at=1:2:3#f",
        "project=sh+op&at=1:2:3",
    ] {
        for route in ["log", "record"] {
            let answer = get(&server, &format!("/api/{route}?{query}")).await;
            assert_eq!(answer.status, 404, "{route}?{query}");
            answer.safe();
        }
    }
    assert_eq!(get(&server, "/api/log?project=shop&at=1:2:3").await.status, 404);
    assert_eq!(get(&server, "/api/record?project=shop&at=9:9:9").await.status, 404);
    assert_eq!(anyone(&server, "/api/log").await.status, 401);
}

#[tokio::test]
async fn a_state_that_fails_gives_500_without_text_and_the_server_goes_on() {
    let log = format!("/api/log?project=shop&at={AT}");
    let record = format!("/api/record?project=shop&at={AT}");
    let cases = [
        ("projects", log.as_str()),
        ("older", &log),
        ("record", &record),
        ("projects", &record),
        ("picture", "/api/stream"),
        ("open", "/api/stream"),
    ];
    for (broken, path) in cases {
        let server = start(&Fake::broken(broken));
        let answer = get(&server, path).await;
        assert_eq!(
            (answer.status, answer.text().as_str()),
            (500, "{\"error\":\"failed\"}"),
            "{broken} {path}"
        );
        answer.safe();
        assert_eq!(anyone(&server, "/").await.status, 200);
        until(|| server.tabs() == 0).await;
    }
}

#[tokio::test]
async fn a_stream_gives_the_picture_then_each_change_as_lines() {
    let state = Fake::two();
    let server = start(&state);
    let mut tab = Tab::open(&server).await;
    assert_eq!(tab.head.status, 200);
    assert_eq!(
        tab.head.header("content-type"),
        Some("application/x-ndjson; charset=utf-8")
    );
    assert_eq!(tab.head.header("transfer-encoding"), Some("chunked"));
    tab.head.safe();
    assert_eq!(tab.lines(2).await.len(), 2);
    assert_eq!(server.tabs(), 1);
    state.change(&json!({"n": 3}));
    state.change(&json!({"n": 4}));
    assert_eq!(
        tab.lines(4).await,
        [json!({"n": 1}), json!({"n": 2}), json!({"n": 3}), json!({"n": 4})]
    );
    drop(tab);
    until(|| server.tabs() == 0).await;
    until(|| state.closed.load(Ordering::SeqCst) == 1).await;
}

#[tokio::test]
async fn a_stream_for_http_1_0_is_not_in_chunks() {
    let state = Fake::two();
    let server = start(&state);
    let port = server.port();
    let text = format!("GET /api/stream HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {KEY}\r\n\r\n");
    let (got, closed) = raw(&server, &text).await;
    assert!(!closed);
    assert!(
        got.contains("\r\nConnection: close\r\n\r\n{\"n\":1}\n{\"n\":2}\n"),
        "{got}"
    );
    assert!(!got.contains("Transfer-Encoding"));
}

#[tokio::test]
async fn an_empty_picture_still_opens_the_answer() {
    let server = start(&Fake::new(Vec::new()));
    let tab = Tab::open(&server).await;
    assert_eq!(tab.head.status, 200);
}

#[tokio::test]
async fn a_change_given_inside_open_waits_for_the_picture() {
    let state = Fake::two();
    *state.inside.lock().unwrap() = Inside::OpenChanges;
    let server = start(&state);
    let mut tab = Tab::open(&server).await;
    assert_eq!(
        tab.lines(3).await,
        [json!({"n": 1}), json!({"n": 2}), json!({"early": true})]
    );
}

#[tokio::test]
async fn five_tabs_the_fifth_gets_429_a_closed_tab_frees_a_slot_open_and_close_once() {
    let state = Fake::two();
    let server = start(&state);
    let mut tabs = Vec::new();
    for _ in 0..4 {
        tabs.push(Tab::open(&server).await);
    }
    until(|| server.tabs() == 4).await;
    let fifth = get(&server, "/api/stream").await;
    assert_eq!(
        (fifth.status, fifth.text().as_str()),
        (429, "{\"error\":\"too many tabs\"}")
    );
    assert_eq!(fifth.line, "HTTP/1.1 429 Too Many Requests");
    fifth.safe();
    assert_eq!(server.tabs(), 4);
    tabs.remove(0);
    until(|| server.tabs() == 3).await;
    tabs.push(Tab::open(&server).await);
    assert_eq!(tabs.last().unwrap().head.status, 200);
    until(|| server.tabs() == 4).await;
    assert_eq!(state.opened.load(Ordering::SeqCst), 1);
    assert_eq!(state.closed.load(Ordering::SeqCst), 0);
    tabs.clear();
    until(|| server.tabs() == 0).await;
    until(|| state.closed.load(Ordering::SeqCst) == 1).await;
    // A new first tab opens the state again.
    let next = Tab::open(&server).await;
    assert_eq!(state.opened.load(Ordering::SeqCst), 2);
    drop(next);
    until(|| state.closed.load(Ordering::SeqCst) == 2).await;
}

#[tokio::test]
async fn a_first_picture_of_3_mb_reaches_a_slow_reader_whole_and_in_order_and_changes_come_after_it() {
    let state = Fake::new((0..300).map(|i| json!({"i": i, "pad": "x".repeat(10000)})).collect());
    let limits = PageLimits {
        chunk: 20000,
        ..PageLimits::default()
    };
    let server = start_with(&state, None, limits, &FILES);
    let mut tab = Tab::open(&server).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    state.change(&json!({"change": 1}));
    let lines = tab.lines(301).await;
    for (i, line) in lines.iter().take(300).enumerate() {
        assert_eq!(line["i"], json!(i));
    }
    assert_eq!(lines[300], json!({"change": 1}));
}

#[tokio::test]
async fn a_tab_that_takes_nothing_for_the_stall_time_is_cut() {
    let state = Fake::new(big_picture(1000));
    let limits = PageLimits {
        stall: Duration::from_millis(100),
        ..PageLimits::default()
    };
    let server = start_with(&state, None, limits, &FILES);
    let tab = Tab::open(&server).await;
    until(|| server.tabs() == 0).await;
    until(|| state.closed.load(Ordering::SeqCst) == 1).await;
    drop(tab);
}

#[tokio::test]
async fn a_tab_that_drains_again_is_not_cut() {
    let state = Fake::new(big_picture(200));
    let limits = PageLimits {
        stall: Duration::from_secs(2),
        ..PageLimits::default()
    };
    let server = start_with(&state, None, limits, &FILES);
    let mut tab = Tab::open(&server).await;
    // Pauses that together are longer than the stall time.
    for part in 1..=4 {
        tokio::time::sleep(Duration::from_millis(600)).await;
        tab.read_until(|text| text.len() >= part * 2_000_000).await;
    }
    assert_eq!(tab.lines(200).await.len(), 200);
    assert_eq!(server.tabs(), 1);
}

#[tokio::test]
async fn a_tab_whose_waiting_changes_pass_8_mib_is_cut_the_others_go_on() {
    let state = Fake::new(Vec::new());
    let server = start(&state);
    let mut slow = Tab::open(&server).await;
    let mut fast = Tab::open(&server).await;
    let big = json!({"pad": "y".repeat(1 << 20)});
    let mut sent = 0;
    while sent < 40 && server.tabs() == 2 {
        state.change(&big);
        sent += 1;
        fast.lines(sent).await;
    }
    assert_eq!(server.tabs(), 1);
    slow.end().await;
    assert!(!fast.ended);
}

#[tokio::test]
async fn a_single_big_change_that_a_fast_tab_takes_does_not_cut_it() {
    let state = Fake::new(Vec::new());
    let server = start(&state);
    let mut tab = Tab::open(&server).await;
    state.change(&json!({"pad": "y".repeat(9 << 20)}));
    assert_eq!(tab.lines(1).await.len(), 1);
    assert_eq!(server.tabs(), 1);
}

#[tokio::test]
async fn a_tab_cut_while_it_opens_does_not_close_the_state_inside_a_call() {
    let state = Fake::two();
    let server = start(&state);
    let mut fast = Tab::open(&server).await;
    fast.lines(2).await;
    // Too big for the queue of a tab that is not ready, while another tab takes it.
    *state.inside.lock().unwrap() = Inside::PictureChangesBig;
    let (got, closed) = raw(&server, &req("/api/stream").text(server.port())).await;
    assert_eq!((got.as_str(), closed), ("", true));
    fast.lines(3).await;
    assert_eq!(server.tabs(), 1);
    drop(fast);
    until(|| server.tabs() == 0).await;
    until(|| state.closed.load(Ordering::SeqCst) == 1).await;
    // And the only tab: the state is closed after its calls, not inside them.
    let (got, closed) = raw(&server, &req("/api/stream").text(server.port())).await;
    assert_eq!((got.as_str(), closed), ("", true));
    until(|| state.closed.load(Ordering::SeqCst) == 2).await;
    assert!(!state.closed_inside.load(Ordering::SeqCst));
    assert_eq!(server.tabs(), 0);
}

#[tokio::test]
async fn a_close_of_the_state_that_fails_is_ignored() {
    let state = Fake::broken("close");
    let server = start(&state);
    drop(Tab::open(&server).await);
    until(|| server.tabs() == 0).await;
    assert_eq!(anyone(&server, "/").await.status, 200);
}

#[tokio::test]
async fn a_dropped_server_ends_the_open_tabs_and_closes_the_state_once() {
    let state = Fake::new(big_picture(1000));
    let server = start(&state);
    let mut a = Tab::open(&server).await;
    let mut b = Tab::open(&server).await;
    until(|| server.tabs() == 2).await;
    let listened = ports::Listening::at(server.port());
    drop(server);
    a.end().await;
    b.end().await;
    until(|| state.closed.load(Ordering::SeqCst) == 1).await;
    // Nothing of the server listens any more.
    while !listened.is_shut() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(state.closed.load(Ordering::SeqCst), 1);
}

#[test]
fn a_key_that_is_not_64_hex_characters_is_refused_without_showing_it() {
    for bad in [
        "".to_string(),
        "ab".into(),
        "AB".repeat(32),
        "ab".repeat(33),
        "zz".repeat(32),
    ] {
        let state = Fake::two() as Arc<dyn PageState>;
        let refused = start_page(&bad, &FILES, state, None, PageLimits::default(), listener());
        assert_eq!(refused.err(), Some("the key must be 64 hex characters"), "{bad}");
    }
}

#[tokio::test]
async fn expect_is_refused_with_417_and_the_safe_headers() {
    let server = start(&Fake::two());
    for (expect, connection) in [("100-continue", "close"), ("something-else", "keep-alive")] {
        let asked = Req {
            auth: None,
            host: Some("x".into()),
            more: vec![("Expect", expect.into())],
            ..req("/")
        };
        let answer = asked.ask(&server).await;
        assert_eq!(answer.line, "HTTP/1.1 417 Expectation Failed", "{expect}");
        assert_eq!(answer.text(), "{\"error\":\"not supported\"}");
        assert_eq!(answer.header("connection"), Some(connection), "{expect}");
        answer.safe();
    }
}

#[tokio::test]
async fn garbage_on_a_socket_that_already_has_an_answer_cuts_it_without_a_400() {
    let state = Fake::two();
    let server = start(&state);
    let text = req("/api/stream").text(server.port()) + "GARBAGE GARBAGE\r\n\r\n";
    let (got, closed) = raw(&server, &text).await;
    assert!(
        closed && got.starts_with("HTTP/1.1 200 ") && !got.contains(" 400 "),
        "{got}"
    );
    until(|| server.tabs() == 0).await;
    let text = req("/").text(server.port()) + "GARBAGE\r\n\r\n";
    let (got, closed) = raw(&server, &text).await;
    assert!(
        closed && got.ends_with("<p>page</p>") && !got.contains(" 400 "),
        "{got}"
    );
}

#[tokio::test]
async fn a_request_that_the_parser_refuses_gets_400_with_the_safe_headers() {
    let server = start(&Fake::two());
    let port = server.port();
    let mut expected = String::from("HTTP/1.1 400 Bad Request\r\nContent-Security-Policy: ");
    expected += CSP;
    expected += "\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nCross-Origin-Resource-Policy: same-origin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    let long = format!(
        "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX: {}\r\n\r\n",
        "a".repeat(9000)
    );
    let many = format!(
        "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{}\r\n",
        "a:\r\n".repeat(50)
    );
    for text in [
        "NOT HTTP AT ALL\r\n\r\n",
        "GET / HTTP/1.1\nHost: x\r\n\r\n",
        &long,
        &many,
    ] {
        let (got, closed) = raw(&server, text).await;
        assert_eq!((got.as_str(), closed), (expected.as_str(), true), "{}", &text[..20]);
    }
    let fifty = format!(
        "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{}\r\n",
        "a:\r\n".repeat(49)
    );
    assert!(raw(&server, &fifty).await.0.starts_with("HTTP/1.1 200 "));
    // A request that is not whole when the other side ends.
    let mut socket = connect(&server).await;
    socket.write_all(b"GET / HT").await.unwrap();
    socket.shutdown().await.unwrap();
    let mut got = String::new();
    socket.read_to_string(&mut got).await.unwrap();
    assert_eq!(got, expected);
    // Nothing at all is answered by nothing.
    let mut socket = connect(&server).await;
    socket.shutdown().await.unwrap();
    let mut got = String::new();
    socket.read_to_string(&mut got).await.unwrap();
    assert_eq!(got, "");
}

#[tokio::test]
async fn the_versions_and_the_connection_of_an_answer_are_those_of_node() {
    let server = start(&Fake::two());
    let port = server.port();
    let host = format!("Host: 127.0.0.1:{port}\r\n");
    let keep = "\r\nConnection: keep-alive\r\nKeep-Alive: timeout=5\r\n\r\n<p>page</p>";
    let close = "\r\nConnection: close\r\n\r\n<p>page</p>";
    let cases = [
        (format!("GET / HTTP/1.1\r\n{host}\r\n"), keep, false),
        (format!("\r\nGET / HTTP/1.1\r\n{host}\r\n"), keep, false),
        (
            format!("GET / HTTP/1.1\r\n{host}Connection: close\r\n\r\n"),
            close,
            true,
        ),
        (format!("GET / HTTP/1.0\r\n{host}\r\n"), close, true),
        (
            format!("GET / HTTP/1.0\r\n{host}Connection: keep-alive\r\n\r\n"),
            keep,
            false,
        ),
        (format!("GET /\r\n{host}\r\n"), close, true),
        (format!("GET / HTTP/2.0\r\n{host}\r\n"), close, true),
        (
            format!("GET / HTTP/1.0\r\n{host}Expect: 100-continue\r\n\r\n"),
            close,
            true,
        ),
        (
            format!("GET / HTTP/1.1\r\n{host}Connection: Upgrade\r\nUpgrade: websocket\r\n\r\n"),
            keep,
            false,
        ),
    ];
    for (text, end, closed) in cases {
        let got = raw(&server, &text).await;
        assert!(
            got.0.starts_with("HTTP/1.1 200 OK\r\nContent-Security-Policy: "),
            "{text} {}",
            got.0
        );
        assert!(got.0.ends_with(end), "{text} {}", got.0);
        assert!(
            got.0
                .contains("\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: 11\r\nDate: ")
        );
        assert_eq!(got.1, closed, "{text}");
    }
    // HTTP/1.1 without a Host is refused before anything, as Node does, without the safe headers.
    let (got, closed) = raw(&server, "GET / HTTP/1.1\r\n\r\n").await;
    assert!(
        closed && got.starts_with("HTTP/1.1 400 Bad Request\r\nConnection: close\r\nDate: "),
        "{got}"
    );
    assert!(
        got.ends_with("\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"),
        "{got}"
    );
    // After HEAD the chunks have no end, as of every answer to it.
    let (got, _) = raw(&server, "HEAD / HTTP/1.1\r\n\r\n").await;
    assert!(
        got.starts_with("HTTP/1.1 400 ") && got.ends_with("\r\nTransfer-Encoding: chunked\r\n\r\n"),
        "{got}"
    );
    // Date comes before Connection, also where the answer closes of itself.
    let (got, _) = raw(
        &server,
        &format!("GET / HTTP/1.1\r\n{host}Expect: 100-continue\r\n\r\n"),
    )
    .await;
    assert!(
        got.contains("\r\nContent-Length: 25\r\nDate: ") && got.contains(" GMT\r\nConnection: close\r\n\r\n"),
        "{got}"
    );
    // HTTP/1.0 without one gets as far as the check of the Host.
    let (got, _) = raw(&server, "GET / HTTP/1.0\r\n\r\n").await;
    assert!(got.starts_with("HTTP/1.1 403 Forbidden\r\n"), "{got}");
    // CONNECT is closed without a word.
    let got = raw(&server, &format!("CONNECT 127.0.0.1:1 HTTP/1.1\r\n{host}\r\n")).await;
    assert_eq!(got, (String::new(), true));
}

#[tokio::test]
async fn requests_on_one_connection_are_answered_in_turn_and_a_body_is_passed_over() {
    let server = start(&Fake::two());
    let second = Req {
        auth: None,
        ..req("/x")
    }
    .text(server.port());
    let first = Req {
        method: "POST",
        auth: None,
        body: Some("hello".into()),
        ..req("/")
    }
    .text(server.port());
    let (got, closed) = raw(&server, &(first.clone() + &second)).await;
    assert!(!closed);
    let (one, used) = answer_of(got.as_bytes(), false).unwrap();
    let (two, _) = answer_of(&got.as_bytes()[used..], false).unwrap();
    assert_eq!((one.status, two.status), (405, 404));
    // The answer does not wait for the body.
    let part = first.replace("Content-Length: 5", "Content-Length: 500");
    let (got, closed) = raw(&server, &part).await;
    assert!(got.starts_with("HTTP/1.1 405 ") && !closed, "{got}");
}

// POST /api/test.
fn post(server: &Server, body: &str) -> Req {
    Req {
        method: "POST",
        origin: Some(format!("http://127.0.0.1:{}", server.port())),
        more: vec![("Content-Type", "application/json".into())],
        body: Some(body.into()),
        ..req("/api/test")
    }
}

fn asking(bodies: &Arc<Mutex<Vec<Value>>>) -> Ask {
    let bodies = Arc::clone(bodies);
    Arc::new(move |value: &Value| {
        bodies.lock().unwrap().push(value.clone());
        let value = value.clone();
        Box::pin(async move {
            assert!(value.get("fail").is_none(), "secret detail");
            (200, json!({"ok": true, "got": value}))
        })
    })
}

#[tokio::test]
async fn the_test_route_has_its_checks_and_limits_each_with_a_fixed_answer_then_the_answer_of_ask() {
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let state = Fake::two();
    let server = start_with(&state, Some(asking(&bodies)), PageLimits::default(), &FILES);
    let good = "{\"a\":1}";
    let ok = post(&server, good).ask(&server).await;
    assert_eq!(
        (ok.status, ok.text().as_str()),
        (200, "{\"ok\":true,\"got\":{\"a\":1}}")
    );
    ok.safe();
    let typed = |kind: &str| Req {
        more: vec![("Content-Type", kind.into())],
        ..post(&server, good)
    };
    assert_eq!(
        typed(" Application/JSON ; charset=utf-8").ask(&server).await.status,
        200
    );
    // Host, Origin (required on POST), the key.
    let evil = Req {
        host: Some("evil.example:80".into()),
        ..post(&server, good)
    };
    assert_eq!(evil.ask(&server).await.text(), "{\"error\":\"not allowed\"}");
    let other = Req {
        origin: Some("http://evil.example".into()),
        ..post(&server, good)
    };
    assert_eq!(other.ask(&server).await.status, 403);
    assert_eq!(
        Req {
            origin: None,
            ..post(&server, good)
        }
        .ask(&server)
        .await
        .status,
        403
    );
    assert_eq!(
        Req {
            auth: None,
            ..post(&server, good)
        }
        .ask(&server)
        .await
        .status,
        401
    );
    let zeros = Req {
        auth: Some(format!("Bearer {}", "0".repeat(64))),
        ..post(&server, good)
    };
    assert_eq!(zeros.ask(&server).await.status, 401);
    // POST only here, GET only elsewhere.
    let get = get(&server, "/api/test").await;
    assert_eq!((get.status, get.header("allow")), (405, Some("POST")));
    let elsewhere = Req {
        path: "/api/record".into(),
        ..post(&server, good)
    }
    .ask(&server)
    .await;
    assert_eq!((elsewhere.status, elsewhere.header("allow")), (405, Some("GET")));
    // The type, the size, JSON.
    let invalid = "{\"ok\":false,\"code\":\"bad_request\",\"error\":\"the test is not valid\"}";
    let plain = typed("text/plain").ask(&server).await;
    assert_eq!(
        (plain.line.as_str(), plain.text().as_str()),
        ("HTTP/1.1 415 Unsupported Media Type", invalid)
    );
    assert_eq!(
        Req {
            more: Vec::new(),
            ..post(&server, good)
        }
        .ask(&server)
        .await
        .status,
        415
    );
    let big = post(&server, &format!("{{\"a\":\"{}\"}}", "x".repeat(MAX_TEST_BODY)))
        .ask(&server)
        .await;
    assert_eq!(big.line, "HTTP/1.1 413 Payload Too Large");
    assert_eq!(
        big.text(),
        "{\"ok\":false,\"code\":\"too_large\",\"error\":\"the test is too large\"}"
    );
    assert_eq!(big.header("connection"), Some("close"));
    big.safe();
    // One byte past the limit is too much.
    let over = post(&server, &format!("\"{}\"", "x".repeat(MAX_TEST_BODY - 1)))
        .ask(&server)
        .await;
    assert_eq!(over.status, 413);
    let whole = post(&server, &format!("\"{}\"", "x".repeat(MAX_TEST_BODY - 2)))
        .ask(&server)
        .await;
    assert_eq!(whole.status, 200);
    for broken in ["{\"a\":", "", "\u{feff}{}"] {
        let answer = post(&server, broken).ask(&server).await;
        assert_eq!((answer.status, answer.text().as_str()), (400, invalid), "{broken}");
    }
    let without = Req {
        body: None,
        ..post(&server, good)
    }
    .ask(&server)
    .await;
    assert_eq!(without.status, 400);
    // An ask that fails: a fixed answer.
    let failed = post(&server, "{\"fail\":true}").ask(&server).await;
    assert_eq!((failed.status, failed.text().as_str()), (500, "{\"error\":\"failed\"}"));
    assert_eq!(bodies.lock().unwrap().len(), 4);
    // Without ask the route is not there.
    let none = start(&state);
    assert_eq!(post(&none, "{}").ask(&none).await.status, 404);
}

#[tokio::test]
async fn a_body_of_a_test_sent_in_pieces_past_the_limit_is_answered_and_cut() {
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let server = start_with(&Fake::two(), Some(asking(&bodies)), PageLimits::default(), &FILES);
    let head = Req {
        body: None,
        more: vec![
            ("Content-Type", "application/json".into()),
            ("Transfer-Encoding", "chunked".into()),
        ],
        ..post(&server, "")
    };
    let mut socket = connect(&server).await;
    socket.write_all(head.text(server.port()).as_bytes()).await.unwrap();
    let chunk = format!("bb8\r\n{}\r\n", "x".repeat(3000));
    for _ in 0..3 {
        socket.write_all(chunk.as_bytes()).await.ok();
    }
    let mut got = Vec::new();
    let mut buffer = vec![0; 4096];
    while let Ok(read @ 1..) = socket.read(&mut buffer).await {
        got.extend_from_slice(&buffer[..read]);
    }
    let (answer, _) = answer_of(&got, false).unwrap();
    assert_eq!(answer.status, 413);
    // Said once that it closes, and nothing of keeping it.
    let head = String::from_utf8_lossy(&got).to_ascii_lowercase();
    assert_eq!(head.matches("connection:").count(), 1, "{head}");
    assert!(head.contains("connection: close"), "{head}");
    assert!(bodies.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_request_that_does_not_end_is_given_up_and_an_idle_connection_closed() {
    let limits = PageLimits {
        idle: Duration::from_millis(100),
        request: Duration::from_millis(300),
        ..PageLimits::default()
    };
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let server = start_with(&Fake::two(), Some(asking(&bodies)), limits, &FILES);
    // A head that stops half way, and a connection that says nothing.
    for text in ["GET / HT", ""] {
        let (got, closed) = raw(&server, text).await;
        assert!(closed && got.starts_with("HTTP/1.1 400 "), "{text:?} {got}");
    }
    // A body of a test that stops half way.
    let text = post(&server, "{}")
        .text(server.port())
        .replace("Content-Length: 2", "Content-Length: 20");
    let (got, closed) = raw(&server, &text).await;
    assert!(closed && got.starts_with("HTTP/1.1 400 "), "{got}");
    // After an answer: closed without another word.
    let (got, closed) = raw(&server, &req("/").text(server.port())).await;
    assert!(closed && got.ends_with("<p>page</p>"), "{got}");
    assert!(bodies.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_server_listens_on_127_0_0_1_only() {
    let server = start(&Fake::two());
    assert_eq!(server.address().ip(), std::net::IpAddr::from([127, 0, 0, 1]));
}

#[test]
fn a_key_with_one_character_that_is_not_hex_is_refused() {
    let key = format!("g{}", "a".repeat(63));
    let state = Fake::two() as Arc<dyn PageState>;
    let refused = start_page(&key, &FILES, state, None, PageLimits::default(), listener());
    assert!(refused.is_err());
}

#[tokio::test]
async fn an_expect_of_100_continue_is_answered_and_closed_without_waiting_for_the_body() {
    let limits = PageLimits {
        request: Duration::from_secs(3600),
        ..PageLimits::default()
    };
    let server = start_with(&Fake::two(), None, limits, &FILES);
    let mut asked = req("/");
    asked.more = vec![("Expect", "100-continue".into()), ("Content-Length", "5".into())];
    let (got, closed) = raw(&server, &asked.text(server.port())).await;
    assert!(closed && got.starts_with("HTTP/1.1 417 "), "{closed} {got}");
}

#[tokio::test]
async fn an_idle_connection_is_closed_by_the_idle_limit_not_by_that_of_a_request() {
    let limits = PageLimits {
        idle: Duration::from_millis(100),
        request: Duration::from_secs(3600),
        ..PageLimits::default()
    };
    let server = start_with(&Fake::two(), None, limits, &FILES);
    let (got, closed) = raw(&server, &req("/").text(server.port())).await;
    assert!(closed && got.ends_with("<p>page</p>"), "{closed} {got}");
}

// The version of each request on a connection is its own.
#[tokio::test]
async fn a_second_request_is_read_from_its_own_first_line() {
    let server = start(&Fake::two());
    let first = req("/").text(server.port());
    let second = "GET / HTTP/1.0\r\n\r\n";
    let (got, _) = raw(&server, &(first + second)).await;
    assert_eq!(got.matches("HTTP/1.1 ").count(), 2, "{got}");
    assert!(!got.contains("Transfer-Encoding"), "{got}");
}

#[tokio::test]
async fn a_body_in_chunks_is_read_as_it_was_meant() {
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let server = start_with(&Fake::two(), Some(asking(&bodies)), PageLimits::default(), &FILES);
    let mut head = post(&server, "");
    head.body = None;
    head.more = vec![
        ("Content-Type", "application/json".into()),
        ("Transfer-Encoding", "chunked".into()),
    ];
    let request = head.text(server.port()) + "3\r\n{\"a\r\n4\r\n\":12\r\n1\r\n}\r\n0\r\n\r\n";
    let answer = exchange(&server, request.as_bytes()).await;
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(*bodies.lock().unwrap(), [json!({"a": 12})]);
}

#[tokio::test]
async fn blank_lines_from_a_client_leave_its_stream_open_and_an_empty_picture_takes_changes() {
    let state = Fake::new(Vec::new());
    let server = start(&state);
    let mut tab = Tab::open(&server).await;
    tab.socket.write_all(b"\r\n\r\n").await.unwrap();
    until(|| state.on_change.lock().unwrap().is_some()).await;
    for n in 0..3 {
        state.change(&json!({ "n": n }));
        assert_eq!(tab.lines(n + 1).await.len(), n + 1);
    }
    assert!(!tab.ended);
}

#[tokio::test]
async fn a_log_of_a_project_that_the_state_does_not_name_is_404() {
    let server = start(&Fake::two());
    assert_eq!(
        get(&server, &format!("/api/log?project=other&at={AT}")).await.status,
        404
    );
}

// The framing of a body may come apart from what it frames.
#[tokio::test]
async fn a_chunk_whose_size_comes_alone_is_read_as_it_was_meant() {
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let server = start_with(&Fake::two(), Some(asking(&bodies)), PageLimits::default(), &FILES);
    let mut head = post(&server, "");
    head.body = None;
    head.more = vec![
        ("Content-Type", "application/json".into()),
        ("Transfer-Encoding", "chunked".into()),
    ];
    let mut socket = connect(&server).await;
    let head = head.text(server.port());
    for piece in [head.as_str(), "7\r\n", "{\"a\":1}", "\r\n", "0\r\n", "\r\n"] {
        socket.write_all(piece.as_bytes()).await.unwrap();
        // Each piece in a read of its own, as far as a test can make it.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    until(|| !bodies.lock().unwrap().is_empty()).await;
    assert_eq!(*bodies.lock().unwrap(), [json!({"a": 1})]);
}

// The words of each status, as Node writes them.
#[test]
fn each_status_has_the_words_of_node() {
    for (status, words) in [
        (409, "Conflict"),
        (422, "Unprocessable Entity"),
        (503, "Service Unavailable"),
    ] {
        assert_eq!(reason(status), words);
    }
}
