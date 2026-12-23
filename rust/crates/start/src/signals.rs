//! The signals of the process, for every command that runs until it is stopped.

use std::sync::Arc;

use ksp_base::traits::Hook;
use tokio::sync::broadcast;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Interrupt,
    Terminate,
    HangUp,
    /// The window of the terminal changed its size.
    Resize,
}

/// SIGINT, SIGTERM, SIGHUP and SIGWINCH as one stream. It holds a `started::Claim`, so that the list of the started
/// programs leaves the stop signals to the command. **Drop** of the last clone gives the claim back.
#[derive(Clone)]
pub struct ProcessSignals(Arc<()>);

impl ProcessSignals {
    pub fn listen() -> std::io::Result<ProcessSignals> {
        todo!()
    }

    /// Those that come from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<Signal> {
        todo!()
    }

    /// As the signal itself: the quit of the full screen, and a Ctrl-C at a question.
    pub fn send(&self, signal: Signal) {
        todo!()
    }

    /// The `interrupt` of `Input::terminal`: it sends `Interrupt`.
    pub fn interrupt(&self) -> Hook {
        todo!()
    }
}
