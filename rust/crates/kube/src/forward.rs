//! The second kubectl proxy of a cluster, the one of its port forwards (src/kinds/kubernetes/forward.js).

use crate::cluster::{plain, port_held, port_listening, tunnel_port_in_use};
use crate::pod_stream::PodStream;
use crate::pod_stream::{api_get, reasons};
use crate::process::{Proxy, Start};
use crate::routes::Access;
use ksp_base::password_login::{LookUp, Next, look_up_login};
use ksp_base::session::process_start_time;
use ksp_base::traits::{
    Askpass, Boxed, Hide, Master, MasterOpen, OpenFailed, PasswordLogin, RouteStream, SecretFiles, SshConnections,
    Stop, fetch_private, stopped,
};
use ksp_base::{Env, Object, js, login_texts, paths};
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::UnixStream;

/// The limit of the start: the socket file, then the first answer of the API.
pub const FORWARD_START_MS: u64 = 10_000;

/// The place of a route: `{ namespace, service, pod?, port }` of an entry, whose labels the inventory checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub namespace: String,
    pub service: String,
    pub pod: Option<String>,
    pub port: i64,
}

impl Place {
    /// The place of a route.
    pub fn of(route: &Object) -> Place {
        let text = |key: &str| route.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        Place {
            namespace: text("namespace"),
            service: text("service"),
            pod: route.get("pod").and_then(Value::as_str).map(str::to_owned),
            port: route.get("port").and_then(Value::as_i64).unwrap_or_default(),
        }
    }
}

/// The limit of a close: SIGTERM to its process group, then SIGKILL, all within it.
pub const FORWARD_CLOSE: Duration = Duration::from_millis(5000);
const KILL: Duration = Duration::from_millis(1000);
const PROBE: Duration = Duration::from_millis(4000);
pub const FORWARD_REJECT_METHODS: &str = "^(POST|PUT|PATCH|DELETE)$";
/// A pod name, as a service may pick any pod of its namespace.
const POD_NAME: &str = "[a-z0-9]([-a-z0-9.]*[a-z0-9])?";
/// The path of the version of the cluster, which the proxy of a cluster that is open for the port forwards only lets
/// through too.
pub const VERSION_PATH: &str = "/version";

struct OwnTunnel {
    ssh: Arc<dyn SshConnections>,
    host: String,
    socket: String,
    pid: Option<i32>,
}

/// A running proxy of the forwards, with what goes with it. Dropping it without `close` ends it all.
pub struct ForwardHandle {
    socket: String,
    proxy: Option<Arc<Proxy>>,
    pid_file: Option<String>,
    tunnel: Option<OwnTunnel>,
    /// The private files of its kubeconfig and key, and the name they are written under.
    files: Option<(Arc<dyn SecretFiles>, String)>,
    env: Env,
    /// True once a close has ended. It is held for the whole of one, so that a second close returns when the first did.
    done: tokio::sync::Mutex<bool>,
}

impl ForwardHandle {
    fn empty(env: &Env) -> ForwardHandle {
        ForwardHandle {
            socket: String::new(),
            proxy: None,
            pid_file: None,
            tunnel: None,
            files: None,
            env: env.clone(),
            done: tokio::sync::Mutex::new(false),
        }
    }

    /// A handle without a process, for a test of the routes.
    pub fn stand_in(socket: &str) -> Arc<ForwardHandle> {
        let mut handle = ForwardHandle::empty(&Env::new());
        socket.clone_into(&mut handle.socket);
        Arc::new(handle)
    }

    /// The socket file it listens on.
    pub fn socket(&self) -> &str {
        &self.socket
    }

    /// The pid of its proxy.
    pub fn pid(&self) -> Option<i32> {
        self.proxy.as_ref().map(|proxy| proxy.pid())
    }

    fn remove_files(&self) {
        for file in [Some(&self.socket), self.pid_file.as_ref()].into_iter().flatten() {
            if !file.is_empty() {
                let _ = fs::remove_file(file);
            }
        }
    }

    fn remove_private(&self) {
        if let Some((files, target)) = &self.files {
            files.remove_target(target);
        }
    }

    /// Stops the proxy of the forwards: SIGTERM to its process group, SIGKILL after `limit` less a second, then removes
    /// its socket file, which kubectl leaves, its pid file and, at the end, the private files of the handle. A group
    /// whose proxy is gone already is not signalled: its pid may belong to another process by then.
    pub async fn close(&self, limit: Duration) {
        let mut done = self.done.lock().await;
        if *done {
            return;
        }
        if let Some(proxy) = &self.proxy
            && !proxy.exited()
        {
            proxy.signal_group(libc::SIGTERM);
            if !proxy.wait(limit.saturating_sub(KILL)).await {
                proxy.kill();
                proxy.wait(KILL).await;
            }
        }
        self.remove_files();
        if let Some(tunnel) = &self.tunnel {
            let closed = tunnel
                .ssh
                .close_master(&tunnel.socket, &tunnel.host, tunnel.pid, &self.env);
            closed.await;
        }
        self.remove_private();
        *done = true;
    }
}

/// A close that was given up half way leaves the rest to this.
impl Drop for ForwardHandle {
    fn drop(&mut self) {
        if *self.done.get_mut() {
            return;
        }
        if let Some(proxy) = &self.proxy {
            proxy.kill();
        }
        self.remove_files();
        if let Some(tunnel) = self.tunnel.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let env = self.env.clone();
            runtime.spawn(async move {
                tunnel
                    .ssh
                    .close_master(&tunnel.socket, &tunnel.host, tunnel.pid, &env)
                    .await;
            });
        }
        self.remove_private();
    }
}

/// The `--accept-paths` of the forwards of one cluster: for a service, GET of it, the list of the pods of its namespace
/// and the port-forward of any pod there, since its selector may pick any; for a pod, GET of that pod and its
/// port-forward only. Each once, in the order of the places.
pub fn accept_paths(places: &[Place], version: bool) -> String {
    let mut paths = Vec::new();
    if version {
        paths.push(format!("^{VERSION_PATH}$"));
    }
    for place in places {
        let ns = format!("^/api/v1/namespaces/{}", place.namespace);
        let pod = place.pod.as_deref().unwrap_or(POD_NAME);
        if place.pod.is_none() {
            paths.push(format!("{ns}/services/{}$", place.service));
            paths.push(format!("{ns}/pods$"));
        } else {
            paths.push(format!("{ns}/pods/{pod}$"));
        }
        paths.push(format!("{ns}/pods/{pod}/portforward$"));
    }
    let mut once: Vec<String> = Vec::new();
    for path in paths {
        if !once.contains(&path) {
            once.push(path);
        }
    }
    once.join(",")
}

/// The path that the start and the health check ask for: the service, or the pod, of a place.
pub fn probe_path(place: &Place) -> String {
    let ns = format!("/api/v1/namespaces/{}", place.namespace);
    match &place.pod {
        None => format!("{ns}/services/{}", place.service),
        Some(pod) => format!("{ns}/pods/{pod}"),
    }
}

/// The words of `kubectl proxy` of the forwards.
pub fn proxy_args(kubeconfig: &str, socket: &str, places: &[Place], version: bool) -> Vec<String> {
    vec![
        "--kubeconfig".to_owned(),
        kubeconfig.to_owned(),
        "proxy".to_owned(),
        format!("--unix-socket={socket}"),
        format!("--accept-paths={}", accept_paths(places, version)),
        format!("--reject-methods={FORWARD_REJECT_METHODS}"),
    ]
}

/// The version of the cluster that the proxy reaches, or a fixed reason.
async fn version_of(socket: &str, stop: Stop) -> Result<String, &'static str> {
    let answer = api_get(socket, VERSION_PATH, PROBE, Some(stop)).await?;
    match answer.get("gitVersion").and_then(Value::as_str) {
        Some(version) if !version.is_empty() => Ok(js::slice(&plain(version), 0, Some(64))),
        _ => Err(reasons::ANSWER),
    }
}

/// What the proxy says about a place: None when it works (a service that is not there yet counts, as each stream asks
/// again), else a fixed reason.
async fn place_problem(socket: &str, place: &Place, limit: Duration, stop: Option<Stop>) -> Option<&'static str> {
    let problem = api_get(socket, &probe_path(place), limit, stop).await.err();
    problem.filter(|reason| *reason != reasons::NOT_FOUND)
}

/// The health of the proxy of the forwards: None, or a fixed reason (the proxy is gone, the login expired).
pub async fn forward_health(handle: &ForwardHandle, place: &Place, stop: Option<Stop>) -> Option<&'static str> {
    if handle.proxy.as_ref().is_none_or(|proxy| proxy.exited()) {
        return Some(reasons::PROXY_GONE);
    }
    place_problem(&handle.socket, place, PROBE, stop).await
}

// What a proxy that did not start said, for `ksproxy doctor`, whose folder and the log in it go when it ends.
const TAIL_BYTES: u64 = 4096;
const TAIL_LINES: usize = 3;
const TAIL_WIDTH: i64 = 200;
const HIDDEN: &str = "<hidden>";

/// `^[-([{<]*[A-Za-z]{1,20}[)\]}>.,;:!?]*$`.
fn is_plain_word(word: &str) -> bool {
    let rest = word.trim_start_matches(['-', '(', '[', '{', '<']);
    let letters = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
    let after = rest.get(letters..).unwrap_or_default();
    (1..=20).contains(&letters) && after.chars().all(|c| ")]}>.,;:!?".contains(c))
}

/// Only plain words are said, as no other text of doctor shows the host of a cluster: every other word is hidden, and
/// so is the word after one that says a secret, the word after one that names a place, and the words of a list that
/// such a word begins.
pub fn plain_words(line: &str) -> String {
    const SECRET: [&str; 9] = [
        "token",
        "password",
        "passwd",
        "pwd",
        "secret",
        "key",
        "bearer",
        "basic",
        "authorization",
    ];
    const NAMED: [&str; 14] = [
        "lookup", "host", "hostname", "server", "for", "not", "user", "username", "context", "cluster", "match", "via",
        "at", "get",
    ];
    let mut said: Vec<&str> = Vec::new();
    let (mut secret, mut naming) = (false, false);
    for word in line.split(' ').filter(|word| !word.is_empty()) {
        let hide = !is_plain_word(word) || secret || naming;
        let letters: String = word.chars().filter(char::is_ascii_alphabetic).collect();
        let letters = letters.to_ascii_lowercase();
        if word.bytes().any(|b| b.is_ascii_alphanumeric()) {
            secret = SECRET.iter().any(|s| letters.contains(s)) || letters.contains("credential");
            naming = NAMED.contains(&letters.as_str()) || letters == "post" || (naming && word.ends_with(','));
        }
        if !hide {
            said.push(word);
        } else if said.last() != Some(&HIDDEN) {
            said.push(HIDDEN);
        }
    }
    said.join(" ")
}

/// The last lines of the end of a log, hidden and cut.
pub fn tail_text(log: &[u8]) -> String {
    let start = log.len().saturating_sub(TAIL_BYTES as usize);
    let text = String::from_utf8_lossy(log.get(start..).unwrap_or_default());
    let lines: Vec<String> = text
        .split(['\r', '\n'])
        .filter(|line| !line.is_empty())
        .map(|line| {
            let shown: String = line
                .encode_utf16()
                .map(|u| match u8::try_from(u) {
                    Ok(byte @ 0x20..=0x7e) => char::from(byte),
                    _ => '?',
                })
                .collect();
            plain_words(&shown)
        })
        .filter(|line| !line.is_empty())
        .collect();
    let last = lines.get(lines.len().saturating_sub(TAIL_LINES)..).unwrap_or_default();
    let shown: Vec<String> = last
        .iter()
        .map(|line| js::trim(&js::slice(line, 0, Some(TAIL_WIDTH))).to_owned())
        .collect();
    if shown.is_empty() {
        ", and said nothing".to_owned()
    } else {
        format!(": {}", shown.join(" | "))
    }
}

fn log_tail(file: &str) -> Result<String, String> {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(file)?;
        let size = file.metadata()?.len();
        file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))?;
        let mut bytes = Vec::new();
        file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = read().map_err(|error| js::system_error(&error, "open", &[file]))?;
    Ok(tail_text(&bytes))
}

/// What the saved password of the own tunnel said.
#[derive(Default)]
struct Login {
    from: Option<String>,
    gave_secret: Option<String>,
    unused_secrets: Vec<String>,
}

/// The cluster that the forwards open.
struct Cluster<'a> {
    name: String,
    kubeconfig: &'a str,
    tunnel: Option<&'a Value>,
}

/// What `open_forward` is called with, beside the options of the routes.
struct Opening<'a> {
    cluster: Cluster<'a>,
    places: &'a [Place],
    options: &'a ForwardOptions,
    ssh: &'a Arc<dyn SshConnections>,
    env: &'a Env,
}

/// The words of the ssh connection of a tunnel.
struct TunnelWords<'a> {
    socket: &'a str,
    host: &'a str,
    extra: &'a [String],
    identity: Option<&'a str>,
    options: &'a [String],
}

const ABORTED: &str = "This operation was aborted";

fn aborted(stop: &Stop) -> Result<(), String> {
    if *stop.borrow() {
        Err(ABORTED.to_owned())
    } else {
        Ok(())
    }
}

fn millis() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or_default()
}

impl Opening<'_> {
    /// The path of a field of the cluster: the private file of a value from a source.
    async fn made(&self, key: &str, value: &str) -> Result<String, String> {
        let keys = self.options.keys.as_ref();
        let target = format!("forward {}", self.cluster.name);
        let lookup = keys.and_then(|keys| {
            let access = keys.access.clone()?;
            let label = keys.name.clone();
            Some(move |reference: String| async move {
                let found = access.lookup(&reference, &label).await;
                found.map(|found| found.value).map_err(|missing| missing.error)
            })
        });
        let files = keys.map(|keys| keys.files.as_ref());
        fetch_private(files, &target, key, value, lookup, Some(self.options.stop.clone())).await
    }

    fn hide(&self) -> Hide {
        match &self.options.keys {
            Some(keys) => {
                let files = keys.files.clone();
                Arc::new(move |text: &str| files.hide(text))
            }
            None => Arc::new(str::to_owned),
        }
    }

    /// Opens the ssh tunnel of the cluster for this proxy alone, as `open_cluster` opens it.
    async fn open_tunnel(&self, tunnel: &Value, handle: &mut ForwardHandle, login: &mut Login) -> Result<(), String> {
        let text = |key: &str| tunnel.get(key).and_then(Value::as_str);
        let local = tunnel["localPort"]
            .as_u64()
            .and_then(|port| u16::try_from(port).ok())
            .unwrap_or_default();
        // A port of the tunnel that something holds already: said as it is, before ssh runs, whose own words would name
        // the address. A bind tells first, so the tunnel that holds it gets no connection.
        if port_held(local) || port_listening(local, Duration::from_millis(500)).await {
            return Err(tunnel_port_in_use(local));
        }
        let socket = paths::socket_path("tun", &self.cluster.name, self.env)?;
        let identity = match text("identityFile") {
            Some(file) => Some(self.made("tunnel.identityFile", file).await?),
            None => None,
        };
        let host = text("host").unwrap_or_default().to_owned();
        let forward = format!("127.0.0.1:{local}:{}", text("remote").unwrap_or_default());
        let extra = ["-L".to_owned(), forward];
        let options: Vec<String> = tunnel["options"]
            .as_array()
            .map(|list| list.iter().map(js::to_text).collect())
            .unwrap_or_default();
        let words = TunnelWords {
            socket: &socket,
            host: &host,
            extra: &extra,
            identity: identity.as_deref(),
            options: &options,
        };
        let again = self.options.again;
        let secret = text("passwordEnv");
        let master = match (&self.options.password, secret) {
            (Some(password), Some(secret)) => {
                let mut way = tunnel.as_object().cloned().unwrap_or_default();
                way.insert("name".into(), password.name.clone().into());
                let with = LookUp {
                    askpass: password.askpass.as_ref(),
                    way: &way,
                    reconnect: again,
                    has_key: text("identityFile").is_some(),
                    stop: Some(&self.options.stop),
                    stopped: &|| false,
                };
                let value = password.access.lookup(secret, &password.name);
                match look_up_login(with, value).await {
                    Next::Fail(error) => return Err(format!("ssh tunnel: {error}")),
                    // A tunnel with an identityFile whose value is not found opens with the key alone, batch.
                    Next::KeyAlone(missing) => self.master(&words, None, true).await.map_err(|failed| {
                        login.gave_secret = failed.gave_secret.clone();
                        format!("ssh tunnel: {}", login_texts::key_alone_text(&failed.error, &missing))
                    })?,
                    Next::Value(found) => {
                        login.from = Some(found.from.clone());
                        let password = PasswordLogin {
                            askpass: password.askpass.as_ref(),
                            way: &way,
                            value: &found.value,
                            reconnect: again,
                        };
                        self.master(&words, Some(password), again).await.map_err(|failed| {
                            login.gave_secret = failed.gave_secret.clone();
                            format!("ssh tunnel: {}", failed.error)
                        })?
                    }
                }
            }
            _ => self
                .master(&words, None, again)
                .await
                .map_err(|failed| format!("ssh tunnel: {}", failed.error))?,
        };
        login.unused_secrets = master.unused_secrets;
        handle.tunnel = Some(OwnTunnel {
            ssh: self.ssh.clone(),
            host,
            socket,
            pid: master.pid,
        });
        Ok(())
    }

    /// One open of the ssh connection of the tunnel. With a password it is never `batch`.
    fn master<'a>(
        &'a self,
        words: &'a TunnelWords<'a>,
        password: Option<PasswordLogin<'a>>,
        batch: bool,
    ) -> Boxed<'a, Result<Master, OpenFailed>> {
        let batch = batch && password.is_none();
        let open = MasterOpen {
            socket: words.socket,
            host: words.host,
            extra: words.extra,
            identity_file: words.identity,
            options: words.options,
            stop: Some(self.options.stop.clone()),
            batch,
            login: password,
            hide: self.hide(),
        };
        self.ssh.open_master(open, self.env)
    }

    /// The steps of the start; what they open is in `handle`, which closes it.
    async fn steps(
        &self,
        handle: &mut ForwardHandle,
        login: &mut Login,
    ) -> Result<(Option<&'static str>, Option<String>), String> {
        let options = self.options;
        let name = &self.cluster.name;
        let socket = paths::socket_path("kfw", name, self.env)?;
        let dir = paths::socket_dir(self.env)?;
        paths::ensure_dir(&dir)?;
        let kubeconfig = self.made("kubeconfig", self.cluster.kubeconfig).await?;
        // Said without its path, which a port forward never shows.
        if fs::metadata(&kubeconfig).is_err() {
            return Err("its kubeconfig file is not found".to_owned());
        }
        if options.own_tunnel
            && let Some(tunnel) = self.cluster.tunnel
        {
            self.open_tunnel(tunnel, handle, login).await?;
        }
        aborted(&options.stop)?;
        let _ = fs::remove_file(&socket);
        handle.socket.clone_from(&socket);
        let log_name = format!("fwd-{name}.log");
        let log_path = js::path::join(&[&options.session_dir, &log_name]);
        let log = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&log_path)
            .map_err(|error| js::system_error(&error, "open", &[&log_path]))?;
        let mut env = self.env.clone();
        env.insert("KUBERC".to_owned(), "off".to_owned());
        env.insert("KUBECTL_KUBERC".to_owned(), "false".to_owned());
        let program = paths::kubectl_bin(self.env);
        let spawned_at = millis();
        // A kubectl that cannot be started has no socket either: it is said as one that did not start.
        handle.proxy = Proxy::start(Start {
            program: &program,
            args: &proxy_args(&kubeconfig, &socket, self.places, options.version),
            env: &env,
            log,
            group: true,
            listed_group: true,
            started_at: Some(spawned_at),
        })
        .ok();
        if let Some(pid) = handle.pid() {
            let file = js::path::join(&[&dir, &format!("fwd-{name}.pid")]);
            handle.pid_file = Some(file.clone());
            // group: the proxy leads a process group, so the cleanup sends its SIGKILL to the whole group.
            let write = |started_at: Value| {
                let record = json!({
                    "pid": pid, "startedAt": started_at, "program": js::path::basename(&program, None), "group": true,
                });
                let text = format!("{}\n", js::stringify(&record));
                paths::write_file_atomic(&file, text.as_bytes(), || true)
            };
            write(spawned_at.into())?;
            let started = tokio::task::spawn_blocking(move || process_start_time(pid)).await;
            match started.ok().flatten() {
                Some(started) => write(started.into())?,
                None => write(spawned_at.into())?,
            };
        }
        let until = tokio::time::Instant::now() + Duration::from_millis(options.start_ms);
        let alive = |handle: &ForwardHandle| handle.proxy.as_ref().is_some_and(|proxy| !proxy.exited());
        let mut up = false;
        while !up && alive(handle) && tokio::time::Instant::now() < until {
            up = UnixStream::connect(&socket).await.is_ok();
            if !up {
                tokio::select! {
                    biased;
                    () = stopped(options.stop.clone()) => return Err(ABORTED.to_owned()),
                    () = tokio::time::sleep(Duration::from_millis(100)) => {}
                }
            }
        }
        let mut version = None;
        let mut problem = None;
        if !up {
            problem = Some(reasons::PROXY_GONE);
        } else if options.version {
            match version_of(&socket, options.stop.clone()).await {
                Ok(found) => version = Some(found),
                Err(reason) => problem = Some(reason),
            }
        }
        if up
            && problem.is_none()
            && let Some(first) = self.places.first()
        {
            problem = place_problem(&socket, first, PROBE, Some(options.stop.clone())).await;
        }
        aborted(&options.stop)?;
        if problem == Some(reasons::PROXY_GONE) {
            let told = if options.own_tunnel {
                log_tail(&log_path)?
            } else {
                format!("; see {log_name}")
            };
            return Err(format!("the kubectl proxy of the forwards did not start{told}"));
        }
        Ok((problem, version))
    }
}

/// Starts the proxy of the forwards of a cluster for its places. A failure leaves nothing running. With the own tunnel
/// (a cluster that is open for the port forwards only, and `ksproxy doctor`) the ssh tunnel of the cluster is opened
/// first and closed with the proxy.
pub async fn open_forward(
    target: &Object,
    places: &[Place],
    options: &ForwardOptions,
    ssh: &Arc<dyn SshConnections>,
    env: &Env,
) -> ForwardOpen {
    let cluster = Cluster {
        name: target.get("name").map(js::to_text).unwrap_or_default(),
        kubeconfig: target.get("kubeconfig").and_then(Value::as_str).unwrap_or_default(),
        tunnel: target.get("tunnel").filter(|tunnel| js::is_truthy(tunnel)),
    };
    let mut handle = ForwardHandle::empty(env);
    handle.files = options
        .keys
        .as_ref()
        .map(|keys| (keys.files.clone(), format!("forward {}", cluster.name)));
    let opening = Opening {
        cluster,
        places,
        options,
        ssh,
        env,
    };
    let mut login = Login::default();
    let done = opening.steps(&mut handle, &mut login).await;
    let Login {
        from,
        gave_secret,
        unused_secrets,
    } = login;
    let said = ForwardOpen {
        from,
        gave_secret,
        unused_secrets,
        ..ForwardOpen::default()
    };
    match done {
        Ok((problem, version)) => ForwardOpen {
            handle: Some(Arc::new(handle)),
            problem: problem.map(str::to_owned),
            version,
            ..said
        },
        Err(error) => {
            handle.close(FORWARD_CLOSE).await;
            ForwardOpen {
                error: (opening.hide())(&error),
                ..said
            }
        }
    }
}

/// What a start of the proxy of the forwards gave.
#[derive(Clone, Default)]
pub struct ForwardOpen {
    /// The running proxy; None when it failed, with `error`.
    pub handle: Option<Arc<ForwardHandle>>,
    pub error: String,
    /// The fixed reason of its first answer: the login failed, the role is short.
    pub problem: Option<String>,
    /// The version of the cluster, when it was asked.
    pub version: Option<String>,
    /// Where the saved password of its own tunnel came from, and what the login said about it.
    pub from: Option<String>,
    pub gave_secret: Option<String>,
    pub unused_secrets: Vec<String>,
}

impl ForwardOpen {
    pub fn up(handle: Arc<ForwardHandle>) -> ForwardOpen {
        ForwardOpen {
            handle: Some(handle),
            ..ForwardOpen::default()
        }
    }

    pub fn failed(error: impl Into<String>) -> ForwardOpen {
        ForwardOpen {
            error: error.into(),
            ..ForwardOpen::default()
        }
    }
}

/// The saved password of the login of the ssh tunnel of a cluster.
#[derive(Clone)]
pub struct TunnelPassword {
    pub askpass: Arc<dyn Askpass>,
    /// What its questions name.
    pub name: String,
    pub access: Arc<dyn Access>,
}

/// What a kubeconfig or a key from a source needs.
#[derive(Clone)]
pub struct Keys {
    pub files: Arc<dyn SecretFiles>,
    pub access: Option<Arc<dyn Access>>,
    /// What the questions of the lookup name.
    pub name: String,
}

/// What a start of the proxy gets, beside the cluster and its places.
#[derive(Clone)]
pub struct ForwardOptions {
    pub session_dir: String,
    /// The proxy opens the ssh tunnel of the cluster itself.
    pub own_tunnel: bool,
    /// The proxy lets GET /version through too, and that is the first answer.
    pub version: bool,
    pub start_ms: u64,
    pub stop: Stop,
    /// A reconnect: its ssh cannot ask a question.
    pub again: bool,
    pub password: Option<TunnelPassword>,
    pub keys: Option<Keys>,
}

/// The work of forward.js and pod-stream.js that the routes use, so that a test gives its own.
pub trait Forwards: Send + Sync {
    fn open(&self, target: Object, places: Vec<Place>, options: ForwardOptions) -> Boxed<'static, ForwardOpen>;
    fn close(&self, handle: Arc<ForwardHandle>) -> Boxed<'static, ()>;
    /// What the proxy says about a place: None when it works, else a fixed reason.
    fn health(&self, handle: Arc<ForwardHandle>, place: Place, stop: Option<Stop>) -> Boxed<'static, Option<String>>;
    fn stream(&self, socket: &str, place: &Place) -> Box<dyn RouteStream>;
}

/// The forwards of this system: the proxy of a cluster over `ssh`, and streams through it.
pub struct KubeForwards {
    ssh: Arc<dyn SshConnections>,
    env: Env,
}

impl KubeForwards {
    pub fn new(ssh: Arc<dyn SshConnections>, env: Env) -> KubeForwards {
        KubeForwards { ssh, env }
    }
}

impl Forwards for KubeForwards {
    fn open(&self, target: Object, places: Vec<Place>, options: ForwardOptions) -> Boxed<'static, ForwardOpen> {
        let (ssh, env) = (self.ssh.clone(), self.env.clone());
        Box::pin(async move { open_forward(&target, &places, &options, &ssh, &env).await })
    }

    fn close(&self, handle: Arc<ForwardHandle>) -> Boxed<'static, ()> {
        Box::pin(async move { handle.close(FORWARD_CLOSE).await })
    }

    fn health(&self, handle: Arc<ForwardHandle>, place: Place, stop: Option<Stop>) -> Boxed<'static, Option<String>> {
        Box::pin(async move { forward_health(&handle, &place, stop).await.map(str::to_owned) })
    }

    fn stream(&self, socket: &str, place: &Place) -> Box<dyn RouteStream> {
        Box::new(PodStream::open(socket, place))
    }
}
