// test/web-page-process.test.js and the parts of test/web-tester-route.test.js that run the page process, with a stand-in
// for the page server. The real process is "Root".
use super::*;
use crate::testing::TempDir;
use ksp_base::js;
use serde_json::{Value, json};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

fn env(dir: &TempDir) -> Env {
    [
        ("KSPROXY_CONFIG_DIR".to_string(), dir.join("c")),
        ("KSPROXY_STATE_DIR".to_string(), dir.join("s")),
    ]
    .into()
}

struct Closed(Arc<AtomicUsize>);

impl Drop for Closed {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

// The key, the number of files, the state and the asker that the server was started with.
type Given = Arc<Mutex<Option<(String, usize, Arc<State>, Arc<Asker>)>>>;

struct Page {
    // Keeps the folders.
    _dir: TempDir,
    input: Option<DuplexStream>,
    output: Option<DuplexStream>,
    run: JoinHandle<i32>,
    setup: Given,
    closed: Arc<AtomicUsize>,
}

// Runs the page; its server gives `port`, or cannot start, once `release` lets it.
fn page(port: Option<u16>, release: Option<oneshot::Receiver<()>>) -> Page {
    let dir = TempDir::new();
    let (input, page_input) = duplex(1 << 20);
    let (page_output, output) = duplex(1 << 20);
    let setup = Arc::new(Mutex::new(None));
    let closed = Arc::new(AtomicUsize::new(0));
    let (kept, count) = (Arc::clone(&setup), Arc::clone(&closed));
    let start: Start = Box::new(move |given: Setup| {
        *kept.lock().unwrap() = Some((given.key.clone(), given.files.len(), given.state, given.asker));
        Box::pin(async move {
            if let Some(release) = release {
                release.await.ok();
            }
            port.map(|port| Serving {
                port,
                server: Box::new(Closed(count)),
            })
        })
    });
    let run = tokio::spawn(run(env(&dir), ksp_kinds::all(), page_input, page_output, start));
    Page {
        _dir: dir,
        input: Some(input),
        output: Some(output),
        run,
        setup,
        closed,
    }
}

impl Page {
    async fn say(&mut self, text: &str) {
        self.input.as_mut().unwrap().write_all(text.as_bytes()).await.unwrap();
    }

    // The next line of the page.
    async fn line(&mut self) -> Value {
        let mut line = Vec::new();
        let output = self.output.as_mut().unwrap();
        loop {
            let byte = tokio::time::timeout(Duration::from_secs(30), output.read_u8())
                .await
                .unwrap()
                .unwrap();
            if byte == b'\n' {
                return js::parse(&String::from_utf8(line).unwrap()).unwrap();
            }
            line.push(byte);
        }
    }

    async fn end(&mut self) -> i32 {
        tokio::time::timeout(Duration::from_secs(30), &mut self.run)
            .await
            .unwrap()
            .unwrap()
    }

    // All that the page wrote, once it has ended.
    async fn rest(&mut self) -> String {
        let mut rest = String::new();
        self.output.as_mut().unwrap().read_to_string(&mut rest).await.unwrap();
        rest
    }

    fn state(&self) -> Arc<State> {
        Arc::clone(&self.setup.lock().unwrap().as_ref().unwrap().2)
    }

    fn asker(&self) -> Arc<Asker> {
        Arc::clone(&self.setup.lock().unwrap().as_ref().unwrap().3)
    }
}

async fn wait_for(ready: impl Fn() -> bool) {
    for _ in 0..3000 {
        if ready() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it did not come");
}

#[tokio::test]
async fn the_server_starts_with_a_new_key_the_ready_line_goes_out_once_and_lines_go_to_the_state() {
    let mut p = page(Some(52144), None);
    let ready = p.line().await;
    let key = ready["ready"]["key"].as_str().unwrap().to_string();
    assert_eq!(ready["ready"]["port"], 52144);
    assert!(key.len() == 64 && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    let (given, files) = {
        let setup = p.setup.lock().unwrap();
        let setup = setup.as_ref().unwrap();
        (setup.0.clone(), setup.1)
    };
    assert_eq!(given, key);
    assert_eq!(files, crate::page_files::page_files().len());
    p.say("{\"project\":\"shop\"}\nnot json\n[1]\n{\"boom\":true}\n{\"secrets\"")
        .await;
    p.say(":{\"project\":\"shop\",\"items\":[]}}\n").await;
    p.say(&format!("{}\n{{\"project\":\"ops\"}}\n", "x".repeat(70 * 1024)))
        .await;
    let state = p.state();
    wait_for(|| state.projects() == ["shop", "ops"]).await;
    let mut other = page(Some(1), None);
    assert_ne!(other.line().await["ready"]["key"], json!(key));
    // The end of its input ends it, and the server with it.
    p.input = None;
    assert_eq!(p.end().await, 0);
    assert_eq!(p.closed.load(Ordering::SeqCst), 1);
    assert_eq!(p.rest().await, "");
}

#[tokio::test]
async fn an_error_of_the_output_ends_it_at_once() {
    let mut p = page(Some(1), None);
    p.line().await;
    // The reader of the output is gone: the next line cannot be written.
    p.output = None;
    let asked = p
        .asker()
        .ask(&json!({"mode": "examples", "project": "shop", "kind": "ssh", "name": "web1"}));
    drop(asked);
    p.say("{\"project\":\"shop\"}\n").await;
    let state = p.state();
    wait_for(|| state.projects() == ["shop"]).await;
    drop(
        p.asker()
            .ask(&json!({"mode": "examples", "project": "shop", "kind": "ssh", "name": "web1"})),
    );
    assert_eq!(p.end().await, 0);
    assert_eq!(p.closed.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_server_that_cannot_start_ends_it_with_code_1_and_no_ready_line() {
    let mut p = page(None, None);
    assert_eq!(p.end().await, 1);
    assert_eq!(p.rest().await, "");
}

#[tokio::test]
async fn the_input_ends_while_the_server_starts_no_ready_line() {
    let (release, released) = oneshot::channel();
    let mut p = page(Some(1), Some(released));
    wait_for(|| p.setup.lock().unwrap().is_some()).await;
    p.input = None;
    tokio::time::sleep(Duration::from_millis(100)).await;
    release.send(()).ok();
    assert_eq!(p.end().await, 0);
    assert_eq!(p.rest().await, "");
}

// test/web-tester-route.test.js: a test goes to start on standard output, and start's answer goes back to the request.
#[tokio::test]
async fn a_rule_test_goes_to_start_and_its_answer_comes_back() {
    let mut p = page(Some(1), None);
    p.line().await;
    p.say("{\"project\":\"shop\"}\n").await;
    let state = p.state();
    wait_for(|| state.projects() == ["shop"]).await;
    let pending = p
        .asker()
        .ask(&json!({"mode": "examples", "project": "shop", "kind": "cmd", "name": "tool"}));
    assert_eq!(
        p.line().await,
        json!({"test": {"id": 1, "mode": "examples", "project": "shop", "kind": "command", "name": "tool", "input": null, "logged": null}})
    );
    let answer = json!({"ok": true, "examples": {"allowed": [], "refused": []}});
    p.say(&format!(
        "{}\n{{\"project\":\"ops\"}}\n",
        js::stringify(&json!({"tested": {"id": 1, "answer": answer}}))
    ))
    .await;
    assert_eq!(pending.await, (200, answer));
    // The answer is not a line of the state; other lines still are.
    let state = p.state();
    wait_for(|| state.projects() == ["shop", "ops"]).await;
    p.input = None;
    assert_eq!(p.end().await, 0);
}

// test/web-page-process.test.js, "main.js runs the page": the real `run_page`, locked, in a process of its own, with
// pipes as start makes them.
mod whole {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::Stdio;

    const MODE: &str = "KSP_PAGE_TEST";

    // What the second process does. No test of its own.
    #[test]
    #[ignore = "run by the test below in a process of its own"]
    fn inside() {
        if std::env::var_os(MODE).is_some() {
            println!();
            #[cfg(target_os = "linux")]
            if std::env::var(MODE).is_ok_and(|mode| mode == "old") {
                crate::lock::tests::without_landlock();
            }
            println!("CODE {}", run_page(Env::from_process(), ksp_kinds::all()));
            println!("HEAP {}", crate::lock::most_heap());
        }
    }

    fn request(port: u16, text: &str, enough: &str) -> String {
        let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(240))).unwrap();
        socket.write_all(text.as_bytes()).unwrap();
        let mut got = Vec::new();
        let mut buffer = vec![0; 65536];
        while !String::from_utf8_lossy(&got).contains(enough) {
            let read = socket.read(&mut buffer).unwrap_or_else(|error| {
                panic!("no {enough}: {error}: {}", String::from_utf8_lossy(&got));
            });
            assert!(read > 0, "closed before {enough}: {}", String::from_utf8_lossy(&got));
            got.extend_from_slice(&buffer[..read]);
        }
        String::from_utf8_lossy(&got).into_owned()
    }

    struct Running {
        dir: TempDir,
        child: std::process::Child,
        input: Option<std::process::ChildStdin>,
        output: BufReader<std::process::ChildStdout>,
    }

    impl Running {
        // The next line of the page that holds `start`, from there on.
        fn line_with(&mut self, start: &str) -> String {
            let mut line = String::new();
            loop {
                line.clear();
                assert!(self.output.read_line(&mut line).unwrap() > 0, "no line with {start}");
                if let Some(at) = line.find(start) {
                    return line.split_off(at);
                }
            }
        }

        // The port and the key of the ready line.
        fn ready(&mut self) -> (u16, String) {
            let ready = js::parse(&self.line_with("{\"ready\"")).unwrap();
            let port = u16::try_from(ready["ready"]["port"].as_u64().unwrap()).unwrap();
            (port, ready["ready"]["key"].as_str().unwrap().to_owned())
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    // The page process with one ssh target and an empty log folder.
    fn running() -> Running {
        started("1", |_, _| {})
    }

    fn started(mode: &str, before: impl FnOnce(&TempDir, &mut Env)) -> Running {
        let dir = TempDir::new();
        std::fs::create_dir_all(dir.join("c")).unwrap();
        std::fs::create_dir_all(dir.join("s/logs")).unwrap();
        let inventory = r#"{"ssh":[{"name":"web1","host":"192.0.2.10"}]}"#;
        std::fs::write(dir.join("c/inventory.json"), inventory).unwrap();
        // Through a link, as a Mac reaches /tmp: the page has to walk to its files.
        std::os::unix::fs::symlink(".", dir.join("l")).unwrap();
        let mut env = env(&dir);
        env.insert("KSPROXY_CONFIG_DIR".into(), dir.join("l/c"));
        env.insert("KSPROXY_STATE_DIR".into(), dir.join("l/s"));
        before(&dir, &mut env);
        // Made here as the side of start makes them.
        crate::lock::prepare(&env);
        env.insert(MODE.into(), mode.into());
        // For the coverage of the run: its profile goes where that of the test goes.
        if let Ok(file) = std::env::var("LLVM_PROFILE_FILE") {
            env.insert("LLVM_PROFILE_FILE".into(), file);
        }
        let program = std::env::current_exe().unwrap();
        let mut command = ksp_base::exec::command(program.to_str().unwrap(), &env);
        command.args([
            "page::tests::whole::inside",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ]);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = ksp_base::started::spawn_alone(|| command.spawn()).unwrap();
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        Running {
            dir,
            child,
            input,
            output,
        }
    }

    #[test]
    fn the_locked_page_serves_its_files_and_the_log_and_ends_with_its_input() {
        let mut page = running();
        let (port, key) = page.ready();
        let head = format!("Host: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\n");

        let index = request(port, &format!("GET / HTTP/1.1\r\n{head}\r\n"), "</html>");
        assert!(index.starts_with("HTTP/1.1 200 OK\r\n"), "{index}");
        // The picture holds the target of the inventory, and then a line that is written now.
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        stream
            .write_all(format!("GET /api/stream HTTP/1.1\r\n{head}\r\n").as_bytes())
            .unwrap();
        let mut got = Vec::new();
        let mut read_until = |text: &str| {
            let mut buffer = vec![0; 65536];
            while !String::from_utf8_lossy(&got).contains(text) {
                let read = stream.read(&mut buffer).unwrap_or_else(|error| {
                    panic!("no {text}: {error}: {}", String::from_utf8_lossy(&got));
                });
                assert!(read > 0, "closed before {text}: {}", String::from_utf8_lossy(&got));
                got.extend_from_slice(&buffer[..read]);
            }
        };
        read_until("\"web1\"");
        let entry = r#"{"ts":"2026-12-17T10:00:00.000Z","event":"call","tool":"ssh_exec","kind":"ssh","target":"web1","command":"uptime-of-the-test","decision":"allowed"}"#;
        std::fs::write(page.dir.join("s/logs/audit.log"), format!("{entry}\n")).unwrap();
        read_until("uptime-of-the-test");

        // A rule test goes out on standard output, and the answer of start comes back.
        let body = r#"{"mode":"examples","project":"default","kind":"ssh","name":"web1"}"#;
        let test = format!(
            "POST /api/test HTTP/1.1\r\n{head}Origin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let asked = std::thread::spawn(move || request(port, &test, "from-start"));
        let sent = js::parse(&page.line_with("{\"test\"")).unwrap();
        assert_eq!(sent["test"]["name"], "web1");
        page.input
            .as_mut()
            .unwrap()
            .write_all(b"{\"tested\":{\"id\":1,\"answer\":{\"ok\":true,\"note\":\"from-start\"}}}\n")
            .unwrap();
        assert!(asked.join().unwrap().starts_with("HTTP/1.1 200 OK\r\n"));

        // The end of its input ends it.
        drop(page.input.take());
        assert_eq!(page.line_with("CODE ").trim_end_matches('\n'), "CODE 0");
        // The page set the limit of its heap.
        assert_eq!(
            page.line_with("HEAP ").trim_end_matches('\n'),
            format!("HEAP {MOST_HEAP}")
        );
        assert!(page.child.wait().unwrap().success());
    }

    // The real process is locked: it has the filters of seccomp, and it does not read a file of its folders that is a
    // link to a place outside of them.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_real_page_process_is_locked() {
        let entry = |command: &str| long_line(0, 'y').replace(&format!("0 {}", "y".repeat(3490)), command);
        let mut page = started("1", |dir, _| {
            std::fs::create_dir_all(dir.join("outside")).unwrap();
            std::fs::write(dir.join("outside/old.log"), entry("line-from-outside")).unwrap();
            std::os::unix::fs::symlink(
                dir.join("outside/old.log"),
                dir.join("s/logs/audit-20261201-100000.log"),
            )
            .unwrap();
            std::fs::write(dir.join("s/logs/audit.log"), entry("line-from-inside")).unwrap();
        });
        let (port, key) = page.ready();
        let head = format!("Host: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\n");
        let picture = request(
            port,
            &format!("GET /api/stream HTTP/1.1\r\n{head}\r\n"),
            "line-from-inside",
        );
        assert!(!picture.contains("line-from-outside"), "{picture}");
        // The lock is of the thread that called run_page and of those it started.
        let filters = |status: std::path::PathBuf| -> u32 {
            let text = std::fs::read_to_string(status).unwrap_or_default();
            let line = text.lines().find_map(|line| line.strip_prefix("Seccomp_filters:"));
            line.map_or(0, |count| count.trim_ascii().parse().unwrap())
        };
        let process = format!("/proc/{}", page.child.id());
        let outer = filters(format!("{process}/status").into());
        let tasks = std::fs::read_dir(format!("{process}/task")).unwrap();
        let most = tasks
            .map(|task| filters(task.unwrap().path().join("status")))
            .max()
            .unwrap();
        assert_eq!(most, outer + 2, "one filter for clone3, one for the rest");
    }

    // The first start ever: there is no state folder yet, and what start writes into it later shows.
    #[test]
    fn a_state_folder_that_does_not_exist_yet_is_made_and_read() {
        let mut state = String::new();
        let mut page = started("1", |dir, env| {
            state = dir.join("not/there");
            env.insert("KSPROXY_STATE_DIR".into(), state.clone());
        });
        let (port, key) = page.ready();
        let env: Env = [("KSPROXY_STATE_DIR".to_string(), state.clone())].into();
        let session = ksp_base::paths::session_dir(&env).unwrap();
        ksp_base::paths::ensure_dir(&session).unwrap();
        let file = serde_json::json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-12-17T10:00:00.000Z",
            "targets": [{"kind": "ssh", "name": "web1", "state": "up"}]});
        ksp_base::session::write_session(&session, &file).unwrap();
        std::fs::create_dir_all(format!("{state}/logs")).unwrap();
        std::fs::write(format!("{state}/logs/audit.log"), long_line(7, 'y')).unwrap();
        let head = format!("Host: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\n");
        let text = format!("GET /api/stream HTTP/1.1\r\n{head}\r\n");
        let mut got = request(port, &text, "\"7 y");
        if !got.contains("\"state\":\"up\"") {
            got = request(port, &text, "\"state\":\"up\"");
        }
        assert!(got.contains("\"state\":\"up\""));
    }

    // A kernel without Landlock: no page at all.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_page_that_cannot_be_locked_does_not_run() {
        let mut page = started("old", |_, _| {});
        // A page that would run all the same ends with its input, and the test with it.
        drop(page.input.take());
        let mut said = String::new();
        page.output.read_to_string(&mut said).unwrap();
        assert!(said.contains("CODE 1") && !said.contains("ready"), "{said}");
    }

    // A line of the log whose command is cut to the longest cell.
    fn long_line(n: usize, letter: char) -> String {
        let command = format!("{n} {}", letter.to_string().repeat(3490));
        let entry = serde_json::json!({"ts": "2026-12-17T10:00:00.000Z", "event": "call", "tool": "ssh_exec",
            "kind": "ssh", "target": "web1", "command": command, "decision": "allowed"});
        js::stringify(&entry) + "\n"
    }

    // A tab that asks for the stream and never reads.
    fn deaf(port: u16, head: &str) -> TcpStream {
        let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
        socket
            .write_all(format!("GET /api/stream HTTP/1.1\r\n{head}\r\n").as_bytes())
            .unwrap();
        socket
    }

    // The page lives while `tabs` tabs are opened that never read, each on a picture of other lines.
    fn lives_with_deaf_tabs(tabs: usize, letter: char) {
        let mut page = running();
        let log = page.dir.join("s/logs/audit.log");
        let mut written = 0;
        let mut add = |count: usize| {
            let text: String = (written..written + count).map(|n| long_line(n, letter)).collect();
            written += count;
            let mut file = std::fs::File::options().create(true).append(true).open(&log).unwrap();
            file.write_all(text.as_bytes()).unwrap();
        };
        add(2000);
        let (port, key) = page.ready();
        let head = format!("Host: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\n");
        let mut open = Vec::new();
        for tab in 0..tabs {
            open.push(deaf(port, &head));
            // Enough new lines that the next tab's picture shares little with this one; only four tabs are taken.
            if tab < 5 {
                add(500);
            }
            std::thread::sleep(Duration::from_millis(400));
            assert!(
                page.child.try_wait().unwrap().is_none(),
                "the page ended with {} tabs",
                open.len()
            );
        }
        for _ in 0..2 {
            add(500);
            std::thread::sleep(Duration::from_millis(500));
        }
        // It still answers, a new tab too once the deaf ones are cut or gone.
        drop(open);
        let index = request(port, &format!("GET / HTTP/1.1\r\n{head}\r\n"), "</html>");
        assert!(index.starts_with("HTTP/1.1 200 OK\r\n"), "{index}");
        add(1);
        let last = format!("\"{} {letter}", written - 1);
        request(port, &format!("GET /api/stream HTTP/1.1\r\n{head}\r\n"), &last);
        assert!(page.child.try_wait().unwrap().is_none(), "the page ended");
    }

    #[test]
    fn eight_tabs_that_do_not_read_do_not_end_the_page() {
        lives_with_deaf_tabs(8, 'y');
    }

    #[test]
    fn twenty_tabs_that_do_not_read_with_japanese_text_do_not_end_the_page() {
        lives_with_deaf_tabs(20, '日');
    }
}
