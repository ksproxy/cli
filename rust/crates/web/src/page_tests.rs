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
