//! A state folder with a live session, a link that notes what it is asked, and the audit log.

use super::Scratch;
use ksp_base::broker::{CallAnswer, NotSent, call_refusal};
use ksp_base::traits::{Boxed, CallOptions, Certainty, Reviewed, SessionLink, Stop};
use ksp_base::{Env, js};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::Duration;

pub struct World {
    pub dir: Scratch,
    pub env: Env,
    said: Mutex<Vec<String>>,
}

impl World {
    pub fn new(name: &str) -> World {
        let dir = Scratch::new(name);
        std::fs::create_dir_all(dir.at("st/session")).expect("the folder");
        std::fs::create_dir_all(dir.at("st/logs")).expect("the folder");
        let env = [
            ("PATH", std::env::var("PATH").expect("PATH")),
            ("HOME", dir.at("home")),
            ("KSPROXY_STATE_DIR", dir.at("st")),
            ("KSPROXY_CONFIG_DIR", dir.at("cfg")),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        World {
            dir,
            env,
            said: Mutex::default(),
        }
    }

    pub fn say(&self, line: &str) {
        self.said.lock().expect("the lock").push(line.to_owned());
    }

    pub fn said(&self) -> String {
        self.said.lock().expect("the lock").join("")
    }

    pub fn session_value(targets: Value) -> Value {
        json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-12-22T10:00:00.000Z", "targets": targets})
    }

    /// Writes a session of this process with these targets.
    pub fn session(&self, targets: Value) {
        self.write_session(&Self::session_value(targets));
    }

    pub fn write_session(&self, session: &Value) {
        self.dir.write("st/session/session.json", js::stringify(session));
    }

    /// What the fake kind shows of a call: the two streams that its program prints.
    pub fn output(&self, out: &str, err: &str) {
        self.dir.write("st/session/out", out);
        self.dir.write("st/session/err", err);
    }

    pub fn audit(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.dir.at("st/logs/audit.log")).unwrap_or_default();
        text.lines().map(|l| js::parse(l).expect("a line")).collect()
    }
}

/// A review that did not approve.
pub fn refused(short: &str) -> Reviewed {
    Reviewed::Not {
        short: short.to_owned(),
    }
}

/// An approval of the reviewer.
pub fn approved() -> Reviewed {
    Reviewed::Approved {
        certainty: Certainty::Sure,
        reason: "it only reads".to_owned(),
    }
}

/// Notes what it is asked and gives the answers that it was made with.
pub struct Link {
    pub answer: CallAnswer,
    pub review: Reviewed,
    /// The answer is that of `askCall` for a socket where nothing listens: it names the kind and the target.
    pub unheard: bool,
    pub calls: Mutex<Vec<Value>>,
    pub reviews: Mutex<Vec<Value>>,
}

impl Default for Link {
    fn default() -> Self {
        Link {
            answer: CallAnswer {
                answer: call_refusal("no session here", None),
                not_sent: None,
            },
            review: refused("review not available"),
            unheard: false,
            calls: Mutex::default(),
            reviews: Mutex::default(),
        }
    }
}

impl Link {
    /// Nothing listens on the call socket.
    pub fn unheard() -> Link {
        Link {
            unheard: true,
            ..Link::not_sent("the session did not answer", "session did not answer")
        }
    }

    pub fn not_sent(reason: &str, short: &str) -> Link {
        Link {
            answer: CallAnswer {
                answer: call_refusal(reason, None),
                not_sent: Some(NotSent {
                    reason: reason.to_owned(),
                    short: short.to_owned(),
                }),
            },
            ..Link::default()
        }
    }
}

impl SessionLink for Link {
    fn call<'a>(
        &'a self,
        socket: &'a str,
        request: &'a Value,
        wait: Duration,
        options: CallOptions<'a>,
    ) -> Boxed<'a, CallAnswer> {
        let asked = json!({"socket": socket, "request": request, "wait": wait.as_millis() as u64,
            "word": options.word, "acks": options.acks});
        self.calls.lock().expect("the lock").push(asked);
        let mut answer = self.answer.clone();
        if self.unheard {
            let target = options.word.zip(request["name"].as_str());
            answer.answer = call_refusal("the session did not answer", target);
        }
        Box::pin(async { answer })
    }

    fn review<'a>(
        &'a self,
        socket: &'a str,
        subject: &'a Value,
        _wait: Duration,
        _leave: Option<Stop>,
    ) -> Boxed<'a, Reviewed> {
        let asked = json!({"socket": socket, "subject": subject});
        self.reviews.lock().expect("the lock").push(asked);
        Box::pin(async { self.review.clone() })
    }
}

/// An output as standard output of tokio is: a write is taken at once, and that the client is gone shows only at a
/// later try, a moment after.
#[derive(Default)]
pub struct Late {
    first: Option<std::time::Instant>,
}

impl tokio::io::AsyncWrite for Late {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        self.first.get_or_insert_with(std::time::Instant::now);
        std::task::Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        if self.first.is_some_and(|at| at.elapsed() > Duration::from_millis(30)) {
            return std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()));
        }
        let waker = cx.waker().clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            waker.wake();
        });
        std::task::Poll::Pending
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}
