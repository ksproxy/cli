//! The program itself: what test/self.test.js says of src/entry.js and bin/ksproxy.js, as far as a program file has it
//! (`KSPROXY_PART`), and what Node does for a process by itself. "Root": the ignored ones pass once all four parts of
//! wave 2 are in.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::time::Duration;

use ksp_base::{Env, exec};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::process::{Child, Command};

const PROGRAM: &str = env!("CARGO_BIN_EXE_ksproxy");
const LIMIT: Duration = Duration::from_secs(60);

// A short folder that goes with the test: the path of a socket has a limit.
struct World {
    folder: String,
    env: Env,
}

impl World {
    fn new(name: &str) -> World {
        let folder = format!("/tmp/ke-{}-{name}", tmp_names::tag());
        std::fs::create_dir_all(&folder).unwrap();
        let mut env = Env::default();
        for (key, value) in [
            ("HOME", folder.clone()),
            ("KSPROXY_CONFIG_DIR", format!("{folder}/config")),
            ("KSPROXY_STATE_DIR", format!("{folder}/state")),
            ("PATH", "/usr/bin:/bin".to_owned()),
        ] {
            env.insert(key.to_owned(), value);
        }
        World { folder, env }
    }

    // The program with these words and only the variables of this world, killed with the test.
    fn program(&self, args: &[&str], more: &[(&str, &str)]) -> Command {
        let mut env = self.env.clone();
        for (key, value) in more {
            env.insert((*key).to_owned(), (*value).to_owned());
        }
        let mut command = Command::from(exec::command(PROGRAM, &env));
        command.args(args).kill_on_drop(true);
        command
    }

    async fn run(&self, args: &[&str], more: &[(&str, &str)]) -> (Option<i32>, String, String) {
        let mut command = self.program(args, more);
        command.stdin(Stdio::null());
        let out = tokio::time::timeout(LIMIT, command.output())
            .await
            .expect("the program did not end")
            .unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
        (out.status.code(), text(out.stdout), text(out.stderr))
    }
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

#[tokio::test]
async fn the_part_askpass_is_the_helper_with_its_words_and_its_exit_code() {
    let w = World::new("ask");
    let part = [("KSPROXY_PART", "askpass")];
    // The trial of ksproxy: no word, nothing said.
    assert_eq!(w.run(&[], &part).await, (Some(0), String::new(), String::new()));
    // A question and no start to ask: nothing, 1.
    assert_eq!(
        w.run(&["42", "Password:"], &part).await,
        (Some(1), String::new(), String::new())
    );

    // A socket that is not there: nothing on either stream.
    let none = format!("{}/none", w.folder);
    let missing = [
        ("KSPROXY_PART", "askpass"),
        ("KSPROXY_ASK_SOCKET", none.as_str()),
        ("KSPROXY_ASK_TOKEN", "t"),
    ];
    assert_eq!(
        w.run(&["42", "Password:"], &missing).await,
        (Some(1), String::new(), String::new())
    );

    let socket = format!("{}/ask", w.folder);
    let server = UnixListener::bind(&socket).unwrap();
    let answering = tokio::spawn(async move {
        let (connection, _) = server.accept().await.unwrap();
        let mut connection = BufReader::new(connection);
        let mut line = String::new();
        connection.read_line(&mut line).await.unwrap();
        connection.write_all(b"{\"answer\":\"made-up\"}\n").await.unwrap();
        line
    });
    let more = [
        ("KSPROXY_PART", "askpass"),
        ("KSPROXY_ASK_SOCKET", socket.as_str()),
        ("KSPROXY_ASK_TOKEN", "t"),
    ];
    let got = w.run(&["42", "Password:"], &more).await;
    assert_eq!(got, (Some(0), "made-up\n".to_owned(), String::new()));
    let asked = tokio::time::timeout(LIMIT, answering).await.unwrap().unwrap();
    assert_eq!(asked, "{\"token\":\"t\",\"pid\":42,\"prompt\":\"Password:\"}\n");
}

#[tokio::test]
#[ignore = "Root: needs the whole program"]
async fn without_the_variable_or_with_another_value_it_is_the_command_line() {
    let w = World::new("cli");
    for more in [&[][..], &[("KSPROXY_PART", "other")], &[("KSPROXY_PART", "")]] {
        let got = w.run(&["--version"], more).await;
        assert_eq!(
            got,
            (Some(0), format!("{}\n", env!("CARGO_PKG_VERSION")), String::new())
        );
    }
}

// Node ignores SIGPIPE: what is written to a reader that is gone fails, and the program ends by itself, with no panic.
#[tokio::test]
#[ignore = "Root: needs the whole program"]
async fn a_standard_output_that_is_closed_ends_no_program_by_a_signal() {
    let w = World::new("pipe");
    let mut command = w.program(&["--help"], &[]);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    drop(child.stdout.take());
    let mut said = String::new();
    child.stderr.take().unwrap().read_to_string(&mut said).await.unwrap();
    let status = tokio::time::timeout(LIMIT, child.wait()).await.unwrap().unwrap();
    assert!(status.code().is_some(), "{status:?}");
    assert!(!said.contains("internal error"), "{said}");
}

// What bin/ksproxy.js and Node itself do to the process: SIGUSR1 ends nothing, and the limit of open files is the hard
// one. `ksproxy mcp` stands for a ksproxy that runs.
#[tokio::test]
#[ignore = "Root: needs the whole program"]
async fn a_running_ksproxy_keeps_running_at_sigusr1_and_has_the_hard_limit_of_files() {
    let w = World::new("node");
    let mut command = w.program(&["mcp"], &[]);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // A soft limit below the hard one, so that the raise shows also where the two are the same for the test (CI).
    // SAFETY: getrlimit and setrlimit alone, which may be called between fork and exec.
    unsafe {
        command.pre_exec(|| {
            let mut limit: libc::rlimit = std::mem::zeroed();
            if libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            limit.rlim_cur = limit.rlim_max.min(200);
            if libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut ping = async |id: u32| {
        let request = format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"ping\"}}\n");
        input.write_all(request.as_bytes()).await.unwrap();
        let mut line = String::new();
        tokio::time::timeout(LIMIT, output.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        assert!(line.contains(&format!("\"id\":{id}")), "{line}");
    };
    ping(1).await;
    let pid = i32::try_from(child.id().unwrap()).unwrap();
    ksp_base::session::signal(pid, libc::SIGUSR1).unwrap();
    ping(2).await;
    // Linux alone tells the limits of another process.
    if let Ok(limits) = std::fs::read_to_string(format!("/proc/{pid}/limits")) {
        let open = limits.lines().find(|line| line.starts_with("Max open files")).unwrap();
        let numbers: Vec<&str> = open.split(' ').filter(|word| word.parse::<u64>().is_ok()).collect();
        assert_eq!(numbers.first(), numbers.last(), "{open}");
        assert_ne!(numbers.first(), Some(&"200"), "{open}");
    }
    drop(input);
    let status = tokio::time::timeout(LIMIT, child.wait()).await.unwrap().unwrap();
    assert_eq!(status.code(), Some(0));
}

impl World {
    // An inventory with one ssh target, and the stand-in of ssh of the part ssh, whose connection is a process that
    // stays, with the path of its socket in its command line.
    fn with_ssh(&mut self) {
        let config = format!("{}/config", self.folder);
        std::fs::create_dir_all(&config).unwrap();
        let inventory = r#"{"ssh":[{"name":"web1","description":"","host":"web1.example.com","allow":["uptime"]}]}"#;
        let file = format!("{config}/inventory.json");
        std::fs::write(&file, inventory).unwrap();
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let ssh = format!("{}/ssh", self.folder);
        std::fs::write(&ssh, include_str!("../../ssh/tests/common/fake-ssh.sh")).unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o700)).unwrap();
        self.env.insert("KSPROXY_SSH".into(), ssh);
        self.env
            .insert("KSPROXY_FAKE_PROCESS".into(), "while :; do sleep 0.1; done".into());
    }

    // The process that stands for the connection of web1: the socket file holds its pid.
    fn connection(&self) -> i32 {
        let folder = format!("{}/state/s", self.folder);
        let socket = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.file_name().unwrap().to_string_lossy().starts_with("ssh-"))
            .expect("the socket of the connection");
        std::fs::read_to_string(socket).unwrap().parse().unwrap()
    }

    // `ksproxy start --all`, once it says that it runs.
    async fn start(&self) -> (Child, i32) {
        let mut command = self.program(&["start", "--all"], &[]);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let ready = async {
            while let Some(line) = lines.next_line().await.unwrap() {
                if line.contains("Leave this running") {
                    return true;
                }
            }
            false
        };
        assert!(tokio::time::timeout(LIMIT, ready).await.unwrap(), "start ended");
        // What it writes later is read on, so that it never waits for a reader.
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        let pid = i32::try_from(child.id().unwrap()).unwrap();
        (child, pid)
    }
}

async fn gone(pid: i32) {
    let wait = async {
        while !ksp_base::session::pid_gone(pid) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(LIMIT, wait).await.expect("the process stayed");
}

// SIGUSR1 would end a program by itself; bin/ksproxy.js listens to it.
#[tokio::test]
#[ignore = "Root: needs the whole program"]
async fn a_running_start_keeps_running_at_sigusr1() {
    let mut w = World::new("usr1");
    w.with_ssh();
    let (mut child, pid) = w.start().await;
    let connection = w.connection();
    ksp_base::session::signal(pid, libc::SIGUSR1).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(child.try_wait().unwrap().is_none(), "start ended at SIGUSR1");
    assert!(!ksp_base::session::pid_gone(connection));
    ksp_base::session::signal(pid, libc::SIGINT).unwrap();
    let status = tokio::time::timeout(LIMIT, child.wait()).await.unwrap().unwrap();
    assert_eq!(status.code(), Some(0));
    gone(connection).await;
}

// What a run that was killed hard left is ended by the next start, which then opens its own.
#[tokio::test]
#[ignore = "Root: needs the whole program"]
async fn what_a_killed_start_left_is_ended_by_the_next_one() {
    let mut w = World::new("reap");
    w.with_ssh();
    let (mut first, _) = w.start().await;
    let left = w.connection();
    first.kill().await.unwrap();
    assert!(
        !ksp_base::session::pid_gone(left),
        "the connection is to stay after the kill"
    );
    let (mut second, pid) = w.start().await;
    gone(left).await;
    let own = w.connection();
    assert_ne!(own, left);
    ksp_base::session::signal(pid, libc::SIGINT).unwrap();
    let status = tokio::time::timeout(LIMIT, second.wait()).await.unwrap().unwrap();
    assert_eq!(status.code(), Some(0));
    gone(own).await;
}
