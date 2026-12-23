//! src/web/main.js and page-process.js: the page process itself. It reads the lines that start sends on standard input,
//! serves the page with a new key, and writes its address once on standard output. When start ends, also by kill -9, its
//! end of the pipe closes, and the page ends at once.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use ksp_base::paths::random_bytes;
use ksp_base::traits::{Boxed, Kinds};
use ksp_base::{Env, js};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::page_files::{PageFile, page_files};
use crate::process::{Lines, MAX_LINE, parse_line};
use crate::state::{Options, State};
use crate::tester_route::{Asker, Limits, Sender, SystemClock, TestState};

/// What the page server is started with.
pub(crate) struct Setup {
    pub key: String,
    pub files: &'static [PageFile],
    pub state: Arc<State>,
    pub asker: Arc<Asker>,
}

/// A page server that runs; its drop closes it.
pub(crate) struct Serving {
    pub port: u16,
    pub server: Box<dyn Send>,
}

/// Starts the page server; None when it cannot.
pub(crate) type Start = Box<dyn FnOnce(Setup) -> Boxed<'static, Option<Serving>> + Send>;

// A new key of the page: 32 random bytes as 64 hex characters.
fn new_key() -> Option<String> {
    let bytes = random_bytes(32).ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

// Takes the lines of start until the input ends or fails: an answer of a rule test goes to the asker of the test, every
// other one to the state. One that the state cannot take is dropped.
async fn hear(mut input: impl AsyncRead + Unpin, state: &State, asker: &Asker) {
    let mut lines = Lines::new(MAX_LINE);
    let mut buffer = vec![0; 8192];
    while let Ok(read) = input.read(&mut buffer).await {
        if read == 0 {
            break;
        }
        lines.take(buffer.get(..read).unwrap_or_default(), &mut |text| {
            let Some(line) = parse_line(text) else {
                return;
            };
            match line.get("tested") {
                Some(tested) => asker.answer(tested),
                None => {
                    let line = Value::Object(line);
                    catch_unwind(AssertUnwindSafe(|| state.told(&line))).ok();
                }
            }
        });
    }
}

// Ends the writer when the run ends.
struct Writer(JoinHandle<()>);

impl Drop for Writer {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Runs the page until its input ends or its output fails: 0; 1 when the server cannot start, and start then sees no
/// address. It needs a runtime.
pub(crate) async fn run<I, O>(env: Env, kinds: Kinds, input: I, mut output: O, start: Start) -> i32
where
    I: AsyncRead + Unpin,
    O: AsyncWrite + Unpin + Send + 'static,
{
    let Some(key) = new_key() else {
        return 1;
    };
    let kinds = Arc::new(kinds);
    let state = Arc::new(State::new(env, Arc::clone(&kinds), Options::default()));
    let (lines, mut waiting) = mpsc::unbounded_channel::<String>();
    let (broken, mut failed) = oneshot::channel();
    let _writer = Writer(tokio::spawn(async move {
        while let Some(line) = waiting.recv().await {
            if output.write_all(line.as_bytes()).await.is_err() || output.flush().await.is_err() {
                broken.send(()).ok();
                return;
            }
        }
    }));
    let write = lines.clone();
    let send: Sender = Arc::new(move |line: &Value| {
        write.send(js::stringify(line) + "\n").ok();
    });
    let asker = Arc::new(Asker::new(
        kinds,
        send,
        Arc::clone(&state) as Arc<dyn TestState>,
        Limits::default(),
        Arc::new(SystemClock),
    ));
    let heard = hear(input, &state, &asker);
    tokio::pin!(heard);
    let setup = Setup {
        key: key.clone(),
        files: page_files(),
        state: Arc::clone(&state),
        asker: Arc::clone(&asker),
    };
    let serving = tokio::select! {
        biased;
        () = &mut heard => return 0,
        _ = &mut failed => return 0,
        serving = start(setup) => serving,
    };
    let Some(serving) = serving else {
        return 1;
    };
    let ready = json!({"ready": {"port": serving.port, "key": key}});
    lines.send(js::stringify(&ready) + "\n").ok();
    tokio::select! {
        () = &mut heard => {}
        _ = &mut failed => {}
    }
    // The server closes, then the state stops reading.
    drop(serving.server);
    state.close();
    0
}

/// `runPage`: what the program does in place of its command line when `KSPROXY_PART` says `page`; the exit code.
///
/// It is not async: it listens, then locks the process ("The lock of the page" in rust/INTERFACES.md), and only then
/// makes its own runtime of one thread and reads. Landlock binds the calling thread and those it starts, so **no thread and no runtime may exist
/// when it is called.**
pub fn run_page(env: Env, kinds: Kinds) -> i32 {
    todo!()
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
