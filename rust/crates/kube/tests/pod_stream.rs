//! The stream to a port of a pod (test/pod-stream.test.js), against the stand-in of tests/common/api.rs, with an echo
//! service as the far end of a forwarded port.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

#[path = "common/api.rs"]
mod api;

use api::{Objects, channel, client_frames, server_frame};
use ksp_base::js;
use ksp_base::traits::{RouteStream, StreamEnd};
use ksp_kube::forward::Place;
use ksp_kube::pod_stream::{
    self, FrameReader, MAX_MESSAGE, PROTOCOL, PodStream, Wire, client_frame, error_reason, find_pod, reasons,
};
use serde_json::{Value, json};
use std::future::Future;
use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::net::{TcpListener, UnixListener};
use tokio::task::JoinSet;

const NS: &str = "/api/v1/namespaces/billing";
const LIMIT: Duration = Duration::from_secs(10);

fn dir(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("ksp-pod-{}-{name}", tmp_names::tag()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.to_string_lossy().into_owned()
}

async fn within<T>(what: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), what)
        .await
        .expect("in time")
}

async fn until(check: impl Fn() -> bool) {
    within(async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
}

/// A service that sends back what it gets, or says `bye` and ends.
async fn far_end(set: &mut JoinSet<()>, bye: bool) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    set.spawn(async move {
        let mut each = JoinSet::new();
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            each.spawn(async move {
                if bye {
                    let _ = socket.write_all(b"bye").await;
                } else {
                    let (mut read, mut write) = socket.split();
                    let _ = tokio::io::copy(&mut read, &mut write).await;
                }
            });
        }
    });
    port
}

fn pod(name: &str, extra: Value) -> Value {
    let mut pod = json!({
        "metadata": { "name": name },
        "spec": { "containers": [{ "name": "db", "ports": [{ "name": "pg", "containerPort": 5432 }] }] },
        "status": { "phase": "Running", "conditions": [{ "type": "Ready", "status": "True" }] },
    });
    for (key, value) in extra.as_object().unwrap() {
        pod[key] = value.clone();
    }
    pod
}

fn service() -> Value {
    json!({ "spec": { "selector": { "app": "pg", "tier": "db" }, "ports": [{ "name": "db", "port": 5432, "targetPort": "pg" }] } })
}

fn services() -> String {
    format!("{NS}/services/postgres")
}

fn list() -> String {
    format!("{NS}/pods?labelSelector=app%3Dpg%2Ctier%3Ddb")
}

fn named(name: &str) -> String {
    format!("{NS}/pods/{name}")
}

fn objects(port: u16) -> Objects {
    let mut objects = Objects::default()
        .with(&services(), 200, service())
        .with(
            &list(),
            200,
            json!({ "items": [pod("postgres-b", json!({})), pod("postgres-a", json!({}))] }),
        )
        .with(&named("postgres-0"), 200, pod("postgres-0", json!({})));
    objects.ports = [(5432, port), (7000, port)].into();
    objects
}

fn place() -> Place {
    Place {
        namespace: "billing".into(),
        service: "postgres".into(),
        pod: None,
        port: 5432,
    }
}

fn of_pod(name: &str, port: i64) -> Place {
    Place {
        pod: Some(name.into()),
        port,
        ..place()
    }
}

/// A stand-in with an echo behind it.
struct Stage {
    api: api::Api,
    socket: String,
    _far: JoinSet<()>,
}

async fn stage(name: &str, mode: &str) -> Stage {
    let mut far = JoinSet::new();
    let port = far_end(&mut far, false).await;
    let socket = format!("{}/s", dir(name));
    let api = api::serve(&socket, objects(port), mode);
    Stage { api, socket, _far: far }
}

async fn round_trip(stream: &mut PodStream, data: &[u8]) -> Vec<u8> {
    let (mut read, mut write) = tokio::io::split(stream);
    let mut got = vec![0; data.len()];
    within(async {
        let (written, answered) = tokio::join!(write.write_all(data), read.read_exact(&mut got));
        written.unwrap();
        answered.unwrap();
    })
    .await;
    got
}

async fn exited(handle: &pod_stream::PodHandle) -> Option<String> {
    within(handle.exited()).await
}

/// The reason a read ends with, or None for a whole end.
async fn read_out(stream: &mut PodStream) -> (Vec<u8>, Option<String>) {
    let mut got = Vec::new();
    let end = within(stream.read_to_end(&mut got)).await;
    (got, end.err().map(|error| error.to_string()))
}

async fn found(socket: &str, place: &Place) -> Result<(String, i64), &'static str> {
    within(find_pod(socket, place, LIMIT, None)).await
}

#[tokio::test]
async fn the_first_ready_pod_of_the_selector_by_name_and_the_port_of_the_name() {
    let stage = stage("first", "forward").await;
    let mut all = objects(1);
    all = all.with(
        &list(),
        200,
        json!({ "items": [
            pod("postgres-c", json!({})), pod("postgres-b", json!({})),
            pod("postgres-a", json!({ "status": { "phase": "Pending" } })),
            pod("postgres-0", json!({ "metadata": { "name": "postgres-0", "deletionTimestamp": "x" } })),
            pod("postgres-d", json!({ "status": { "phase": "Running" } })),
            pod("postgres-1", json!({ "status": { "phase": "Running", "conditions": [{ "type": "Ready", "status": "False" }] } })),
            { "metadata": {} }, null,
        ] }),
    );
    let socket = format!("{}2", stage.socket);
    let api = api::serve(&socket, all, "forward");
    assert_eq!(found(&socket, &place()).await, Ok(("postgres-b".to_owned(), 5432)));
    assert_eq!(
        api.state().requests,
        [
            format!("GET {} localhost", services()),
            format!("GET {} localhost", list())
        ]
    );
}

/// Names are put in order by their UTF-16 units, as `<` of JavaScript does.
#[tokio::test]
async fn the_first_by_name_is_the_first_by_utf16_units() {
    let socket = format!("{}/s", dir("units"));
    let items = json!({ "items": [pod("\u{ff5a}", json!({})), pod("\u{1f600}", json!({}))] });
    let _api = api::serve(&socket, objects(1).with(&list(), 200, items), "forward");
    assert_eq!(found(&socket, &place()).await, Ok(("\u{1f600}".to_owned(), 5432)));
}

#[tokio::test]
async fn a_number_as_target_none_a_named_pod_and_every_fixed_refusal() {
    type Want = Result<(&'static str, i64), &'static str>;
    type Case = (Vec<(String, u16, Value)>, Want);
    let spec = |spec: Value| vec![(services(), 200, json!({ "spec": spec }))];
    let selector = json!({ "app": "pg", "tier": "db" });
    let ports = |ports: Value| spec(json!({ "selector": selector, "ports": ports }));
    let pods = |status: u16, body: Value| vec![(list(), status, body)];
    let answer = |status: u16, body: &str| vec![(services(), status, json!(body))];
    let mut cases: Vec<Case> = vec![
        (
            ports(json!([{ "port": 5432, "targetPort": 6432 }])),
            Ok(("postgres-a", 6432)),
        ),
        (ports(json!([{ "port": 5432 }])), Ok(("postgres-a", 5432))),
        (
            ports(json!([{ "port": 5432, "targetPort": null }])),
            Ok(("postgres-a", 5432)),
        ),
        (
            spec(json!({ "type": "ExternalName", "externalName": "db.example.com" })),
            Err(reasons::EXTERNAL_NAME),
        ),
        (spec(json!({ "ports": [{ "port": 5432 }] })), Err(reasons::NO_SELECTOR)),
        (
            spec(json!({ "selector": {}, "ports": [{ "port": 5432 }] })),
            Err(reasons::NO_SELECTOR),
        ),
        (
            spec(json!({ "selector": ["a"], "ports": [{ "port": 5432 }] })),
            Err(reasons::NO_SELECTOR),
        ),
        (vec![(services(), 200, json!({}))], Err(reasons::NO_SELECTOR)),
        (vec![(services(), 200, json!(null))], Err(reasons::NO_SELECTOR)),
        (ports(json!([{ "port": 5433 }, null])), Err(reasons::NO_PORT)),
        (ports(json!([{ "port": "5432" }])), Err(reasons::NO_PORT)),
        (spec(json!({ "selector": selector })), Err(reasons::NO_PORT)),
        (pods(200, json!({ "items": [] })), Err(reasons::NO_POD)),
        (pods(200, json!({})), Err(reasons::NO_POD)),
        (pods(200, json!(null)), Err(reasons::NO_POD)),
    ];
    for target in [
        json!("nope"),
        json!(0),
        json!(65536),
        json!(1.5),
        json!(true),
        json!({}),
        json!("5432"),
    ] {
        cases.push((
            ports(json!([{ "port": 5432, "targetPort": target }])),
            Err(reasons::NO_NAMED_PORT),
        ));
    }
    for containers in [
        json!({}),
        json!({ "containers": [null, { "name": "x" }, { "ports": [null, { "name": "pg" }] }] }),
    ] {
        let mut objects = pods(200, json!({ "items": [pod("p", json!({ "spec": containers }))] }));
        objects.extend(ports(json!([{ "port": 5432, "targetPort": "pg" }])));
        cases.push((objects, Err(reasons::NO_NAMED_PORT)));
    }
    for (status, body, want) in [
        (
            403,
            "User \"system:serviceaccount:billing:none\" cannot get",
            reasons::FORBIDDEN,
        ),
        (401, "{}", reasons::LOGIN),
        (
            500,
            "getting credentials: exec plugin cannot support interactive mode",
            reasons::LOGIN,
        ),
        (502, "{}", reasons::ANSWER),
        (200, "not json", reasons::ANSWER),
    ] {
        cases.push((answer(status, body), Err(want)));
    }
    let dir = dir("refusals");
    for (i, (extra, want)) in cases.into_iter().enumerate() {
        let mut all = objects(1).with(&list(), 200, json!({ "items": [pod("postgres-a", json!({}))] }));
        for (path, status, body) in &extra {
            all = all.with(path, *status, body.clone());
        }
        let socket = format!("{dir}/{i}");
        let _api = api::serve(&socket, all, "forward");
        let want = want.map(|(pod, port)| (pod.to_owned(), port));
        assert_eq!(found(&socket, &place()).await, want, "{extra:?}");
    }
    let socket = format!("{dir}/pods");
    let _api = api::serve(&socket, objects(1), "forward");
    let gone = Place {
        service: "gone".into(),
        ..place()
    };
    assert_eq!(found(&socket, &gone).await, Err(reasons::NOT_FOUND));
    assert_eq!(
        found(&socket, &of_pod("postgres-0", 7000)).await,
        Ok(("postgres-0".to_owned(), 7000))
    );
    for (i, body) in [
        pod("postgres-0", json!({ "status": { "phase": "Pending" } })),
        pod("postgres-0", json!({ "status": null })),
        json!(null),
    ]
    .into_iter()
    .enumerate()
    {
        let socket = format!("{dir}/phase{i}");
        let _api = api::serve(&socket, objects(1).with(&named("postgres-0"), 200, body), "forward");
        assert_eq!(
            found(&socket, &of_pod("postgres-0", 5432)).await,
            Err(reasons::POD_NOT_RUNNING)
        );
    }
}

#[tokio::test]
async fn names_are_escaped_in_the_paths_and_the_selector_is_written_as_node_writes_it() {
    let dir = dir("escaped");
    let socket = format!("{dir}/s");
    let odd = json!({ "spec": { "selector": { "b": 1, "a b": null, "2": "x/y", "1": [true, "z"] }, "ports": [{ "port": 5432 }] } });
    let api = api::serve(
        &socket,
        Objects::default().with("/api/v1/namespaces/a%2Fb/services/c%3Fd", 200, odd),
        "forward",
    );
    let place = Place {
        namespace: "a/b".into(),
        service: "c?d".into(),
        ..place()
    };
    assert_eq!(found(&socket, &place).await, Err(reasons::NOT_FOUND));
    assert_eq!(
        api.state().requests[1],
        "GET /api/v1/namespaces/a%2Fb/pods?labelSelector=1%3Dtrue%2Cz%2C2%3Dx%2Fy%2Cb%3D1%2Ca%20b%3Dnull localhost"
    );
}

#[tokio::test]
async fn api_get_a_proxy_that_is_gone_a_slow_one_and_an_answer_too_large() {
    let gone = pod_stream::api_get("/nonexistent/ks/socket", "/api", LIMIT, None).await;
    assert_eq!(gone, Err(reasons::PROXY_GONE));
    let dir = dir("get");
    let socket = format!("{dir}/s");
    let big = json!("x".repeat(MAX_MESSAGE + 10));
    let mut all = Objects::default();
    all.objects.insert("/big".into(), (200, ksp_base::js::stringify(&big)));
    let _api = api::serve(&socket, all, "forward");
    let large = within(pod_stream::api_get(&socket, "/big", LIMIT, None)).await;
    assert_eq!(large, Err(reasons::ANSWER));
}

/// A server on a socket file that answers each request with `head`, then does `after`.
async fn raw_server(set: &mut JoinSet<()>, socket: &str, head: &'static str, trickle: bool) {
    let listener = UnixListener::bind(socket).unwrap();
    set.spawn(async move {
        let mut each = JoinSet::new();
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            each.spawn(async move {
                let mut some = [0; 1024];
                let _ = socket.read(&mut some).await;
                let _ = socket.write_all(head.as_bytes()).await;
                if trickle {
                    loop {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                        if socket.write_all(b" ").await.is_err() {
                            break;
                        }
                    }
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            });
        }
    });
}

#[tokio::test]
async fn api_get_a_body_cut_off_one_that_trickles_no_answer_and_a_stop() {
    let dir = dir("cut");
    let mut set = JoinSet::new();
    let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 100\r\n\r\n";
    let (cut, trickle, silent) = (format!("{dir}/cut"), format!("{dir}/trickle"), format!("{dir}/silent"));
    raw_server(
        &mut set,
        &cut,
        "HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\n{\"a\":",
        false,
    )
    .await;
    raw_server(&mut set, &trickle, head, true).await;
    let _listening = UnixListener::bind(&silent).unwrap();
    let ask = |socket: String, limit: u64, stop| async move {
        within(pod_stream::api_get(&socket, "/api", Duration::from_millis(limit), stop)).await
    };
    assert_eq!(ask(cut, 5000, None).await, Err(reasons::PROXY_GONE));
    let from = Instant::now();
    assert_eq!(ask(trickle.clone(), 200, None).await, Err(reasons::SLOW));
    assert!(from.elapsed() < Duration::from_secs(5));
    assert_eq!(ask(silent, 50, None).await, Err(reasons::SLOW));
    let (send, stop) = tokio::sync::watch::channel(false);
    let asked = tokio::spawn(ask(trickle, 5000, Some(stop)));
    send.send_replace(true);
    assert_eq!(asked.await.unwrap(), Err(reasons::PROXY_GONE));
}

#[tokio::test]
async fn bytes_both_ways_and_what_was_written_before_it_was_up() {
    for mode in ["forward", "late", "split", "ping", "tokens"] {
        let stage = stage(&format!("ways-{mode}"), mode).await;
        let mut stream = PodStream::open(&stage.socket, &place());
        let handle = stream.handle();
        assert_eq!(round_trip(&mut stream, b"before-up").await, b"before-up", "{mode}");
        assert!(within(handle.connected()).await);
        within(stream.flush()).await.unwrap();
        if mode == "forward" {
            assert_eq!(round_trip(&mut stream, b"x").await, b"x");
            let mut big = vec![7; 1024 * 1024];
            big[0] = 1;
            assert!(round_trip(&mut stream, &big).await == big);
        }
        if mode == "ping" {
            until(|| stage.api.state().pongs.len() == 1).await;
        }
        let pongs: &[&str] = if mode == "ping" { &["hi"] } else { &[] };
        assert_eq!(stage.api.state().pongs, pongs);
        assert_eq!(
            *stage.api.state().requests.last().unwrap(),
            format!("UPGRADE {NS}/pods/postgres-a/portforward?ports=5432 {PROTOCOL}")
        );
        drop(stream);
        assert_eq!(exited(&handle).await, None);
        within(handle.closed()).await;
        until(|| stage.api.state().closed[0]).await;
        assert_eq!(stage.api.state().closes, [vec![0x03, 0xe8]]);
        assert!(!stage.api.state().unmasked, "every frame of the client is masked");
    }
}

#[tokio::test]
async fn the_end_of_what_is_written_does_not_close_the_stream() {
    let stage = stage("half", "forward").await;
    let mut stream = PodStream::open(&stage.socket, &place());
    let handle = stream.handle();
    within(stream.write_all(b"last words")).await.unwrap();
    within(stream.shutdown()).await.unwrap();
    let mut got = [0; 10];
    within(stream.read_exact(&mut got)).await.unwrap();
    assert_eq!(&got, b"last words");
    assert!(!stage.api.state().closed[0], "no close was sent for the end");
    handle.destroy();
    assert_eq!(exited(&handle).await, None);
}

#[tokio::test]
async fn the_far_end_closes_the_stream_ends_without_an_error_and_writes_are_dropped() {
    let mut far = JoinSet::new();
    let port = far_end(&mut far, true).await;
    let socket = format!("{}/s", dir("bye"));
    let _api = api::serve(&socket, objects(port), "forward");
    let mut stream = PodStream::open(&socket, &place());
    let handle = stream.handle();
    let (got, error) = read_out(&mut stream).await;
    assert_eq!((got.as_slice(), error), (&b"bye"[..], None));
    assert_eq!(exited(&handle).await, None);
    for _ in 0..8 {
        within(stream.write_all(&vec![1; 100_000])).await.unwrap();
    }
    let mut closed = std::pin::pin!(handle.closed());
    let early = tokio::time::timeout(Duration::from_millis(50), &mut closed).await;
    assert!(early.is_err(), "still in the hands of its user");
    drop(stream);
    within(closed).await;
}

#[tokio::test]
async fn closed_comes_once_the_connection_is_gone_and_the_stream_was_dropped() {
    // Both sides ended counts as done with it too, as for a stream over ssh.
    let mut far = JoinSet::new();
    let port = far_end(&mut far, true).await;
    let socket = format!("{}/s", dir("closed"));
    let _api = api::serve(&socket, objects(port), "forward");
    let mut stream = PodStream::open(&socket, &place());
    let handle = stream.handle();
    let (_, error) = read_out(&mut stream).await;
    assert_eq!(error, None);
    within(stream.shutdown()).await.unwrap();
    within(handle.closed()).await;
    let whole = tokio::time::timeout(Duration::from_millis(50), handle.broken()).await;
    assert!(whole.is_err(), "a whole end breaks nothing");
    // Dropped while it is up: closed only when the connection is gone, and it does come.
    let stage = stage("closed-drop", "forward").await;
    stage.api.state().deaf = true;
    let mut stream = PodStream::open(&stage.socket, &place());
    let handle = stream.handle();
    round_trip(&mut stream, b"a").await;
    drop(stream);
    let from = Instant::now();
    within(handle.closed()).await;
    assert!(from.elapsed() >= Duration::from_millis(900));
    assert_eq!(exited(&handle).await, None);
    within(handle.broken()).await;
}

#[tokio::test]
async fn failures_a_fixed_reason_never_the_text_of_the_cluster() {
    for (mode, reason) in [
        ("refused", reasons::REFUSED),
        ("deny", reasons::FORBIDDEN),
        ("protocol", reasons::UPGRADE),
        ("garbage", reasons::PROTOCOL),
        ("plain", reasons::UPGRADE),
        ("channel3", reasons::PROTOCOL),
        ("bare", reasons::REFUSED),
        ("badaccept", reasons::UPGRADE),
        // As Node, which takes these for a plain answer 101.
        ("no-connection", reasons::ANSWER),
        ("no-upgrade", reasons::ANSWER),
    ] {
        let stage = stage(&format!("fail-{mode}"), mode).await;
        let mut stream = PodStream::open(&stage.socket, &place());
        let handle = stream.handle();
        assert_eq!(exited(&handle).await.as_deref(), Some(reason), "{mode}");
        let (_, error) = read_out(&mut stream).await;
        assert_eq!(error.as_deref(), Some(reason), "{mode}");
        let written = within(stream.write_all(b"x")).await;
        assert_eq!(written.unwrap_err().to_string(), reason);
        within(handle.closed()).await;
        within(handle.broken()).await;
    }
    let mut gone = PodStream::open("/nonexistent/ks/socket", &place());
    assert_eq!(read_out(&mut gone).await.1.as_deref(), Some(reasons::PROXY_GONE));
    let stage = stage("fail-missing", "deny").await;
    let stream = PodStream::open(&stage.socket, &of_pod("postgres-0", 5432));
    assert_eq!(exited(&stream.handle()).await.as_deref(), Some(reasons::FORBIDDEN));
}

/// A read that waits is woken by the failure, and does not take it for an end.
#[tokio::test]
async fn a_read_that_waits_gets_the_failure() {
    let stage = stage("waits", "refused").await;
    let mut stream = PodStream::open(&stage.socket, &place());
    let mut some = [0; 8];
    let read = within(stream.read(&mut some)).await;
    assert_eq!(read.unwrap_err().to_string(), reasons::REFUSED);
}

/// The server end of a stream whose socket the test drives itself.
fn over_wire(capacity: usize) -> (PodStream, DuplexStream) {
    let (near, far) = tokio::io::duplex(capacity);
    let stream = PodStream::over(LIMIT, async move { Ok(Box::new(near) as Wire) });
    (stream, far)
}

// A connect that panics is a stream that failed, never one that ended well. Node gives a failure without a fixed
// reason as "the proxy does not answer" (reasonOf).
#[tokio::test]
async fn a_connect_that_panics_ends_the_stream_with_a_reason() {
    let mut stream = PodStream::over(LIMIT, async { panic!("a connect that panics") });
    let handle = stream.handle();
    assert_eq!(exited(&handle).await.as_deref(), Some(reasons::PROXY_GONE));
    assert!(!handle.connected().await);
    let mut read = [0u8; 1];
    let error = tokio::io::AsyncReadExt::read(&mut stream, &mut read)
        .await
        .expect_err("a failure");
    assert_eq!(error.to_string(), reasons::PROXY_GONE);
}

#[tokio::test]
async fn a_connect_that_fails_and_one_that_never_comes() {
    let failed = PodStream::over(LIMIT, async { Err(reasons::NOT_FOUND) });
    assert_eq!(exited(&failed.handle()).await.as_deref(), Some(reasons::NOT_FOUND));
    let stage = stage("silent", "silent").await;
    let socket = stage.socket.clone();
    let slow = PodStream::over(Duration::from_millis(100), async move {
        let found = find_pod(&socket, &place(), LIMIT, None).await;
        found?;
        std::future::pending().await
    });
    assert_eq!(exited(&slow.handle()).await.as_deref(), Some(reasons::SLOW));
}

/// Counts that it was given up.
struct Given(Arc<AtomicUsize>);

impl Drop for Given {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn destroyed_before_it_is_up_the_connect_is_given_up_and_a_write_waiting_is_let_go() {
    for by_drop in [false, true] {
        let given = Arc::new(AtomicUsize::new(0));
        let guard = Given(given.clone());
        let mut stream = PodStream::over(LIMIT, async move {
            let _guard = guard;
            std::future::pending().await
        });
        let handle = stream.handle();
        if by_drop {
            drop(stream);
        } else {
            let data = vec![1; 1024 * 1024];
            let (written, ()) = within(async {
                tokio::join!(stream.write_all(&data), async {
                    tokio::task::yield_now().await;
                    handle.destroy();
                })
            })
            .await;
            assert!(written.is_err());
            assert!(read_out(&mut stream).await.1.is_some());
        }
        assert_eq!(exited(&handle).await, None);
        until(|| given.load(Ordering::SeqCst) == 1).await;
        within(handle.broken()).await;
    }
}

#[tokio::test]
async fn a_reader_that_waits_pauses_the_socket_and_nothing_is_lost() {
    let stage = stage("pressure", "forward").await;
    let stream = PodStream::open(&stage.socket, &place());
    let (mut read, mut write) = tokio::io::split(stream);
    let mut big = vec![3; 4 * 1024 * 1024];
    *big.last_mut().unwrap() = 4;
    let data = big.clone();
    let writing = tokio::spawn(async move {
        write.write_all(&data).await.unwrap();
        write
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut got = vec![0; big.len()];
    within(read.read_exact(&mut got)).await.unwrap();
    assert!(got == big);
    within(writing).await.unwrap();
}

#[tokio::test]
async fn a_far_end_that_stops_reading_a_write_waits_and_is_let_go_when_the_socket_goes() {
    let stage = stage("stall", "stall").await;
    let mut stream = PodStream::open(&stage.socket, &place());
    let handle = stream.handle();
    // Far more than the buffers on the way hold: it can end only because the socket goes.
    let data = vec![0; 16 * 1024 * 1024];
    within(stream.write_all(&data)).await.unwrap();
    assert_eq!(exited(&handle).await, None);
}

#[tokio::test]
async fn a_close_of_the_server_is_answered_and_a_socket_it_never_ends_is_dropped() {
    let stage = stage("closer", "closer").await;
    stage.api.state().deaf = true;
    let mut stream = PodStream::open(&stage.socket, &place());
    let handle = stream.handle();
    let from = Instant::now();
    assert_eq!(read_out(&mut stream).await, (Vec::new(), None));
    assert_eq!(exited(&handle).await, None);
    assert!(from.elapsed() >= Duration::from_millis(900));
    until(|| stage.api.state().closed[0]).await;
}

fn messages(reader: &mut FrameReader, chunk: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let got = reader.push(chunk).expect("a whole protocol");
    got.into_iter().map(|m| (m.op, m.payload)).collect()
}

fn long_head(first: u8, len: u64) -> Vec<u8> {
    [&[first, 127][..], &len.to_be_bytes()].concat()
}

#[test]
fn frames_in_pieces_long_lengths_and_a_message_in_pieces() {
    let mut reader = FrameReader::default();
    let one = channel(0, b"hello");
    assert!(messages(&mut reader, &one[..1]).is_empty());
    assert!(messages(&mut reader, &one[1..3]).is_empty());
    assert_eq!(messages(&mut reader, &one[3..]), [(2, b"\0hello".to_vec())]);
    for (size, cut) in [(300, 3), (70000, 9)] {
        let frame = channel(0, &vec![1; size]);
        assert!(messages(&mut reader, &frame[..cut]).is_empty());
        assert!(reader.partial());
        assert_eq!(messages(&mut reader, &frame[cut..])[0].1.len(), size + 1);
        assert!(!reader.partial());
    }
    let parts = [0x02, 2, 0, 65, 0x89, 0, 0x80, 1, 66];
    assert_eq!(messages(&mut reader, &parts), [(9, Vec::new()), (2, vec![0, 65, 66])]);
    // A head and a body that come a byte at a time.
    let frame = [&[0x82, 126, 0, 200][..], &[5; 200]].concat();
    let got: Vec<_> = frame.iter().flat_map(|byte| messages(&mut reader, &[*byte])).collect();
    assert_eq!(got, [(2, vec![5; 200])]);
    // Many small pieces, empty ones too.
    assert!(messages(&mut reader, &[0x02, 1, 0]).is_empty());
    for i in 0..20000 {
        let piece: &[u8] = if i % 2 == 0 { &[0, 0] } else { &[0, 1, 7] };
        assert!(messages(&mut reader, piece).is_empty());
        assert!(reader.partial());
    }
    let whole = [&[0][..], &[7; 10001]].concat();
    assert_eq!(messages(&mut reader, &[0x80, 1, 7]), [(2, whole)]);
    assert!(!reader.partial());
}

#[test]
fn every_broken_frame() {
    let broken: [&[u8]; 9] = [
        &[0x82, 0x81, 1, 2, 3, 4, 5],
        &[0x80, 1, 0],
        &[0x09, 0],
        &[0xc2, 0],
        &[0x83, 0],
        &[0x8b, 0],
        &[0x89, 126, 0, 126],
        &[0x02, 1, 7, 0x82, 0],
        &[0x88, 126],
    ];
    for frame in broken {
        let got = FrameReader::default().push(frame).err();
        assert_eq!(got, Some(reasons::PROTOCOL), "{frame:?}");
    }
    let over = long_head(0x82, MAX_MESSAGE as u64 + 1);
    assert!(FrameReader::default().push(&over).is_err());
    assert!(FrameReader::default().push(&long_head(0x82, u64::MAX)).is_err());
}

#[test]
fn a_message_in_pieces_over_the_limit_is_refused_once_the_head_is_read() {
    let first = |len: usize| {
        let mut reader = FrameReader::default();
        let chunk = [long_head(0x02, len as u64), vec![0; len]].concat();
        assert!(messages(&mut reader, &chunk).is_empty());
        reader
    };
    assert!(first(MAX_MESSAGE).push(&[0x80, 1]).is_err());
    // Its head says 11 bytes, and only the 2 bytes of it are here.
    assert!(first(MAX_MESSAGE - 10).push(&[0x80, 11]).is_err());
    let mut fits = first(MAX_MESSAGE - 10);
    assert!(messages(&mut fits, &[0x80, 10]).is_empty());
    assert_eq!(messages(&mut fits, &[0; 10])[0].1.len(), MAX_MESSAGE);
}

#[test]
fn a_client_frame_is_masked_with_each_form_of_the_length() {
    for size in [0, 125, 126, 65535, 65536] {
        let frame = client_frame(2, &vec![9; size], [1, 2, 3, 4]);
        let (frames, rest) = client_frames(&frame);
        assert!(rest.is_empty());
        assert!(frames[0].masked);
        assert_eq!(frames[0].payload, vec![9; size]);
    }
}

#[test]
fn the_text_of_the_error_channel_gives_one_of_two_fixed_texts() {
    assert_eq!(
        error_reason("dial tcp4 127.0.0.1:5999: connect: Connection refused"),
        reasons::REFUSED
    );
    assert_eq!(
        error_reason("failed to execute portforward in network namespace"),
        reasons::UNREACHABLE
    );
}

fn ping(text: &str) -> Vec<u8> {
    server_frame(9, text.as_bytes())
}

/// The pongs among the frames that the client sent, as much as `wire` gives until `last` is there. Each frame is
/// read once: the wire of the test gives a few bytes at a time, and the frames of the data are long.
async fn pongs_until(wire: &mut DuplexStream, read: &mut Vec<u8>, pongs: &mut Vec<String>, last: &str) {
    within(async {
        while pongs.last().is_none_or(|got| got != last) {
            let mut some = [0; 4096];
            let n = wire.read(&mut some).await.unwrap();
            assert!(n > 0);
            read.extend_from_slice(&some[..n]);
            let (frames, rest) = client_frames(read);
            *read = rest;
            let new = frames.iter().filter(|frame| frame.op == 10);
            pongs.extend(new.map(|frame| String::from_utf8_lossy(&frame.payload).into_owned()));
        }
    })
    .await
}

#[tokio::test]
async fn pings_only_the_latest_one_is_answered_while_more_than_the_cap_waits() {
    let (mut stream, mut wire) = over_wire(4);
    let (mut read, mut pongs) = (Vec::new(), Vec::new());
    wire.write_all(&ping("a")).await.unwrap();
    pongs_until(&mut wire, &mut read, &mut pongs, "a").await;
    assert_eq!(pongs, ["a"]);
    // More than the cap waits to be sent: the wire takes 4 bytes and is not read.
    let writing = tokio::spawn(async move {
        stream.write_all(&vec![0; 128 * 1024]).await.unwrap();
        stream
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    for text in ["c", "d", "e"] {
        wire.write_all(&ping(text)).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    pongs_until(&mut wire, &mut read, &mut pongs, "e").await;
    assert_eq!(pongs, ["a", "e"]);
    wire.write_all(&ping("f")).await.unwrap();
    pongs_until(&mut wire, &mut read, &mut pongs, "f").await;
    assert_eq!(pongs, ["a", "e", "f"], "each ping once");
    drop(within(writing).await.unwrap());
}

#[tokio::test]
async fn a_socket_that_closes_in_the_middle_of_a_frame_or_a_message_broke_the_protocol() {
    for cut in [&[0x82, 10, 0, 1][..], &[0x02, 2, 0, 65]] {
        let (stream, mut wire) = over_wire(1024);
        wire.write_all(cut).await.unwrap();
        drop(wire);
        assert_eq!(exited(&stream.handle()).await.as_deref(), Some(reasons::PROTOCOL));
    }
    let (mut stream, mut wire) = over_wire(1024);
    wire.write_all(&channel(0, &[0, 0])).await.unwrap();
    drop(wire);
    assert_eq!(read_out(&mut stream).await, (Vec::new(), None));
    assert_eq!(exited(&stream.handle()).await, None);
    // One that our own destroy causes has no reason either.
    let (stream, mut wire) = over_wire(1024);
    wire.write_all(&[0x82, 10, 0]).await.unwrap();
    let handle = stream.handle();
    assert!(within(handle.connected()).await);
    tokio::time::sleep(Duration::from_millis(20)).await;
    drop(stream);
    drop(wire);
    assert_eq!(exited(&handle).await, None);
}

#[tokio::test]
async fn a_socket_that_is_not_read_is_not_seen_to_close_and_a_destroy_ends_it() {
    for destroy in [false, true] {
        let (mut stream, mut wire) = over_wire(1024 * 1024);
        let handle = stream.handle();
        wire.write_all(&channel(0, &[0, 0])).await.unwrap();
        // More than one read of the socket holds: the error comes in a later one.
        for _ in 0..3 {
            wire.write_all(&channel(0, &[8; 60_000])).await.unwrap();
        }
        wire.write_all(&channel(1, &[0, 0])).await.unwrap();
        wire.write_all(&channel(1, b"connection refused")).await.unwrap();
        drop(wire);
        let mut pending = std::pin::pin!(handle.exited());
        let early = tokio::time::timeout(Duration::from_millis(50), &mut pending).await;
        assert!(early.is_err(), "the data waits for its reader");
        if destroy {
            handle.destroy();
            assert_eq!(within(pending).await, None);
            within(handle.closed()).await;
        } else {
            let (_, error) = read_out(&mut stream).await;
            assert_eq!(error.as_deref(), Some(reasons::REFUSED));
            assert_eq!(within(pending).await.as_deref(), Some(reasons::REFUSED));
        }
    }
}

/// The route stream of the trait, and a task that is given up with its runtime.
#[test]
fn a_stream_given_as_a_route_stream_and_a_runtime_that_goes() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (stream, handle) = runtime.block_on(async {
        let stream: Box<dyn RouteStream> = Box::new(PodStream::over(LIMIT, std::future::pending()));
        let handle: Arc<dyn StreamEnd> = stream.handle();
        (stream, handle)
    });
    drop(runtime);
    let other = tokio::runtime::Runtime::new().unwrap();
    assert_eq!(other.block_on(within(handle.exited())), None);
    drop(stream);
}

/// What `find_pod` asked and said, beside what Node did with the same answers. A throw of Node that is not one of its
/// fixed texts is taken for a proxy that does not answer, as its stream does.
async fn pod_case(socket: &str, raw: &[Value], want: &Value) -> Result<(), String> {
    let text = |at: usize| raw[at].as_str().unwrap_or_default();
    let given = js::parse(text(0)).expect("a place");
    let answers = js::parse(text(1)).expect("the answers");
    let place = Place::of(given.as_object().expect("a place"));
    let asked: Vec<&str> = want["asked"]
        .as_array()
        .expect("paths")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut objects = Objects::default();
    for path in &asked {
        let kind = if path.contains("/services/") {
            "service"
        } else if path.contains("/pods?") {
            "list"
        } else {
            "pod"
        };
        let (status, body) = (&answers[kind][0], answers[kind][1].as_str().unwrap_or_default());
        let status = u16::try_from(status.as_u64().unwrap_or_default()).expect("a status");
        objects.objects.insert((*path).to_owned(), (status, body.to_owned()));
    }
    // Served anew for each case.
    let _ = std::fs::remove_file(socket);
    let api = api::serve(socket, objects, "forward");
    let got = match found(socket, &place).await {
        Ok((pod, port)) => json!({ "found": { "pod": pod, "port": port } }),
        Err(reason) => json!({ "error": reason }),
    };
    let expected = if let Some(found) = want.get("found") {
        json!({ "found": found })
    } else {
        json!({ "error": want["error"].as_str().unwrap_or(reasons::PROXY_GONE) })
    };
    let requests: Vec<String> = asked.iter().map(|path| format!("GET {path} localhost")).collect();
    if got != expected || api.state().requests != requests {
        return Err(format!("{got} and {:?}, Node: {want}", api.state().requests));
    }
    Ok(())
}

fn frames_case(raw: &[Value], want: &Value) -> Result<(), String> {
    let mut reader = FrameReader::default();
    let mut got = Vec::new();
    for chunk in raw {
        match reader.push(&js::base64_decode(chunk.as_str().unwrap_or_default())) {
            Ok(messages) => {
                let messages: Vec<Value> = messages
                    .iter()
                    .map(|m| {
                        let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &m.payload);
                        let hex: String = digest.as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect();
                        json!([m.op, m.payload.len(), hex])
                    })
                    .collect();
                got.push(Value::Array(messages));
            }
            Err(reason) => {
                got.push(json!(reason));
                break;
            }
        }
    }
    if !got.last().is_some_and(Value::is_string) {
        got.push(json!(reader.partial()));
    }
    let got = Value::Array(got);
    if got != *want {
        return Err(format!("{got}, Node: {want}"));
    }
    Ok(())
}

/// The bytes and the pods of tests/random/make-stream.mjs, or of the files in `KSPROXY_RANDOM_STREAM`.
#[tokio::test]
async fn random_frames_and_pods_answer_as_node() {
    let folder = std::env::var("KSPROXY_RANDOM_STREAM")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/random/stream").to_owned());
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .expect("the folder of the random calls")
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.to_string_lossy().ends_with(".jsonl.gz"))
        .collect();
    files.sort();
    let socket = format!("{}/s", dir("random"));
    let (mut frames, mut pods, mut wrong) = (0, 0, Vec::new());
    for file in files {
        let file = std::fs::File::open(file).expect("a file of calls");
        for line in BufReader::new(flate2::read::GzDecoder::new(file)).lines() {
            let case = js::parse(&line.expect("a line")).expect("JSON");
            let raw = case["raw"].as_array().expect("the input");
            let said = if case["f"] == "frames" {
                frames += 1;
                frames_case(raw, &case["want"])
            } else {
                pods += 1;
                pod_case(&socket, raw, &case["want"]).await
            };
            if let Err(said) = said {
                wrong.push(format!("{said}\n  for {raw:?}"));
            }
        }
    }
    println!("{frames} readings of frames, {pods} pods");
    assert!(frames > 1000 && pods > 1000);
    assert!(
        wrong.is_empty(),
        "{} differ; the first:\n{:.3000}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn frames_cut_in_two_at_every_byte_give_the_same_messages() {
    let all = [
        channel(0, b"hello"),
        channel(1, &[3; 200]),
        server_frame(9, b"hi"),
        vec![0x02, 2, 0, 65, 0x80, 1, 66],
        channel(0, &[4; 66_000]),
    ]
    .concat();
    let whole = messages(&mut FrameReader::default(), &all);
    assert_eq!(whole.len(), 5);
    // Every byte of the heads and of the short frames, and the ends of the long one.
    for cut in (0..300).chain(all.len() - 300..=all.len()) {
        let mut reader = FrameReader::default();
        let mut got = messages(&mut reader, &all[..cut]);
        got.extend(messages(&mut reader, &all[cut..]));
        assert!(got == whole, "cut at {cut}");
        assert!(!reader.partial());
    }
}

#[tokio::test]
async fn a_proxy_that_dies_in_the_middle_ends_the_stream() {
    let Stage { api, socket, _far } = stage("dies", "forward").await;
    let mut stream = PodStream::open(&socket, &place());
    let handle = stream.handle();
    assert_eq!(round_trip(&mut stream, b"before").await, b"before");
    drop(api);
    assert_eq!(read_out(&mut stream).await, (Vec::new(), None));
    assert_eq!(exited(&handle).await, None);
    drop(stream);
    within(handle.closed()).await;
}

#[tokio::test]
async fn a_second_close_of_the_server_is_not_answered_again() {
    let (mut stream, mut wire) = over_wire(1024);
    let close = server_frame(8, &[0x03, 0xe8]);
    wire.write_all(&[close.clone(), close].concat()).await.unwrap();
    let mut read = Vec::new();
    within(wire.read_to_end(&mut read)).await.unwrap();
    let (frames, _) = client_frames(&read);
    assert_eq!(frames.iter().map(|frame| frame.op).collect::<Vec<_>>(), [8]);
    drop(wire);
    assert_eq!(read_out(&mut stream).await, (Vec::new(), None));
}

/// The data that came before the far end went waits for its reader, while what is written is taken and dropped.
#[tokio::test]
async fn after_the_far_end_went_a_write_is_dropped_while_the_data_waits() {
    let (mut stream, mut wire) = over_wire(1024 * 1024);
    let handle = stream.handle();
    wire.write_all(&channel(0, &[0, 0])).await.unwrap();
    let data = vec![8; 100_000];
    wire.write_all(&channel(0, &[&[0, 0][..], &data].concat()[2..]))
        .await
        .unwrap();
    // Closed by the server: its end is read once the data is on its way to the user.
    wire.write_all(&server_frame(8, &[])).await.unwrap();
    wire.shutdown().await.unwrap();
    drop(wire);
    // Longer than a close is waited for: the socket is given up with the data still on its way.
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert_eq!(exited(&handle).await, None);
    within(stream.write_all(&vec![1; 300_000])).await.unwrap();
    within(stream.shutdown()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let (got, error) = read_out(&mut stream).await;
    assert_eq!(error, None);
    assert_eq!(got.len(), data.len() - 2 + 2);
    assert_eq!(exited(&handle).await, None);
}

/// The bytes of data that the client sent until its close, as the far end of `wire` gets them.
async fn data_until_close(wire: &mut DuplexStream) -> usize {
    within(async {
        let (mut read, mut data) = (Vec::new(), 0);
        loop {
            let mut some = vec![0; 65536];
            let n = wire.read(&mut some).await.unwrap();
            assert!(n > 0, "no close came");
            read.extend_from_slice(&some[..n]);
            let (frames, rest) = client_frames(&read);
            read = rest;
            for frame in frames {
                match frame.op {
                    2 => data += frame.payload.len() - 1,
                    8 => return data,
                    _ => {}
                }
            }
        }
    })
    .await
}

/// A client says its last words and its stream is let go right after: they are sent, then the close.
#[tokio::test]
async fn what_was_written_before_a_drop_or_a_destroy_is_sent_before_the_close() {
    for size in [5, 1_000, 300_000] {
        for by_drop in [true, false] {
            let (mut stream, mut wire) = over_wire(1024 * 1024);
            let handle = stream.handle();
            assert!(within(handle.connected()).await);
            within(stream.write_all(&vec![7; size])).await.unwrap();
            if by_drop {
                drop(stream);
            } else {
                handle.destroy();
            }
            assert_eq!(data_until_close(&mut wire).await, size, "drop: {by_drop}");
        }
    }
}

/// A far end that takes nothing holds the writer back: nothing piles up for it.
#[tokio::test]
async fn a_wire_that_takes_nothing_holds_the_writer_back() {
    let (mut stream, wire) = over_wire(4);
    let data = vec![1; 1024 * 1024];
    let written = tokio::time::timeout(Duration::from_millis(300), stream.write_all(&data)).await;
    assert!(written.is_err(), "all of it was taken");
    drop(wire);
}
