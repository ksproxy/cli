//! `openTarget`, `openTunnel`, `closeTarget` and `prepareTargets` of src/start.js: one target opened and closed as
//! `start` does it, which `doctor` does too.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use ksp_base::login_texts::way_out_of;
use ksp_base::opening_line::{Opening, notice_of};
use ksp_base::password_login::{Found, NotFound};
use ksp_base::traits::{
    Askpass, Boxed, Hook, Kind, Kinds, LoginCtx, OpenCtx, Opened, PlaceFile, Say, SecretFiles, Stop, count_of,
};
use ksp_base::{Env, Object, checks, js, paths};
use ksp_inventory::projects::{UsedPorts, port_problem};
use ksp_secrets::secret_file::PrivateFiles;
use ksp_ssh::master;
use serde_json::{Value, json};

use crate::routes::{Routes, route_text};
use crate::targets::Selection;
use crate::tunnel::{self, Made, TunnelGuard, TunnelOptions};

const EMPTY_ALLOW: &str = "allowlist is empty, every command will be refused";
const DEFAULT_HEALTH_MS: u64 = 30000;
const MIN_HEALTH_MS: i64 = 200;
const TUNNEL_CLOSE: Duration = Duration::from_millis(5000);

/// The value of a name for one target, or why there is none (`lookup`).
pub type Lookup = Arc<dyn Fn(&str) -> Boxed<'static, Result<Found, NotFound>> + Send + Sync>;

/// What `prepare` of the kinds gave, by `KIND:NAME`.
pub type Prepared = BTreeMap<String, Value>;

fn name_of(target: &Object) -> &str {
    target.get("name").and_then(Value::as_str).unwrap_or_default()
}

/// `prepareTargets`: the socket paths, checked before anything opens; the first error.
pub fn prepare_targets(kinds: &Kinds, selection: &Selection, env: &Env) -> Result<Prepared, String> {
    let mut prepared = Prepared::new();
    let of = |key: &str| -> Vec<Object> {
        let chosen = selection.targets.iter().filter(|(kind, _)| kind.names().key == key);
        chosen.map(|(_, target)| target.clone()).collect()
    };
    for kind in kinds.iter() {
        let key = kind.names().key;
        for (name, value) in kind.prepare(&of(key), env)? {
            prepared.insert(format!("{key}:{name}"), value);
        }
    }
    let reviewed = selection
        .targets
        .iter()
        .any(|(_, target)| target.get("review").is_some_and(js::is_truthy));
    if reviewed {
        paths::review_socket_path(env)?;
    }
    if selection.targets.iter().any(|(kind, _)| kind.brokered()) {
        paths::call_socket_path(env)?;
    }
    Ok(prepared)
}

/// `countEntries`: the opened entries of the kind in the session, in list order, with the one given in its place; what
/// `Kind::count` gets as `entries` for the UP line (mcp counts over all its open targets).
pub type CountEntries = dyn Fn(&Arc<Opened>) -> Vec<Arc<Opened>> + Send + Sync;

/// `context` of `openTarget`. The ssh connections of `OpenCtx` are made inside.
#[non_exhaustive]
pub struct TargetContext {
    pub env: Env,
    pub session_dir: String,
    pub private_files: Option<Arc<PrivateFiles>>,
    pub secret_files: Vec<String>,
    pub secret_files_problem: Option<String>,
    pub extra_ca_bundle: Option<String>,
    pub prepared: Option<Value>,
    /// `signal`: of this target alone.
    pub stop: Stop,
    pub say: Say,
    pub login: Option<LoginCtx>,
    pub askpass: Option<Arc<dyn Askpass>>,
    pub on_refused: Option<Hook>,
    pub reconnect: bool,
    pub verbose: bool,
    pub in_screen: bool,
    /// As in `OpenCtx`: `ksproxy doctor`.
    pub checking: bool,
    /// `host.limits` of a test: the close limit of each kind by its name, and `tunnelCloseMs`.
    pub close_limits: BTreeMap<String, Duration>,
    pub tunnel_close: Option<Duration>,
}

impl TargetContext {
    /// Everything else is off or empty.
    pub fn new(env: Env, session_dir: String, stop: Stop, say: Say) -> TargetContext {
        TargetContext {
            env,
            session_dir,
            private_files: None,
            secret_files: Vec::new(),
            secret_files_problem: None,
            extra_ca_bundle: None,
            prepared: None,
            stop,
            say,
            login: None,
            askpass: None,
            on_refused: None,
            reconnect: false,
            verbose: false,
            in_screen: false,
            checking: false,
            close_limits: BTreeMap::new(),
            tunnel_close: None,
        }
    }
}

/// The route of a target with a tunnel.
pub struct TunnelWanted {
    pub route: Object,
    pub masters: Arc<Routes>,
    /// `limits.tunnelStepMs`; None: 10 s.
    pub step: Option<Duration>,
}

#[non_exhaustive]
pub struct OpenRequest<'a> {
    pub kind: Arc<dyn Kind>,
    pub target: &'a Object,
    pub context: TargetContext,
    pub lookup: Lookup,
    /// The secrets as soon as they are read, before the trial of the tunnel.
    pub on_secrets: Option<&'a (dyn Fn(&Env) + Send + Sync)>,
    pub ports: &'a UsedPorts,
    pub tunnel: Option<TunnelWanted>,
    pub opening: Option<&'a Opening>,
    /// The warnings of the old fields of the entry.
    pub old_fields: &'a [String],
    /// None: the UP line counts the target alone (`doctor`).
    pub count_entries: Option<&'a CountEntries>,
    /// start's lines for the target, one entry at a time.
    pub lifecycle: &'a (dyn Fn(Object) + Send + Sync),
    /// A stop was asked: a target that opens then is closed again and is `Late`.
    pub stopping: Stop,
}

impl<'a> OpenRequest<'a> {
    /// Without a tunnel, an OPENING line, old fields or a count over other entries.
    pub fn new(
        kind: Arc<dyn Kind>,
        target: &'a Object,
        context: TargetContext,
        lookup: Lookup,
        ports: &'a UsedPorts,
        lifecycle: &'a (dyn Fn(Object) + Send + Sync),
        stopping: Stop,
    ) -> OpenRequest<'a> {
        OpenRequest {
            kind,
            target,
            context,
            lookup,
            on_secrets: None,
            ports,
            tunnel: None,
            opening: None,
            old_fields: &[],
            count_entries: None,
            lifecycle,
            stopping,
        }
    }
}

// What closing needs besides the opened entry.
struct Closing {
    kind: Arc<dyn Kind>,
    private_files: Option<Arc<PrivateFiles>>,
    close_limits: BTreeMap<String, Duration>,
    tunnel_close: Option<Duration>,
}

impl Closing {
    // The close of the kind within its limit; one that passes it runs on.
    async fn close_kind(&self, opened: &Arc<Opened>, env: &Env) {
        let Some(limit) = self.kind.close_limit() else {
            return;
        };
        let limit = self.close_limits.get(limit.name).copied().unwrap_or(limit.limit);
        let (kind, held, env) = (self.kind.clone(), opened.clone(), env.clone());
        let closing = tokio::spawn(async move { kind.close(&held, &env).await });
        if tokio::time::timeout(limit, closing).await.is_err() {
            self.kind.on_close_timeout(opened);
        }
    }

    fn remove_files(&self, target: &str) {
        if let Some(files) = &self.private_files {
            files.remove_target(target);
        }
    }
}

/// An open target and the right to close it. Calls hold `Arc<Opened>`; only this closes.
///
/// **Drop** without `close`: what can be done without waiting: `on_close_timeout` of the kind, the drop of the tunnel
/// and `remove_target` of the private files.
pub struct OpenedTarget {
    target: Object,
    opened: Arc<Opened>,
    secrets: Env,
    closing: Closing,
    tunnel: Option<TunnelGuard>,
    // How far the close came, for one that is dropped half way.
    kind_closed: bool,
    closed: bool,
}

impl OpenedTarget {
    pub fn kind(&self) -> &Arc<dyn Kind> {
        &self.closing.kind
    }
    /// The inventory target.
    pub fn target(&self) -> &Object {
        &self.target
    }
    pub fn opened(&self) -> &Arc<Opened> {
        &self.opened
    }
    pub fn secrets(&self) -> &Env {
        &self.secrets
    }
    /// The text of the WARN line that replaced UP.
    pub fn warn(&self) -> Option<&str> {
        self.opened.warn.as_deref()
    }
    /// The names that the open says it never used.
    pub fn unused_secrets(&self) -> &[String] {
        &self.opened.unused_secrets
    }

    /// The state of the tunnel, for the health round.
    pub(crate) fn tunnel(&self) -> Option<&TunnelGuard> {
        self.tunnel.as_ref()
    }

    /// `closeTarget`: the kind within its limit, its tunnel, its private files. **Await it to its end.**
    pub async fn close(mut self, env: &Env) {
        self.closing.close_kind(&self.opened, env).await;
        self.kind_closed = true;
        if let Some(tunnel) = self.tunnel.take() {
            tunnel.close(self.closing.tunnel_close.unwrap_or(TUNNEL_CLOSE)).await;
        }
        self.closing.remove_files(name_of(&self.target));
        self.closed = true;
    }
}

impl Drop for OpenedTarget {
    fn drop(&mut self) {
        if !self.closed {
            if !self.kind_closed {
                kept_in(|| self.closing.kind.on_close_timeout(&self.opened));
            }
            self.tunnel = None;
            kept_in(|| self.closing.remove_files(name_of(&self.target)));
        }
    }
}

// A step of a drop. No panic leaves it: a drop that runs because of a panic would then end the process at once, with
// every file left. The panic has been told by the hook by now.
fn kept_in(step: impl FnOnce()) {
    drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(step)));
}

// Removes the private files of a target whose open did not end with it open.
struct Unfinished<'a> {
    files: Option<Arc<PrivateFiles>>,
    name: &'a str,
}

impl Drop for Unfinished<'_> {
    fn drop(&mut self) {
        if let Some(files) = &self.files {
            kept_in(|| {
                files.remove_target(self.name);
            });
        }
    }
}

pub enum OpenResult {
    Open(Box<OpenedTarget>),
    Skipped {
        message: String,
        /// The connection to the first server failed.
        first_failed: bool,
    },
    /// A stop came: nothing is open and nothing more is said.
    Late,
}

fn skipped(message: impl Into<String>) -> OpenResult {
    OpenResult::Skipped {
        message: message.into(),
        first_failed: false,
    }
}

// The private files of a run without any: a key from a source cannot be written.
struct NoFiles;

impl SecretFiles for NoFiles {
    fn place<'a>(&'a self, file: PlaceFile<'a>) -> Boxed<'a, Result<String, String>> {
        Box::pin(async move { Err(format!("{} was not looked up for this connection", file.value)) })
    }
    fn hide(&self, text: &str) -> String {
        text.to_owned()
    }
    fn remove_target(&self, _: &str) -> bool {
        true
    }
    fn paths(&self) -> Vec<String> {
        Vec::new()
    }
}

// The secrets of one target, from `lookup` and the files it names.
struct Secrets {
    values: Env,
    // Where each value came from, for the way out of a secret that a server refused.
    from: BTreeMap<String, String>,
    // At a reconnect, or a start that cannot ask: why a name that may be missing was not found.
    missing: BTreeMap<String, String>,
}

async fn read_secrets(kind: &dyn Kind, target: &Object, lookup: &Lookup, reconnect: bool) -> Result<Secrets, String> {
    let wanted = kind.secrets(target);
    let mut got = Secrets {
        values: Env::new(),
        from: BTreeMap::new(),
        missing: BTreeMap::new(),
    };
    for name in &wanted.env {
        match lookup(name).await {
            Ok(found) => {
                got.values.insert(name.clone(), found.value);
                got.from.insert(name.clone(), found.from);
            }
            Err(not) if (reconnect || not.unasked) && wanted.optional_at_reconnect.contains(name) => {
                got.missing.insert(name.clone(), not.error);
            }
            Err(not) => return Err(not.error),
        }
    }
    for file in &wanted.files {
        let bytes = tokio::fs::read(file)
            .await
            .map_err(|_| format!("{file} cannot be read"))?;
        let text = String::from_utf8_lossy(&bytes);
        let text = text
            .strip_suffix('\n')
            .map_or(&*text, |t| t.strip_suffix('\r').unwrap_or(t));
        if text.is_empty() {
            return Err(format!("{file} is empty"));
        }
        got.values.insert(file.clone(), text.to_owned());
    }
    Ok(got)
}

/// `openTarget`. **Always await it to its end.**
pub async fn open_target(request: OpenRequest<'_>) -> OpenResult {
    let OpenRequest {
        kind,
        target,
        context,
        lookup,
        on_secrets,
        ports,
        tunnel: route,
        opening,
        old_fields,
        count_entries,
        lifecycle,
        stopping,
    } = request;
    let name = name_of(target).to_owned();
    let label = kind.names().label;
    let closing = Closing {
        kind: kind.clone(),
        private_files: context.private_files.clone(),
        close_limits: context.close_limits.clone(),
        tunnel_close: context.tunnel_close,
    };
    // A text of a program may name the private file of a key or a kubeconfig: the path is hidden in every line.
    let line = |event: &str, message: &str| {
        let message = closing
            .private_files
            .as_ref()
            .map_or_else(|| message.to_owned(), |files| files.hide(message));
        lifecycle(entry_of(event, label, &name, Some(&message)));
    };
    // A local target with a programs list runs commands without a rule, so an empty allow list refuses nothing there.
    let allow_empty = target.get("allow").and_then(Value::as_array).is_some_and(Vec::is_empty);
    if allow_empty && !target.contains_key("programs") {
        line("target_warn", EMPTY_ALLOW);
    }
    for warning in checks::target_warnings(kind.rule_warnings(target), target)
        .iter()
        .chain(old_fields)
    {
        line("target_warn", warning);
    }
    let connection = kind.opening_message(target, context.extra_ca_bundle.as_deref());
    let shown = match &route {
        None => connection,
        Some(wanted) => format!("{connection}, {}", route_text(&wanted.route)),
    };
    line("target_opening", &shown);
    let description = target.get("description").cloned().unwrap_or(Value::Null);
    let notice = notice_of(label, &name, &description, opening, context.stop.clone());
    // An open that may start an ssh that can ask its own question: the line at once, before that ssh starts.
    let may_ask = match &route {
        None => kind.ssh_may_ask(target),
        Some(wanted) => {
            let host = wanted.route.get("host").and_then(Value::as_str).unwrap_or_default();
            ksp_kube::routes::route_asks(&wanted.route) || wanted.masters.asks(host)
        }
    };
    if may_ask {
        notice.now().await;
    }
    // Before any secret is looked up, so that no value is asked for a target that is not tried: a port another file
    // names, or a login with a saved password that cannot be tried.
    let reconnect = context.reconnect;
    let way = kind.password_way(target);
    let blocked = port_problem(&*kind, target, ports).or_else(|| {
        let way = way.as_ref()?;
        context.askpass.as_ref()?.problem(way, reconnect)
    });
    if let Some(blocked) = blocked {
        line("target_skipped", &blocked);
        return skipped(blocked);
    }
    let secrets = read_secrets(&*kind, target, &lookup, reconnect).await;
    // A stop asked by the time the secrets were looked up: the target is not opened, and what the lookup gave, which may
    // be the answer the stop gave it, is not shown as a reason.
    if *context.stop.borrow() {
        return OpenResult::Late;
    }
    let secrets = match secrets {
        Ok(secrets) => secrets,
        Err(error) => {
            line("target_skipped", &error);
            return skipped(error);
        }
    };
    if let Some(on_secrets) = on_secrets {
        on_secrets(&secrets.values);
    }
    // The timer of the OPENING line runs only while the tunnel and then the kind open the target, and ends with them.
    notice.start();
    let mut made_tunnel = None;
    if let Some(wanted) = route {
        let made = tunnel::open_tunnel(
            &kind,
            target,
            &secrets.values,
            TunnelOptions {
                route: wanted.route,
                masters: wanted.masters,
                env: &context.env,
                stop: context.stop.clone(),
                step: wanted.step,
                extra_ca_bundle: context.extra_ca_bundle.as_deref(),
            },
        )
        .await;
        match made {
            Made::Late => return OpenResult::Late,
            Made::Skipped {
                message,
                way_out,
                first_failed,
            } => {
                // At a reconnect, a tunnel step that failed once the stop fired ended at the stop, whatever its text.
                if reconnect && *context.stop.borrow() {
                    return OpenResult::Late;
                }
                // The way out of a failed trial, said as the open of the kind says one: a line of its own.
                if let Some(way_out) = way_out {
                    (context.say)(&way_out, false);
                }
                line("target_skipped", &message);
                return OpenResult::Skipped { message, first_failed };
            }
            Made::Open(tunnel) => made_tunnel = Some(tunnel),
        }
    }
    let shut = |tunnel: Option<TunnelGuard>| async {
        if let Some(tunnel) = tunnel {
            tunnel.close(closing.tunnel_close.unwrap_or(TUNNEL_CLOSE)).await;
        }
    };
    let held = made_tunnel.as_ref().and_then(TunnelGuard::hold);
    let files: Arc<dyn SecretFiles> = match &context.private_files {
        Some(files) => files.clone(),
        None => Arc::new(NoFiles),
    };
    // The private files of a target that does not end up open go with its open, also when that is dropped half way.
    let mut unfinished = Unfinished {
        files: closing.private_files.clone(),
        name: &name,
    };
    // The result of open is always awaited; the listener of a tunnel accepts connections while it runs.
    let result = {
        let ctx = OpenCtx {
            env: &context.env,
            session_dir: &context.session_dir,
            secret_files: &context.secret_files,
            secret_files_problem: context.secret_files_problem.as_deref(),
            prepared: context.prepared.as_ref(),
            secrets: &secrets.values,
            stop: context.stop.clone(),
            say: context.say.clone(),
            ssh: Arc::new(master::Masters),
            files,
            tunnel: made_tunnel.as_ref().map(TunnelGuard::object),
            login: context.login,
            on_refused: context.on_refused.clone(),
            askpass: context.askpass.as_deref(),
            missing_secrets: (!secrets.missing.is_empty()).then_some(&secrets.missing),
            reconnect,
            extra_ca_bundle: context.extra_ca_bundle.as_deref(),
            verbose: context.verbose,
            in_screen: context.in_screen,
            checking: context.checking,
        };
        kind.open(target, ctx).await
    };
    notice.end();
    drop(held);
    let opened = match result {
        Ok(mut opened) => {
            // `{ target, ...extras }`: the target that the kind filled counts, else that of the inventory.
            if opened.target.is_empty() {
                opened.target = target.clone();
            }
            opened.tunnel = made_tunnel.as_ref().map(TunnelGuard::object);
            Arc::new(opened)
        }
        Err(failed) => {
            shut(made_tunnel).await;
            // An open that says that a stop ended it, and at a reconnect any open that failed once the stop fired.
            if failed.late || (reconnect && *context.stop.borrow()) {
                return OpenResult::Late;
            }
            // A secret that the open gave to the server: the way out to replace it, said as one line of its own.
            if let Some(gave) = &failed.gave_secret {
                let from = secrets.from.get(gave).map_or("", String::as_str);
                (context.say)(&way_out_of(gave, from), false);
            }
            line("target_skipped", &failed.error);
            return skipped(failed.error);
        }
    };
    // A stop asked meanwhile: what a kind that can close opened is closed again.
    if *stopping.borrow() && kind.close_limit().is_some() {
        closing.close_kind(&opened, &context.env).await;
        shut(made_tunnel).await;
        return OpenResult::Late;
    }
    unfinished.files = None;
    let open = OpenedTarget {
        target: target.clone(),
        opened,
        secrets: secrets.values,
        closing,
        tunnel: made_tunnel,
        kind_closed: false,
        closed: false,
    };
    let opened = open.opened.clone();
    match &opened.warn {
        None => {
            let entries = count_entries.map(|count| count(&opened));
            let entries: Option<Vec<&Opened>> = entries.as_ref().map(|list| list.iter().map(Arc::as_ref).collect());
            let mut up = entry_of("target_up", label, &name, None);
            if let Some(description) = target.get("description").and_then(Value::as_str)
                && !description.is_empty()
            {
                up.insert("description".into(), description.into());
            }
            let count = count_of(&**open.kind(), target, &opened, entries.as_deref());
            up.insert("count".into(), count.into());
            lifecycle(up);
        }
        Some(warn) => lifecycle(entry_of("target_warn", label, &name, Some(&open.hidden(warn)))),
    }
    for note in &opened.notes {
        lifecycle(entry_of("target_warn", label, &name, Some(&open.hidden(note))));
    }
    OpenResult::Open(Box::new(open))
}

impl OpenedTarget {
    fn hidden(&self, text: &str) -> String {
        let files = self.closing.private_files.as_ref();
        files.map_or_else(|| text.to_owned(), |files| files.hide(text))
    }
}

// `{ event, kind, target, message? }`, in this order.
fn entry_of(event: &str, kind: &str, target: &str, message: Option<&str>) -> Object {
    let mut entry = json!({ "event": event, "kind": kind, "target": target });
    let entry = entry.as_object_mut().map(std::mem::take).unwrap_or_default();
    let mut entry: Object = entry;
    if let Some(message) = message {
        entry.insert("message".into(), message.into());
    }
    entry
}

/// `healthEvery`: `KSPROXY_HEALTH_MS`, at least 200 ms, else 30 s.
pub fn health_every(env: &Env) -> Duration {
    let set = env.get("KSPROXY_HEALTH_MS").map(String::as_str).unwrap_or_default();
    // Number.parseInt: white space, a sign, then the digits.
    let text = set.trim_start_matches(js::is_space);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    let digits = digits.get(..end).unwrap_or_default();
    if digits.is_empty() {
        return Duration::from_millis(DEFAULT_HEALTH_MS);
    }
    // More digits than a number holds is a very long time.
    let number = digits.parse::<i64>().unwrap_or(i64::MAX).saturating_mul(sign);
    Duration::from_millis(u64::try_from(number.max(MIN_HEALTH_MS)).unwrap_or(DEFAULT_HEALTH_MS))
}
