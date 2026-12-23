//! `process.stdout` and `process.stderr`, as start and the commands write them.

use std::sync::Arc;

/// One output stream. A test keeps what is written.
pub trait Stream: Send + Sync {
    /// An error is an output that is closed: a run stops at the first one.
    fn write(&self, text: &str) -> std::io::Result<()>;
    fn is_tty(&self) -> bool;
    fn columns(&self) -> Option<u64>;
    fn rows(&self) -> Option<u64>;
    /// The device of a terminal, so that two streams of one terminal share a count of rows; None: its own.
    fn device(&self) -> Option<u64>;
}

#[derive(Clone)]
pub struct Io {
    pub stdout: Arc<dyn Stream>,
    pub stderr: Arc<dyn Stream>,
}

impl Io {
    /// The streams of this process.
    pub fn own() -> Io {
        todo!()
    }
}
