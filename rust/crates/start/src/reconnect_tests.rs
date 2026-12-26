//! The server side of a reconnect (in src/start.js), with a stand-in run behind the control socket.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use ksp_base::traits::Boxed;
use ksp_wire::control::{Asked, Message, ask_control};

async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), work)
        .await
        .expect("no answer")
}

/// A socket in a folder of its own, at a short path also on a Mac.
struct Socket(String);

impl Socket {
    fn new() -> Socket {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let folder = format!("/tmp/ksrs-{}-{}", tmp_names::tag(), NEXT.fetch_add(1, Ordering::SeqCst));
        std::fs::create_dir_all(&folder).unwrap();
        Socket(folder)
    }
    fn path(&self) -> String {
        format!("{}/s", self.0)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Stand {
    stopping: bool,
    // What `target` answers: None for a name that is not selected.
    said: Option<(String, Vec<String>, bool)>,
    fails: bool,
    // A stop comes while the target or the port is connected again.
    stops: bool,
    stopped: std::sync::atomic::AtomicBool,
    asked: Mutex<Vec<String>>,
}

impl Run for Stand {
    fn ready(&self) -> Boxed<'_, bool> {
        Box::pin(async move { !self.stopping })
    }

    fn stopping(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    fn port(&self, name: &str, send: Reply) -> Option<Boxed<'static, Vec<Message>>> {
        self.asked.lock().unwrap().push(format!("port {name}"));
        self.stopped.store(self.stops, Ordering::SeqCst);
        (name == "admin-ui").then(|| {
            Box::pin(async move {
                send(&Message::Wait);
                vec![
                    Message::Line("fwd admin-ui UP on 127.0.0.1:15433".into()),
                    Message::End(true),
                ]
            }) as Boxed<'static, Vec<Message>>
        })
    }

    fn target(&self, name: &str, send: Reply) -> Result<Boxed<'static, Done>, String> {
        self.asked.lock().unwrap().push(format!("target {name}"));
        let Some((said, earlier, open)) = self.said.clone() else {
            return Err(format!("{name} is not part of the running session"));
        };
        let fails = self.fails;
        self.stopped.store(self.stops, Ordering::SeqCst);
        Ok(Box::pin(async move {
            send(&Message::Wait);
            assert!(!fails, "a step failed");
            Done {
                label: "ssh".into(),
                said,
                earlier,
                open,
            }
        }))
    }
}

fn up() -> Stand {
    Stand {
        said: Some(("UP".into(), Vec::new(), true)),
        ..Stand::default()
    }
}

async fn asked(stand: Stand, name: &str) -> (Vec<Message>, Asked) {
    let socket = Socket::new();
    let server = control_server(&socket.path(), reconnect(Arc::new(stand))).unwrap();
    let mut got = Vec::new();
    let result = within(ask_control(&socket.path(), name, |message| {
        got.push(message);
        true
    }))
    .await;
    within(server.close()).await;
    (got, result)
}

fn line(text: &str) -> Message {
    Message::Line(text.into())
}

#[tokio::test]
async fn a_target_left_open_says_its_earlier_warnings_first_and_ends_with_0() {
    let stand = Stand {
        said: Some((
            "WARN calls are off".into(),
            vec!["review is off".into(), "x".repeat(3000)],
            true,
        )),
        ..Stand::default()
    };
    let (got, result) = asked(stand, "web1").await;
    assert_eq!(result, Asked::End(true));
    let long = format!("ssh web1 WARN {}…", "x".repeat(2000 - 15));
    assert_eq!(
        got,
        [
            Message::Wait,
            Message::Error("ssh web1 WARN review is off".into()),
            Message::Error(long),
            line("ssh web1 WARN calls are off"),
        ]
    );
}

#[tokio::test]
async fn a_target_left_closed_ends_with_1_without_the_earlier_warnings() {
    let stand = Stand {
        said: Some(("SKIPPED no".into(), vec!["left out".into()], false)),
        ..Stand::default()
    };
    let (got, result) = asked(stand, "web1").await;
    assert_eq!(
        (got, result),
        (vec![Message::Wait, line("ssh web1 SKIPPED no")], Asked::End(false))
    );
}

#[tokio::test]
async fn a_name_that_is_refused_gets_its_error_and_1() {
    let (got, result) = asked(Stand::default(), "db9").await;
    let error = Message::Error("db9 is not part of the running session".into());
    assert_eq!((got, result), (vec![error], Asked::End(false)));
}

#[tokio::test]
async fn a_port_of_the_owner_is_reconnected_by_its_own_way() {
    let (got, result) = asked(up(), "admin-ui").await;
    assert_eq!(result, Asked::End(true));
    assert_eq!(got, [Message::Wait, line("fwd admin-ui UP on 127.0.0.1:15433")]);
}

#[tokio::test]
async fn a_stop_before_the_sessions_are_ready_does_nothing_and_closes() {
    let stand = Arc::new(Stand { stopping: true, ..up() });
    let sent = Arc::new(AtomicUsize::new(0));
    let count = sent.clone();
    let send: Reply = Arc::new(move |_| count.fetch_add(1, Ordering::SeqCst) == 0);
    assert!(within(reconnect(stand.clone())("web1".into(), send)).await);
    assert_eq!(sent.load(Ordering::SeqCst), 0);
    assert!(stand.asked.lock().unwrap().is_empty());
    let (got, result) = asked(Stand { stopping: true, ..up() }, "web1").await;
    assert_eq!((got, result), (Vec::new(), Asked::Closed));
}

// `start` spawns each call and gives false for one that failed; the socket answers 1 for that, and for a panic.
#[tokio::test]
async fn a_reconnect_that_fails_inside_ends_with_1() {
    let failing = || Stand { fails: true, ..up() };
    let (got, result) = asked(failing(), "web1").await;
    assert_eq!((got, result), (vec![Message::Wait], Asked::End(false)));
    let socket = Socket::new();
    let failed: Reconnect = Arc::new(|_, _| Box::pin(async { false }));
    let server = control_server(&socket.path(), failed).unwrap();
    let result = within(ask_control(&socket.path(), "web1", |_| true)).await;
    assert_eq!(result, Asked::End(false));
    within(server.close()).await;
}

#[tokio::test]
async fn a_control_socket_that_cannot_be_made_is_an_error() {
    let handle = reconnect(Arc::new(up()));
    assert!(control_server("/nowhere/at/all/s", handle).is_err());
}

#[tokio::test]
async fn a_reconnect_that_a_stop_cut_sends_nothing_and_the_command_sees_the_connection_close() {
    for name in ["web1", "admin-ui"] {
        let stand = Stand { stops: true, ..up() };
        let (got, result) = asked(stand, name).await;
        assert_eq!((got, result), (vec![Message::Wait], Asked::Closed), "{name}");
    }
}
