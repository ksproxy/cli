//! The signals of the process, for every command that runs until it is stopped.

use std::sync::Arc;

use ksp_base::started::Claim;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::input::Interrupt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Interrupt,
    Terminate,
    HangUp,
    /// The window of the terminal changed its size.
    Resize,
    /// The program goes on after a stop (`fg`): the full screen sets its modes and paints again.
    Continue,
}

// Room for the signals that a reader has not taken: a stop must not be pushed out by a storm of resizes.
const ROOM: usize = 256;

/// SIGINT, SIGTERM, SIGHUP, SIGWINCH and SIGCONT as one stream. It holds a `started::Claim`, so that the list of the started
/// programs leaves the stop signals to the command. **Drop** of the last clone gives the claim back.
#[derive(Clone)]
pub struct ProcessSignals(Arc<Listening>);

struct Listening {
    all: broadcast::Sender<Signal>,
    heard: JoinHandle<()>,
    _claim: Claim,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.heard.abort();
    }
}

impl ProcessSignals {
    /// Inside a runtime.
    pub fn listen() -> std::io::Result<ProcessSignals> {
        // First, so that no signal between the two ends the process.
        let claim = Claim::new();
        let mut interrupt = signal(SignalKind::interrupt())?;
        let mut terminate = signal(SignalKind::terminate())?;
        let mut hang_up = signal(SignalKind::hangup())?;
        let mut resize = signal(SignalKind::window_change())?;
        let mut go_on = signal(SignalKind::from_raw(libc::SIGCONT))?;
        let all = broadcast::Sender::new(ROOM);
        let into = all.clone();
        let heard = tokio::spawn(async move {
            loop {
                let heard = tokio::select! {
                    Some(()) = interrupt.recv() => Signal::Interrupt,
                    Some(()) = terminate.recv() => Signal::Terminate,
                    Some(()) = hang_up.recv() => Signal::HangUp,
                    Some(()) = resize.recv() => Signal::Resize,
                    Some(()) = go_on.recv() => Signal::Continue,
                    else => return,
                };
                // No reader is no failure.
                into.send(heard).ok();
            }
        });
        Ok(ProcessSignals(Arc::new(Listening {
            all,
            heard,
            _claim: claim,
        })))
    }

    /// Those that come from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<Signal> {
        self.0.all.subscribe()
    }

    /// As the signal itself: the quit of the full screen, and a Ctrl-C at a question.
    pub fn send(&self, signal: Signal) {
        self.0.all.send(signal).ok();
    }

    /// The `interrupt` of `Input::terminal`: it sends `Interrupt`.
    pub fn interrupt(&self) -> Interrupt {
        // The sender alone: a terminal that is kept holds no claim.
        let all = self.0.all.clone();
        Arc::new(move || {
            all.send(Signal::Interrupt).ok();
        })
    }
}
