//! src/kinds/ssh/password-login.js: a login with a saved password (`passwordEnv`) for each ssh that ksproxy opens with
//! one. The texts are in `ksp_base::login_texts`.
//!
//! A way is what a login goes to: `{ name, host, options, passwordEnv }`, `name` being what the lines and the questions
//! say (the target, or the tunnel of a target), never the host.

use crate::master::open_once;
use ksp_base::Env;
use ksp_base::login_texts::refused_by_server;
use ksp_base::traits::{AskLogin, Master, MasterOpen, OpenFailed, PasswordLogin};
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
                late: false,
            })
        }
    }
}
