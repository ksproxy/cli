use super::*;
use crate::testing::{Dir, names_in};
use ksp_base::answers;
use ksp_base::checks;
use ksp_base::http::{Chunks, FetchError};
use ksp_base::stand_ins;
use ksp_base::traits::Boxed;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::net::UnixListener;
use tokio::sync::{Notify, mpsc};

const ALLOW: &str = r#"{"verdict":"allow","certainty":"sure","reason":"fine"}"#;
const LONG: Duration = Duration::from_secs(60);

fn object(value: Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn reviewer() -> Value {
    json!({"name": "r", "baseUrl": "https://api.example.com/v1/", "model": "m", "keyEnv": null, "timeoutSeconds": 60, "maxCalls": 3})
}

fn review() -> Value {
    json!({"reviewer": "r", "policy": "read only", "accept": ["sure"]})
}

fn unavailable() -> Reviewed {
    Reviewed::Not {
        short: "review not available".into(),
    }
}

fn not(short: &str) -> Reviewed {
    Reviewed::Not { short: short.into() }
}

fn approved(certainty: Certainty, reason: &str) -> Reviewed {
    Reviewed::Approved {
        certainty,
        reason: reason.into(),
    }
}

fn fine() -> Reviewed {
    approved(Certainty::Sure, "fine")
}

const REFUSED: FetchError = FetchError { reason: None };

// The pieces of a body, then its end.
struct Pieces(VecDeque<Result<Vec<u8>, FetchError>>);

impl Chunks for Pieces {
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>> {
        Box::pin(async { self.0.pop_front().transpose() })
    }
}

// A body that never ends, and says how much of it was read.
struct Endless(Arc<AtomicUsize>);

impl Chunks for Endless {
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>> {
        self.0.fetch_add(1000, Ordering::SeqCst);
        Box::pin(async { Ok(Some(vec![b'x'; 1000])) })
    }
}

// One request, as it was given.
struct Asked {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: String,
}

type Answer = Boxed<'static, Result<Reply, FetchError>>;

struct Fake<F>(F);

impl<F: Fn(Asked) -> Answer + Send + Sync> Fetch for Fake<F> {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        (self.0)(Asked {
            method: request.method.into(),
            url: request.url.into(),
            headers: request.headers.to_vec(),
            body: String::from_utf8(request.body.unwrap().to_vec()).unwrap(),
        })
    }
}

fn fetching(answer: impl Fn(Asked) -> Answer + Send + Sync + 'static) -> Arc<dyn Fetch> {
    Arc::new(Fake(answer))
}

fn reply(status: u16, body: impl Into<Vec<u8>>) -> Result<Reply, FetchError> {
    Ok(Reply {
        status,
        headers: Vec::new(),
        body: Box::new(Pieces(vec![Ok(body.into())].into())),
    })
}

fn content(text: &str) -> Result<Reply, FetchError> {
    reply(
        200,
        js::stringify(&json!({"choices": [{"message": {"content": text}}]})),
    )
}

// A client that answers each call with what `answer` gives for its number, from 1.
fn client(
    answer: impl Fn(usize) -> Result<Reply, FetchError> + Send + Sync + 'static,
) -> (Arc<dyn Fetch>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let answer = Arc::new(answer);
    let client = fetching(move |_| {
        let n = count.fetch_add(1, Ordering::SeqCst) + 1;
        let answer = answer.clone();
        Box::pin(async move { answer(n) })
    });
    (client, calls)
}

fn target(reviewer: Value, review: Value) -> ReviewTarget {
    ReviewTarget {
        entry: object(json!({"reviewer": reviewer, "review": review})),
        key: None,
    }
}

struct World {
    dir: Dir,
    socket: String,
    targets: ReviewTargets,
    server: ReviewServer,
}

fn serve_with(client: Arc<dyn Fetch>, targets: Vec<(&str, ReviewTarget)>, request_timeout: Duration) -> World {
    let dir = Dir::new("review");
    let socket = dir.path("review-sock");
    let targets: ReviewTargets = Arc::new(Mutex::new(
        targets
            .into_iter()
            .map(|(name, target)| (name.to_owned(), target))
            .collect(),
    ));
    let kinds = stand_ins::kinds();
    let server = start_review_server(ReviewOptions {
        kinds: &kinds,
        socket: &socket,
        targets: targets.clone(),
        client,
        request_timeout,
    });
    World {
        dir,
        socket,
        targets,
        server: server.unwrap(),
    }
}

fn serve(client: Arc<dyn Fetch>) -> World {
    serve_with(
        client,
        vec![("ssh:web1", target(reviewer(), review()))],
        REQUEST_TIMEOUT,
    )
}

fn subject(argv: &[&str]) -> Value {
    json!({"kind": "ssh", "name": "web1", "argv": argv})
}

async fn ask(world: &World, argv: &[&str]) -> Reviewed {
    ask_review(&world.socket, &subject(argv), LONG, None).await
}

// What the server answers to these bytes.
async fn raw(socket: &str, bytes: &[u8]) -> String {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    // A server that has enough closes while it is written to.
    stream.write_all(bytes).await.ok();
    let mut got = Vec::new();
    stream.read_to_end(&mut got).await.ok();
    String::from_utf8(got).unwrap()
}

#[test]
fn the_recorded_answers() {
    answers::check("review", "buildRequest", |a| {
        let [reviewer, review, subject] = [0, 1, 2].map(|i| object(a[i].clone()));
        Ok(build_request(&reviewer, &review, &subject))
    });
    answers::check("review", "parseAnswer", |a| Ok(answer_json(parse_answer(Some(&a[0])))));
    answers::check("review", "judge", |a| {
        Ok(judged_json(judge(&result_of(&a[0]), Some(&a[1])).ok_or("threw")?))
    });
}

#[test]
fn the_golden_request() {
    let file = format!(
        "{}/../../../test/golden/review-request.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let golden = js::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
    for request in golden.as_array().unwrap() {
        assert_eq!(request["messages"][0]["content"], SYSTEM_TEXT);
        let asked = js::parse(request["messages"][1]["content"].as_str().unwrap()).unwrap();
        let subject = json!({"kind": asked["target"]["kind"], "name": asked["target"]["name"], "argv": asked["command"], "cwd": "/x"});
        let review = json!({"policy": asked["policy"], "accept": ["sure"]});
        let built = build_request(
            &object(json!({"model": request["model"], "keyEnv": "K"})),
            &object(review),
            &object(subject),
        );
        assert_eq!(js::stringify(&built), js::stringify(request));
    }
}

fn answer_json(answer: Option<ModelAnswer>) -> Value {
    answer.map_or(Value::Null, |answer| {
        let certainty = answer.certainty.map_or("unsure", Certainty::as_str);
        json!({"verdict": if answer.allow { "allow" } else { "refuse" }, "certainty": certainty, "reason": answer.reason})
    })
}

fn result_of(value: &Value) -> Result<ModelAnswer, String> {
    if value["ok"] == false {
        return Err(value["problem"].as_str().unwrap().into());
    }
    let answer = &value["answer"];
    Ok(ModelAnswer {
        allow: answer["verdict"] == "allow",
        certainty: certainty_in(&answer["certainty"]),
        reason: answer["reason"].as_str().unwrap().into(),
    })
}

fn judged_json(judged: Judged) -> Value {
    match judged {
        Judged::Approved { certainty, reason } => {
            json!({"allowed": true, "certainty": certainty.as_str(), "reason": reason})
        }
        Judged::Refused { answer: None, short } => json!({"allowed": false, "short": short}),
        Judged::Refused {
            answer: Some(answer),
            short,
        } => {
            let certainty = answer.certainty.map_or("unsure", Certainty::as_str);
            json!({"allowed": false, "certainty": certainty, "reason": answer.reason, "short": short})
        }
    }
}

#[test]
fn an_answer_is_an_object_in_any_text() {
    let reason = |text: &str| parse_answer(Some(&text.into())).unwrap().reason;
    assert_eq!(reason(&format!("```json\n{ALLOW}\n```")), "fine");
    assert_eq!(
        reason(r#"{"verdict":"refuse","certainty":"unsure","reason":" a\n  b "}"#),
        "a b"
    );
    assert_eq!(reason(r#"{"verdict":"refuse","certainty":"sure"}"#), "");
    assert_eq!(js::len(&reason(&ALLOW.replace("fine", &"x".repeat(300)))), 120);
    let wrong = [
        "",
        "allow",
        "}{",
        "{not json}",
        r#"{"verdict":"yes","certainty":"sure"}"#,
        r#"{"verdict":"allow","certainty":"very"}"#,
    ];
    for text in wrong {
        assert_eq!(parse_answer(Some(&text.into())), None, "{text}");
    }
    assert_eq!((parse_answer(None), parse_answer(Some(&42.into()))), (None, None));
}

#[test]
fn a_review_without_what_it_accepts_approves_nothing() {
    let allow = Ok(parse_answer(Some(&ALLOW.into())).unwrap());
    assert_eq!(judge(&allow, None), None);
    assert_eq!(judge(&allow, Some(&"sure".into())), None);
    let refused = judge(&Err("x".into()), None).unwrap();
    assert_eq!(
        refused,
        Judged::Refused {
            answer: None,
            short: "review failed: x".into()
        }
    );
}

async fn ask_with(
    client: &Arc<dyn Fetch>,
    key: Option<&str>,
    reviewer: Value,
    stop: Stop,
) -> Result<ModelAnswer, String> {
    ask_model(
        &object(reviewer),
        key,
        &object(review()),
        &object(subject(&["uptime"])),
        &**client,
        stop,
    )
    .await
}

#[tokio::test]
async fn the_model_gets_the_key_in_a_header_alone() {
    let (send, mut seen) = mpsc::unbounded_channel();
    let client = fetching(move |request| {
        send.send(request).unwrap();
        Box::pin(async { content(ALLOW) })
    });
    let (_hold, stop) = watch::channel(false);
    let answer = ask_with(&client, Some("secret-key"), reviewer(), stop.clone()).await;
    assert_eq!(answer_json(answer.ok()), js::parse(ALLOW).unwrap());
    let request = seen.recv().await.unwrap();
    assert_eq!(
        (request.method.as_str(), request.url.as_str()),
        ("POST", "https://api.example.com/v1/chat/completions")
    );
    let header = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    assert_eq!(
        request.headers,
        [
            header("content-type", "application/json"),
            header("authorization", "Bearer secret-key")
        ]
    );
    let body = build_request(&object(reviewer()), &object(review()), &object(subject(&["uptime"])));
    assert_eq!(request.body, js::stringify(&body));
    for key in [None, Some("")] {
        ask_with(&client, key, reviewer(), stop.clone()).await.unwrap();
        assert_eq!(
            seen.recv().await.unwrap().headers,
            [header("content-type", "application/json")]
        );
    }
    let kept = ReviewTarget {
        key: Some("secret-key".into()),
        ..target(reviewer(), review())
    };
    assert!(!format!("{kept:?}").contains("secret-key"));
}

#[tokio::test]
async fn each_failure_of_a_model_is_a_problem() {
    let (_hold, stop) = watch::channel(false);
    let ask = async |make: fn() -> Result<Reply, FetchError>| {
        let (client, _) = client(move |_| make());
        ask_with(&client, Some("secret-key"), reviewer(), stop.clone())
            .await
            .unwrap_err()
    };
    assert_eq!(ask(|| Err(REFUSED)).await, "reviewer unreachable");
    // A redirect is an error, wherever it leads.
    for status in [301, 302, 303, 307, 308] {
        let (client, _) = client(move |_| reply(status, "no"));
        let problem = ask_with(&client, None, reviewer(), stop.clone()).await;
        assert_eq!(problem, Err("reviewer unreachable".into()), "{status}");
    }
    assert_eq!(ask(|| reply(304, "")).await, "reviewer answered HTTP 304");
    assert_eq!(ask(|| reply(401, "no")).await, "reviewer answered HTTP 401");
    assert_eq!(ask(|| reply(300, "no")).await, "reviewer answered HTTP 300");
    assert_eq!(ask(|| reply(200, "not json")).await, "reviewer answer unreadable");
    assert_eq!(ask(|| reply(200, "")).await, "reviewer answer unreadable");
    assert_eq!(
        ask(|| reply(200, "x".repeat(70_000))).await,
        "reviewer answer too large"
    );
    assert_eq!(
        ask(|| reply(200, " ".repeat(65_537))).await,
        "reviewer answer too large"
    );
    assert_eq!(
        ask(|| reply(200, " ".repeat(65_534) + "{}")).await,
        "reviewer answer unusable"
    );
    assert_eq!(ask(|| reply(204, "null")).await, "reviewer answer unusable");
    assert_eq!(ask(|| content("maybe")).await, "reviewer answer unusable");
    // A break after some of it, and pieces of an answer that come one by one.
    let pieces = |last: Result<Vec<u8>, FetchError>| Reply {
        status: 200,
        headers: Vec::new(),
        body: Box::new(Pieces([Ok(b"nu".to_vec()), last].into())),
    };
    let (broken, _) = client(move |_| Ok(pieces(Err(REFUSED))));
    let (whole, _) = client(move |_| Ok(pieces(Ok(b"ll".to_vec()))));
    for (client, problem) in [(broken, "reviewer unreachable"), (whole, "reviewer answer unusable")] {
        let got = ask_with(&client, None, reviewer(), stop.clone()).await;
        assert_eq!(got, Err(problem.into()));
    }
    // An answer that never ends is read to the limit only.
    let read = Arc::new(AtomicUsize::new(0));
    let count = read.clone();
    let (endless, _) = client(move |_| {
        Ok(Reply {
            status: 200,
            headers: Vec::new(),
            body: Box::new(Endless(count.clone())),
        })
    });
    let got = ask_with(&endless, None, reviewer(), stop.clone()).await;
    assert_eq!(got, Err("reviewer answer too large".into()));
    assert_eq!(read.load(Ordering::SeqCst), 66_000);
}

// `new URL('chat/completions', baseUrl)`.
#[tokio::test]
async fn the_request_goes_under_the_base() {
    let (send, mut seen) = mpsc::unbounded_channel();
    let client = fetching(move |request| {
        send.send(request.url).unwrap();
        Box::pin(async { content(ALLOW) })
    });
    let (_hold, stop) = watch::channel(false);
    for (base, url) in [
        ("https://API.example.com", "https://api.example.com/chat/completions"),
        ("http://127.0.0.1:8080/v1/", "http://127.0.0.1:8080/v1/chat/completions"),
        ("https://api.example.com/v1", "https://api.example.com/chat/completions"),
        (
            "https://api.example.com/a/b/?q=/x/y#/z/",
            "https://api.example.com/a/b/chat/completions",
        ),
    ] {
        let mut asked = reviewer();
        asked["baseUrl"] = base.into();
        ask_with(&client, None, asked, stop.clone()).await.unwrap();
        assert_eq!(seen.recv().await.as_deref(), Some(url));
    }
    let mut none = reviewer();
    none["baseUrl"] = "no address".into();
    let got = ask_with(&client, None, none, stop).await;
    assert_eq!(got, Err("reviewer unreachable".into()));
    assert!(seen.try_recv().is_err());
}

// The fetch of the program against a server: what is sent, a redirect that is not followed, and a connection that is
// closed when the review ends before its answer.
#[tokio::test]
async fn the_fetch_of_the_program_asks_a_model() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1/", listener.local_addr().unwrap());
    let mut asked = reviewer();
    asked["baseUrl"] = base.as_str().into();
    let client: Arc<dyn Fetch> = Arc::new(ksp_base::http::NodeFetch);
    let serve = async |answer: Option<String>| {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = String::new();
        let mut buffer = [0; 4096];
        while !request.ends_with("]}") {
            let read = stream.read(&mut buffer).await.unwrap();
            request += std::str::from_utf8(&buffer[..read]).unwrap();
        }
        match answer {
            Some(answer) => {
                stream.write_all(answer.as_bytes()).await.unwrap();
                stream.shutdown().await.unwrap();
            }
            // Until the client closes.
            None => assert_eq!(stream.read(&mut buffer).await.unwrap_or(0), 0),
        }
        request
    };
    let (_hold, stop) = watch::channel(false);
    let body = js::stringify(&json!({"choices": [{"message": {"content": ALLOW}}]}));
    let good = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    let (got, request) = tokio::join!(
        ask_with(&client, Some("secret-key"), asked.clone(), stop.clone()),
        serve(Some(good))
    );
    assert_eq!(answer_json(got.ok()), js::parse(ALLOW).unwrap());
    let (head, sent) = request.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"), "{head}");
    let head = head.to_ascii_lowercase();
    assert!(head.contains("\r\nauthorization: bearer secret-key"), "{head}");
    assert!(head.contains("\r\ncontent-type: application/json"), "{head}");
    let wanted = build_request(&object(asked.clone()), &object(review()), &object(subject(&["uptime"])));
    assert_eq!(sent, js::stringify(&wanted));

    let away = format!("HTTP/1.1 307 x\r\nLocation: {base}other\r\nContent-Length: 0\r\n\r\n");
    let (got, _) = tokio::join!(
        ask_with(&client, Some("secret-key"), asked.clone(), stop.clone()),
        serve(Some(away))
    );
    assert_eq!(got, Err("reviewer unreachable".into()));
    asked["timeoutSeconds"] = 0.3.into();
    let (got, _) = tokio::join!(ask_with(&client, Some("secret-key"), asked, stop), serve(None));
    assert_eq!(got, Err("reviewer timed out".into()));
}

// Says when the request is dropped.
struct Gone(mpsc::UnboundedSender<&'static str>);

impl Drop for Gone {
    fn drop(&mut self) {
        self.0.send("gone").ok();
    }
}

// A client that never answers: it says "asked" at each call, and "gone" when the request is dropped.
fn silent() -> (Arc<dyn Fetch>, mpsc::UnboundedReceiver<&'static str>) {
    let (send, said) = mpsc::unbounded_channel();
    let client = fetching(move |_| {
        let gone = Gone(send.clone());
        send.send("asked").unwrap();
        Box::pin(async move {
            let _gone = gone;
            std::future::pending().await
        })
    });
    (client, said)
}

#[tokio::test]
async fn a_model_is_stopped_at_its_time_limit_and_by_a_stop() {
    let (client, mut said) = silent();
    let (send, stop) = watch::channel(false);
    let mut quick = reviewer();
    quick["timeoutSeconds"] = 0.05.into();
    assert_eq!(
        ask_with(&client, None, quick, stop.clone()).await,
        Err("reviewer timed out".into())
    );
    assert_eq!((said.recv().await, said.recv().await), (Some("asked"), Some("gone")));
    let asked = ask_with(&client, None, reviewer(), stop.clone());
    let stopping = async {
        assert_eq!(said.recv().await, Some("asked"));
        send.send(true).unwrap();
    };
    assert_eq!(tokio::join!(asked, stopping).0, Err("review stopped".into()));
    assert_eq!(said.recv().await, Some("gone"));
    assert_eq!(
        ask_with(&client, None, reviewer(), stop).await,
        Err("review stopped".into())
    );
    assert!(said.try_recv().is_err());
}

#[tokio::test]
async fn an_approval_and_a_refusal_come_back() {
    let world = serve(client(|_| content(ALLOW)).0);
    assert_eq!(crate::testing::mode_of(&world.socket), 0o600);
    assert_eq!(ask(&world, &["uptime"]).await, fine());
    assert_eq!(world.server.ask(&subject(&["uptime"])).await, fine());
    world.server.close().await;
    assert!(names_in(&world.dir.0).is_empty());
    let world = serve(client(|_| content(r#"{"verdict":"refuse","certainty":"sure","reason":"restarts"}"#)).0);
    assert_eq!(ask(&world, &["reboot"]).await, not("model refused: restarts"));
}

#[tokio::test]
async fn a_command_is_asked_once_and_a_failure_again() {
    let (client, calls) = client(|n| if n == 1 { reply(500, "no") } else { content(ALLOW) });
    let world = serve(client);
    assert_eq!(
        ask(&world, &["uptime"]).await,
        not("review failed: reviewer answered HTTP 500")
    );
    assert_eq!(
        (ask(&world, &["uptime"]).await, ask(&world, &["uptime"]).await),
        (fine(), fine())
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

// A yes for a target of one kind is none for a target of another kind with the same name and words.
#[tokio::test]
async fn the_answer_of_one_kind_is_not_that_of_another() {
    let (client, calls) = client(|n| {
        content(if n == 1 {
            ALLOW
        } else {
            r#"{"verdict":"refuse","certainty":"sure","reason":"restarts"}"#
        })
    });
    let targets = vec![
        ("ssh:web1", target(reviewer(), review())),
        ("kubernetes:web1", target(reviewer(), review())),
    ];
    let world = serve_with(client, targets, REQUEST_TIMEOUT);
    let other = json!({"kind": "kubernetes", "name": "web1", "argv": ["get", "pods"]});
    for _ in 0..2 {
        assert_eq!(ask(&world, &["get", "pods"]).await, fine());
        assert_eq!(
            ask_review(&world.socket, &other, LONG, None).await,
            not("model refused: restarts")
        );
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn the_budget_of_a_reviewer_is_kept_over_its_targets() {
    let targets = vec![
        ("ssh:web1", target(reviewer(), review())),
        ("ssh:web2", target(reviewer(), review())),
    ];
    let world = serve_with(client(|_| content(ALLOW)).0, targets, REQUEST_TIMEOUT);
    for word in ["a", "b"] {
        assert_eq!(ask(&world, &[word]).await, fine());
    }
    let other = json!({"kind": "ssh", "name": "web2", "argv": ["c"]});
    assert_eq!(world.server.ask(&other).await, fine());
    assert_eq!(ask(&world, &["d"]).await, not("review limit reached"));
    assert_eq!(ask(&world, &["a"]).await, fine());
    // A reviewer without a number has no budget: Node would ask without a limit.
    let mut open = reviewer();
    open.as_object_mut().unwrap().shift_remove("maxCalls");
    locked(&world.targets).insert("ssh:web2".into(), target(open, review()));
    assert_eq!(
        world
            .server
            .ask(&json!({"kind": "ssh", "name": "web2", "argv": ["e"]}))
            .await,
        not("review limit reached")
    );
}

#[tokio::test]
async fn the_newest_500_answers_are_kept() {
    let (client, calls) = client(|_| content(ALLOW));
    let mut many = reviewer();
    many["maxCalls"] = 1000.into();
    let world = serve_with(client, vec![("ssh:web1", target(many, review()))], REQUEST_TIMEOUT);
    for i in 0..=500 {
        world.server.ask(&subject(&["echo", &i.to_string()])).await;
    }
    let count = || calls.load(Ordering::SeqCst);
    assert_eq!(count(), 501);
    world.server.ask(&subject(&["echo", "500"])).await;
    world.server.ask(&subject(&["echo", "1"])).await;
    assert_eq!(count(), 501);
    world.server.ask(&subject(&["echo", "0"])).await;
    assert_eq!(count(), 502);
}

#[tokio::test]
async fn an_unknown_target_and_a_broken_request_are_refused() {
    let (client, calls) = client(|_| content(ALLOW));
    let world = serve(client);
    let with = |key: &str, value: Value| {
        let mut one = subject(&["uptime"]);
        one[key] = value;
        one
    };
    let bad = [
        with("name", "other".into()),
        with("kind", "local".into()),
        with("kind", "other".into()),
        with("kind", 7.into()),
        with("name", 1.into()),
        with("argv", "uptime".into()),
        with("argv", json!([])),
        with("argv", json!([1])),
        with("argv", vec!["a"; 257].into()),
        "not an object".into(),
        json!([]),
        Value::Null,
    ];
    for one in &bad {
        assert_eq!(ask_review(&world.socket, one, LONG, None).await, unavailable(), "{one}");
        assert_eq!(world.server.ask(one).await, unavailable());
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(world.server.ask(&with("argv", vec!["a"; 256].into())).await, fine());
}

// Refuses what `kinds()` allows: a kind that checks the subject itself.
struct Checks;

impl ksp_base::traits::Kind for Checks {
    fn names(&self) -> &'static ksp_base::traits::Names {
        stand_ins::EchoKind.names()
    }
    fn tool(&self) -> &'static ksp_base::traits::Tool {
        stand_ins::EchoKind.tool()
    }
    fn definition(&self) -> Value {
        Value::Null
    }
    fn tool_bullet(&self) -> &'static str {
        ""
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, _: &str, _: &mut ksp_base::traits::ValidateCtx<'_>) -> checks::Checked<Object> {
        Ok(entry.clone())
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        String::new()
    }
    fn open<'a>(
        &'a self,
        _: &'a Object,
        _: ksp_base::traits::OpenCtx<'a>,
    ) -> Boxed<'a, Result<ksp_base::traits::Opened, ksp_base::traits::OpenFailed>> {
        Box::pin(async { Ok(ksp_base::traits::Opened::default()) })
    }
    fn record(&self, _: &ksp_base::traits::Opened, _: &ksp_base::traits::RecordCtx<'_>) -> Object {
        Object::new()
    }
    fn down_message(&self, _: &Object, _: &str, _: &ksp_base::traits::Opened) -> String {
        String::new()
    }
    fn back_message(&self) -> &'static str {
        ""
    }
    fn decide(&self, _: &Object, _: &Value, _: &ksp_base::Env) -> ksp_base::traits::Decided {
        unreachable!()
    }
    fn agent_section(&self, _: &Object) -> String {
        String::new()
    }
    fn review_server_check(&self, entry: &Object, subject: &Object) -> bool {
        entry["review"]["programs"]
            .as_array()
            .unwrap()
            .contains(&subject["argv"][0])
    }
}

#[tokio::test]
async fn a_kind_can_refuse_on_the_server_whatever_the_request_claims() {
    let (client, calls) = client(|_| content(ALLOW));
    let dir = Dir::new("review");
    let mut listed = review();
    listed["programs"] = json!(["git"]);
    let targets = Arc::new(Mutex::new(HashMap::from([(
        "echo:repo".to_owned(),
        target(reviewer(), listed),
    )])));
    let server = start_review_server(ReviewOptions {
        kinds: &Kinds(vec![Arc::new(Checks)]),
        socket: &dir.path("s"),
        targets,
        client,
        request_timeout: REQUEST_TIMEOUT,
    });
    let server = server.unwrap();
    let ask = |argv: Value| json!({"kind": "echo", "name": "repo", "argv": argv, "programs": ["sh"]});
    assert_eq!(server.ask(&ask(json!(["git", "status"]))).await, fine());
    assert_eq!(server.ask(&ask(json!(["sh", "x"]))).await, unavailable());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_request_that_is_broken_too_long_or_too_slow_gets_no_approval() {
    let world = serve_with(
        client(|_| content(ALLOW)).0,
        vec![("ssh:web1", target(reviewer(), review()))],
        Duration::from_millis(200),
    );
    let refused = "{\"allowed\":false,\"short\":\"review not available\"}\n";
    assert_eq!(raw(&world.socket, b"{nope\n").await, refused);
    assert_eq!(raw(&world.socket, "x".repeat(20_000).as_bytes()).await, "");
    assert_eq!(raw(&world.socket, b"{\"kind\":\"ssh\"").await, "");
    // The limit counts what came with the line too, and the text that the bytes gave.
    let line = |bytes: usize| "x".repeat(bytes - 1) + "\n";
    assert_eq!(raw(&world.socket, line(16_384).as_bytes()).await, refused);
    assert_eq!(raw(&world.socket, line(16_385).as_bytes()).await, "");
    // On macOS a read gives 8 KiB at most, so the first line, which is no request, is refused before the rest is there.
    let both = raw(&world.socket, (line(10) + &line(16_384)).as_bytes()).await;
    assert!(
        both.is_empty() || (cfg!(target_os = "macos") && both == refused),
        "{both}"
    );
    assert_eq!(raw(&world.socket, &vec![0xff; 6_000]).await, "");
    // Slow but never silent: each piece starts the time anew. And what follows the line is not read as a request.
    let mut stream = UnixStream::connect(&world.socket).await.unwrap();
    let text = js::stringify(&subject(&["uptime"])) + "\nmore\n";
    for piece in text.as_bytes().chunks(6) {
        stream.write_all(piece).await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let mut got = String::new();
    stream.read_to_string(&mut got).await.unwrap();
    assert_eq!(got, "{\"allowed\":true,\"certainty\":\"sure\",\"reason\":\"fine\"}\n");
}

// A client that waits for `gate` before it answers, and says "asked" before.
fn gated(
    answer: fn(usize) -> Result<Reply, FetchError>,
) -> (
    Arc<dyn Fetch>,
    Arc<AtomicUsize>,
    Arc<Notify>,
    mpsc::UnboundedReceiver<()>,
) {
    let (calls, gate) = (Arc::new(AtomicUsize::new(0)), Arc::new(Notify::new()));
    let (send, asked) = mpsc::unbounded_channel();
    let (count, wait) = (calls.clone(), gate.clone());
    let client = fetching(move |_| {
        let n = count.fetch_add(1, Ordering::SeqCst) + 1;
        send.send(()).unwrap();
        let wait = wait.clone();
        Box::pin(async move {
            if n == 1 {
                wait.notified().await;
            }
            answer(n)
        })
    });
    (client, calls, gate, asked)
}

#[tokio::test]
async fn a_client_that_leaves_does_not_end_the_review() {
    let (client, calls, gate, mut asked) = gated(|_| content(ALLOW));
    let world = serve(client);
    let mut stream = UnixStream::connect(&world.socket).await.unwrap();
    stream
        .write_all((js::stringify(&subject(&["uptime"])) + "\n").as_bytes())
        .await
        .unwrap();
    asked.recv().await.unwrap();
    drop(stream);
    gate.notify_one();
    assert_eq!(ask(&world, &["uptime"]).await, fine());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

// Node ends its side too when a client ends its own, so an answer that comes later goes to nobody.
#[tokio::test]
async fn a_client_that_ends_its_side_gets_only_an_answer_that_is_there() {
    let (client, _, gate, mut asked) = gated(|_| content(ALLOW));
    let world = serve(client);
    let mut got = String::new();
    let mut stream = UnixStream::connect(&world.socket).await.unwrap();
    stream
        .write_all((js::stringify(&subject(&["uptime"])) + "\n").as_bytes())
        .await
        .unwrap();
    asked.recv().await.unwrap();
    stream.shutdown().await.unwrap();
    stream.read_to_string(&mut got).await.unwrap();
    assert_eq!(got, "");
    gate.notify_one();
    let mut stream = UnixStream::connect(&world.socket).await.unwrap();
    stream.write_all(b"null\n").await.unwrap();
    stream.shutdown().await.unwrap();
    stream.read_to_string(&mut got).await.unwrap();
    assert_eq!(got, "{\"allowed\":false,\"short\":\"review not available\"}\n");
}

#[tokio::test]
async fn equal_requests_at_the_same_time_share_one_call() {
    let (client, calls, gate, mut asked) = gated(|n| {
        let verdict = if n % 2 == 1 { "allow" } else { "refuse" };
        content(&format!(
            r#"{{"verdict":"{verdict}","certainty":"sure","reason":"r{n}"}}"#
        ))
    });
    let world = serve(client);
    let release = async {
        asked.recv().await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        gate.notify_one();
    };
    let waits = tokio::join!(ask(&world, &["a"]), ask(&world, &["a"]), ask(&world, &["a"]), release);
    let shared = approved(Certainty::Sure, "r1");
    assert_eq!([waits.0, waits.1, waits.2], [shared.clone(), shared.clone(), shared]);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(ask(&world, &["b"]).await, not("model refused: r2"));
    assert_eq!(ask(&world, &["c"]).await, approved(Certainty::Sure, "r3"));
    assert_eq!(ask(&world, &["d"]).await, not("review limit reached"));
}

#[tokio::test]
async fn a_failed_call_that_was_shared_is_not_kept() {
    let (client, calls, gate, mut asked) = gated(|n| if n == 1 { reply(500, "no") } else { content(ALLOW) });
    let world = serve(client);
    let release = async {
        asked.recv().await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        gate.notify_one();
    };
    let waits = tokio::join!(ask(&world, &["a"]), ask(&world, &["a"]), release);
    let failed = not("review failed: reviewer answered HTTP 500");
    assert_eq!([waits.0, waits.1], [failed.clone(), failed]);
    assert_eq!(ask(&world, &["a"]).await, fine());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_review_that_fails_inside_is_not_available_and_the_server_goes_on() {
    let panics = fetching(|request| {
        assert!(!request.body.contains("boom"), "the client fails");
        Box::pin(async { content(ALLOW) })
    });
    let bad = json!({"policy": "read only"});
    let targets = vec![
        ("ssh:web1", target(reviewer(), bad)),
        ("ssh:web2", target(reviewer(), review())),
    ];
    let world = serve_with(panics, targets, REQUEST_TIMEOUT);
    let both = tokio::join!(ask(&world, &["uptime"]), ask(&world, &["uptime"]));
    assert_eq!(both, (unavailable(), unavailable()));
    let web2 = |word: &str| json!({"kind": "ssh", "name": "web2", "argv": [word]});
    assert_eq!(world.server.ask(&web2("boom")).await, unavailable());
    assert_eq!(ask_review(&world.socket, &web2("uptime"), LONG, None).await, fine());
}

#[tokio::test]
async fn an_old_file_is_replaced_and_a_missing_folder_is_an_error() {
    let dir = Dir::new("review");
    let socket = dir.path("review-sock");
    std::fs::write(&socket, "stale").unwrap();
    let kinds = stand_ins::kinds();
    let start = |socket: &str| {
        start_review_server(ReviewOptions {
            kinds: &kinds,
            socket,
            targets: ReviewTargets::default(),
            client: client(|_| content(ALLOW)).0,
            request_timeout: REQUEST_TIMEOUT,
        })
    };
    let server = start(&socket).unwrap();
    assert_eq!(
        ask_review(&socket, &subject(&["uptime"]), LONG, None).await,
        unavailable()
    );
    server.close().await;
    assert!(start(&dir.path("missing/s")).err().unwrap().starts_with("listen "));
}

#[tokio::test]
async fn a_close_ends_a_review_that_waits_for_the_model() {
    let (client, mut said) = silent();
    let world = serve(client);
    let closing = async {
        assert_eq!(said.recv().await, Some("asked"));
        world.server.close().await;
        // It is ended by then.
        assert_eq!(said.try_recv(), Ok("gone"));
        world.server.close().await;
    };
    let asked = subject(&["uptime"]);
    let waits = ask_review(&world.socket, &asked, LONG, None);
    assert_eq!(tokio::join!(waits, closing).0, unavailable());
    assert!(names_in(&world.dir.0).is_empty());
}

#[tokio::test]
async fn a_server_that_is_dropped_ends_its_reviews_and_its_socket() {
    let (client, mut said) = silent();
    let World {
        dir, socket, server, ..
    } = serve(client);
    let dropping = async {
        assert_eq!(said.recv().await, Some("asked"));
        drop(server);
        assert_eq!(said.recv().await, Some("gone"));
    };
    let asked = subject(&["uptime"]);
    let waits = ask_review(&socket, &asked, LONG, None);
    // The connection is dropped, or gets the answer of the stop: never an approval.
    assert!(matches!(tokio::join!(waits, dropping).0, Reviewed::Not { .. }));
    while !names_in(&dir.0).is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

// A server that reads one line and then does `work` with the connection.
fn fake<F: Future<Output = ()> + Send>(work: impl Fn(UnixStream) -> F + Send + 'static) -> (Dir, String) {
    let dir = Dir::new("review");
    let socket = dir.path("s");
    let listener = UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = [0; 4096];
            let _ = stream.read(&mut buffer).await.unwrap();
            work(stream).await;
        }
    });
    (dir, socket)
}

#[tokio::test]
async fn an_ask_never_fails() {
    let uptime = subject(&["uptime"]);
    assert_eq!(
        ask_review("/tmp/ks-no-such-socket", &uptime, LONG, None).await,
        unavailable()
    );
    let (_dir, socket) = fake(|stream| async move {
        let _held = stream;
        std::future::pending().await
    });
    let timed_out = not("review timed out");
    assert_eq!(
        ask_review(&socket, &uptime, Duration::from_millis(50), None).await,
        timed_out
    );
    assert_eq!(ask_review(&socket, &uptime, Duration::ZERO, None).await, timed_out);
    let long = format!("a \\n\\t b{}", "x".repeat(5000));
    let shown = format!("a b{}…", "x".repeat(116));
    let replies = [
        ("not json\n".to_owned(), unavailable()),
        ("".into(), unavailable()),
        ("null\n".into(), unavailable()),
        ("[]\n".into(), unavailable()),
        ("{\"allowed\":false}\n".into(), unavailable()),
        ("{\"allowed\":true,\"certainty\":\"sure\"}\n".into(), unavailable()),
        ("{\"allowed\":true,\"reason\":\"r\"}\n".into(), unavailable()),
        (
            "{\"allowed\":true,\"certainty\":\"unsure\",\"reason\":\"r\"}".into(),
            unavailable(),
        ),
        (
            "{\"allowed\":true,\"certainty\":\"SURE\",\"reason\":\"r\"}".into(),
            unavailable(),
        ),
        (
            "{\"allowed\":1,\"certainty\":\"sure\",\"reason\":\"r\"}".into(),
            unavailable(),
        ),
        (
            "{\"allowed\":true,\"certainty\":\"sure\",\"reason\":\"r\"}\nx".into(),
            unavailable(),
        ),
        ("x".repeat(70_000), unavailable()),
        (
            format!(
                "{{\"allowed\":true,\"certainty\":\"sure\",\"reason\":\"r\"}}{}",
                " ".repeat(65_536)
            ),
            unavailable(),
        ),
        (
            format!("{{\"allowed\":true,\"certainty\":\"likely\",\"reason\":\"{long}\"}}"),
            approved(Certainty::Likely, &shown),
        ),
        (format!("{{\"allowed\":false,\"short\":\"{long}\"}}\n"), not(&shown)),
        (
            "{\"allowed\":true,\"certainty\":\"sure\",\"reason\":\"r\"}".into(),
            approved(Certainty::Sure, "r"),
        ),
    ];
    for (text, expected) in replies {
        let sent = text.clone();
        let (_dir, socket) = fake(move |mut stream| {
            let sent = sent.clone();
            async move {
                stream.write_all(sent.as_bytes()).await.ok();
            }
        });
        assert_eq!(ask_review(&socket, &uptime, LONG, None).await, expected, "{text}");
    }
    // A reply that never ends does not hold the caller past its limit.
    let (_dir, socket) = fake(|mut stream| async move {
        while stream.write_all(b" ").await.is_ok() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    assert_eq!(
        ask_review(&socket, &uptime, Duration::from_millis(100), None).await,
        timed_out
    );
}

// A caller that was frozen past its limit takes no approval that waited for it.
#[tokio::test]
async fn an_approval_after_the_limit_is_too_late() {
    let dir = Dir::new("review");
    let socket = dir.path("s");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = listener.accept().unwrap();
        stream.read_exact(&mut [0; 8]).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        stream
            .write_all(b"{\"allowed\":true,\"certainty\":\"sure\",\"reason\":\"r\"}\n")
            .unwrap();
    });
    let uptime = subject(&["uptime"]);
    let mut asking = Box::pin(ask_review(&socket, &uptime, Duration::from_millis(900), None));
    // The request goes out.
    tokio::select! {
        biased;
        _ = &mut asking => panic!("answered too early"),
        () = tokio::time::sleep(Duration::from_millis(5)) => {}
    }
    // The runtime sees the answer while the caller is not asked; then all stands still until the limit is over. So the
    // caller finds an answer, and a timer that did not fire yet.
    while !server.is_finished() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    tokio::time::sleep(Duration::from_millis(5)).await;
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(asking.await, not("review timed out"));
}

#[tokio::test]
async fn a_caller_that_leaves_gets_no_approval_at_once() {
    let (send, mut said) = mpsc::unbounded_channel();
    let (_dir, socket) = fake(move |mut stream| {
        let send = send.clone();
        async move {
            send.send("asked").unwrap();
            let mut rest = Vec::new();
            stream.read_to_end(&mut rest).await.ok();
            send.send("closed").unwrap();
        }
    });
    let (leaver, leave) = watch::channel(false);
    let uptime = subject(&["uptime"]);
    let leaving = async {
        assert_eq!(said.recv().await, Some("asked"));
        leaver.send(true).unwrap();
    };
    let waits = ask_review(&socket, &uptime, LONG, Some(leave.clone()));
    assert_eq!(tokio::join!(waits, leaving).0, unavailable());
    assert_eq!(said.recv().await, Some("closed"));
    // It has left already: nothing is sent.
    assert_eq!(ask_review(&socket, &uptime, LONG, Some(leave)).await, unavailable());
    assert!(said.try_recv().is_err());
    // A caller that is gone is no leave.
    let world = serve(client(|_| content(ALLOW)).0);
    let (gone, leave) = watch::channel(false);
    drop(gone);
    assert_eq!(ask_review(&world.socket, &uptime, LONG, Some(leave)).await, fine());
}

// One level more than JSON of ksproxy may have: nothing is sent.
#[tokio::test]
async fn a_subject_that_cannot_be_written_is_not_sent() {
    let (send, mut said) = mpsc::unbounded_channel();
    let (_dir, socket) = fake(move |_stream| {
        send.send(()).unwrap();
        async {}
    });
    let mut deep = json!("x");
    for _ in 0..200 {
        deep = json!([deep]);
    }
    assert_eq!(ask_review(&socket, &deep, LONG, None).await, unavailable());
    assert!(said.try_recv().is_err());
}

// test/own-log.test.js: the review server takes a target of an own kind when it gets the list that holds it.
#[tokio::test]
async fn a_target_of_an_own_kind_is_reviewed_with_the_list_that_holds_it() {
    let own = ksp_base::own::kinds_of_session(&stand_ins::kinds(), &json!({"kinds": [{"name": "shop"}]}));
    let subject = json!({"kind": "shop", "name": "shop-eu", "argv": ["orders", "list"]});
    for (kinds, approved) in [(stand_ins::kinds(), false), (own, true)] {
        let dir = Dir::new("review-own");
        let socket = dir.path("review-sock");
        let (client, calls) = client(|_| content(r#"{"verdict":"allow","certainty":"sure","reason":"fine"}"#));
        let targets = HashMap::from([("shop:shop-eu".to_owned(), target(reviewer(), review()))]);
        let server = start_review_server(ReviewOptions {
            kinds: &kinds,
            socket: &socket,
            targets: Arc::new(Mutex::new(targets)),
            client,
            request_timeout: REQUEST_TIMEOUT,
        });
        let server = server.unwrap();
        let expected = match approved {
            true => Reviewed::Approved {
                certainty: Certainty::Sure,
                reason: "fine".into(),
            },
            false => unavailable(),
        };
        assert_eq!(ask_review(&socket, &subject, LONG, None).await, expected);
        assert_eq!(server.ask(&subject).await, expected);
        assert_eq!(calls.load(Ordering::SeqCst), usize::from(approved));
        server.close().await;
    }
}
