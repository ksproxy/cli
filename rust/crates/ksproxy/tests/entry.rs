//! The program itself: what test/self.test.js says of src/entry.js and bin/ksproxy.js, as far as a program file has it
//! (`KSPROXY_PART`), and what Node does for a process by itself. "Root": the ignored ones pass once all four parts of
//! wave 2 are in.

use std::process::Stdio;
use std::time::Duration;

use ksp_base::{Env, exec};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ksproxy");
const LIMIT: Duration = Duration::from_secs(60);

// A short folder that goes with the test: the path of a socket has a limit.
struct World {
    folder: String,
    env: Env,
}

impl World {
    fn new(name: &str) -> World {
        let folder = format!("/tmp/ke-{}-{name}", std::process::id());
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
    }
    drop(input);
    let status = tokio::time::timeout(LIMIT, child.wait()).await.unwrap().unwrap();
    assert_eq!(status.code(), Some(0));
}
