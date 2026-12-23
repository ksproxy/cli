//! `openAskpass` and `loginMemory` of src/start.js: the helper of the saved ssh passwords of one project.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use ksp_base::refs::{secret_name_of, shown_ref};
use ksp_base::traits::{AskLogin, Askpass, OwnerTerminal};
use ksp_base::{Env, Object, exec, js, paths};
use ksp_ssh::askpass::{AskpassServer, Questions, ServerOptions, TerminalQuestions};
use serde_json::Value;

use crate::routes::RouteList;
use crate::targets::Selection;

const OLD_SSH: &str = "a saved password needs OpenSSH 8.4 or later on this machine";
const CLOSED: &str = "the ssh helper is closed";
const VERSION_WAIT: Duration = Duration::from_millis(5000);

pub struct AskpassWanted<'a> {
    pub env: &'a Env,
    pub session_dir: &'a str,
    pub terminal: Arc<dyn OwnerTerminal>,
    pub selection: &'a Selection,
    pub routes: &'a RouteList,
    /// Of `clusters_of`.
    pub clusters: &'a [Object],
}

/// The open helper. **Drop:** its socket and program file go and its connections end; `close` waits for them.
pub struct AskpassRun {
    server: Arc<AskpassServer>,
    login: Arc<Helper>,
}

impl AskpassRun {
    /// `ctx.askpass`, with the memory of the logins of this run.
    pub fn askpass(&self) -> Arc<dyn Askpass> {
        self.login.clone()
    }

    pub async fn close(&self) {
        self.server.close().await;
    }
}

/// None when no login of the run would use a saved password.
pub async fn open_askpass(wanted: AskpassWanted<'_>) -> Result<Option<AskpassRun>, String> {
    if !password_wanted(wanted.selection, wanted.routes, wanted.clusters) {
        return Ok(None);
    }
    let too_old = ssh_too_old(wanted.env).await;
    let server = Arc::new(AskpassServer::open(ServerOptions::new(wanted.env, wanted.session_dir))?);
    let login = Arc::new(Helper {
        // Weak: the helper that is kept elsewhere never keeps the socket of a run that is gone.
        server: Arc::downgrade(&server),
        terminal: wanted.terminal,
        too_old,
        memory: Mutex::default(),
    });
    Ok(Some(AskpassRun { server, login }))
}

// Whether a login of a run would use a saved password: a chosen ssh target or the tunnel of a chosen kubernetes target
// with passwordEnv, a route of `routes` with it, or the tunnel of one of the clusters that the routes go through.
fn password_wanted(selection: &Selection, routes: &RouteList, clusters: &[Object]) -> bool {
    let tunnel_has = |entry: &Object| entry.get("tunnel").and_then(|t| t.get("passwordEnv")).is_some();
    let chosen = |key: &'static str| {
        selection
            .targets
            .iter()
            .filter(move |(kind, _)| kind.names().key == key)
    };
    chosen("ssh").any(|(_, target)| target.contains_key("passwordEnv"))
        || chosen("kubernetes").any(|(_, target)| tunnel_has(target))
        || routes.iter().any(|(_, route)| route.contains_key("passwordEnv"))
        || clusters.iter().any(tunnel_has)
}

// Whether the ssh of this machine is older than OpenSSH 8.4, which ignores SSH_ASKPASS_REQUIRE: one ssh -V. A version
// that cannot be read, a program that does not run or another ssh, counts as new enough.
async fn ssh_too_old(env: &Env) -> bool {
    let mut options = exec::Options::new(env);
    options.timeout = VERSION_WAIT;
    let ran = exec::run(&paths::ssh_bin(env), &["-V"], options).await;
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&ran.stderr),
        String::from_utf8_lossy(&ran.stdout)
    );
    version_of(&said).is_some_and(|(major, minor)| major < 8 || (major == 8 && minor < 4))
}

// The first `OpenSSH_MAJOR.MINOR` of a text.
fn version_of(text: &str) -> Option<(u64, u64)> {
    let digits = |text: &str| {
        let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
        let (number, rest) = text.split_at(end);
        // A number too big for this machine is above every version.
        (!number.is_empty()).then(|| (number.parse().unwrap_or(u64::MAX), rest.to_owned()))
    };
    text.match_indices("OpenSSH_").find_map(|(at, mark)| {
        let (major, rest) = digits(text.get(at + mark.len()..)?)?;
        let (minor, _) = digits(rest.strip_prefix('.')?)?;
        Some((major, minor))
    })
}

// What a run knows about the ssh logins that use a saved password: the server that was asked for by the logins that
// failed after they got their value, and for the ones that worked, so that one value is never sent twice to the same
// server in one run. A server is the name of the secret, the host, and the User and Port of the options.
#[derive(Default)]
struct Memory {
    // The name of the target of the first login that failed.
    failed: BTreeMap<String, String>,
    worked: BTreeSet<String>,
}

fn server_of(way: &Object) -> Option<String> {
    let text = |key: &str| way.get(key).and_then(Value::as_str);
    let options = way.get("options").and_then(Value::as_array);
    let option = |key: &str| {
        let prefix = format!("{key}=");
        let found = options
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .find(|item| js::lower(item).starts_with(&prefix));
        found.map_or(String::new(), |item| {
            js::slice(item, i64::try_from(js::len(&prefix)).unwrap_or(0), None)
        })
    };
    let reference = text("passwordEnv")?;
    // The same name written in the old form and in credentials is one password: a refused one is not sent twice.
    let name = secret_name_of(reference).unwrap_or(reference);
    Some([name, text("host").unwrap_or_default(), &option("user"), &option("port")].join("\n"))
}

// The helper of the run as a kind and a connection get it: `{ login, other, memory }` of the JavaScript.
struct Helper {
    server: Weak<AskpassServer>,
    terminal: Arc<dyn OwnerTerminal>,
    too_old: bool,
    memory: Mutex<Memory>,
}

impl Helper {
    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Askpass for Helper {
    fn login(&self, target: &str, name: &str, value: &str, ask_owner: bool) -> Result<Box<dyn AskLogin>, String> {
        let server = self.server.upgrade().ok_or(CLOSED)?;
        let other = ask_owner.then(|| Arc::new(TerminalQuestions(Some(self.terminal.clone()))) as Arc<dyn Questions>);
        server.login(target, name, value, other)
    }

    fn problem(&self, way: &Object, reconnect: bool) -> Option<String> {
        let server = server_of(way)?;
        if self.too_old {
            return Some(OLD_SSH.to_owned());
        }
        // A reconnect looks the value up again and may try again.
        let memory = self.memory();
        let first = memory.failed.get(&server).filter(|_| !reconnect)?;
        let reference = way.get("passwordEnv").and_then(Value::as_str).unwrap_or_default();
        Some(format!(
            "not tried: an earlier login of {first} failed after it got {}",
            shown_ref("password", reference)
        ))
    }

    fn worked(&self, way: &Object) {
        if let Some(server) = server_of(way) {
            self.memory().worked.insert(server);
        }
    }

    fn failed(&self, way: &Object) {
        let Some(server) = server_of(way) else {
            return;
        };
        let mut memory = self.memory();
        if !memory.worked.contains(&server) {
            let name = way.get("name").and_then(Value::as_str).unwrap_or_default();
            memory.failed.entry(server).or_insert_with(|| name.to_owned());
        }
    }
}
