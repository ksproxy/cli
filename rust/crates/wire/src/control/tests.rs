use super::*;
use crate::testing::{Dir, mode_of, names_in};
use std::sync::Mutex;
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Notify, mpsc};

const BAD: &str = "{\"error\":\"the request could not be read\"}\n";
const ASK: &str = "{\"reconnect\":\"web1\"}\n";
const LONG: Duration = Duration::from_secs(60);

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn line(text: impl Into<String>) -> Message {
    Message::Line(text.into())
}

struct World {
    dir: Dir,
    socket: String,
    server: ControlServer,
    calls: Arc<Mutex<Vec<String>>>,
}

fn serve_with<F>(work: impl Fn(String, ControlSend, Stop) -> F + Send + Sync + 'static, limit: Duration) -> World
where
    F: Future<Output = ()> + Send + 'static,
{
    let dir = Dir::new("control");
    let socket = dir.path("ctl");
    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let note = calls.clone();
    let handle: Handle = Arc::new(move |name, send, stop| {
        note.lock().unwrap().push(name.clone());
        Box::pin(work(name, send, stop))
    });
    let server = start_control_server(&socket, handle, limit).unwrap();
    World {
        dir,
        socket,
        server,
        calls,
    }
}

fn serve<F>(work: impl Fn(String, ControlSend, Stop) -> F + Send + Sync + 'static) -> World
where
    F: Future<Output = ()> + Send + 'static,
{
    serve_with(work, REQUEST_TIMEOUT)
}

async fn end(_: String, send: ControlSend, _: Stop) {
    send.send(&Message::End(true));
}

async fn connect(socket: &str, text: &str) -> UnixStream {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    stream.write_all(text.as_bytes()).await.ok();
    stream
}

async fn rest_of(stream: &mut UnixStream) -> String {
    let mut got = Vec::new();
    stream.read_to_end(&mut got).await.ok();
    String::from_utf8(got).unwrap()
}

async fn raw(socket: &str, text: &str) -> String {
    let mut got = String::new();
    connect(socket, text).await.read_to_string(&mut got).await.ok();
    got
}

async fn ask(socket: &str) -> (Asked, Vec<Message>) {
    let mut seen = Vec::new();
    let result = ask_control(socket, "web1", |message| {
        seen.push(message);
        true
    });
    (result.await, seen)
}

fn fake<F>(work: impl Fn(UnixStream) -> F + Send + 'static) -> (Dir, String)
where
    F: Future<Output = ()> + Send + 'static,
{
    let dir = Dir::new("control");
    let socket = dir.path("ctl");
    let listener = UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(work(stream));
        }
    });
    (dir, socket)
}

// A server that reads the request, writes the text, and waits until the client leaves; with `end` it ends its side.
fn says(text: impl Into<String>, end: bool) -> (Dir, String) {
    let text: Arc<str> = text.into().into();
    fake(move |mut stream| {
        let text = text.clone();
        async move {
            let mut request = vec![0; ASK.len()];
            stream.read_exact(&mut request).await.unwrap();
            assert_eq!(request, ASK.as_bytes());
            stream.write_all(text.as_bytes()).await.ok();
            if end {
                stream.shutdown().await.ok();
            }
            let mut rest = Vec::new();
            stream.read_to_end(&mut rest).await.ok();
            assert!(rest.is_empty(), "the client sends exactly the request line");
        }
    })
}

#[test]
fn the_limits() {
    assert_eq!(
        (
            MAX_CONTROL_REQUEST_BYTES,
            MAX_CONTROL_LINE_BYTES,
            MAX_CONTROL_CONNECTIONS
        ),
        (1024, 16384, 8)
    );
}

#[tokio::test]
async fn an_answer_arrives_in_order_and_the_socket_is_private() {
    let messages = [
        Message::Wait,
        Message::Login("http://127.0.0.1:1/x".into()),
        line("live web1 UP \u{1b}"),
        Message::Error("a reason".into()),
    ];
    let sent = messages.clone();
    let world = serve(move |name, send, _| {
        let sent = sent.clone();
        async move {
            for message in &sent {
                assert!(send.send(message));
                tokio::task::yield_now().await;
            }
            assert!(send.send(&Message::End(name == "web1")));
        }
    });
    assert_eq!(mode_of(&world.socket), 0o600);
    assert_eq!(ask(&world.socket).await, (Asked::End(true), messages.to_vec()));
    assert_eq!(ask_control(&world.socket, "web2", |_| true).await, Asked::End(false));
    let expected = "{\"wait\":\"passphrase\"}\n{\"login\":\"http://127.0.0.1:1/x\"}\n{\"line\":\"live web1 UP \\u001b\"}\n{\"error\":\"a reason\"}\n{\"end\":0}\n";
    assert_eq!(raw(&world.socket, ASK).await, expected);
    assert_eq!(*world.calls.lock().unwrap(), ["web1", "web2", "web1"]);
}

#[tokio::test]
async fn a_request_that_is_not_exactly_one_gets_one_error() {
    let world = serve(end);
    let padded = |spaces: usize| format!("{{\"reconnect\":\"web1\"{}}}\n", " ".repeat(spaces));
    let requests = [
        "{\"reconnect\":\"web 1\"}\n".to_owned(),
        "{\"reconnect\":\"Web1\"}\n".into(),
        "{\"reconnect\":\"\"}\n".into(),
        format!("{{\"reconnect\":\"{}\"}}\n", "a".repeat(32)),
        "{\"reconnect\":1}\n".into(),
        "{\"reconnect\":\"web1\",\"x\":1}\n".into(),
        "{\"x\":\"web1\"}\n".into(),
        "{}\n".into(),
        "[]\n".into(),
        "null\n".into(),
        "\"web1\"\n".into(),
        "not json\n".into(),
        "\n".into(),
        "x".repeat(MAX_CONTROL_REQUEST_BYTES + 1) + "\n",
        "x".repeat(MAX_CONTROL_REQUEST_BYTES + 1),
        "x".repeat(100_000),
        padded(MAX_CONTROL_REQUEST_BYTES - 20),
    ];
    for request in &requests {
        // The whole answer is read, also when more was sent than the server reads.
        let mut stream = connect(&world.socket, request).await;
        let mut got = String::new();
        stream.read_to_string(&mut got).await.unwrap();
        assert_eq!(got, BAD, "{}", &request[..request.len().min(40)]);
    }
    assert!(world.calls.lock().unwrap().is_empty());
    let whole = padded(MAX_CONTROL_REQUEST_BYTES - 21);
    assert_eq!(whole.len(), MAX_CONTROL_REQUEST_BYTES);
    assert_eq!(raw(&world.socket, &whole).await, "{\"end\":0}\n");
    // Only the first line is a request.
    assert_eq!(
        raw(&world.socket, &(ASK.to_owned() + "{\"reconnect\":\"web2\"}\n")).await,
        "{\"end\":0}\n"
    );
    assert_eq!(*world.calls.lock().unwrap(), ["web1", "web1"]);
}

#[tokio::test]
async fn a_request_in_pieces_is_read_once_its_line_is_whole() {
    let world = serve(end);
    let mut stream = connect(&world.socket, &ASK[..8]).await;
    tokio::time::sleep(ms(30)).await;
    assert!(world.calls.lock().unwrap().is_empty());
    stream.write_all(&ASK.as_bytes()[8..]).await.unwrap();
    let mut got = String::new();
    stream.read_to_string(&mut got).await.unwrap();
    assert_eq!(got, "{\"end\":0}\n");
}

#[tokio::test]
async fn a_client_without_a_whole_line_is_dropped() {
    let world = serve_with(end, ms(100));
    let mut stream = connect(&world.socket, "").await;
    let start = Instant::now();
    // The limit is for the whole line, whatever comes in between.
    while stream.write_all(b" ").await.is_ok() {
        assert!(start.elapsed() < LONG);
        tokio::time::sleep(ms(20)).await;
    }
    let world = serve_with(end, LONG);
    let mut stream = connect(&world.socket, "{\"reconnect\"").await;
    stream.shutdown().await.unwrap();
    let mut got = String::new();
    stream.read_to_string(&mut got).await.unwrap();
    assert_eq!(got, "");
    assert!(world.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_message_over_the_limit_is_not_sent_and_says_so() {
    let (tell, mut told) = mpsc::unbounded_channel();
    let empty = "{\"line\":\"\"}\n".len();
    let world = serve(move |_, send, _| {
        let tell = tell.clone();
        async move {
            let of = |bytes: usize| line("x".repeat(bytes - empty));
            let sent = [
                of(MAX_CONTROL_LINE_BYTES + 1),
                of(MAX_CONTROL_LINE_BYTES),
                line("after"),
            ]
            .map(|m| send.send(&m));
            tell.send(sent).unwrap();
            send.send(&Message::End(true));
        }
    });
    let (result, seen) = ask(&world.socket).await;
    assert_eq!((result, seen.len(), &seen[1]), (Asked::End(true), 2, &line("after")));
    assert_eq!(told.recv().await, Some([false, true, true]));
}

#[tokio::test]
async fn a_handler_that_fails_ends_with_1_and_harms_no_other() {
    let world = serve(async |name: String, send: ControlSend, _: Stop| {
        send.send(&line("before"));
        assert_ne!(name, "boom", "secret reason");
    });
    let mut seen = Vec::new();
    let mut note = |message| {
        seen.push(message);
        true
    };
    assert_eq!(ask_control(&world.socket, "boom", &mut note).await, Asked::End(false));
    // One that ends without an end leaves the connection to close.
    assert_eq!(ask_control(&world.socket, "quiet", &mut note).await, Asked::Closed);
    assert_eq!(seen, [line("before"), line("before")]);
    let dir = Dir::new("control");
    let handle: Handle = Arc::new(|_, _, _| panic!("before the first await"));
    let _server = start_control_server(&dir.path("s"), handle, LONG).unwrap();
    assert_eq!(ask(&dir.path("s")).await, (Asked::End(false), vec![]));
}

#[tokio::test]
async fn a_close_tells_the_handler_and_drops_the_connection() {
    let (tell, mut told) = mpsc::unbounded_channel();
    let world = serve(move |_, send, stop| {
        let tell = tell.clone();
        async move {
            tell.send("in").unwrap();
            ksp_base::traits::stopped(stop).await;
            // The connection goes with the close.
            while send.send(&line("too late")) {
                tokio::task::yield_now().await;
            }
            tell.send("ended").unwrap();
        }
    });
    let closing = async {
        assert_eq!(told.recv().await, Some("in"));
        world.server.close().await;
    };
    let (asked, ()) = tokio::join!(ask(&world.socket), closing);
    assert_eq!(asked.0, Asked::Closed);
    assert!(names_in(&world.dir.0).is_empty());
    assert_eq!(told.recv().await, Some("ended"));
    assert_eq!(ask(&world.socket).await, (Asked::Refused, vec![]));
}

// Node writes a message at once, so the close that comes right after it takes nothing back: the wait of a reconnect
// reaches its command also when the stop comes before the task of the connection ran again.
#[tokio::test]
async fn a_message_that_was_taken_before_a_close_reaches_the_client() {
    let (give, mut taken) = mpsc::unbounded_channel();
    let world = serve(move |_, send, stop| {
        let give = give.clone();
        async move {
            give.send(send).unwrap();
            ksp_base::traits::stopped(stop).await;
        }
    });
    let World {
        dir: _dir,
        socket,
        server,
        ..
    } = world;
    let mut client = connect(&socket, ASK).await;
    let send = taken.recv().await.unwrap();
    // One thread runs all of this: the drop wakes the server and the send wakes the connection, in this order, and
    // neither runs before this test waits.
    drop(server);
    assert!(send.send(&Message::Wait));
    assert_eq!(rest_of(&mut client).await, "{\"wait\":\"passphrase\"}\n");
    // What is sent once the stop is there goes nowhere.
    assert!(!send.send(&line("too late")));
}

#[tokio::test]
async fn a_server_that_is_dropped_ends() {
    let world = serve(async |_: String, send: ControlSend, stop: Stop| {
        send.send(&line("in"));
        ksp_base::traits::stopped(stop).await;
    });
    let World {
        dir, socket, server, ..
    } = world;
    let mut server = Some(server);
    let result = ask_control(&socket, "web1", |_| {
        server.take();
        true
    });
    assert_eq!(result.await, Asked::Closed);
    while !names_in(&dir.0).is_empty() {
        tokio::time::sleep(ms(5)).await;
    }
}

#[tokio::test]
async fn a_client_that_leaves_does_not_stop_the_handler() {
    let gate = Arc::new(Notify::new());
    let wait = gate.clone();
    let (tell, mut told) = mpsc::unbounded_channel();
    let world = serve(move |_, send, stop| {
        let (wait, tell) = (wait.clone(), tell.clone());
        async move {
            let first = send.send(&line("first"));
            wait.notified().await;
            while send.send(&line("again")) {
                tokio::task::yield_now().await;
            }
            tell.send((first, *stop.borrow())).unwrap();
        }
    });
    let mut stream = connect(&world.socket, ASK).await;
    stream.read_u8().await.unwrap();
    drop(stream);
    gate.notify_one();
    assert_eq!(told.recv().await, Some((true, false)));
}

#[tokio::test]
async fn a_client_that_does_not_read_is_dropped_after_the_end() {
    let (tell, mut told) = mpsc::unbounded_channel();
    let world = serve_with(
        move |_, send, _| {
            let tell = tell.clone();
            async move {
                // More than a socket holds; none of it waits for the client.
                let sent = (0..200).all(|_| send.send(&line("x".repeat(16_000))));
                tell.send(sent).unwrap();
            }
        },
        ms(300),
    );
    let mut held = Vec::new();
    for _ in 0..MAX_CONTROL_CONNECTIONS {
        held.push(connect(&world.socket, ASK).await);
        assert_eq!(told.recv().await, Some(true));
    }
    let start = Instant::now();
    while raw(&world.socket, "nope\n").await != BAD {
        assert!(start.elapsed() < LONG);
        tokio::time::sleep(ms(10)).await;
    }
    // One that reads gets all of it.
    assert_eq!(
        raw(&world.socket, ASK).await.len(),
        200 * (16_000 + "{\"line\":\"\"}\n".len())
    );
}

// The time for reading what is left starts with the end of the handler, not with the request.
#[tokio::test]
async fn a_long_handler_leaves_its_client_the_whole_time_to_read() {
    let world = serve_with(
        async |_: String, send: ControlSend, _: Stop| {
            tokio::time::sleep(ms(700)).await;
            (0..50).for_each(|_| assert!(send.send(&line("x".repeat(16_000)))));
        },
        ms(600),
    );
    let mut stream = connect(&world.socket, ASK).await;
    tokio::time::sleep(ms(900)).await;
    let mut got = Vec::new();
    stream.read_to_end(&mut got).await.unwrap();
    assert_eq!(got.len(), 50 * (16_000 + "{\"line\":\"\"}\n".len()));
}

#[tokio::test]
async fn clients_that_leave_while_the_handler_is_silent_give_their_place_back() {
    let world = serve(async |name: String, send: ControlSend, _: Stop| {
        if name == "web1" {
            std::future::pending::<()>().await;
        }
        send.send(&Message::End(true));
    });
    for n in 1..=MAX_CONTROL_CONNECTIONS {
        let stream = connect(&world.socket, ASK).await;
        while world.calls.lock().unwrap().len() < n {
            tokio::task::yield_now().await;
        }
        drop(stream);
    }
    let start = Instant::now();
    while ask_control(&world.socket, "web2", |_| true).await != Asked::End(true) {
        assert!(start.elapsed() < LONG);
    }
}

#[tokio::test]
async fn nothing_is_sent_after_the_handler_ended() {
    let (tell, mut told) = mpsc::unbounded_channel();
    let world = serve_with(
        move |_, send, _| {
            let tell = tell.clone();
            async move {
                (0..200).for_each(|_| assert!(send.send(&line("x".repeat(16_000)))));
                tell.send(send).unwrap();
            }
        },
        LONG,
    );
    // The client does not read, so its connection is still there.
    let _held = connect(&world.socket, ASK).await;
    let send = told.recv().await.unwrap();
    tokio::time::sleep(ms(50)).await;
    assert!(!send.send(&line("late")));
}

#[tokio::test]
async fn at_most_8_connections_are_open_at_once() {
    let world = serve_with(end, LONG);
    let mut idle = Vec::new();
    for _ in 0..MAX_CONTROL_CONNECTIONS {
        idle.push(connect(&world.socket, "").await);
    }
    assert_eq!(raw(&world.socket, ASK).await, "");
    assert_eq!(ask(&world.socket).await, (Asked::Closed, vec![]));
    idle.pop();
    let start = Instant::now();
    while raw(&world.socket, ASK).await != "{\"end\":0}\n" {
        assert!(start.elapsed() < LONG);
    }
}

#[tokio::test]
async fn an_old_file_is_replaced_and_a_missing_folder_is_an_error() {
    let dir = Dir::new("control");
    let socket = dir.path("ctl");
    std::fs::write(&socket, "old").unwrap();
    let start = |socket: &str| start_control_server(socket, Arc::new(|n, s, t| Box::pin(end(n, s, t))), LONG);
    // A file that nothing listens on.
    assert_eq!(ask(&socket).await, (Asked::Refused, vec![]));
    let server = start(&socket).unwrap();
    assert_eq!(ask(&socket).await, (Asked::End(true), vec![]));
    server.close().await;
    assert_eq!(ask(&socket).await, (Asked::Refused, vec![]));
    assert!(start(&dir.path("none/ctl")).err().unwrap().contains("EACCES"));
}

#[tokio::test]
async fn an_answer_of_another_shape_ends_as_closed() {
    let bad = [
        "{\"other\":1}",
        "{\"wait\":\"other\"}",
        "{\"wait\":1}",
        "{\"login\":1}",
        "{\"line\":1}",
        "{\"error\":null}",
        "{\"end\":2}",
        "{\"end\":\"0\"}",
        "{\"end\":true}",
        "{\"line\":\"a\",\"end\":0}",
        "[]",
        "null",
        "7",
        "not json",
        "{}",
        "",
    ];
    let fine = line("fine");
    for text in bad {
        let (_dir, socket) = says(format!("{{\"line\":\"fine\"}}\n{text}\n{{\"end\":0}}\n"), false);
        assert_eq!(ask(&socket).await, (Asked::Closed, vec![fine.clone()]), "{text}");
    }
    let empty = "{\"line\":\"\"}\n".len();
    let long = |bytes: usize| format!("{{\"line\":\"{}\"}}\n{{\"end\":1}}\n", "x".repeat(bytes - empty));
    let (_dir, socket) = says(long(MAX_CONTROL_LINE_BYTES), false);
    assert_eq!(ask(&socket).await.0, Asked::End(false));
    // One that is too long, and one that never ends while the server stays: the client ends it.
    for text in [long(MAX_CONTROL_LINE_BYTES + 1), "y".repeat(MAX_CONTROL_LINE_BYTES)] {
        let (_dir, socket) = says(text, false);
        assert_eq!(ask(&socket).await, (Asked::Closed, vec![]));
    }
}

#[tokio::test]
async fn an_answer_without_its_end_is_closed_and_nothing_after_an_end_is_read() {
    let a = vec![line("a")];
    for text in ["{\"line\":\"a\"}\n", "{\"line\":\"a\"}\n{\"end\":0}"] {
        let (_dir, socket) = says(text, true);
        assert_eq!(ask(&socket).await, (Asked::Closed, a.clone()));
    }
    let (_dir, socket) = says("{\"end\":0}\n{\"line\":\"late\"}\n", false);
    assert_eq!(ask(&socket).await, (Asked::End(true), vec![]));
    let (_dir, socket) = says("{\"end\":0.0}\n", false);
    assert_eq!(ask(&socket).await, (Asked::End(true), vec![]));
    // A connection that breaks after the connect is closed, not refused.
    let (_dir, socket) = fake(|stream| async move { drop(stream) });
    assert_eq!(ask(&socket).await, (Asked::Closed, vec![]));
}

#[tokio::test]
async fn a_message_that_the_command_cannot_take_ends_the_answer() {
    let (_dir, socket) = says("{\"line\":\"a\"}\n{\"login\":\"x\"}\n{\"line\":\"late\"}\n", false);
    let mut seen = Vec::new();
    let result = ask_control(&socket, "web1", |message| {
        seen.push(message.clone());
        !matches!(message, Message::Login(_))
    });
    assert_eq!(result.await, Asked::Closed);
    assert_eq!(seen, [line("a"), Message::Login("x".into())]);
}
