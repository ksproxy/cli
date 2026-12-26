//! What a killed `ksproxy doctor` leaves, and how the next `doctor` or `start` cleans it up, all of them the built
//! program: the "Root" cases of test/doctor-leftovers.test.js. The ssh is the stand-in of the part ssh, the kubectl this
//! test program (`fake_kubectl`).

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Stdio;
use std::time::Duration;

use ksp_base::{Env, exec, js, started};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};

#[path = "../../start/tests/support/ports.rs"]
mod pick;

use pick::free_port;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ksproxy");
const FAKE_SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ssh/tests/common/fake-ssh.sh");

// The variables of the stand-in kubectl: this program, and the file that it writes when it holds a request.
const EXE: &str = "KSPROXY_TEST_KUBECTL";
const HELD: &str = "KSPROXY_TEST_HELD";

/// Not a test: the program that the stand-in `kubectl` of a world runs, `kubectl proxy`. It answers the first GET
/// /version, the probe of the open, and with HELD no later one: the check of doctor waits.
#[test]
fn fake_kubectl() {
    if std::env::var_os(EXE).is_none() {
        return;
    }
    let port: u16 = std::env::args()
        .find_map(|word| word.strip_prefix("--port=").and_then(|port| port.parse().ok()))
        .expect("a port");
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("the port");
    let mut versions = 0;
    let mut held: Vec<TcpStream> = Vec::new();
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let mut asked = [0_u8; 4096];
        let Ok(read) = stream.read(&mut asked) else { continue };
        let asked = String::from_utf8_lossy(&asked[..read]).into_owned();
        if asked.is_empty() {
            continue;
        }
        let version = asked.starts_with("GET /version ");
        versions += u32::from(version);
        if let Some(file) = std::env::var_os(HELD).filter(|_| version && versions > 1) {
            std::fs::write(file, "held\n").unwrap();
            held.push(stream);
            continue;
        }
        let body = if version {
            r#"{"major":"1","minor":"31","gitVersion":"v1.31.2"}"#
        } else {
            "{}"
        };
        let answer = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(answer.as_bytes()).ok();
    }
}

// A world with ssh web1 and the cluster lab behind an ssh tunnel, in the default inventory.
struct World {
    folder: String,
    env: Env,
    port: u16,
}

impl World {
    fn new(name: &str) -> World {
        let folder = format!("/tmp/krl-{}-{name}", tmp_names::tag());
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(format!("{folder}/config")).unwrap();
        let folder = std::fs::canonicalize(&folder).unwrap().to_str().unwrap().to_owned();
        let (port, tunnel) = (free_port(), free_port());
        let inventory = json!({
            "ssh": [{"name": "web1", "host": "web1.example.com", "description": "web box", "allow": ["uptime"]}],
            "kubernetes": [{"name": "lab", "proxyPort": port, "description": "lab cluster", "allow": ["get ..."],
                "credentials": {"kubeconfig": {"from": "file", "key": format!("{folder}/kube.yaml")}},
                "tunnel": {"host": "bastion1.example.com", "localPort": tunnel, "remote": "127.0.0.1:6443"}}],
        });
        std::fs::write(format!("{folder}/kube.yaml"), "apiVersion: v1\n").unwrap();
        std::fs::write(format!("{folder}/config/inventory.json"), js::stringify(&inventory)).unwrap();
        // The stand-ins are written before a program is started: none is run while it is open for writing.
        let script = |name: &str, text: String| {
            let file = format!("{folder}/{name}");
            started::spawn_alone(|| {
                use std::os::unix::fs::PermissionsExt;
                std::fs::write(&file, text).unwrap();
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            });
            file
        };
        let ssh = script("ssh", std::fs::read_to_string(FAKE_SSH).unwrap());
        let kubectl = script(
            "kubectl",
            format!("#!/bin/sh\nexec \"${EXE}\" --quiet --exact fake_kubectl --nocapture -- \"$@\"\n"),
        );
        let program = std::env::current_exe().unwrap().to_str().unwrap().to_owned();
        let env = [
            ("HOME", folder.clone()),
            ("KSPROXY_CONFIG_DIR", format!("{folder}/config")),
            ("KSPROXY_STATE_DIR", format!("{folder}/state")),
            ("PATH", "/usr/bin:/bin".to_owned()),
            ("NO_COLOR", "1".to_owned()),
            ("KSPROXY_SSH", ssh),
            ("KSPROXY_KUBECTL", kubectl),
            ("KSPROXY_HEALTH_MS", "200".to_owned()),
            ("KSPROXY_FAKE_LOG", format!("{folder}/ssh.log")),
            (EXE, program),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
        World { folder, env, port }
    }

    fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.folder)
    }

    fn command(&self, args: &[&str], more: &[(&str, String)]) -> Command {
        let mut env = self.env.clone();
        env.extend(more.iter().map(|(key, value)| ((*key).to_owned(), value.clone())));
        let mut command = Command::from(exec::command(PROGRAM, &env));
        command.args(args).stdin(Stdio::null()).kill_on_drop(true);
        command
    }

    async fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let mut command = self.command(args, &[]);
        let child = started::spawn_alone(|| command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn());
        let out = tokio::time::timeout(Duration::from_secs(60), child.unwrap().wait_with_output())
            .await
            .expect("the program did not end")
            .unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        (out.status.code(), text(out.stdout), text(out.stderr))
    }

    // The temporary folders of doctor in the state folder.
    fn doctor_folders(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.at("state")).into_iter().flatten();
        let names = entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned());
        names.filter(|name| name.starts_with("d-")).collect()
    }

    // How often the master at `socket` was closed as a leftover: ssh -S SOCKET -O exit stale.
    fn stale_exits(&self, socket: &str) -> usize {
        let log = std::fs::read_to_string(self.at("ssh.log")).unwrap_or_default();
        let want = format!("-S|{socket}|-O|exit|stale|");
        log.lines().filter(|line| *line == want).count()
    }
}

impl Drop for World {
    // A proxy that a failed test left ends by its pid file.
    fn drop(&mut self) {
        for folder in self.doctor_folders() {
            let record = std::fs::read_to_string(self.at(&format!("state/{folder}/s/kube-lab.pid")));
            let record = record.ok().and_then(|text| js::parse(&text).ok());
            if let Some(pid) = record.as_ref().and_then(|record| record["pid"].as_i64())
                && let Ok(pid) = libc::pid_t::try_from(pid)
                && alive(pid)
            {
                // SAFETY: the signal goes to a proxy that this test started.
                #[allow(unsafe_code)]
                let _ = unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

fn alive(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 sends nothing and only asks whether the process is there.
    #[allow(unsafe_code)]
    let there = unsafe { libc::kill(pid, 0) } == 0;
    there
        && !std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|stat| stat.rsplit_once(") ").is_some_and(|(_, rest)| rest.starts_with('Z')))
}

fn listening(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).is_ok()
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..2000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

struct Left {
    proxy: libc::pid_t,
    tunnel: String,
}

// Runs `ksproxy doctor --kube lab`, waits until its check of lab waits on the proxy, so that the proxy and the ssh
// master of the tunnel run, and kills it with SIGKILL while it still runs. Gives what it left.
async fn killed_doctor(world: &World) -> Left {
    let held = world.at("held");
    let mut command = world.command(&["doctor", "--kube", "lab"], &[(HELD, held.clone())]);
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child: Child = started::spawn_alone(|| command.spawn()).unwrap();
    until("the check of doctor to wait on the proxy", || {
        std::path::Path::new(&held).exists()
    })
    .await;
    let folders = world.doctor_folders();
    let [name] = folders.as_slice() else {
        panic!("one folder: {folders:?}");
    };
    assert!(
        name.len() == 8 && name[2..].chars().all(|c| c.is_ascii_alphanumeric()),
        "d- and six random characters: {name}"
    );
    let read = |file: &str| -> Value {
        js::parse(&std::fs::read_to_string(world.at(&format!("state/{name}/{file}"))).unwrap()).unwrap()
    };
    assert_eq!(read("owner.json")["pid"].as_u64(), child.id().map(u64::from));
    let proxy = read("s/kube-lab.pid")["pid"].as_i64().unwrap();
    let proxy = libc::pid_t::try_from(proxy).unwrap();
    let tunnel = world.at(&format!("state/{name}/s/tun-lab"));
    assert!(child.try_wait().unwrap().is_none(), "the doctor still runs");
    child.kill().await.unwrap();
    // It left its folder, the proxy on the port of lab and the master of the tunnel.
    assert_eq!(world.doctor_folders(), folders);
    assert!(alive(proxy) && listening(world.port));
    assert!(std::path::Path::new(&tunnel).exists());
    assert_eq!(world.stale_exits(&tunnel), 0);
    Left { proxy, tunnel }
}

// Each line of doctor without its time and the padding.
fn brief(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let timed = line.len() > 10 && line.as_bytes()[2] == b':' && line.as_bytes()[5] == b':';
            let line = if timed { &line[10..] } else { line };
            js::split_space(line)
                .into_iter()
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_doctor_stops_what_a_killed_doctor_left_and_removes_its_folder() {
    let world = World::new("doctor");
    let left = killed_doctor(&world).await;
    let (code, out, err) = world.run(&["doctor", "--kube", "lab"]).await;
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    let lines = brief(&out);
    assert_eq!(lines.len(), 5, "{out}");
    assert_eq!(
        lines[..2],
        [
            format!("-- inventory OK loaded {}", world.at("config/inventory.json")),
            "-- session OK no session is running".to_owned(),
        ]
    );
    assert!(
        lines[2].starts_with("-- leftovers OK ended 1 program that an earlier run left: ")
            && lines[2].ends_with(&format!("(pid {})", left.proxy)),
        "{out}"
    );
    assert_eq!(lines[3..], ["kube lab OK server v1.31.2", "1 of 1 targets OK"]);
    until("the stale proxy to be gone", || !alive(left.proxy)).await;
    assert_eq!(world.stale_exits(&left.tunnel), 1, "the master of the tunnel is closed");
    assert_eq!(world.doctor_folders(), Vec::<String>::new());
    assert!(!listening(world.port));
}

// An older version listed no program (src/started.js): its .pid file alone tells of its proxy.
const OLD_LINE: &str = "closed 1 proxy process(es) left by an earlier run";

#[tokio::test(flavor = "multi_thread")]
async fn the_next_doctor_stops_what_a_killed_doctor_of_an_older_version_left() {
    let world = World::new("older");
    let left = killed_doctor(&world).await;
    std::fs::remove_dir_all(world.at("state/started")).unwrap();
    let (code, out, _) = world.run(&["doctor", "--kube", "lab"]).await;
    assert_eq!(code, Some(0), "{out}");
    assert!(brief(&out).contains(&format!("-- leftovers OK {OLD_LINE}")), "{out}");
    until("the stale proxy to be gone", || !alive(left.proxy)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_start_stops_what_a_killed_doctor_of_an_older_version_left_and_opens_the_cluster() {
    let world = World::new("start");
    let left = killed_doctor(&world).await;
    std::fs::remove_dir_all(world.at("state/started")).unwrap();
    let mut command = world.command(&["start", "--all"], &[]);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut start = started::spawn_alone(|| command.spawn()).unwrap();
    let mut out = BufReader::new(start.stdout.take().unwrap()).lines();
    let mut said = String::new();
    let ready = tokio::time::timeout(Duration::from_secs(60), async {
        while !said.contains("Leave this running") {
            let line = out.next_line().await.unwrap().expect("start ended");
            said.push_str(&line);
            said.push('\n');
        }
    });
    ready.await.expect("start is not ready");
    until("the stale proxy to be gone", || !alive(left.proxy)).await;
    assert_eq!(world.stale_exits(&left.tunnel), 1, "the master of the tunnel is closed");
    assert_eq!(world.doctor_folders(), Vec::<String>::new());
    let session = std::fs::read_to_string(world.at("state/session/session.json")).unwrap();
    let session = js::parse(&session).unwrap();
    let targets: Vec<String> = session["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|target| {
            format!(
                "{} {}",
                target["name"].as_str().unwrap(),
                target["state"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(targets, ["web1 up", "lab up"]);
    let pid = libc::pid_t::try_from(start.id().unwrap()).unwrap();
    // SAFETY: the signal goes to the child of this test, which has not been waited for.
    #[allow(unsafe_code)]
    let sent = unsafe { libc::kill(pid, libc::SIGINT) };
    assert_eq!(sent, 0);
    let mut err = String::new();
    start.stderr.take().unwrap().read_to_string(&mut err).await.unwrap();
    assert!(err.starts_with(&format!("{OLD_LINE}\n")), "{err}");
    assert_eq!(start.wait().await.unwrap().code(), Some(0));
    assert!(!listening(world.port));
}
