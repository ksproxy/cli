//! `lookedUpLogin` of src/kinds/ssh/password-login.js: the lookup before a login with a saved password, for a connection
//! that `start` does not open as a target (the first server of a tunnel, the tunnel of a cluster of the port forwards).
//! The part ssh runs the login itself; the texts are in `login_texts`.

use crate::Object;
use crate::traits::{Askpass, Stop};

/// The value of a secret and where it came from (`env`, `store`, `typed`, ...), for `way_out_of`. It has no `Debug`.
pub struct Found {
    pub value: String,
    pub from: String,
}

/// Why a lookup has no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotFound {
    pub error: String,
    /// The owner could not be asked for it.
    pub unasked: bool,
}

/// What a login with a saved password does next. It has no `Debug`: it can hold the value.
pub enum Next {
    /// Nothing is opened.
    Fail(String),
    /// One open with the value through the helper (`MasterOpen::login`).
    Value(Found),
    /// One open with the key alone, `batch`, as the value was not found; `key_alone_text` with this text says it when
    /// that fails.
    KeyAlone(String),
}

/// What a login is looked up for.
pub struct LookUp<'a> {
    pub askpass: &'a dyn Askpass,
    /// `{ name, host, options, passwordEnv }`.
    pub way: &'a Object,
    pub reconnect: bool,
    /// The connection has an identity file: it can be tried without the value.
    pub has_key: bool,
    pub stop: Option<&'a Stop>,
    /// Asked once the value is there: nothing opens after a stop.
    pub stopped: &'a (dyn Fn() -> bool + Send + Sync),
}

/// First the memory of the run (a server that refused the value, an ssh too old), then the value, whose error is the
/// failure as it is, then a stop. Without the value a connection with a key opens with the key alone at a reconnect, or
/// when the owner could not be asked; never after an answer.
pub async fn look_up_login(with: LookUp<'_>, value: impl Future<Output = Result<Found, NotFound>>) -> Next {
    if let Some(problem) = with.askpass.problem(with.way, with.reconnect) {
        return Next::Fail(problem);
    }
    let next = match value.await {
        Ok(found) => Next::Value(found),
        Err(missing) if with.has_key && (with.reconnect || missing.unasked) => Next::KeyAlone(missing.error),
        Err(missing) => return Next::Fail(missing.error),
    };
    if with.stop.is_some_and(|stop| *stop.borrow()) || (with.stopped)() {
        return Next::Fail("stopped".into());
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::AskLogin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::watch;

    const VALUE: &str = "correct horse 42";

    /// The memory of a run that knows one problem.
    struct Remembers(Option<&'static str>);

    impl Askpass for Remembers {
        fn login(&self, _: &str, _: &str, _: &str, _: bool) -> Result<Box<dyn AskLogin>, String> {
            Err("the ssh helper is closed".into())
        }
        fn problem(&self, _: &Object, reconnect: bool) -> Option<String> {
            self.0.filter(|_| !reconnect).map(str::to_owned)
        }
        fn worked(&self, _: &Object) {}
        fn failed(&self, _: &Object) {}
    }

    fn next(next: Next) -> String {
        match next {
            Next::Fail(why) => format!("fail: {why}"),
            Next::KeyAlone(why) => format!("key: {why}"),
            Next::Value(found) => format!("value: {} {}", found.value, found.from),
        }
    }

    #[tokio::test]
    async fn a_login_is_looked_up_after_the_memory_and_before_a_stop() {
        let looked = AtomicUsize::new(0);
        let there = || async {
            looked.fetch_add(1, Ordering::SeqCst);
            Ok(Found {
                value: VALUE.into(),
                from: "env".into(),
            })
        };
        let missing = |unasked| async move {
            Err(NotFound {
                error: "P is not set".into(),
                unasked,
            })
        };
        let way = Object::new();
        let with = |askpass, reconnect, has_key| LookUp {
            askpass,
            way: &way,
            reconnect,
            has_key,
            stop: None,
            stopped: &|| false,
        };
        let (failed, fresh) = (Remembers(Some("not tried")), Remembers(None));
        assert_eq!(
            next(look_up_login(with(&failed, false, true), there()).await),
            "fail: not tried"
        );
        assert_eq!(looked.load(Ordering::SeqCst), 0);
        let value = "value: correct horse 42 env";
        assert_eq!(next(look_up_login(with(&failed, true, true), there()).await), value);
        assert_eq!(next(look_up_login(with(&fresh, false, false), there()).await), value);
        // Without the value: the key alone at a reconnect and when the owner could not be asked, never after an answer.
        let not_set = "fail: P is not set";
        assert_eq!(
            next(look_up_login(with(&fresh, false, true), missing(false)).await),
            not_set
        );
        assert_eq!(
            next(look_up_login(with(&fresh, true, false), missing(true)).await),
            not_set
        );
        assert_eq!(
            next(look_up_login(with(&fresh, false, true), missing(true)).await),
            "key: P is not set"
        );
        assert_eq!(
            next(look_up_login(with(&fresh, true, true), missing(false)).await),
            "key: P is not set"
        );
        // A stop never opens, with the value or with the key alone.
        let (send, stop) = watch::channel(false);
        for (on, stopped) in [(true, false), (false, true)] {
            send.send_replace(on);
            let with = || LookUp {
                stop: Some(&stop),
                stopped: if stopped { &|| true } else { &|| false },
                ..with(&fresh, false, true)
            };
            assert_eq!(next(look_up_login(with(), there()).await), "fail: stopped");
            assert_eq!(next(look_up_login(with(), missing(true)).await), "fail: stopped");
            assert_eq!(next(look_up_login(with(), missing(false)).await), not_set);
        }
    }
}
