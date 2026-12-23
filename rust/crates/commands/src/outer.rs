//! What stands around every command: a standard output that cannot be written, and a panic.

use std::future::Future;
use std::io::{self, ErrorKind};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};

use ksp_base::js;
use ksp_base::traits::Boxed;
use ksp_start::io::Stream;
use ksp_start::signals::{ProcessSignals, Signal};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::broadcast;

/// None when the future panicked. The panic hook of the program has said so; what the panic said is never printed.
/// The caller then ends what the future held, as Node does at an error that nothing caught.
pub(crate) async fn caught<F: Future>(work: F) -> Option<F::Output> {
    let work = pin!(work);
    Caught(work).await
}

struct Caught<'a, F>(Pin<&'a mut F>);

impl<F: Future> Future for Caught<'_, F> {
    type Output = Option<F::Output>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        match catch_unwind(AssertUnwindSafe(|| self.0.as_mut().poll(context))) {
            Ok(Poll::Ready(output)) => Poll::Ready(Some(output)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(_) => Poll::Ready(None),
        }
    }
}

/// Standard output, which keeps the first error that is not that of a closed pipe: a full disk must not cut what a
/// command writes in silence.
pub(crate) struct Watched {
    stream: Arc<dyn Stream>,
    failed: Mutex<Option<String>>,
}

impl Watched {
    pub(crate) fn new(stream: Arc<dyn Stream>) -> Arc<Watched> {
        Arc::new(Watched {
            stream,
            failed: Mutex::default(),
        })
    }

    pub(crate) fn failed(&self) -> Option<String> {
        self.failed.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Stream for Watched {
    fn write(&self, text: &str) -> io::Result<()> {
        let written = self.stream.write(text);
        if let Err(error) = &written
            && error.kind() != ErrorKind::BrokenPipe
        {
            let said = js::system_error(error, "write", &[]);
            self.failed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_or_insert(said);
        }
        written
    }

    fn is_tty(&self) -> bool {
        self.stream.is_tty()
    }

    fn columns(&self) -> Option<u64> {
        self.stream.columns()
    }

    fn rows(&self) -> Option<u64> {
        self.stream.rows()
    }

    fn device(&self) -> Option<u64> {
        self.stream.device()
    }
}

/// What ends a command that a SIGINT from outside ends in Node, with no handler of its own: the exit code is that of a
/// shell for a program that the signal killed.
pub(crate) const INTERRUPTED: i32 = 130;

/// Ends at the next SIGINT: of the signals that are heard already, or of this process. It hears from the call on.
pub(crate) fn interrupted(signals: Option<&ProcessSignals>) -> Result<Boxed<'static, ()>, String> {
    if let Some(signals) = signals {
        let mut heard = signals.subscribe();
        return Ok(Box::pin(async move {
            loop {
                match heard.recv().await {
                    Ok(Signal::Interrupt) => return,
                    Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
                    _ => {}
                }
            }
        }));
    }
    let mut heard = signal(SignalKind::interrupt()).map_err(|error| error.to_string())?;
    Ok(Box::pin(async move {
        heard.recv().await;
    }))
}
