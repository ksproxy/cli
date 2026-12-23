//! src/listener-lines.js: what stands around the network listener. The checks before it listens, and the lines of the
//! terminal that runs it: those of its token, of the typed `new-token`, of the daily warning and of its events.

use crate::listen::{Address, Event, Tls, live_listener, own_interfaces, parse_listen, tls_acceptor};
use crate::token::{State, expiry_warning, new_token, token_path, token_state};
use ksp_base::traits::Hook;
use ksp_base::{Env, js, paths, trust};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;

#[cfg(test)]
mod tests;

pub const LISTEN: &str = "[listen] ";
/// The default time between two expiry warnings.
pub const WARN_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// A new token is printed only on a terminal, never into a file or a pipe such as tee.
pub const NO_TERMINAL: &str = "a new token is shown only on a terminal";
const NO_TERMINAL_START: &str =
    "a new token is shown only on a terminal: run this expose once with its output on a terminal";

/// The time in milliseconds since 1970.
pub type Now = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The URL of a project that the terminal prints: /mcp for the default, /p/NAME/mcp for a project, on the first bound
/// HOST:PORT that has no zone. Only a link-local IPv6 address has one; when every address is link-local, the first is
/// used, its % written %25 as a URL needs it.
pub fn project_url(scheme: &str, bound: &[String], project: Option<&str>) -> String {
    let address = bound.iter().find(|text| !text.contains('%')).cloned();
    let address = address.unwrap_or_else(|| {
        bound
            .first()
            .map_or_else(String::new, |first| first.replacen('%', "%25", 1))
    });
    let path = project.map_or_else(|| "/mcp".to_owned(), |name| format!("/p/{name}/mcp"));
    format!("{scheme}://{address}{path}")
}

/// What `expose` was asked to listen with.
pub struct Plan {
    /// Each value of `--listen`.
    pub listen: Vec<String>,
    /// `--tls-cert` and `--tls-key`.
    pub tls: Option<(String, String)>,
    pub new_token: bool,
}

/// The TLS files, read into memory, which make a TLS server together. Each is read with pipes, so that it may come from
/// a process substitution such as `<(pass show ...)`, and a named pipe, a device or a file over 4 MiB is refused.
pub fn read_tls(files: Option<&(String, String)>) -> Result<Option<Tls>, String> {
    let Some((cert, key)) = files else {
        return Ok(None);
    };
    let read = |file: &str, flag: &str| {
        trust::read_limited_file(file, true, trust::MAX_FILE_BYTES).map_err(|error| {
            let why = match error {
                trust::ReadError::File(problem) => format!(": {}", problem.0),
                trust::ReadError::System(..) => String::new(),
            };
            format!("{flag}: cannot read {file}{why}")
        })
    };
    let tls = Tls {
        cert: read(cert, "--tls-cert")?,
        key: read(key, "--tls-key")?,
    };
    tls_acceptor(&tls).map_err(|error| format!("--tls-cert and --tls-key cannot be used together: {error}"))?;
    Ok(Some(tls))
}

// The text when the token stops the start: a file that cannot be read unless it is replaced, and a new token with no
// terminal to show it on.
fn token_problem(plan: &Plan, env: &Env, now: i64, terminal: bool) -> Result<(), String> {
    let state = token_state(env, now);
    if !plan.new_token && matches!(state, State::Unreadable) {
        return Err(format!(
            "cannot read {}: run expose with --new-token to replace it",
            token_path(env)?
        ));
    }
    if (plan.new_token || !matches!(state, State::Ok(_))) && !terminal {
        return Err(NO_TERMINAL_START.to_owned());
    }
    Ok(())
}

/// The checks before the listener listens, in order: the addresses, the TLS files, another listener and the token. The
/// first failure stops.
pub fn check_listen(plan: &Plan, env: &Env, now: i64, terminal: bool) -> Result<(Vec<Address>, Option<Tls>), String> {
    let interfaces = own_interfaces();
    let addresses = plan
        .listen
        .iter()
        .map(|text| parse_listen(text, &interfaces))
        .collect::<Result<Vec<_>, _>>()?;
    let tls = read_tls(plan.tls.as_ref())?;
    if let Some(pid) = live_listener(env) {
        return Err(format!("another ksproxy expose is listening (pid {pid})"));
    }
    token_problem(plan, env, now, terminal)?;
    Ok((addresses, tls))
}

/// The lines of one terminal for its listener. No `Debug`: the lines that it writes hold the token.
#[derive(Clone)]
pub struct TerminalLines {
    /// The root environment, for the token.
    pub env: Env,
    pub now: Now,
    pub terminal: bool,
    pub scheme: &'static str,
    /// The names, None for the default, in the order shown.
    pub projects: Vec<Option<String>>,
    /// Writes a line.
    pub show: Hook,
    /// Writes a line of an error.
    pub complain: Hook,
}

/// The warning of a token that expires soon, while it lives.
pub struct ExpiryWatch(JoinHandle<()>);

impl Drop for ExpiryWatch {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl TerminalLines {
    fn say(&self, line: &str) {
        (self.show)(&format!("{LISTEN}{line}"));
    }

    // Each project by its name and URL.
    fn servers<'a>(&'a self, bound: &'a [String]) -> impl Iterator<Item = (&'a str, String)> {
        self.projects.iter().map(move |project| {
            let url = project_url(self.scheme, bound, project.as_deref());
            (project.as_deref().unwrap_or(paths::PROJECT_DEFAULT), url)
        })
    }

    // A new token, and for each project the line that an owner pastes on another machine.
    fn show_new_token(&self, bound: &[String]) -> Result<(), String> {
        let token = new_token(&self.env, (self.now)())?;
        self.say("a new token was made; it is shown only now");
        for (name, url) in self.servers(bound) {
            let token = token.as_str();
            (self.show)(&format!(
                "claude mcp add --transport http ksproxy-{name} {url} --header \"Authorization: Bearer {token}\""
            ));
        }
        Ok(())
    }

    fn warn(&self) {
        let at = (self.now)();
        let state = token_state(&self.env, at);
        if let Some(text) = state.record().and_then(|record| expiry_warning(record, at)) {
            self.say(&text);
        }
    }

    pub fn listening(&self, bound: &[String]) {
        self.say(&format!("listening on {} ({})", bound.join(", "), self.scheme));
    }

    /// The token of a listener that runs: a new one, shown once, when `wants_new` or when the one there lets nobody in,
    /// else the dates of the one there and the addresses. False when a new one is needed and the output is no terminal:
    /// the check before refused that, but the token can have been revoked or removed since, and then none is made.
    pub fn token(&self, bound: &[String], wants_new: bool) -> Result<bool, String> {
        match token_state(&self.env, (self.now)()) {
            State::Ok(record) if !wants_new => {
                let day = |time: &str| js::slice(time, 0, Some(10));
                self.say(&format!(
                    "token from {}, expires {}",
                    day(&record.created),
                    day(&record.expires)
                ));
                for (name, url) in self.servers(bound) {
                    self.say(&format!("{name}: {url}"));
                }
            }
            _ if !self.terminal => return Ok(false),
            _ => self.show_new_token(bound)?,
        }
        Ok(true)
    }

    /// Takes a line that the owner types in the terminal of the listener.
    pub fn typed(&self, bound: &[String], line: &str) {
        match js::trim(line) {
            "" => {}
            "new-token" if !self.terminal => (self.complain)(&format!("{LISTEN}{NO_TERMINAL}")),
            "new-token" => {
                if let Err(error) = self.show_new_token(bound) {
                    (self.complain)(&format!("{LISTEN}cannot make a new token: {error}"));
                }
            }
            _ => self.say("type new-token to replace the token"),
        }
    }

    pub fn on_event(&self, event: &Event) {
        match event {
            Event::Connected { from, client, .. } => self.say(&format!("{from} {client} connected")),
            Event::Refused { from, count } => {
                let tokens = if *count == 1 { "token" } else { "tokens" };
                self.say(&format!("refused {count} wrong {tokens} from {from}"));
            }
        }
    }

    /// The warning of a token that expires soon, now and every `every`, until the watch is dropped. It runs in the
    /// runtime that calls it.
    pub fn watch_expiry(&self, every: Duration) -> ExpiryWatch {
        self.warn();
        let lines = self.clone();
        ExpiryWatch(tokio::spawn(async move {
            let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
            loop {
                ticks.tick().await;
                lines.warn();
            }
        }))
    }
}
