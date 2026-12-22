//! src/kinds/ssh/password-login.js: a login with a saved password (`passwordEnv`) for each ssh that ksproxy opens with
//! one. The texts are in `ksp_base::login_texts`.
//!
//! A way is what a login goes to: `{ name, host, options, passwordEnv }`, `name` being what the lines and the questions
//! say (the target, or the tunnel of a target), never the host.

use crate::master::open_once;
use ksp_base::Env;
use ksp_base::Object;
use ksp_base::login_texts::refused_by_server;
use ksp_base::traits::{AskLogin, Askpass, Master, MasterOpen, OpenFailed, PasswordLogin, Stop};
use serde_json::Value;
use std::time::Duration;

/// Ends the login on every way out.
struct Ends(Box<dyn AskLogin>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// One login with the value through the helper of the run. At a reconnect there is no terminal: any other question ends
/// the login. A login that cannot be made (the helper is closed, a value ssh cannot take) fails before anything runs.
///
/// A login that got the value and opened marks its server as right; one that got it and failed with a text of
/// `refused_by_server`, not at a stop, marks it as refused and names the secret, so that the caller can say how to
/// replace it. One that opened without the question names it as not used: the value was never tried.
pub(crate) async fn saved_password_login(
    open: &MasterOpen<'_>,
    with: PasswordLogin<'_>,
    limit: Duration,
    env: &Env,
) -> Result<Master, OpenFailed> {
    let text = |key: &str| with.way.get(key).and_then(Value::as_str).unwrap_or_default();
    let name = text("passwordEnv");
    let login = with.askpass.login(text("name"), name, with.value, !with.reconnect)?;
    let login = Ends(login);
    let opened = open_once(open, Some(login.0.as_ref()), limit, env).await;
    let result = login.0.result();
    match opened {
        Ok(pid) => {
            if result.given {
                with.askpass.worked(with.way);
            }
            let unused = (!result.asked).then(|| name.to_owned());
            Ok(Master {
                pid,
                unused_secrets: unused.into_iter().collect(),
            })
        }
        Err(error) => {
            let stopped = open.stop.as_ref().is_some_and(|stop| *stop.borrow());
            let refused = result.given && !stopped && refused_by_server(&error, name);
            if refused {
                with.askpass.failed(with.way);
            }
            Err(OpenFailed {
                error,
                gave_secret: refused.then(|| name.to_owned()),
            })
        }
    }
}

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

/// `lookedUpLogin`, for a connection that `start` does not open as a target (the first server of a tunnel, the tunnel of
/// a cluster of the port forwards): first the memory of the run (a server that refused the value, an ssh too old), then
/// the value, whose error is the failure as it is, then a stop. Without the value a connection with a key opens with the
/// key alone at a reconnect, or when the owner could not be asked; never after an answer.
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
