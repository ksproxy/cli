//! A kubernetes target that is open (src/kinds/kubernetes/cluster.js): its tunnel and its proxy, the checks through
//! it, what is left behind, and the files of its session.

use crate::lock::reject_paths;
use crate::process::{Proxy, Start};
use http_body_util::{BodyExt, Empty};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use ksp_base::session::{command_line, is_proxy_command, pid_gone, process_start_time};
use ksp_base::text::clip;
use ksp_base::traits::{Boxed, Checkup, Hide, MasterOpen, OpenFailed, PasswordLogin, SshConnections, Stop, stopped};
use ksp_base::{Env, Object, js, paths, session, started};
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;

/// The times of a close: SIGTERM, then SIGKILL after `GRACE`, whose exit is waited for up to `KILL`.
pub const GRACE: Duration = Duration::from_millis(2000);
pub const KILL: Duration = Duration::from_millis(1000);
/// The limit of the start of a proxy.
const START: Duration = Duration::from_secs(10);
const PROBE: Duration = Duration::from_secs(4);
const VERSION_LIMIT: usize = 65536;

/// The ssh tunnel of an open cluster.
struct OwnTunnel {
    ssh: Arc<dyn SshConnections>,
    host: String,
    socket: String,
    pid: Option<i32>,
}

/// What `open` keeps of a cluster, in `Opened::held`. Dropping it without `close` ends the proxy and the tunnel.
pub struct ClusterHandle {
    /// `{ host, socket, pid }` of its ssh tunnel, or null.
    pub tunnel: Value,
    /// "up", "auth" or "fail".
    pub state: String,
    proxy: Option<Arc<Proxy>>,
    own_tunnel: Option<OwnTunnel>,
    pid_file: Option<String>,
    env: Env,
    /// True once a close has ended. It is held for the whole of one, so that a second close returns when the first did.
    done: tokio::sync::Mutex<bool>,
}

impl ClusterHandle {
    /// A handle with nothing running: of a record, and of a test.
    pub fn recorded(tunnel: Value, state: &str) -> ClusterHandle {
        ClusterHandle {
            tunnel,
            state: state.to_owned(),
            proxy: None,
            own_tunnel: None,
            pid_file: None,
            env: Env::default(),
            done: tokio::sync::Mutex::new(false),
        }
    }

    /// The pid of its proxy.
    pub fn pid(&self) -> Option<i32> {
        self.proxy.as_ref().map(|proxy| proxy.pid())
    }

    /// The SIGKILL of the proxy, at the end of a close and at the close limit of the kind.
    pub fn kill(&self) {
        if let Some(proxy) = &self.proxy {
            proxy.kill();
        }
    }

    /// Stops the proxy, then closes its ssh connection, then removes the pid file. The SIGTERM goes to the proxy alone:
    /// a browser that a login opened lives on.
    pub async fn close(&self, grace: Duration, kill: Duration) {
        let mut done = self.done.lock().await;
        if *done {
            return;
        }
        if let Some(proxy) = &self.proxy
            && !proxy.exited()
        {
            proxy.signal(libc::SIGTERM);
            if !proxy.wait(grace).await {
                proxy.kill();
                proxy.wait(kill).await;
            }
        }
        if let Some(tunnel) = &self.own_tunnel {
            let closed = tunnel
                .ssh
                .close_master(&tunnel.socket, &tunnel.host, tunnel.pid, &self.env);
            closed.await;
        }
        if let Some(file) = &self.pid_file {
            let _ = fs::remove_file(file);
        }
        *done = true;
    }
}

/// A close that was given up half way leaves the rest to this.
impl Drop for ClusterHandle {
    fn drop(&mut self) {
        if *self.done.get_mut() {
            return;
        }
        self.kill();
        if let Some(tunnel) = self.own_tunnel.take()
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
        if let Some(file) = &self.pid_file {
            let _ = fs::remove_file(file);
        }
    }
}

/// The text of a port of a tunnel that something holds already, as `ksproxy portforward` says it.
pub fn tunnel_port_in_use(port: u16) -> String {
    format!("port {port} of its tunnel is already in use")
}

/// The kubeconfig of the session: the proxy of each target, with no credential.
pub fn kubeconfig_text(targets: &[(String, String)]) -> String {
    let mut lines = vec![
        "apiVersion: v1".to_owned(),
        "kind: Config".to_owned(),
        "clusters:".to_owned(),
    ];
    for (name, port) in targets {
        lines.push(format!(
            "- name: {name}\n  cluster:\n    server: http://127.0.0.1:{port}"
        ));
    }
    lines.extend([
        "users:".to_owned(),
        "- name: none".to_owned(),
        "  user: {}".to_owned(),
        "contexts:".to_owned(),
    ]);
    for (name, _) in targets {
        lines.push(format!(
            "- name: {name}\n  context:\n    cluster: {name}\n    user: none"
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

/// The words of `kubectl proxy` of a target.
pub fn proxy_args(kubeconfig: &str, port: &str, reject: &str) -> Vec<String> {
    vec![
        "--kubeconfig".to_owned(),
        kubeconfig.to_owned(),
        "proxy".to_owned(),
        "--address=127.0.0.1".to_owned(),
        format!("--port={port}"),
        format!("--reject-paths={reject}"),
    ]
}

/// The words of a call of the agent.
pub fn kubectl_args(kubeconfig: &str, name: &str, args: &[String]) -> Vec<String> {
    let mut out: Vec<String> = ["--kubeconfig", kubeconfig, "--context", name]
        .map(str::to_owned)
        .into();
    out.extend_from_slice(args);
    out
}

/// What `open_cluster` opens a cluster with.
pub struct Opening<'a> {
    /// The checked target, its kubeconfig and key already the files to use.
    pub target: &'a Object,
    pub session_dir: &'a str,
    pub ssh: Arc<dyn SshConnections>,
    /// Ends the ssh of the tunnel.
    pub stop: Option<Stop>,
    /// The ssh cannot ask a question (a reconnect, or the key alone).
    pub batch: bool,
    /// The proxy runs in a session of its own (the screen of `start`).
    pub group: bool,
    /// The stop of the run, which ends a proxy of the screen while its start is waited for.
    pub screen_stop: Option<Stop>,
    /// The stop of the run. Once it was asked, a proxy that has ended did not fail to start: a Ctrl-C ended it.
    pub run_stop: Option<Stop>,
    pub password: Option<PasswordLogin<'a>>,
    pub hide: Hide,
}

/// An open cluster, and the saved passwords that the login of its tunnel did not need.
pub struct OpenCluster {
    pub handle: ClusterHandle,
    pub unused_secrets: Vec<String>,
}

fn port_of(value: &Value) -> Option<u16> {
    value.as_u64().and_then(|port| u16::try_from(port).ok())
}

fn text_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Opens the ssh tunnel of the cluster, when it has one, then its kubectl proxy, and asks the cluster for its version.
pub async fn open_cluster(mut opening: Opening<'_>, env: &Env) -> Result<OpenCluster, OpenFailed> {
    let login = opening.password.take();
    let target = opening.target;
    let name = target.get("name").map(js::to_text).unwrap_or_default();
    let kubeconfig = target.get("kubeconfig").and_then(Value::as_str).unwrap_or_default();
    if fs::metadata(kubeconfig).is_err() {
        return Err((opening.hide)(&format!("kubeconfig not found: {kubeconfig}")).into());
    }
    let port_value = target.get("proxyPort").unwrap_or(&Value::Null);
    let port = port_of(port_value).ok_or_else(|| OpenFailed::from("the proxy port is no port".to_owned()))?;
    if port_listening(port, Duration::from_millis(500)).await {
        return Err(format!("port {port} is already in use").into());
    }
    let mut handle = ClusterHandle::recorded(Value::Null, "");
    handle.env = env.clone();
    let mut unused_secrets = Vec::new();
    let tunnel = target.get("tunnel").filter(|tunnel| js::is_truthy(tunnel));
    if let Some(tunnel) = tunnel {
        let local = port_of(&tunnel["localPort"]).unwrap_or_default();
        if login.is_some() && (port_held(local) || port_listening(local, Duration::from_millis(500)).await) {
            return Err(tunnel_port_in_use(local).into());
        }
        let socket = paths::socket_path("tun", &name, env)?;
        let host = text_of(tunnel, "host").to_owned();
        let forward = format!("127.0.0.1:{local}:{}", text_of(tunnel, "remote"));
        let options: Vec<String> = tunnel["options"]
            .as_array()
            .map(|list| list.iter().map(js::to_text).collect())
            .unwrap_or_default();
        let batch = opening.batch && login.is_none();
        let open = MasterOpen {
            socket: &socket,
            host: &host,
            extra: &["-L".to_owned(), forward],
            identity_file: tunnel.get("identityFile").and_then(Value::as_str),
            options: &options,
            stop: opening.stop.clone(),
            batch,
            login,
            hide: opening.hide.clone(),
        };
        let master = opening.ssh.open_master(open, env).await.map_err(|failed| OpenFailed {
            error: format!("ssh tunnel: {}", failed.error),
            gave_secret: failed.gave_secret,
            late: failed.late,
        })?;
        unused_secrets = master.unused_secrets;
        handle.tunnel = json!({ "host": host, "socket": socket, "pid": master.pid });
        handle.own_tunnel = Some(OwnTunnel {
            ssh: opening.ssh.clone(),
            host,
            socket,
            pid: master.pid,
        });
    }
    // From here on what is open is closed when the handle is dropped, but a failure closes it before it is said.
    let started = start_proxy(&opening, &name, kubeconfig, port, &mut handle, env).await;
    match started {
        Ok(state) => {
            handle.state = state.to_owned();
            Ok(OpenCluster { handle, unused_secrets })
        }
        Err(error) => {
            handle.close(GRACE, KILL).await;
            Err(error.into())
        }
    }
}

/// Sends SIGINT to the group of the proxy when the stop of the run comes while it starts; ends with the start.
struct StopWatch(Option<tokio::task::JoinHandle<()>>);

impl StopWatch {
    fn new(stop: Option<Stop>, proxy: Arc<Proxy>) -> StopWatch {
        // A stop that came before the spawn does nothing here.
        let stop = stop.filter(|stop| !*stop.borrow());
        StopWatch(stop.map(|stop| {
            tokio::spawn(async move {
                stopped(stop).await;
                proxy.signal_group(libc::SIGINT);
            })
        }))
    }
}

impl Drop for StopWatch {
    fn drop(&mut self) {
        if let Some(task) = &self.0 {
            task.abort();
        }
    }
}

/// The state of the cluster once its proxy runs, or why it did not start.
async fn start_proxy(
    opening: &Opening<'_>,
    name: &str,
    kubeconfig: &str,
    port: u16,
    handle: &mut ClusterHandle,
    env: &Env,
) -> Result<&'static str, String> {
    let log_name = format!("kube-{name}.log");
    let log_path = js::path::join(&[opening.session_dir, &log_name]);
    let log = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(&log_path)
        .map_err(|error| js::system_error(&error, "open", &[&log_path]))?;
    let not_started = || format!("kubectl proxy did not start; see {log_name}");
    let block = ksp_base::block::read_block(opening.target.get("block"))?;
    let allow = opening.target.get("allow").unwrap_or(&Value::Null).clone();
    // The lock tries commands against the rules, which can take long with regex rules.
    let of = Env::from_process();
    let reject = tokio::task::spawn_blocking(move || reject_paths(&allow, &block, &of))
        .await
        .map_err(|_| not_started())?;
    let program = paths::kubectl_bin(env);
    // Looked at again: the login of the tunnel can take long, and another program can have taken the port meanwhile.
    if port_listening(port, Duration::from_millis(500)).await {
        return Err(format!("port {port} is already in use"));
    }
    let proxy = Proxy::start(Start {
        program: &program,
        args: &proxy_args(kubeconfig, &port.to_string(), &reject),
        env,
        log,
        group: opening.group,
        listed_group: false,
        started_at: None,
    })
    .map_err(|_| not_started())?;
    handle.proxy = Some(proxy.clone());
    let _stop = StopWatch::new(opening.screen_stop.clone(), proxy.clone());
    handle.pid_file = Some(write_pid_file(name, &program, proxy.pid(), opening.group, env).await?);
    let until = tokio::time::Instant::now() + START;
    let mut listening = false;
    while !proxy.exited() && tokio::time::Instant::now() < until {
        if port_listening(port, Duration::from_millis(500)).await {
            listening = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    if !listening {
        return Err(not_started());
    }
    let state = probe_version(port, PROBE).await;
    // A proxy that is gone did not start, and what answered on its port was another program. Unless the run is being
    // stopped: the Ctrl-C of the terminal ends the proxy too, and the open then ends as that of Node, which looks at no
    // exit here.
    if proxy.exited() && !stop_asked(opening.run_stop.clone()).await {
        return Err(not_started());
    }
    Ok(state)
}

// The same signal reaches the proxy and this process, and the proxy can be seen gone before the stop is known here.
const STOP_HEARD: Duration = Duration::from_millis(500);

async fn stop_asked(stop: Option<Stop>) -> bool {
    match stop {
        Some(stop) => tokio::time::timeout(STOP_HEARD, stopped(stop)).await.is_ok(),
        None => false,
    }
}

/// The record by which a later run finds the proxy of a run that was killed.
async fn write_pid_file(name: &str, program: &str, pid: i32, group: bool, env: &Env) -> Result<String, String> {
    let dir = paths::socket_dir(env)?;
    paths::ensure_dir(&dir)?;
    let file = js::path::join(&[&dir, &format!("kube-{name}.pid")]);
    let started = tokio::task::spawn_blocking(move || process_start_time(pid)).await;
    let mut record = Object::new();
    record.insert("pid".into(), pid.into());
    record.insert("startedAt".into(), json!(started.ok().flatten()));
    record.insert("program".into(), js::path::basename(program, None).into());
    if group {
        record.insert("group".into(), true.into());
    }
    let text = format!("{}\n", js::stringify(&record.into()));
    paths::write_file_atomic(&file, text.as_bytes(), || true)?;
    Ok(file)
}

/// Whether a bind of 127.0.0.1 at the port fails because something holds it. It makes no connection.
pub fn port_held(port: u16) -> bool {
    started::port_is_held(port)
}

/// A connection whose own port is that port met itself, which loopback can do when nothing listens there.
fn answered(own: u16, port: u16) -> bool {
    own != port
}

/// What a try to connect to the port says: a connection that met itself is nobody listening.
fn heard(met: io::Result<TcpStream>, port: u16) -> bool {
    met.is_ok_and(|socket| socket.local_addr().is_ok_and(|own| answered(own.port(), port)))
}

/// Whether something accepts a connection on the port of this machine.
pub async fn port_listening(port: u16, limit: Duration) -> bool {
    let met = tokio::time::timeout(limit, TcpStream::connect(("127.0.0.1", port))).await;
    met.is_ok_and(|met| heard(met, port))
}

/// `GET /version` on the port of this machine: the status, and with `whole` the body up to `VERSION_LIMIT` bytes, None
/// when it is longer. An error when what was asked for did not come.
async fn get_version(port: u16, whole: bool) -> Result<(u16, Option<Vec<u8>>), ()> {
    let stream = TcpStream::connect(("127.0.0.1", port)).await.map_err(drop)?;
    let (mut send, connection) = hyper::client::conn::http1::handshake::<_, Empty<Bytes>>(TokioIo::new(stream))
        .await
        .map_err(drop)?;
    let request = hyper::Request::get("/version")
        .header("host", format!("127.0.0.1:{port}"))
        .body(Empty::new())
        .map_err(drop)?;
    let answer = async {
        let response = send.send_request(request).await.map_err(drop)?;
        let status = response.status().as_u16();
        if !whole {
            return Ok((status, None));
        }
        let mut body = response.into_body();
        let mut read = Vec::new();
        while let Some(frame) = body.frame().await {
            if let Ok(data) = frame.map_err(drop)?.into_data() {
                if read.len() + data.len() > VERSION_LIMIT {
                    return Ok((status, None));
                }
                read.extend_from_slice(&data);
            }
        }
        Ok((status, Some(read)))
    };
    // The connection is driven beside the answer, and dropped with it.
    tokio::pin!(connection, answer);
    tokio::select! {
        biased;
        answered = &mut answer => answered,
        _ = &mut connection => answer.await,
    }
}

/// "up", "auth" or "fail": what `GET /version` through the proxy says. Only the status counts.
pub async fn probe_version(port: u16, limit: Duration) -> &'static str {
    match tokio::time::timeout(limit, get_version(port, false)).await {
        Ok(Ok((200, _))) => "up",
        Ok(Ok((401 | 403, _))) => "auth",
        _ => "fail",
    }
}

/// The answer of the check for a reply of `GET /version`.
fn version_answer(status: u16, body: Option<&[u8]>) -> (bool, String) {
    if status == 401 || status == 403 {
        return (false, format!("the cluster rejected the credential (HTTP {status})"));
    }
    if status != 200 {
        return (false, format!("the cluster answered HTTP {status}"));
    }
    let Some(body) = body else {
        return (false, "the cluster gave an answer that is too long".to_owned());
    };
    let parsed = js::parse(&String::from_utf8_lossy(body)).ok();
    match parsed
        .as_ref()
        .and_then(|value| value.get("gitVersion"))
        .and_then(Value::as_str)
    {
        Some(version) if !version.is_empty() => (true, format!("server {}", clip(&plain(version), 64))),
        _ => (false, "the cluster gave an answer that is not a version".to_owned()),
    }
}

/// Each run of control characters as one space.
pub(crate) fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = false;
    for c in text.chars() {
        let control = c <= '\u{1f}' || c == '\u{7f}';
        if !control {
            out.push(c);
        } else if !run {
            out.push(' ');
        }
        run = control;
    }
    out
}

/// The check of `ksproxy doctor`: `GET /version` through the local proxy, nothing else.
pub async fn version_check(port: u16, limit: Duration, stop: Option<Stop>) -> Checkup {
    let stop = async {
        match stop {
            Some(stop) => stopped(stop).await,
            None => std::future::pending().await,
        }
    };
    let lost = "no answer in time, or the check was stopped";
    let (ok, detail) = tokio::select! {
        biased;
        () = stop => (false, lost.to_owned()),
        () = tokio::time::sleep(limit) => (false, lost.to_owned()),
        answer = get_version(port, true) => match answer {
            Ok((status, body)) => version_answer(status, body.as_deref()),
            Err(()) => (false, "the proxy is not answering".to_owned()),
        },
    };
    Checkup {
        ok,
        detail,
        way_out: None,
    }
}

/// A signal of the cleanup: to the program `pid`, or with a number below zero to the group of that pid.
pub type Kill = Arc<dyn Fn(i32, i32) -> io::Result<()> + Send + Sync>;

fn send(pid: i32, number: i32) -> io::Result<()> {
    if pid < 0 {
        session::signal_group(-pid, number)
    } else {
        session::signal(pid, number)
    }
}

struct Record {
    pid: i32,
    started: f64,
    program: Option<String>,
    group: bool,
}

fn record_of(file: &str) -> Option<Record> {
    let text = fs::read(file).ok()?;
    let record = js::parse(&String::from_utf8_lossy(&text)).ok()?;
    Some(Record {
        pid: record.get("pid").and_then(session::pid_of)?,
        started: record.get("startedAt").and_then(Value::as_f64)?,
        program: record.get("program").and_then(Value::as_str).map(str::to_owned),
        group: record.get("group") == Some(&Value::Bool(true)),
    })
}

/// Stops the proxy of one record; true when it was signalled.
async fn reap(record: Record, kill: &Kill, deadline: Duration) -> bool {
    if kill(record.pid, 0).is_err() {
        return false;
    }
    let pid = record.pid;
    let seen = tokio::task::spawn_blocking(move || (process_start_time(pid), command_line(pid))).await;
    let Ok((Some(started), Some(command))) = seen else {
        return false;
    };
    // Still the same process, and a proxy.
    if (started as f64 - record.started).abs() > 5000.0 || !is_proxy_command(&command, record.program.as_deref()) {
        return false;
    }
    if kill(pid, libc::SIGTERM).is_err() {
        return false;
    }
    let gone = || kill(pid, 0).is_err() && pid_gone(pid);
    let until = tokio::time::Instant::now() + deadline;
    while !gone() && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    if !gone() {
        // Already gone is fine.
        let _ = kill(if record.group { -pid } else { pid }, libc::SIGKILL);
    }
    true
}

/// Stops the proxies that a start which died left, by their pid files, which are removed; how many were signalled.
pub fn reap_stale_proxies(socket_dir: &str, kill: Option<Kill>, deadline: Duration) -> Boxed<'static, usize> {
    let dir = socket_dir.to_owned();
    let kill = kill.unwrap_or_else(|| Arc::new(send));
    Box::pin(async move {
        let Ok(entries) = fs::read_dir(&dir) else {
            return 0;
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.ends_with(".pid"))
            .collect();
        names.sort();
        let mut signalled = 0;
        for name in names {
            let file = js::path::join(&[&dir, &name]);
            if let Some(record) = record_of(&file) {
                signalled += usize::from(reap(record, &kill, deadline).await);
            }
            let _ = fs::remove_file(&file);
        }
        signalled
    })
}

#[cfg(test)]
#[path = "../tests/common/ports.rs"]
mod ports;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cluster::ports;
    use std::sync::atomic::AtomicBool as Flag;
    use std::sync::atomic::Ordering;

    // A program that another thread starts while the port is looked at would hold the listener of the look.
    #[test]
    fn a_look_at_a_port_does_not_leave_it_held_for_the_programs_that_start_meanwhile() {
        // Not one that the system gives by itself: another copy of this program could get the same, and they would look
        // at each other.
        let port = ports::free_port(30_000);
        let done = Arc::new(Flag::new(false));
        let starts: Vec<_> = (0..4)
            .map(|n| {
                let done = done.clone();
                std::thread::spawn(move || {
                    let env = Env::from_iter([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]);
                    while !done.load(Ordering::SeqCst) {
                        // As `ps` is run for the start time of a proxy: without `Starting`.
                        if n % 2 == 0 {
                            ksp_base::exec::run_sync("true", &[], &env, Duration::from_secs(5));
                            continue;
                        }
                        let starting = started::starting();
                        let mut command = ksp_base::exec::command("true", &env);
                        let child = started::spawn_alone(|| command.spawn());
                        drop(starting);
                        if let Ok(mut child) = child {
                            let _ = child.wait();
                        }
                    }
                })
            })
            .collect();
        let seen = (0..3000).filter(|_| port_held(port) || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
        let seen = seen.count();
        done.store(true, Ordering::SeqCst);
        for thread in starts {
            thread.join().unwrap();
        }
        assert_eq!(seen, 0);
    }

    // test/kube-extra.test.js: a connection that met itself is no answer.
    // A socket bound to a port and connected to that port meets itself.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_look_that_met_itself_finds_nothing_listening() {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = socket.local_addr().unwrap();
        let met = socket.connect(address).await;
        assert!(met.is_ok());
        assert!(!heard(met, address.port()));
    }

    #[test]
    fn a_connection_that_met_itself_is_no_answer() {
        assert!(!answered(4321, 4321));
        assert!(answered(50123, 4321));
    }
}
