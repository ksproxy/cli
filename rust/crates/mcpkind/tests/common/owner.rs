//! The owner of a browser login: the terminal of the run, which is asked and never answers, and the browser.

use super::http::Loopback;
use ksp_base::http::{Fetch, FetchRequest};
use ksp_base::opening_line::Exclusive;
use ksp_base::traits::{Boxed, OwnerTerminal, Stop, Turn, Typed, stopped};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A terminal whose questions wait until their stop: the opener answers through the callback.
#[derive(Default)]
pub struct Terminal {
    pub cannot_ask: bool,
    pub asked: AtomicUsize,
    pub notes: Mutex<Vec<String>>,
    pub turn: tokio::sync::Mutex<()>,
}

impl Exclusive for Terminal {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move { work(false) })
    }
}

struct Held<'a>(&'a Terminal, #[allow(dead_code)] tokio::sync::MutexGuard<'a, ()>);

impl Turn for Held<'_> {
    fn ask<'a>(&'a mut self, _: &'a str, stop: Option<Stop>) -> Boxed<'a, Typed> {
        self.0.asked.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            match stop {
                Some(stop) => stopped(stop).await,
                None => std::future::pending().await,
            }
            Typed::Cancelled
        })
    }

    fn note(&mut self, text: &str) {
        self.0.notes.lock().unwrap().push(text.to_owned());
    }

    fn ended(&self) -> bool {
        false
    }
}

impl OwnerTerminal for Terminal {
    fn can_ask(&self) -> bool {
        !self.cannot_ask
    }

    fn exclusive(&self, _: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        Box::pin(async { Box::new(Held(self, self.turn.lock().await)) as Box<dyn Turn + '_> })
    }

    fn note(&self, _: &str) {}

    fn ctrl_c_cancels<'a>(
        &'a self,
        _: Option<Stop>,
        _: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        work
    }

    fn lend_input(&self, _: Arc<dyn Fn() + Send + Sync>, _: Arc<dyn Fn() + Send + Sync>) {}

    fn stop(&self) {}

    fn stopped(&self) -> bool {
        false
    }
}

/// The browser: asks the address and follows the redirect back.
pub async fn follow(address: String) {
    let fetch = Loopback::default();
    let get = |url: String| async move {
        let request = FetchRequest {
            method: "GET",
            url: &url,
            headers: &[],
            body: None,
        };
        Loopback::default().fetch(request).await.expect("an answer")
    };
    let request = FetchRequest {
        method: "GET",
        url: &address,
        headers: &[],
        body: None,
    };
    let back = fetch
        .fetch(request)
        .await
        .expect("an answer")
        .header("location")
        .expect("a redirect");
    get(back).await;
}
