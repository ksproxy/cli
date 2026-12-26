use super::*;
use crate::testing::{Dir, mode_of, names_in};
use ksp_base::broker::call_socket_open;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::Poll;
use tokio::net::UnixListener;
use tokio::sync::{Notify, mpsc};

const LONG: Duration = Duration::from_secs(60);
const NO_SESSION: &str = "session did not answer";

// Taken by each test with very many connections: two of them at once need more than a low limit of open files has.
static MANY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn call() -> Value {
    json!({"kind": "vault", "name": "v1", "input": "say hi", "timeoutSeconds": 5})
}

fn with(key: &str, value: impl Into<Value>) -> Value {
    let mut call = call();
    call[key] = value.into();
    call
}

fn line(value: &Value) -> String {
    js::stringify(value) + "\n"
}

fn asking(wait: impl Into<Value>) -> String {
    line(&with("ackWaitMs", wait))
}

fn said(text: &str) -> CallAnswer {
    CallAnswer {
        answer: Answer {
            text: text.into(),
            is_error: false,
        },
        not_sent: None,
    }
}

fn refused(why: &str) -> CallAnswer {
    CallAnswer {
        answer: call_refusal(why, Some(("vault", "v1"))),
        not_sent: None,
    }
}

fn not_sent(why: &str, short: &str) -> CallAnswer {
    CallAnswer {
        not_sent: Some(NotSent {
            reason: why.into(),
            short: short.into(),
        }),
        ..refused(why)
    }
}

fn plain(why: &str) -> CallAnswer {
    CallAnswer {
        answer: call_refusal(why, None),
        not_sent: None,
    }
}

fn no_session() -> CallAnswer {
    not_sent(call_failed::NO_ANSWER, NO_SESSION)
}

fn late() -> CallAnswer {
    not_sent(call_failed::TIMED_OUT, NO_SESSION)
}

fn acks() -> CallOptions<'static> {
    CallOptions {
        word: Some("vault"),
        acks: true,
        leave: None,
    }
}

fn no_acks() -> CallOptions<'static> {
    CallOptions { acks: false, ..acks() }
}

fn both() -> [CallOptions<'static>; 2] {
    [acks(), no_acks()]
}

struct World {
    dir: Dir,
    socket: String,
    server: CallServer,
    ran: Arc<Mutex<Vec<(Value, bool)>>>,
}

impl World {
    fn ran(&self) -> usize {
        self.ran.lock().unwrap().len()
    }
}

// A server whose handler notes each request, and whether the session was stopping, and then does `work`.
fn serve_with<F>(
    work: impl Fn(Value, Stop) -> F + Send + Sync + 'static,
    request_timeout: Duration,
    go_margin: Duration,
) -> World
where
    F: Future<Output = Answer> + Send + 'static,
{
    let dir = Dir::new("broker");
    let socket = dir.path("call-sock");
    let ran: Arc<Mutex<Vec<(Value, bool)>>> = Arc::default();
    let note = ran.clone();
    let handle: Handle = Arc::new(move |request, stop| {
        note.lock().unwrap().push((request.clone(), *stop.borrow()));
        Box::pin(work(request, stop))
    });
    let server = start_call_server(CallServerOptions {
        socket: &socket,
        handle,
        request_timeout,
        go_margin,
    })
    .unwrap();
    World {
        dir,
        socket,
        server,
        ran,
    }
}

fn serve<F>(work: impl Fn(Value, Stop) -> F + Send + Sync + 'static) -> World
where
    F: Future<Output = Answer> + Send + 'static,
{
    serve_with(work, REQUEST_TIMEOUT, GO_MARGIN)
}

async fn run(_: Value, _: Stop) -> Answer {
    said("ran").answer
}

async fn connect(socket: &str, text: &str) -> UnixStream {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    // The server may close while it is written to.
    stream.write_all(text.as_bytes()).await.ok();
    stream
}

async fn rest_of(stream: &mut UnixStream) -> String {
    let mut got = Vec::new();
    stream.read_to_end(&mut got).await.ok();
    String::from_utf8(got).unwrap()
}

async fn raw(socket: &str, text: &str) -> String {
    rest_of(&mut connect(socket, text).await).await
}

async fn read_ack(stream: &mut UnixStream) {
    let mut ack = vec![0; ACK_LINE.len()];
    stream.read_exact(&mut ack).await.unwrap();
    assert_eq!(ack, ACK_LINE.as_bytes());
}

// A stand-in for a session: `work` gets each connection.
fn fake<F>(work: impl Fn(UnixStream) -> F + Send + 'static) -> (Dir, String)
where
    F: Future<Output = ()> + Send + 'static,
{
    let dir = Dir::new("broker");
    let socket = dir.path("s");
    let listener = UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(work(stream));
        }
    });
    (dir, socket)
}

async fn read_line(stream: &mut UnixStream) -> String {
    let mut got = Vec::new();
    while !got.ends_with(b"\n") {
        got.push(stream.read_u8().await.unwrap());
    }
    String::from_utf8(got).unwrap()
}

// Writes `text` after the request line, ends its side, and reads on until the caller leaves.
fn answers(text: impl Into<String>) -> (Dir, String) {
    let text: Arc<str> = text.into().into();
    fake(move |mut stream| {
        let text = text.clone();
        async move {
            read_line(&mut stream).await;
            stream.write_all(text.as_bytes()).await.ok();
            stream.shutdown().await.ok();
            rest_of(&mut stream).await;
        }
    })
}

async fn ask(socket: &str, request: &Value, options: CallOptions<'_>) -> CallAnswer {
    ask_call(socket, request, LONG, options).await
}

// ---- the server

#[test]
fn the_limits() {
    assert_eq!((MAX_CALL_BYTES, MAX_CONNECTIONS), (262_144, 64));
    assert_eq!(
        (GO_MARGIN, MAX_ACK_WAIT, STOP_GO_WAIT, STOP_HANDLER_WAIT),
        (ms(5000), ms(700_000), ms(200), ms(1000))
    );
    assert_eq!((ACK_LINE, GO_LINE), ("{\"received\":true}\n", "{\"go\":true}\n"));
}

// `start` stops the follower of the log and counts the calls right after the close: what a handler does at its stop is
// done by then. One that does not end holds the close for STOP_HANDLER_WAIT and no longer, and runs on.
#[tokio::test(flavor = "multi_thread")]
async fn a_close_waits_a_short_time_for_the_handlers_that_it_stops() {
    for (takes, within) in [(ms(100), true), (LONG, false)] {
        let done = Arc::new(AtomicBool::new(false));
        let seen = done.clone();
        let world = serve(move |_, stop| {
            let done = seen.clone();
            async move {
                stopped(stop).await;
                tokio::time::sleep(takes).await;
                done.store(true, Ordering::SeqCst);
                run(Value::Null, watch::channel(false).1).await
            }
        });
        let socket = world.socket.clone();
        let caller = tokio::spawn(async move { ask_call(&socket, &call(), LONG, acks()).await });
        while world.ran() == 0 {
            tokio::time::sleep(ms(5)).await;
        }
        let from = Instant::now();
        world.server.close().await;
        let took = from.elapsed();
        assert_eq!(done.load(Ordering::SeqCst), within);
        if within {
            assert!(took >= takes && took < STOP_HANDLER_WAIT, "{took:?}");
        } else {
            assert!(
                took >= STOP_HANDLER_WAIT && took < STOP_HANDLER_WAIT + ms(2000),
                "{took:?}"
            );
        }
        caller.await.unwrap();
    }
}

#[tokio::test]
async fn a_call_reaches_the_handler_and_its_answer_comes_back() {
    let world = serve(async |request: Value, _| said(&format!("did {}", js::to_text(&request["input"]))).answer);
    assert_eq!(mode_of(&world.socket), 0o600);
    for options in both() {
        assert_eq!(ask(&world.socket, &call(), options).await, said("did say hi"));
    }
    let list = with("input", json!(["a", "b"]));
    assert_eq!(ask(&world.socket, &list, no_acks()).await, said("did a,b"));
    let link: &dyn SessionLink = &Link;
    assert_eq!(
        link.call(&world.socket, &call(), LONG, acks()).await,
        said("did say hi")
    );
    let mut full = with("origin", json!({"from": "192.0.2.7"}));
    full["more"] = 1.into();
    ask(&world.socket, &full, acks()).await;
    let ran = world.ran.lock().unwrap().clone();
    // The handler gets the fields of a call and no other, `ackWaitMs` neither.
    assert_eq!(js::stringify(&ran[0].0), js::stringify(&call()));
    assert_eq!(
        js::stringify(&ran[4].0),
        js::stringify(&with("origin", json!({"from": "192.0.2.7"})))
    );
    assert!(ran.iter().all(|(_, stopping)| !stopping));
}

#[tokio::test]
async fn a_review_goes_over_its_own_socket() {
    let gone = Link.review("/tmp/ks-no-such-socket", &Value::Null, LONG, None).await;
    assert_eq!(
        gone,
        Reviewed::Not {
            short: "review not available".into()
        }
    );
}

#[tokio::test]
async fn a_handler_that_fails_is_a_refusal_with_the_fixed_text() {
    let world = serve(async |request: Value, _| {
        assert_eq!(request["input"], "ok", "/secret/path SECRET=1");
        said("ran").answer
    });
    for options in both() {
        assert_eq!(ask(&world.socket, &call(), options).await, plain(call_failed::FAILED));
    }
    assert_eq!(ask(&world.socket, &with("input", "ok"), acks()).await, said("ran"));
    // One that fails before it gives a future.
    let handle: Handle = Arc::new(|_, _| panic!("SECRET=1"));
    let socket = world.dir.path("other");
    let options = CallServerOptions {
        socket: &socket,
        handle,
        request_timeout: REQUEST_TIMEOUT,
        go_margin: GO_MARGIN,
    };
    let _server = start_call_server(options).unwrap();
    assert_eq!(ask(&socket, &call(), acks()).await, plain(call_failed::FAILED));
}

#[tokio::test]
async fn a_request_that_is_no_call_is_refused_before_the_handler() {
    let world = serve(run);
    let without = |key: &str| {
        let mut call = call();
        call.as_object_mut().unwrap().shift_remove(key);
        call
    };
    let bad = [
        Value::Null,
        json!([]),
        "text".into(),
        5.into(),
        without("kind"),
        without("name"),
        without("input"),
        without("timeoutSeconds"),
        with("kind", 1),
        with("name", Value::Null),
        with("timeoutSeconds", 0),
        with("timeoutSeconds", 601),
        with("timeoutSeconds", 1.5),
        with("timeoutSeconds", "5"),
    ];
    for request in &bad {
        for options in both() {
            let got = ask(&world.socket, request, options).await;
            assert_eq!(got, plain(call_failed::BAD_REQUEST), "{request}");
        }
    }
    let refusal = "{\"text\":\"REFUSED: the call could not be read\",\"isError\":true}\n";
    assert_eq!(raw(&world.socket, "{nope\n").await, refusal);
    // Never acknowledged, so it cannot hold a place while it waits for a GO.
    assert_eq!(raw(&world.socket, "{\"ackWaitMs\":700000}\n").await, refusal);
    assert_eq!(world.ran(), 0);
    for fine in [
        with("timeoutSeconds", 600),
        with("timeoutSeconds", 1),
        with("input", Value::Null),
    ] {
        assert_eq!(ask(&world.socket, &fine, acks()).await, said("ran"));
    }
    assert_eq!(
        raw(&world.socket, &line(&call()).replace(":5}", ":5.0}")).await,
        "{\"text\":\"ran\",\"isError\":false}\n"
    );
}

#[tokio::test]
async fn one_request_is_read_across_pieces_and_what_follows_is_not() {
    let world = serve(run);
    let text = line(&call()) + &line(&with("input", "second"));
    let mut stream = connect(&world.socket, &text[..10]).await;
    tokio::time::sleep(ms(20)).await;
    stream.write_all(&text.as_bytes()[10..]).await.unwrap();
    assert_eq!(rest_of(&mut stream).await, "{\"text\":\"ran\",\"isError\":false}\n");
    assert_eq!(
        world
            .ran
            .lock()
            .unwrap()
            .iter()
            .map(|(r, _)| r["input"].clone())
            .collect::<Vec<_>>(),
        ["say hi"]
    );
}

// A close with bytes that nobody read would break the connection for a client that still reads its answer.
#[tokio::test]
async fn an_answer_ends_cleanly_when_more_was_sent_than_was_read() {
    let world = serve(run);
    let mut stream = connect(&world.socket, &("nope\n".to_owned() + &"x".repeat(100_000))).await;
    let mut got = String::new();
    stream.read_to_string(&mut got).await.unwrap();
    assert_eq!(
        got,
        "{\"text\":\"REFUSED: the call could not be read\",\"isError\":true}\n"
    );
}

#[tokio::test]
async fn a_request_that_is_too_long_is_not_sent_and_not_read() {
    let world = serve(run);
    let empty = line(&with("input", "")).len();
    let of = |bytes: usize| with("input", "x".repeat(bytes - empty));
    let unsendable = not_sent(call_failed::UNSENDABLE, "call not sent");
    assert_eq!(ask(&world.socket, &of(MAX_CALL_BYTES + 1), no_acks()).await, unsendable);
    assert_eq!(ask(&world.socket, &of(MAX_CALL_BYTES), no_acks()).await, said("ran"));
    // With the field of the acknowledgement it is longer.
    assert_eq!(ask(&world.socket, &of(MAX_CALL_BYTES), acks()).await, unsendable);
    let mut deep = json!("x");
    for _ in 0..200 {
        deep = json!([deep]);
    }
    assert_eq!(ask(&world.socket, &with("input", deep), acks()).await, unsendable);
    assert_eq!(world.ran(), 1);
    assert_eq!(raw(&world.socket, &"x".repeat(MAX_CALL_BYTES + 1)).await, "");
    assert_eq!(raw(&world.socket, &line(&of(MAX_CALL_BYTES + 1))).await, "");
    // What follows the line does not count.
    let more = line(&of(MAX_CALL_BYTES)) + &"y".repeat(100);
    assert_eq!(
        raw(&world.socket, &more).await,
        "{\"text\":\"ran\",\"isError\":false}\n"
    );
}

#[tokio::test]
async fn an_answer_that_is_too_long_is_replaced() {
    let empty = "{\"text\":\"\",\"isError\":false}\n".len();
    let world = serve(move |request: Value, _| async move {
        said(&"z".repeat(request["input"].as_u64().unwrap() as usize - empty)).answer
    });
    let got = ask(&world.socket, &with("input", MAX_ANSWER_BYTES), acks()).await;
    assert_eq!(
        (got.answer.text.len(), got.answer.is_error),
        (MAX_ANSWER_BYTES - empty, false)
    );
    let got = ask(&world.socket, &with("input", MAX_ANSWER_BYTES + 1), acks()).await;
    assert_eq!(got, plain(call_failed::REPLY_TOO_LARGE));
}

#[tokio::test]
async fn the_time_limit_covers_the_whole_request() {
    let world = serve_with(run, ms(150), GO_MARGIN);
    assert_eq!(raw(&world.socket, "{\"kind\":\"vault\"").await, "");
    let mut stream = connect(&world.socket, "").await;
    let start = Instant::now();
    // A byte now and then does not start the time anew.
    while stream.write_all(b" ").await.is_ok() {
        assert!(start.elapsed() < LONG);
        tokio::time::sleep(ms(20)).await;
    }
    assert_eq!(world.ran(), 0);
}

#[tokio::test]
async fn at_most_64_connections_are_taken() {
    // The place first: who waits for MANY with a place never waits for one that waits for a place.
    crate::testing::room::take(crate::testing::EACH);
    let _alone = MANY.lock().await;
    let world = serve(run);
    let mut held = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        held.push(connect(&world.socket, "").await);
    }
    assert_eq!(raw(&world.socket, &line(&call())).await, "");
    assert_eq!(ask(&world.socket, &call(), acks()).await, no_session());
    assert_eq!(world.ran(), 0);
    held.pop();
    // The place is free as soon as the server saw the end.
    let start = Instant::now();
    while raw(&world.socket, &line(&call())).await.is_empty() {
        assert!(start.elapsed() < LONG);
    }
}

#[tokio::test]
async fn clients_that_never_close_give_their_place_back_after_the_answer() {
    // The place first: who waits for MANY with a place never waits for one that waits for a place.
    crate::testing::room::take(crate::testing::EACH);
    let _alone = MANY.lock().await;
    let world = serve(run);
    let mut held = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        let mut stream = connect(&world.socket, &line(&call())).await;
        assert_eq!(rest_of(&mut stream).await, "{\"text\":\"ran\",\"isError\":false}\n");
        held.push(stream);
    }
    assert_eq!(ask(&world.socket, &call(), acks()).await, said("ran"));
}

#[tokio::test]
async fn a_client_that_does_not_read_its_answer_is_dropped() {
    // The place first: who waits for MANY with a place never waits for one that waits for a place.
    crate::testing::room::take(crate::testing::EACH);
    let _alone = MANY.lock().await;
    // More than a socket holds.
    let big = "x".repeat(600_000);
    let limit = ms(2000);
    let world = serve_with(
        move |request: Value, _| {
            let text = if request["input"] == "big" {
                big.clone()
            } else {
                "ran".into()
            };
            async move { said(&text).answer }
        },
        limit,
        GO_MARGIN,
    );
    let start = Instant::now();
    let mut held = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        held.push(connect(&world.socket, &line(&with("input", "big"))).await);
    }
    while world.ran() < MAX_CONNECTIONS {
        tokio::time::sleep(ms(5)).await;
    }
    let full = ask(&world.socket, &call(), acks()).await;
    // On a machine that took longer the first ones are gone already.
    assert!(full == no_session() || start.elapsed() > limit, "{full:?}");
    while ask(&world.socket, &call(), acks()).await != said("ran") {
        assert!(start.elapsed() < LONG);
        tokio::time::sleep(ms(20)).await;
    }
}

#[tokio::test]
async fn a_long_call_keeps_its_place_past_the_time_for_a_request() {
    let world = serve_with(
        async |_, _| {
            tokio::time::sleep(ms(300)).await;
            said("late").answer
        },
        ms(100),
        GO_MARGIN,
    );
    for options in both() {
        assert_eq!(ask(&world.socket, &call(), options).await, said("late"));
    }
}

#[tokio::test]
async fn a_client_that_leaves_does_not_end_its_call_and_gives_its_place_back() {
    // The place first: who waits for MANY with a place never waits for one that waits for a place.
    crate::testing::room::take(crate::testing::EACH);
    let _alone = MANY.lock().await;
    let (gate, ended) = (Arc::new(Notify::new()), Arc::new(AtomicUsize::new(0)));
    let (wait, count) = (gate.clone(), ended.clone());
    let world = serve(move |request: Value, _| {
        let (wait, count) = (wait.clone(), count.clone());
        async move {
            if request["input"] != "next" {
                wait.notified().await;
                count.fetch_add(1, Ordering::SeqCst);
            }
            said("ran").answer
        }
    });
    for n in 1..=MAX_CONNECTIONS {
        let stream = connect(&world.socket, &line(&call())).await;
        while world.ran() < n {
            tokio::task::yield_now().await;
        }
        drop(stream);
    }
    let start = Instant::now();
    while ask(&world.socket, &with("input", "next"), acks()).await != said("ran") {
        assert!(start.elapsed() < LONG);
    }
    assert_eq!(ended.load(Ordering::SeqCst), 0);
    gate.notify_waiters();
    while ended.load(Ordering::SeqCst) < MAX_CONNECTIONS {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn an_old_file_is_replaced_and_a_missing_folder_is_an_error() {
    let dir = Dir::new("broker");
    let socket = dir.path("call-sock");
    std::fs::write(&socket, "stale").unwrap();
    let start = |socket: &str| {
        let handle: Handle = Arc::new(|request, stop| Box::pin(run(request, stop)));
        start_call_server(CallServerOptions {
            socket,
            handle,
            request_timeout: REQUEST_TIMEOUT,
            go_margin: GO_MARGIN,
        })
    };
    let server = start(&socket).unwrap();
    assert_eq!(ask(&socket, &call(), acks()).await, said("ran"));
    assert!(call_socket_open(&socket).await);
    server.close().await;
    assert!(!call_socket_open(&socket).await);
    assert!(start(&dir.path("missing/s")).err().unwrap().starts_with("listen "));
}

// ---- the acknowledgement and GO, seen from the server

const RAN: &str = "{\"text\":\"ran\",\"isError\":false}\n";

#[tokio::test]
async fn a_call_that_asks_for_it_runs_only_on_go() {
    let world = serve(run);
    let mut stream = connect(&world.socket, &asking(60_000)).await;
    read_ack(&mut stream).await;
    tokio::time::sleep(ms(50)).await;
    assert_eq!(world.ran(), 0);
    // GO may come in pieces.
    for piece in GO_LINE.as_bytes().chunks(5) {
        stream.write_all(piece).await.unwrap();
        tokio::time::sleep(ms(5)).await;
    }
    assert_eq!(rest_of(&mut stream).await, RAN);
    // And it may come with the call.
    assert_eq!(
        raw(&world.socket, &(asking(60_000) + GO_LINE)).await,
        format!("{ACK_LINE}{RAN}")
    );
    assert_eq!(world.ran(), 2);
}

#[tokio::test]
async fn a_wait_that_is_no_positive_number_asks_for_nothing_and_a_long_one_is_capped() {
    let world = serve(run);
    assert_eq!(raw(&world.socket, &line(&call())).await, RAN);
    for wait in [json!(0), json!(-5), json!("100"), Value::Null, json!([5]), json!(true)] {
        assert_eq!(raw(&world.socket, &asking(wait)).await, RAN);
    }
    // Half a millisecond is one that asks.
    let mut stream = connect(&world.socket, &asking(0.5)).await;
    read_ack(&mut stream).await;
    assert_eq!(
        (
            ack_wait_of(&with("ackWaitMs", 1e9)),
            ack_wait_of(&with("ackWaitMs", 1e300))
        ),
        (Some(MAX_ACK_WAIT), Some(MAX_ACK_WAIT))
    );
}

#[tokio::test]
async fn a_call_without_its_go_is_dropped_unrun() {
    let world = serve_with(run, REQUEST_TIMEOUT, ms(20));
    let wrong = [
        "",
        "{\"go\":false}\n",
        "\n",
        "{\"go\": true}\n",
        " {\"go\":true}\n",
        "{\"go\":true} \n",
        "{\"go\":true}",
        "{\"go\":true}\r\n",
        "xxxxxxxxxxxx",
        "{\"go\":true}x",
    ];
    for after in wrong {
        assert_eq!(raw(&world.socket, &(asking(10) + after)).await, ACK_LINE, "{after:?}");
    }
    // One that ends its side without a GO.
    let mut stream = connect(&world.socket, &asking(60_000)).await;
    stream.shutdown().await.unwrap();
    assert_eq!(rest_of(&mut stream).await, ACK_LINE);
    assert_eq!(world.ran(), 0);
    // The long line and the other line are refused at once, not after the wait.
    let start = Instant::now();
    assert_eq!(raw(&world.socket, &(asking(700_000) + "xxxxxxxxxxxx")).await, ACK_LINE);
    assert!(start.elapsed() < LONG);
}

#[tokio::test]
async fn a_go_that_waits_when_the_time_is_over_is_read_first() {
    let world = serve_with(run, REQUEST_TIMEOUT, ms(100));
    let mut stream = connect(&world.socket, &asking(1)).await;
    read_ack(&mut stream).await;
    stream.write_all(GO_LINE.as_bytes()).await.unwrap();
    // The session stands still until its wait is over: this test and the server share the thread.
    std::thread::sleep(ms(300));
    assert_eq!(rest_of(&mut stream).await, RAN);
    assert_eq!(world.ran(), 1);
}

// The time is over in the same turn of the runtime in which the GO comes: the one more look finds it.
#[tokio::test]
async fn a_go_that_comes_as_the_time_ends_is_found_by_one_more_look() {
    let mut looks = 0;
    let coming = std::future::poll_fn(|context| {
        looks += 1;
        context.waker().wake_by_ref();
        if looks < 2 { Poll::Pending } else { Poll::Ready(true) }
    });
    assert!(until(coming, std::future::ready(())).await);
    assert!(!until(std::future::pending(), std::future::ready(())).await);
}

// The caller may write its GO at the very end of its wait: the session waits longer by the margin.
#[tokio::test]
async fn a_go_within_the_margin_after_the_wait_runs_the_call() {
    let world = serve_with(run, REQUEST_TIMEOUT, LONG);
    let mut stream = connect(&world.socket, &asking(20)).await;
    read_ack(&mut stream).await;
    tokio::time::sleep(ms(200)).await;
    stream.write_all(GO_LINE.as_bytes()).await.unwrap();
    assert_eq!(rest_of(&mut stream).await, RAN);
    assert_eq!(world.ran(), 1);
}

// ---- the stop

#[tokio::test]
async fn a_close_ends_a_running_call_as_no_answer() {
    let (tell, mut told) = mpsc::unbounded_channel();
    let world = serve(move |_, stop: Stop| {
        let tell = tell.clone();
        async move {
            tell.send("in").unwrap();
            ksp_base::traits::stopped(stop).await;
            tell.send("stopped").unwrap();
            tokio::time::sleep(ms(50)).await;
            tell.send("ended").unwrap();
            said("late").answer
        }
    });
    let closing = async {
        assert_eq!(told.recv().await, Some("in"));
        world.server.close().await;
    };
    let request = call();
    let (got, ()) = tokio::join!(ask(&world.socket, &request, acks()), closing);
    // Not marked: the session has the call, and audits it.
    assert_eq!(got, refused(call_failed::NO_ANSWER));
    assert!(names_in(&world.dir.0).is_empty());
    // The handler goes on to its end.
    assert_eq!((told.recv().await, told.recv().await), (Some("stopped"), Some("ended")));
    world.server.close().await;
}

#[tokio::test]
async fn a_server_that_is_dropped_ends_as_a_closed_one() {
    let (tell, mut told) = mpsc::unbounded_channel();
    let world = serve(move |_, stop: Stop| {
        let tell = tell.clone();
        async move {
            tell.send("in").unwrap();
            ksp_base::traits::stopped(stop).await;
            tell.send("stopped").unwrap();
            said("late").answer
        }
    });
    let World {
        dir, socket, server, ..
    } = world;
    let dropping = async {
        assert_eq!(told.recv().await, Some("in"));
        drop(server);
        assert_eq!(told.recv().await, Some("stopped"));
    };
    let request = call();
    let (got, ()) = tokio::join!(ask(&socket, &request, acks()), dropping);
    assert_eq!(got.not_sent, None);
    while !names_in(&dir.0).is_empty() {
        tokio::time::sleep(ms(5)).await;
    }
}

#[tokio::test]
async fn a_stop_runs_a_call_whose_go_was_sent_and_drops_one_without() {
    for send_go in [true, false] {
        let world = serve(run);
        let mut stream = connect(&world.socket, &asking(60_000)).await;
        read_ack(&mut stream).await;
        if send_go {
            stream.write_all(GO_LINE.as_bytes()).await.unwrap();
        }
        let start = Instant::now();
        world.server.close().await;
        if !send_go {
            assert!(start.elapsed() >= STOP_GO_WAIT);
        }
        let ran: Vec<bool> = world
            .ran
            .lock()
            .unwrap()
            .iter()
            .map(|(_, stopping)| *stopping)
            .collect();
        assert_eq!(ran, if send_go { vec![true] } else { vec![] });
    }
}

#[tokio::test]
async fn at_a_stop_a_go_that_came_while_the_session_was_busy_is_read_first() {
    let world = serve(run);
    let mut stream = connect(&world.socket, &asking(60_000)).await;
    read_ack(&mut stream).await;
    let closing = world.server.close();
    let busy = async {
        tokio::time::sleep(ms(20)).await;
        stream.write_all(GO_LINE.as_bytes()).await.unwrap();
        // The wait of the stop ends while the GO waits unread.
        std::thread::sleep(STOP_GO_WAIT + ms(100));
    };
    tokio::join!(closing, busy);
    assert_eq!(world.ran(), 1);
}

#[tokio::test]
async fn during_a_stop_no_call_is_acknowledged_and_no_connection_taken() {
    let world = serve(run);
    // One call waits for its GO, so the stop waits; a second connection is open already.
    let mut waiting = connect(&world.socket, &asking(60_000)).await;
    read_ack(&mut waiting).await;
    let mut open = connect(&world.socket, "").await;
    tokio::time::sleep(ms(20)).await;
    let during = async {
        tokio::time::sleep(ms(20)).await;
        open.write_all((asking(60_000) + GO_LINE).as_bytes()).await.unwrap();
        assert_eq!(rest_of(&mut open).await, "");
        assert_eq!(ask(&world.socket, &call(), acks()).await, no_session());
        assert!(!call_socket_open(&world.socket).await);
    };
    tokio::join!(world.server.close(), during);
    assert_eq!(world.ran(), 0);
}

// ---- the caller

#[tokio::test]
async fn an_answer_that_is_none_is_a_refusal() {
    let cases = [
        ("not json\n", refused(call_failed::BAD_REPLY)),
        ("null\n", refused(call_failed::BAD_REPLY)),
        ("{\"text\":5,\"isError\":false}\n", refused(call_failed::BAD_REPLY)),
        (
            "{\"text\":\"t\",\"isError\":\"yes\"}\n",
            refused(call_failed::BAD_REPLY),
        ),
        ("{\"text\":\"t\",\"isError\":false}\nx", refused(call_failed::BAD_REPLY)),
        ("", refused(call_failed::NO_ANSWER)),
        ("{\"text\":\"t\",\"isError\":false,\"more\":1}\n", said("t")),
    ];
    for (text, expected) in &cases {
        let (_dir, socket) = answers(*text);
        assert_eq!(&ask(&socket, &call(), no_acks()).await, expected, "{text}");
        // With acks, no answer at all says that the session never took the call.
        let marked = if text.is_empty() {
            no_session()
        } else {
            expected.clone()
        };
        assert_eq!(ask(&socket, &call(), acks()).await, marked, "{text}");
    }
    // A request that names no target, and one without a word.
    let (_dir, socket) = answers("");
    let nameless = CallOptions {
        word: None,
        ..no_acks()
    };
    assert_eq!(ask(&socket, &call(), nameless).await, plain(call_failed::NO_ANSWER));
    assert_eq!(
        ask(&socket, &json!({"name": 5}), no_acks()).await,
        plain(call_failed::NO_ANSWER)
    );
}

#[tokio::test]
async fn no_socket_is_not_sent() {
    for options in both() {
        assert_eq!(ask("/tmp/ks-no-such-call-socket", &call(), options).await, no_session());
    }
}

#[tokio::test]
async fn the_answer_is_counted_in_bytes_and_the_acknowledgement_does_not_count() {
    let of = |bytes: usize| {
        let empty = "{\"text\":\"\",\"isError\":false}\n".len();
        let text = "é".repeat((bytes - empty) / 2) + &"a".repeat((bytes - empty) % 2);
        format!("{{\"text\":\"{text}\",\"isError\":false}}\n")
    };
    for (bytes, fits) in [(MAX_ANSWER_BYTES, true), (MAX_ANSWER_BYTES + 1, false)] {
        for options in both() {
            let ack = if options.acks { ACK_LINE } else { "" };
            let (_dir, socket) = answers(format!("{ack}{}", of(bytes)));
            let got = ask(&socket, &call(), options).await;
            if fits {
                assert!(!got.answer.is_error && got.answer.text.len() > MAX_ANSWER_BYTES - 40);
            } else {
                assert_eq!(got, refused(call_failed::REPLY_TOO_LARGE));
            }
        }
    }
}

#[tokio::test]
async fn the_caller_gives_up_at_its_limit() {
    let (_dir, socket) = fake(|mut stream| async move {
        rest_of(&mut stream).await;
    });
    assert_eq!(ask_call(&socket, &call(), ms(50), acks()).await, late());
    assert_eq!(
        ask_call(&socket, &call(), ms(50), no_acks()).await,
        refused(call_failed::TIMED_OUT)
    );
    // Bytes that come now and then do not start the time anew.
    let (_dir, socket) = fake(|mut stream| async move {
        while stream.write_all(b" ").await.is_ok() {
            tokio::time::sleep(ms(5)).await;
        }
    });
    for options in both() {
        assert_eq!(
            ask_call(&socket, &call(), ms(80), options).await,
            refused(call_failed::TIMED_OUT)
        );
    }
}

// A session with acknowledgements takes a wait of 0 for a call that asks for none, and runs it at once.
#[tokio::test]
async fn a_call_without_any_time_is_not_sent() {
    let world = serve(run);
    for wait in [Duration::ZERO, Duration::from_micros(900)] {
        assert_eq!(ask_call(&world.socket, &call(), wait, acks()).await, late());
    }
    tokio::time::sleep(ms(30)).await;
    assert_eq!(world.ran(), 0);
}

#[tokio::test]
async fn the_acknowledgement_is_read_in_pieces_and_left_out() {
    for cut in [1, 5, ACK_LINE.len() - 1, ACK_LINE.len()] {
        let (_dir, socket) = fake(move |mut stream| async move {
            let request = js::parse(&read_line(&mut stream).await).unwrap();
            assert_eq!(request["ackWaitMs"], 60_000);
            stream.write_all(&ACK_LINE.as_bytes()[..cut]).await.unwrap();
            tokio::time::sleep(ms(5)).await;
            stream.write_all(&ACK_LINE.as_bytes()[cut..]).await.unwrap();
            assert_eq!(read_line(&mut stream).await, GO_LINE);
            stream.write_all(b"{\"text\":\"t\",\"isError\":false}\n").await.unwrap();
        });
        assert_eq!(ask(&socket, &call(), acks()).await, said("t"));
    }
    // Acknowledged and given its GO, then closed: the session had the call.
    let (_dir, socket) = fake(|mut stream| async move {
        read_line(&mut stream).await;
        stream.write_all(ACK_LINE.as_bytes()).await.unwrap();
        read_line(&mut stream).await;
    });
    assert_eq!(ask(&socket, &call(), acks()).await, refused(call_failed::NO_ANSWER));
}

// An older session answers a call that asks for an acknowledgement without one.
#[tokio::test]
async fn an_answer_without_an_acknowledgement_is_read_as_before() {
    let (_dir, socket) = answers("{\"text\":\"old\",\"isError\":false}\n");
    assert_eq!(ask(&socket, &call(), acks()).await, said("old"));
    // It took the call: what goes wrong then is not marked.
    let (_dir, socket) = fake(|mut stream| async move {
        read_line(&mut stream).await;
        stream.write_all(b"{\"te").await.unwrap();
        rest_of(&mut stream).await;
    });
    assert_eq!(
        ask_call(&socket, &call(), ms(80), acks()).await,
        refused(call_failed::TIMED_OUT)
    );
}

// No GO was sent, so nobody ran the call.
#[tokio::test]
async fn an_acknowledgement_that_is_cut_is_not_sent() {
    for cut in [1, 5, ACK_LINE.len() - 1] {
        let (_dir, socket) = answers(&ACK_LINE[..cut]);
        assert_eq!(
            ask(&socket, &call(), acks()).await,
            not_sent(call_failed::BAD_REPLY, NO_SESSION)
        );
    }
}

// The session is gone when the GO is written: the write fails, and nobody ran the call.
#[tokio::test]
async fn a_go_that_cannot_be_written_is_not_sent() {
    // The place first: who waits for MANY with a place never waits for one that waits for a place.
    crate::testing::room::take(crate::testing::EACH);
    let _alone = MANY.lock().await;
    let (_dir, socket) = fake(|mut stream| async move {
        read_line(&mut stream).await;
        stream.write_all(ACK_LINE.as_bytes()).await.unwrap();
    });
    // The caller may write its GO before the close: then the call is the session's.
    let mut marked = 0;
    for _ in 0..50 {
        let got = ask(&socket, &call(), acks()).await;
        assert!(got == no_session() || got == refused(call_failed::NO_ANSWER), "{got:?}");
        marked += usize::from(got == no_session());
    }
    assert!(marked > 0);
}

#[tokio::test]
async fn an_acknowledgement_after_the_limit_gets_no_go() {
    let after = Arc::new(Mutex::new(None));
    let note = after.clone();
    let (_dir, socket) = fake(move |mut stream| {
        let note = note.clone();
        async move {
            read_line(&mut stream).await;
            stream.write_all(ACK_LINE.as_bytes()).await.unwrap();
            // The caller, on the same thread, stands still past its limit while the acknowledgement waits.
            std::thread::sleep(ms(250));
            *note.lock().unwrap() = Some(rest_of(&mut stream).await);
        }
    });
    assert_eq!(ask_call(&socket, &call(), ms(100), acks()).await, late());
    while after.lock().unwrap().is_none() {
        tokio::time::sleep(ms(1)).await;
    }
    assert_eq!(after.lock().unwrap().as_deref(), Some(""));
}

// The runtime knows of the acknowledgement, but not yet that the limit is over: only the clock says it.
#[tokio::test]
async fn the_clock_is_asked_at_the_acknowledgement() {
    let dir = Dir::new("broker");
    let socket = dir.path("s");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let wrote = Arc::new(AtomicBool::new(false));
    let note = wrote.clone();
    let server = std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Read, Write};
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        reader.read_line(&mut String::new()).unwrap();
        std::thread::sleep(ms(30));
        (&stream).write_all(ACK_LINE.as_bytes()).unwrap();
        note.store(true, Ordering::SeqCst);
        let mut rest = String::new();
        reader.read_to_string(&mut rest).unwrap();
        rest
    });
    let request = call();
    let mut asking = Box::pin(ask_call(&socket, &request, ms(900), acks()));
    tokio::select! {
        biased;
        _ = &mut asking => panic!("answered too early"),
        () = tokio::time::sleep(ms(5)) => {}
    }
    while !wrote.load(Ordering::SeqCst) {
        tokio::time::sleep(ms(1)).await;
    }
    tokio::time::sleep(ms(5)).await;
    std::thread::sleep(ms(1000));
    assert_eq!(asking.await, late());
    assert_eq!(server.join().unwrap(), "");
}

#[tokio::test]
async fn a_caller_that_leaves_before_its_go_sends_none() {
    for options in both() {
        let (leaver, leave) = watch::channel(false);
        let (send, mut read) = mpsc::unbounded_channel();
        let leaver = Arc::new(leaver);
        let (_dir, socket) = fake(move |mut stream| {
            let (send, leaver) = (send.clone(), leaver.clone());
            async move {
                read_line(&mut stream).await;
                leaver.send(true).unwrap();
                // The acknowledgement comes with the leave: it gets no GO.
                stream.write_all(ACK_LINE.as_bytes()).await.unwrap();
                send.send(rest_of(&mut stream).await).unwrap();
            }
        });
        let expected = if options.acks {
            no_session()
        } else {
            refused(call_failed::NO_ANSWER)
        };
        let leaving = || CallOptions {
            leave: Some(leave.clone()),
            acks: options.acks,
            word: options.word,
        };
        assert_eq!(ask(&socket, &call(), leaving()).await, expected);
        assert_eq!(read.recv().await.as_deref(), Some(""));
        // One that has left already sends nothing.
        assert_eq!(ask(&socket, &call(), leaving()).await, no_session());
        assert!(read.try_recv().is_err());
    }
}

#[tokio::test]
async fn a_caller_that_leaves_after_its_go_does_not_stop_the_call() {
    let gate = Arc::new(Notify::new());
    let ended = Arc::new(AtomicBool::new(false));
    let (began, mut begun) = mpsc::unbounded_channel();
    let (wait, note) = (gate.clone(), ended.clone());
    let world = serve(move |_, stop: Stop| {
        let (wait, note, began) = (wait.clone(), note.clone(), began.clone());
        async move {
            began.send(stop).unwrap();
            wait.notified().await;
            note.store(true, Ordering::SeqCst);
            said("ran").answer
        }
    });
    let (leaver, leave) = watch::channel(false);
    let request = call();
    let leaving = async {
        let stop = begun.recv().await.unwrap();
        leaver.send(true).unwrap();
        stop
    };
    let options = CallOptions {
        leave: Some(leave),
        ..acks()
    };
    let (got, stop) = tokio::join!(ask(&world.socket, &request, options), leaving);
    assert_eq!(got, refused(call_failed::NO_ANSWER));
    assert!(!ended.load(Ordering::SeqCst) && !*stop.borrow());
    gate.notify_one();
    while !ended.load(Ordering::SeqCst) {
        tokio::task::yield_now().await;
    }
    assert!(!*stop.borrow());
}

// A caller that is gone is no leave.
#[tokio::test]
async fn a_leave_whose_sender_is_gone_is_none() {
    let world = serve(run);
    let (gone, leave) = watch::channel(false);
    drop(gone);
    let options = CallOptions {
        leave: Some(leave),
        ..acks()
    };
    assert_eq!(ask(&world.socket, &call(), options).await, said("ran"));
}

// ---- both ends together: exactly one side has a call

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whatever_the_moment_a_call_marked_not_sent_never_ran_and_no_other_is_lost() {
    // The place first: who waits for MANY with a place never waits for one that waits for a place.
    crate::testing::room::take(crate::testing::EACH);
    let _alone = MANY.lock().await;
    // The same numbers in every run.
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut below = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let (mut marked, mut ran_all, mut unmarked) = (0, 0, 0);
    for round in 0..60 {
        let world = Arc::new(serve_with(
            async |request: Value, _| {
                tokio::time::sleep(Duration::from_micros(request["input"][1].as_u64().unwrap())).await;
                said("ran").answer
            },
            REQUEST_TIMEOUT,
            GO_MARGIN,
        ));
        let mut calls = tokio::task::JoinSet::new();
        for id in 0..50 {
            let (wait, leave_at, work) = (300 + below(8000), below(12_000), below(3000));
            let (later, leaves) = (below(2000), below(3) == 0);
            // Every fourth waits as long as it takes and stays, so that on a slow machine too calls get through.
            let patient = id % 4 == 0;
            let (wait, leaves) = if patient {
                (LONG.as_micros() as u64, false)
            } else {
                (wait, leaves)
            };
            let world = world.clone();
            calls.spawn(async move {
                tokio::time::sleep(Duration::from_micros(later)).await;
                let (leaver, leave) = watch::channel(false);
                let leaving = async {
                    if leaves {
                        tokio::time::sleep(Duration::from_micros(leave_at)).await;
                        leaver.send(true).ok();
                    }
                };
                let options = CallOptions {
                    leave: Some(leave),
                    ..acks()
                };
                let request = with("input", json!([id, work]));
                let wait = Duration::from_micros(wait.max(1000));
                let (got, ()) = tokio::join!(ask_call(&world.socket, &request, wait, options), leaving);
                (id, got)
            });
        }
        // Every second round stops at a moment by the clock, the others once 4 to 12 calls have run: there are 13
        // patient ones, so that many do run.
        let after = if round % 2 == 0 { 0 } else { 4 + below(9) as usize };
        let stop_at = below(if after == 0 { 12_000 } else { 2000 });
        let stopper = world.clone();
        let stopping = tokio::spawn(async move {
            let start = Instant::now();
            while stopper.ran() < after {
                assert!(start.elapsed() < LONG, "{} calls ran", stopper.ran());
                tokio::time::sleep(Duration::from_micros(100)).await;
            }
            tokio::time::sleep(Duration::from_micros(stop_at)).await;
            stopper.server.close().await;
        });
        let answers = calls.join_all().await;
        stopping.await.unwrap();
        let ran_times = |id: i32| {
            world
                .ran
                .lock()
                .unwrap()
                .iter()
                .filter(|(request, _)| request["input"][0] == id)
                .count()
        };
        // The handler of a call whose GO came just before the stop may not have begun yet.
        let start = Instant::now();
        while answers
            .iter()
            .any(|(id, got)| got.not_sent.is_none() && ran_times(*id) == 0)
        {
            assert!(start.elapsed() < LONG, "a call that is not marked never ran");
            tokio::time::sleep(ms(1)).await;
        }
        for (id, got) in answers {
            let times = ran_times(id);
            assert!(times <= 1, "{id} ran {times} times");
            match &got.not_sent {
                Some(_) => assert_eq!(times, 0, "{id} is marked not sent and ran: {got:?}"),
                None => assert_eq!(times, 1, "{id} is not marked and nobody ran it: {got:?}"),
            }
            marked += usize::from(got.not_sent.is_some());
            unmarked += usize::from(got.not_sent.is_none() && got.answer.is_error);
            ran_all += times;
        }
    }
    assert!(
        marked > 100 && ran_all > 100 && unmarked > 10,
        "{marked} {ran_all} {unmarked}"
    );
}
