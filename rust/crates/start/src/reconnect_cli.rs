//! src/reconnect-cli.js: `ksproxy reconnect`.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use ksp_base::projects::{LiveSession, live_sessions};
use ksp_base::text::sanitize_for_terminal;
use ksp_base::traits::Kinds;
use ksp_base::{Env, checks, js, paths};
use ksp_inventory::projects::{every_credential, other_inventories};
use ksp_mcpkind::browser_login::open_browser;
use ksp_mcpkind::oauth_http::login_url_problem;
use ksp_wire::control::{Asked, Message, ask_control};
use serde_json::Value;

use crate::io::{Io, Stream};
use crate::targets::without_variables;

pub const RECONNECT_USAGE: &str = "usage: ksproxy reconnect [--project NAME] TARGET";

/// What `takeProject` gave.
pub struct Reconnect<'a> {
    pub project: Option<&'a str>,
    /// `--project` was given.
    pub named: bool,
    pub rest: &'a [String],
}

const NO_REQUESTS: &str = "the running start does not take reconnect requests: stop it and start it again";
const STOPPED: &str = "the running start stopped before the reconnect ended";
const WAITING: &str = "waiting for the passphrase of the store in the terminal of start";
const SHOW_LOGIN: &str = "open this address in a browser to log in:";
const WAIT_LOGIN: &str = "waiting for the login in the browser";

// Whether a list of the session holds an entry of this name.
fn lists_name(list: Option<&Value>, name: &str) -> bool {
    let entries = list.and_then(Value::as_array);
    entries.is_some_and(|entries| {
        entries
            .iter()
            .any(|entry| entry.get("name").and_then(Value::as_str) == Some(name))
    })
}

// Whether the session lists a selected target, or a port of the owner, with this name. A session without a list of the
// selection holds none.
fn selects(session: &Value, name: &str) -> bool {
    let selected = session.get("selected");
    selected.is_some_and(Value::is_array) && (lists_name(selected, name) || lists_name(session.get("forwards"), name))
}

// The one live session that the request goes to, or the text to print. With `--project` only that project is looked at,
// else every live session is. It never guesses: more than one session that selects the name is a problem, and so is a
// lone session that cannot tell what it selects.
fn find_session(project: Option<&str>, named: bool, name: &str, env: &Env) -> Result<LiveSession, String> {
    let mut pool: Vec<LiveSession> = live_sessions(env)
        .into_iter()
        .filter(|live| !named || live.project.as_deref() == project)
        .collect();
    if pool.is_empty() {
        let own = paths::with_project(env, project.filter(|_| named));
        return Err(format!("no session — run: {}", paths::start_command(&own)?));
    }
    let holds: Vec<usize> = (0..pool.len())
        .filter(|at| pool.get(*at).is_some_and(|live| selects(&live.session, name)))
        .collect();
    match holds[..] {
        [at] => Ok(pool.swap_remove(at)),
        [] => {
            let untold = |live: &LiveSession| !live.session.get("selected").is_some_and(Value::is_array);
            if pool.len() == 1 && pool.first().is_some_and(untold) {
                return Err(NO_REQUESTS.into());
            }
            Err(match named {
                true => format!("{name} is not part of the running session"),
                false => format!("no running session has a target named {name}"),
            })
        }
        _ => {
            let names: Vec<&str> = holds
                .iter()
                .filter_map(|at| pool.get(*at))
                .map(|live| live.project.as_deref().unwrap_or(paths::PROJECT_DEFAULT))
                .collect();
            Err(format!(
                "{name} is in more than one running project ({}): add --project NAME",
                names.join(", ")
            ))
        }
    }
}

/// Opens an address in a browser, with an environment.
type Opener = Arc<dyn Fn(&str, &Env) + Send + Sync>;

/// What a test replaces: the opener of the browser, and `without_variables`, of the other half of the crate.
struct Hooks {
    open: Opener,
    without: fn(&Env, &[String]) -> Env,
}

impl Hooks {
    fn own() -> Hooks {
        Hooks {
            open: Arc::new(|address, env| {
                open_browser(address, env, paths::PLATFORM);
            }),
            without: without_variables,
        }
    }
}

// The names of the credential variables of every valid inventory file; an error when they cannot all be named.
fn credentials(kinds: &Kinds, env: &Env) -> Result<Vec<String>, String> {
    every_credential(env, &other_inventories(env)?, kinds)
}

fn say(stream: &Arc<dyn Stream>, text: &str) {
    // A closed output changes nothing: the reconnect runs on in the start.
    let _ = stream.write(&format!("{text}\n"));
}

// The login address of a browser login that the running start does again: false, and nothing printed or opened, for a
// text that is not an http or https address; else it is printed between the two lines of the browser login, and given to
// the opener with the environment without any credential variable of any valid inventory file. Plain http is printed
// and opened: TLS is never required.
fn show_login(address: &str, kinds: &Kinds, env: &Env, io: &Io, hooks: &Hooks) -> bool {
    if login_url_problem(&Value::from(address)).is_some() {
        return false;
    }
    let Some(url) = js::url::parse(address) else {
        return false;
    };
    let href = url.href();
    say(&io.stderr, SHOW_LOGIN);
    say(&io.stderr, &href);
    // Whatever fails here is dropped: the address is on the screen.
    if let Ok(names) = credentials(kinds, env) {
        let open = || (hooks.open)(&href, &(hooks.without)(env, &names));
        let _ = catch_unwind(AssertUnwindSafe(open));
    }
    say(&io.stderr, WAIT_LOGIN);
    true
}

async fn command_with(kinds: &Kinds, taken: Reconnect<'_>, env: &Env, io: &Io, hooks: &Hooks) -> Result<i32, String> {
    let name = match taken.rest {
        [name] if checks::is_target_name(name) => name,
        _ => return Err(RECONNECT_USAGE.into()),
    };
    let found = find_session(taken.project, taken.named, name, env);
    let socket = found.and_then(|live| paths::control_socket_path(&live.env).map_err(|_| NO_REQUESTS.to_owned()));
    let socket = match socket {
        Ok(socket) => socket,
        Err(problem) => {
            say(&io.stderr, &problem);
            return Ok(1);
        }
    };
    let asked = ask_control(&socket, name, |message| {
        match message {
            Message::Line(line) => say(&io.stdout, &sanitize_for_terminal(&line)),
            Message::Error(error) => say(&io.stderr, &sanitize_for_terminal(&error)),
            Message::Wait => say(&io.stderr, WAITING),
            Message::Login(address) => return show_login(&address, kinds, env, io, hooks),
            // `ask_control` gives the end as its answer.
            Message::End(_) => {}
        }
        true
    })
    .await;
    Ok(match asked {
        Asked::End(well) => i32::from(!well),
        Asked::Refused => {
            say(&io.stderr, NO_REQUESTS);
            1
        }
        Asked::Closed => {
            say(&io.stderr, STOPPED);
            1
        }
    })
}

/// The exit code, or the message of a usage error, which the command line prints with the usage (exit 2).
pub async fn reconnect_command(kinds: &Kinds, taken: Reconnect<'_>, env: &Env, io: &Io) -> Result<i32, String> {
    command_with(kinds, taken, env, io, &Hooks::own()).await
}

#[cfg(test)]
#[path = "reconnect_cli_tests.rs"]
mod tests;
