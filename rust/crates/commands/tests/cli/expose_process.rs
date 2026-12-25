//! `ksproxy expose` as a process of its own: the real signals, a closed output, and that nothing stays behind. The
//! process is this test program again, which runs the command line in `the_process`.

use std::ffi::CString;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::OpenOptionsExt;
use std::process::{Child, Stdio};
use std::time::Duration;

use ksp_base::{Env, exec, js, started};
use serde_json::json;

use crate::common::{World, kinds};
use crate::expose_more::{post, session, world};
use crate::ports::free_port;

// The words of the command line, one a line, when this process is the one that runs them.
const WORDS: &str = "KSPROXY_TEST_EXPOSE_WORDS";

#[test]
fn the_process() {
    let Ok(words) = std::env::var(WORDS) else {
        return;
    };
    let words: Vec<String> = words.split('\n').map(str::to_owned).collect();
    let mut env = Env::from_process();
    env.remove(WORDS);
    let code = {
        let _list = started::open_list(&env).unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let code = runtime.block_on(ksp_commands::run(words, env, kinds()));
        runtime.shutdown_timeout(Duration::from_millis(100));
        code
    };
    started::exit(code);
}

// An expose that listens, and what it says on standard output until the lines of its token are there.
struct Running {
    child: Child,
    // None once nobody reads it.
    out: Option<BufReader<File>>,
    port: u16,
    token: String,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

// A pipe with a name, both ends open: its name lets a test ask whether an end that reads is left.
fn pipe(at: &str) -> (File, File) {
    let name = CString::new(at).unwrap();
    // SAFETY: mkfifo reads the name, which ends with a 0, and makes one file.
    #[allow(unsafe_code)]
    let made = unsafe { libc::mkfifo(name.as_ptr(), 0o600) };
    assert!(made == 0 || std::io::Error::last_os_error().kind() == std::io::ErrorKind::AlreadyExists);
    // Each open waits for the other.
    let path = at.to_owned();
    let writer = std::thread::spawn(move || File::options().write(true).open(path).unwrap());
    let reader = File::open(at).unwrap();
    (reader, writer.join().unwrap())
}

// Whether no process holds an end of the named pipe that reads: an open to write that does not wait then fails.
fn unread(at: &str) -> bool {
    let asked = File::options().write(true).custom_flags(libc::O_NONBLOCK).open(at);
    asked.is_err_and(|error| error.raw_os_error() == Some(libc::ENXIO))
}

// `expose LIST` on a free port, with a token that is there before: a pipe is shown no new one.
fn run(world: &World, list: &str) -> Running {
    let token = ksp_wire::token::new_token(&world.env, ksp_base::time::now_ms()).unwrap();
    let port = free_port();
    let words = ["expose", list, "--listen", &format!("127.0.0.1:{port}")].join("\n");
    let mut env = world.env.clone();
    env.insert("KSPROXY_EXPOSE_PID_FILE".into(), world.at("slow.pid"));
    env.insert(WORDS.into(), words);
    let program = std::env::current_exe().unwrap();
    let mut command = exec::command(program.to_str().unwrap(), &env);
    let (reader, writer) = pipe(&world.at("expose.out"));
    command
        .args(["--exact", "expose_process::the_process", "--nocapture", "--quiet"])
        .stdin(Stdio::null())
        .stdout(writer)
        .stderr(File::create(world.at("expose.err")).unwrap());
    let child = started::spawn_alone(|| command.spawn()).unwrap();
    // It holds the end that writes: without this the output of an expose that ended would not end.
    drop(command);
    let mut out = BufReader::new(reader);
    let mut said = String::new();
    while !said.ends_with("/mcp\n") {
        assert_ne!(out.read_line(&mut said).unwrap(), 0, "it ended: {said}");
    }
    Running {
        child,
        out: Some(out),
        port,
        token: token.as_str().to_owned(),
    }
}

impl Running {
    fn signal(&self, signal: libc::c_int) {
        let pid = libc::pid_t::try_from(self.child.id()).unwrap();
        // SAFETY: the signal goes to the child of this test, which has not been waited for.
        #[allow(unsafe_code)]
        let sent = unsafe { libc::kill(pid, signal) };
        assert_eq!(sent, 0);
    }

    async fn code(&mut self) -> Option<i32> {
        for _ in 0..2000 {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.code();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it does not end");
    }
}

// All that tells why an expose still runs: how far its end came, who holds its pipes, and where it waits.
fn state_of(pid: u32, world: &World) -> String {
    let file = |at: &str| std::fs::read_to_string(world.at(at)).unwrap_or_else(|error| error.to_string());
    let ran = |program: &str, args: &[&str]| {
        let mut command = exec::command(program, &world.env);
        command.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        let out = started::spawn_alone(|| command.spawn()).and_then(Child::wait_with_output);
        out.map_or_else(
            |error| format!("{error}\n"),
            |out| String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let id = pid.to_string();
    let own = ran("lsof", &["-nP", "-p", &id]);
    let output = world.at("expose.out");
    let holders: Vec<String> = ran("lsof", &["-nP"])
        .lines()
        .filter(|line| line.contains(&output))
        .map(str::to_owned)
        .collect();
    format!(
        "listen.json there: {}\nstderr: {}\nlog: {}\nits files:\n{own}holders of its standard output:\n{}\n{}{}",
        world.exists("st/listen/listen.json"),
        file("expose.err"),
        file("st/logs/audit.log"),
        holders.join("\n"),
        ran("ps", &["-A", "-o", "pid,ppid,stat,command"]),
        ran("sample", &[&id, "1"]),
    )
}

fn gone(pid: i32) -> bool {
    // SAFETY: signal 0 sends nothing and only asks whether the process is there.
    #[allow(unsafe_code)]
    let there = unsafe { libc::kill(pid, 0) } == 0;
    // One that has ended and was not waited for is over too.
    !there
        || std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|stat| stat.rsplit_once(") ").is_some_and(|(_, rest)| rest.starts_with('Z')))
}

fn unexposed_rows(world: &World) -> usize {
    let text = world.read("st/logs/audit.log");
    let entries = text.lines().map(|line| js::parse(line).unwrap());
    entries.filter(|entry| entry["event"] == "session_unexposed").count()
}

#[tokio::test(flavor = "multi_thread")]
async fn each_signal_ends_it_with_0_and_nothing_stays() {
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        let world = world();
        session(&world);
        let mut running = run(&world, "default/ssh");
        let port = running.port;
        let slow = json!({"name": "ssh_exec", "arguments": {"server": "web1", "command": "slow"}});
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": slow});
        let token = running.token.clone();
        let call = tokio::spawn(async move { post(port, "/mcp", &token, &message).await });
        let mut pid = 0;
        for _ in 0..2000 {
            let written = std::fs::read_to_string(world.at("slow.pid")).unwrap_or_default();
            if let Ok(found) = js::trim(&written).parse() {
                pid = found;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(pid > 0, "the program of the call");
        running.signal(signal);
        assert_eq!(running.code().await, Some(0), "signal {signal}");
        for _ in 0..500 {
            if gone(pid) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(gone(pid), "the program of the call stays");
        assert!(!world.exists("st/listen/listen.json"));
        assert_eq!(unexposed_rows(&world), 1);
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
        call.await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pipe_that_is_closed_ends_it_with_1() {
    let world = world();
    let mut running = run(&world, "default/ssh");
    // The reader goes: the next line, that of the first message of an address, cannot be written.
    running.out = None;
    // A child that another test starts holds a copy of the reading end for a moment, also after its spawn returned:
    // Linux wakes the parent before it closes what the program does not get. A write would then still succeed, and no
    // line comes after it. So the message is sent only once no process holds that end.
    let out = world.at("expose.out");
    for _ in 0..2000 {
        if unread(&out) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(unread(&out), "the reading end stays open");
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    let answered = post(running.port, "/mcp", &running.token, &message).await;
    assert_eq!(answered.map(|(status, _)| status), Some(200));
    for _ in 0..2000 {
        if running.child.try_wait().unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let ended = running.child.try_wait().unwrap();
    assert!(
        ended.is_some(),
        "it does not end\n{}",
        state_of(running.child.id(), &world)
    );
    assert_eq!(ended.and_then(|status| status.code()), Some(1));
    assert!(!world.exists("st/listen/listen.json"));
    assert_eq!(unexposed_rows(&world), 1);
}
