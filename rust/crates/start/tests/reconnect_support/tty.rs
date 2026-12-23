//! A terminal on fake streams (`fakeTty` with `makeTerminal` of the JavaScript): what is asked is written into the
//! standard error of the start, and a test types the answer.

#![allow(dead_code)]

use std::any::Any;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ksp_base::traits::{Boxed, OwnerTerminal};
use ksp_secrets::cleared::Cleared;
use ksp_secrets::terminal::{Console, Keys, Terminal};
use ksp_start::io::Stream;
use ksp_start::signals::{ProcessSignals, Signal};
use tokio::sync::mpsc;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

type Typed = Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<Vec<u8>>>>;

/// What the test keeps of the terminal.
pub struct Tty {
    send: mpsc::UnboundedSender<Vec<u8>>,
    typed: Typed,
    /// Each raw mode that was set, and whether it is still on.
    pub raws: Arc<AtomicUsize>,
    pub raw: Arc<AtomicBool>,
    pub interrupts: Arc<AtomicUsize>,
    /// A question of this text is answered with Enter until the start is ready.
    pub enter_at: Mutex<Option<&'static str>>,
    pub ready: AtomicBool,
    pub is_tty: bool,
    /// Called with each text that is written to the terminal, after it was written.
    pub on_write: Mutex<Option<OnWrite>>,
}

pub type OnWrite = Box<dyn Fn(&str) + Send + Sync>;

impl Tty {
    pub fn new(is_tty: bool) -> Arc<Tty> {
        let (send, typed) = mpsc::unbounded_channel();
        Arc::new(Tty {
            send,
            typed: Arc::new(tokio::sync::Mutex::new(typed)),
            raws: Arc::default(),
            raw: Arc::default(),
            interrupts: Arc::default(),
            enter_at: Mutex::new(None),
            ready: AtomicBool::new(false),
            is_tty,
            on_write: Mutex::new(None),
        })
    }

    pub fn types(&self, keys: &str) {
        self.send.send(keys.as_bytes().to_vec()).expect("typed");
    }

    /// The terminal of the start, which writes to `err`; a Ctrl-C at a question outside a scope is a SIGINT.
    pub fn terminal(self: &Arc<Self>, err: Arc<dyn Stream>, signals: ProcessSignals) -> Arc<dyn OwnerTerminal> {
        Arc::new(Terminal::with(Arc::new(Faked {
            tty: self.clone(),
            err,
            signals: Some(signals),
        })))
    }
}

struct Faked {
    tty: Arc<Tty>,
    err: Arc<dyn Stream>,
    signals: Option<ProcessSignals>,
}

struct RawOff(Arc<AtomicBool>);

impl Drop for RawOff {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct FakeKeys(Typed);

impl Keys for FakeKeys {
    fn next(&mut self) -> Boxed<'_, io::Result<Cleared>> {
        Box::pin(async {
            let piece = self.0.lock().await.recv().await;
            Ok(Cleared::new(piece.unwrap_or_default()))
        })
    }

    fn end(&mut self) -> Vec<Cleared> {
        Vec::new()
    }
}

impl Console for Faked {
    fn is_terminal(&self) -> bool {
        self.tty.is_tty
    }
    fn raw(&self) -> io::Result<Box<dyn Any + Send>> {
        self.tty.raws.fetch_add(1, Ordering::SeqCst);
        self.tty.raw.store(true, Ordering::SeqCst);
        Ok(Box::new(RawOff(self.tty.raw.clone())))
    }
    fn keys(&self) -> io::Result<Box<dyn Keys>> {
        Ok(Box::new(FakeKeys(self.tty.typed.clone())))
    }
    fn write(&self, text: &str) {
        self.err.write(text).ok();
        if let Some(hook) = &*lock(&self.tty.on_write) {
            hook(text);
        }
        let asked = lock(&self.tty.enter_at).is_some_and(|question| text.contains(question));
        if asked && !self.tty.ready.load(Ordering::SeqCst) {
            self.tty.types("\r");
        }
    }
    fn interrupt(&self) {
        self.tty.interrupts.fetch_add(1, Ordering::SeqCst);
        if let Some(signals) = &self.signals {
            signals.send(Signal::Interrupt);
        }
    }
    fn hung_up(&self) -> Boxed<'_, ()> {
        Box::pin(std::future::pending())
    }
}
