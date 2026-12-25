//! test/reconnect-cli.test.js, the cases that need no program file (CASES-rows.md), against a real control socket.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::traits::{Boxed, Stop};
use ksp_base::{Env, js, paths, session};
use ksp_wire::control::{ControlSend, ControlServer, Message, REQUEST_TIMEOUT, start_control_server};
use serde_json::{Value, json};

use super::*;

const NO_SOCKET: &str = "the running start does not take reconnect requests: stop it and start it again";
const STOPPED_TEXT: &str = "the running start stopped before the reconnect ended";

async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), work)
        .await
        .expect("no answer")
}

// A short folder, also on a Mac: the path of a socket has a limit.
struct World {
    folder: String,
    env: Env,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn world() -> World {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = format!("/tmp/ksrc-{}-{}", tmp_names::tag(), NEXT.fetch_add(1, Ordering::SeqCst));
    std::fs::create_dir_all(format!("{folder}/c")).unwrap();
    let env = [
        ("PATH", "/usr/bin:/bin".to_owned()),
        ("KSPROXY_STATE_DIR", format!("{folder}/s")),
        ("KSPROXY_CONFIG_DIR", format!("{folder}/c")),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    World { folder, env }
}

fn sel(names: &[&str]) -> Value {
    names.iter().map(|name| json!({"kind": "ssh", "name": name})).collect()
}

impl World {
    // A session file of a live process (this one). `selected` is left out when null.
    fn live(&self, project: Option<&str>, selected: Value, extra: Value) {
        let own = paths::with_project(&self.env, project);
        let dir = paths::session_dir(&own).unwrap();
        paths::ensure_dir(&dir).unwrap();
        let mut file = json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-12-05T00:00:00.000Z",
            "targets": []});
        if !selected.is_null() {
            file["selected"] = selected;
        }
        for (key, value) in extra.as_object().unwrap() {
            file[key] = value.clone();
        }
        session::write_session(&dir, &file).unwrap();
    }

    // A control server at the project's socket, which keeps each name and calls `answer`.
    fn serve(
        &self,
        project: Option<&str>,
        answer: impl Fn(ControlSend, Stop) -> Boxed<'static, ()> + Send + Sync + 'static,
    ) -> (ControlServer, Names) {
        let own = paths::with_project(&self.env, project);
        paths::ensure_dir(&paths::socket_dir(&own).unwrap()).unwrap();
        let names = Names::default();
        let seen = names.clone();
        let handle = Arc::new(move |name: String, send: ControlSend, stop: Stop| {
            seen.lock().unwrap().push(name);
            answer(send, stop)
        });
        let socket = paths::control_socket_path(&own).unwrap();
        (start_control_server(&socket, handle, REQUEST_TIMEOUT).unwrap(), names)
    }

    fn sends(&self, project: Option<&str>, messages: Vec<Message>) -> (ControlServer, Names) {
        self.serve(project, move |send, _| {
            let messages = messages.clone();
            Box::pin(async move {
                for message in &messages {
                    send.send(message);
                }
            })
        })
    }
}

type Names = Arc<Mutex<Vec<String>>>;

fn taken(names: &Names) -> Vec<String> {
    names.lock().unwrap().clone()
}

#[derive(Default)]
struct Text(Mutex<String>);

impl Stream for Text {
    fn write(&self, text: &str) -> std::io::Result<()> {
        self.0.lock().unwrap().push_str(text);
        Ok(())
    }
    fn is_tty(&self) -> bool {
        false
    }
    fn columns(&self) -> Option<u64> {
        None
    }
    fn rows(&self) -> Option<u64> {
        None
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

/// Keeps each address that was opened with its environment, and opens nothing.
#[derive(Default)]
struct Opener {
    opened: Arc<Mutex<Vec<(String, Env)>>>,
    throws: bool,
}

impl Opener {
    fn hooks(&self) -> Hooks {
        let (opened, throws) = (self.opened.clone(), self.throws);
        Hooks {
            open: Arc::new(move |address: &str, env: &Env| {
                opened.lock().unwrap().push((address.to_owned(), env.clone()));
                assert!(!throws, "no browser here");
            }),
            without: |env, names| {
                let kept = env.iter().filter(|(k, _)| !names.contains(k));
                kept.map(|(k, v)| (k.clone(), v.clone())).collect()
            },
        }
    }
    fn addresses(&self) -> Vec<String> {
        self.opened.lock().unwrap().iter().map(|(a, _)| a.clone()).collect()
    }
}

/// The exit code or the usage text, stdout and stderr.
type Ran = (Result<i32, String>, String, String);

async fn run_with(w: &World, project: Option<&str>, named: bool, rest: &[&str], opener: &Opener) -> Ran {
    let (out, err) = (Arc::new(Text::default()), Arc::new(Text::default()));
    let io = Io {
        stdout: out.clone(),
        stderr: err.clone(),
    };
    let rest: Vec<String> = rest.iter().map(|word| (*word).to_owned()).collect();
    let asked = Reconnect {
        project,
        named,
        rest: &rest,
    };
    let kinds = ksp_kinds::all();
    let code = within(command_with(&kinds, asked, &w.env, &io, &opener.hooks())).await;
    let text = |of: &Text| of.0.lock().unwrap().clone();
    (code, text(&out), text(&err))
}

async fn run(w: &World, name: &str) -> Ran {
    run_with(w, None, false, &[name], &Opener::default()).await
}

async fn run_in(w: &World, project: Option<&str>, name: &str) -> Ran {
    run_with(w, project, true, &[name], &Opener::default()).await
}

fn ran(code: i32, out: &str, err: &str) -> Ran {
    (Ok(code), out.to_owned(), err.to_owned())
}

fn up_line() -> Vec<Message> {
    vec![Message::Line("ssh web1 UP".into()), Message::End(true)]
}

#[tokio::test]
async fn a_wrong_line_of_arguments_is_a_usage_error_and_sends_nothing() {
    let w = world();
    w.live(None, sel(&["web1"]), json!({}));
    let (_server, names) = w.sends(None, up_line());
    let long = "a".repeat(32);
    let cases: [&[&str]; 7] = [
        &[],
        &["a", "b"],
        &["--all", "web1"],
        &["web 1"],
        &["--all"],
        &["Web1"],
        &[&long],
    ];
    for rest in cases {
        let got = run_with(&w, None, false, rest, &Opener::default()).await;
        assert_eq!(
            got,
            (Err(RECONNECT_USAGE.to_owned()), String::new(), String::new()),
            "{rest:?}"
        );
    }
    assert_eq!(RECONNECT_USAGE, "usage: ksproxy reconnect [--project NAME] TARGET");
    assert!(taken(&names).is_empty());
}

#[tokio::test]
async fn no_live_session_gives_the_text_of_status_for_the_project_asked() {
    let w = world();
    assert_eq!(run(&w, "web1").await, ran(1, "", "no session — run: ksproxy start\n"));
    let shop = ran(1, "", "no session — run: ksproxy start --project shop\n");
    assert_eq!(run_in(&w, Some("shop"), "web1").await, shop);
    w.live(None, sel(&["web1"]), json!({}));
    w.live(Some("ops"), sel(&["web1"]), json!({"pid": (1 << 22) + 12345}));
    assert_eq!(run_in(&w, Some("shop"), "web1").await, shop);
    let ops = ran(1, "", "no session — run: ksproxy start --project ops\n");
    assert_eq!(run_in(&w, Some("ops"), "web1").await, ops);
    let v = world();
    v.live(Some("shop"), sel(&["web1"]), json!({}));
    assert_eq!(
        run_in(&v, None, "web1").await,
        ran(1, "", "no session — run: ksproxy start\n")
    );
}

#[tokio::test]
async fn one_session_that_selects_the_target_gets_the_request_and_its_end_is_the_exit_code() {
    let w = world();
    w.live(
        None,
        sel(&["web1", "web2"]),
        json!({"targets": [{"kind": "ssh", "name": "web2"}]}),
    );
    let (server, names) = w.sends(None, up_line());
    assert_eq!(run(&w, "web1").await, ran(0, "ssh web1 UP\n", ""));
    assert_eq!(taken(&names), ["web1"]);
    within(server.close()).await;
    let cases = [
        (
            vec![
                Message::Line("ssh web1 SKIPPED web1.example.com is not reachable".into()),
                Message::End(false),
            ],
            ran(1, "ssh web1 SKIPPED web1.example.com is not reachable\n", ""),
        ),
        (
            vec![
                Message::Error("web1 is being connected again already".into()),
                Message::End(false),
            ],
            ran(1, "", "web1 is being connected again already\n"),
        ),
        (
            vec![
                Message::Error("ssh web1 WARN review is off".into()),
                Message::Line("ssh web1 WARN calls are off".into()),
                Message::End(true),
            ],
            ran(0, "ssh web1 WARN calls are off\n", "ssh web1 WARN review is off\n"),
        ),
        (
            [vec![Message::Wait], up_line()].concat(),
            ran(
                0,
                "ssh web1 UP\n",
                "waiting for the passphrase of the store in the terminal of start\n",
            ),
        ),
        (
            vec![
                Message::Line("ssh web1 UP\u{1b}[31m\nx\r\u{7}\u{9b}".into()),
                Message::Error("\u{1b}]0;title\u{7}bad\u{200e}".into()),
                Message::End(false),
            ],
            ran(
                1,
                "ssh web1 UP\\u001b[31m\\u000ax\\u000d\\u0007\\u009b\n",
                "\\u001b]0;title\\u0007bad\\u200e\n",
            ),
        ),
        (
            vec![Message::Line("ssh web1 UP".into())],
            ran(1, "ssh web1 UP\n", &format!("{STOPPED_TEXT}\n")),
        ),
    ];
    for (messages, wanted) in cases {
        let (server, _) = w.sends(None, messages);
        assert_eq!(run(&w, "web1").await, wanted);
        within(server.close()).await;
    }
    // A handle that fails ends with 1 and no text.
    let (_server, _) = w.serve(None, |_, _| Box::pin(async { panic!("boom") }));
    assert_eq!(run(&w, "web1").await, ran(1, "", ""));
}

#[tokio::test]
async fn more_than_one_session_that_selects_the_name_is_not_asked() {
    let w = world();
    let mut servers = Vec::new();
    for (project, name) in [
        (None, "web1"),
        (Some("shop"), "web1"),
        (Some("abc"), "web1"),
        (Some("ops"), "web2"),
    ] {
        w.live(project, sel(&[name]), json!({}));
        servers.push(w.sends(project, up_line()));
    }
    let asked = || servers.iter().map(|(_, names)| taken(names).len()).collect::<Vec<_>>();
    let said = "web1 is in more than one running project (default, abc, shop): add --project NAME\n";
    assert_eq!(run(&w, "web1").await, ran(1, "", said));
    assert_eq!(asked(), [0, 0, 0, 0]);
    assert_eq!(run_in(&w, Some("shop"), "web1").await, ran(0, "ssh web1 UP\n", ""));
    assert_eq!(asked(), [0, 1, 0, 0]);
    assert_eq!(run_in(&w, None, "web1").await.0, Ok(0));
    assert_eq!(run(&w, "web2").await.0, Ok(0));
    assert_eq!(asked(), [1, 1, 0, 1]);
}

#[tokio::test]
async fn a_name_that_no_session_selects_is_not_asked() {
    let w = world();
    w.live(None, sel(&["web1"]), json!({}));
    w.live(Some("shop"), sel(&["web2"]), json!({}));
    let servers = [w.sends(None, up_line()), w.sends(Some("shop"), up_line())];
    assert_eq!(
        run(&w, "db9").await,
        ran(1, "", "no running session has a target named db9\n")
    );
    let part = |name: &str| ran(1, "", &format!("{name} is not part of the running session\n"));
    assert_eq!(run_in(&w, Some("shop"), "web1").await, part("web1"));
    assert_eq!(run_in(&w, None, "web2").await, part("web2"));
    assert!(servers.iter().all(|(_, names)| taken(names).is_empty()));
}

#[tokio::test]
async fn a_session_file_without_a_selection_cannot_be_asked() {
    let w = world();
    w.live(None, Value::Null, json!({"targets": [{"kind": "ssh", "name": "web1"}]}));
    let (_server, names) = w.sends(None, up_line());
    let refused = ran(1, "", &format!("{NO_SOCKET}\n"));
    assert_eq!(run(&w, "web1").await, refused);
    assert_eq!(run_in(&w, None, "web1").await, refused);
    w.live(None, "web1".into(), json!({}));
    assert_eq!(run(&w, "web1").await, refused);
    assert!(taken(&names).is_empty());
    // With a second session, the one without a selection holds nothing.
    let v = world();
    v.live(None, Value::Null, json!({}));
    v.live(Some("shop"), sel(&["web1"]), json!({}));
    let (_shop, asked) = v.sends(Some("shop"), up_line());
    assert_eq!(run(&v, "web1").await.0, Ok(0));
    assert_eq!(taken(&asked), ["web1"]);
    assert_eq!(
        run(&v, "web9").await,
        ran(1, "", "no running session has a target named web9\n")
    );
}

#[tokio::test]
async fn entries_of_the_selection_without_a_name_are_passed_over_and_the_forwards_count() {
    let w = world();
    w.live(
        None,
        json!([null, "web1", {"kind": "ssh"}, {"kind": "ssh", "name": "web1"}]),
        json!({}),
    );
    let (_server, names) = w.sends(None, up_line());
    assert_eq!(run(&w, "web1").await.0, Ok(0));
    assert_eq!(taken(&names), ["web1"]);
    let v = world();
    v.live(None, json!([null, "web1", {"kind": "ssh"}]), json!({}));
    assert_eq!(run(&v, "web1").await.2, "no running session has a target named web1\n");
    let p = world();
    p.live(None, sel(&[]), json!({"forwards": [{"name": "admin-ui"}]}));
    let (_server, asked) = p.sends(None, up_line());
    assert_eq!(run(&p, "admin-ui").await.0, Ok(0));
    assert_eq!(taken(&asked), ["admin-ui"]);
}

#[tokio::test]
async fn no_control_socket_or_a_path_too_long_for_one_is_the_text_of_a_start_without() {
    let w = world();
    w.live(None, sel(&["web1"]), json!({}));
    let refused = ran(1, "", &format!("{NO_SOCKET}\n"));
    assert_eq!(run(&w, "web1").await, refused);
    let mut long = world();
    long.env.insert(
        "KSPROXY_STATE_DIR".into(),
        format!("{}/{}", long.folder, "x".repeat(100)),
    );
    long.live(None, sel(&["web1"]), json!({}));
    assert_eq!(run(&long, "web1").await, refused);
}

const ADDRESS: &str = "https://auth.example.com/authorize?x=1";

fn login_said(address: &str) -> String {
    format!("open this address in a browser to log in:\n{address}\nwaiting for the login in the browser\n")
}

async fn login(w: &World, given: &str, then: Vec<Message>, opener: &Opener) -> Ran {
    let (server, _) = w.sends(None, [vec![Message::Login(given.into())], then].concat());
    let got = run_with(w, None, false, &["cloudflare"], opener).await;
    within(server.close()).await;
    got
}

#[tokio::test]
async fn a_login_address_is_printed_and_opened_and_the_request_goes_on() {
    let w = world();
    w.live(None, sel(&["cloudflare"]), json!({}));
    let up = vec![Message::Line("mcp cloudflare UP".into()), Message::End(true)];
    for (given, shown) in [
        (ADDRESS, ADDRESS),
        ("HTTPS://Auth.Example.com/authorize?x=1", ADDRESS),
        (
            "http://auth.example.com:8080/authorize?state=s1",
            "http://auth.example.com:8080/authorize?state=s1",
        ),
    ] {
        let opener = Opener::default();
        let got = login(&w, given, up.clone(), &opener).await;
        assert_eq!(got, ran(0, "mcp cloudflare UP\n", &login_said(shown)), "{given}");
        assert_eq!(opener.addresses(), [shown]);
    }
    // A closed connection after it: the text of a stopped start, once.
    let opener = Opener::default();
    let got = login(&w, ADDRESS, Vec::new(), &opener).await;
    assert_eq!(got, ran(1, "", &format!("{}{STOPPED_TEXT}\n", login_said(ADDRESS))));
}

#[tokio::test]
async fn an_address_that_is_none_of_a_browser_ends_the_request_at_once() {
    let w = world();
    w.live(None, sel(&["cloudflare"]), json!({}));
    for given in [
        "https://auth.example.com/a b",
        "file:///x",
        "javascript:1",
        "not a url",
        "https://user:pw@auth.example.com/a",
        "https://auth.example.com/a#f",
        "https://auth.example.com/\u{1b}[31m",
    ] {
        let address = given.to_owned();
        // A start would wait for the login: only the command can end this request.
        let (server, _) = w.serve(None, move |send, mut stop| {
            let address = address.clone();
            Box::pin(async move {
                send.send(&Message::Line("mcp cloudflare said before".into()));
                send.send(&Message::Login(address));
                let _ = tokio::time::timeout(Duration::from_secs(120), stop.wait_for(|stop| *stop)).await;
                send.send(&Message::End(true));
            })
        });
        let opener = Opener::default();
        let got = run_with(&w, None, false, &["cloudflare"], &opener).await;
        let wanted = ran(1, "mcp cloudflare said before\n", &format!("{STOPPED_TEXT}\n"));
        assert_eq!(got, wanted, "{given:?}");
        assert!(opener.addresses().is_empty());
        within(server.close()).await;
    }
}

fn mcp(name: &str, variable: &str) -> String {
    js::stringify(
        &json!({"mcp": [{"name": name, "url": "https://mcp.example.com/mcp", "login": "token",
        "tokenEnv": variable, "allow": ["get_issue"]}]}),
    )
}

#[tokio::test]
async fn the_opener_gets_no_credential_variable_and_its_failure_is_dropped() {
    let mut w = world();
    let config = format!("{}/c", w.folder);
    std::fs::create_dir(format!("{config}/projects")).unwrap();
    std::fs::write(format!("{config}/inventory.json"), mcp("api", "CLOUDFLARE_API_TOKEN")).unwrap();
    std::fs::write(format!("{config}/projects/ops.json"), mcp("opsapi", "OPS_API_TOKEN")).unwrap();
    for (name, value) in [
        ("CLOUDFLARE_API_TOKEN", "good-value"),
        ("OPS_API_TOKEN", "good-value"),
        ("DISPLAY", ":0"),
    ] {
        w.env.insert(name.into(), value.into());
    }
    w.live(None, sel(&["cloudflare"]), json!({}));
    let up = vec![Message::Line("mcp cloudflare UP".into()), Message::End(true)];
    let opener = Opener {
        throws: true,
        ..Opener::default()
    };
    assert_eq!(login(&w, ADDRESS, up.clone(), &opener).await.0, Ok(0));
    let env = opener.opened.lock().unwrap()[0].1.clone();
    assert_eq!(env.get("DISPLAY").map(String::as_str), Some(":0"));
    assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin:/bin"));
    assert!(!env.values().any(|value| value == "good-value"));
    // A credential file that cannot be read: the names are not known, so nothing is opened.
    std::fs::write(format!("{config}/inventory.json"), "{\"a\":1e400}").unwrap();
    let opener = Opener::default();
    let got = login(&w, ADDRESS, up, &opener).await;
    assert_eq!(got, ran(0, "mcp cloudflare UP\n", &login_said(ADDRESS)));
    assert!(opener.addresses().is_empty());
}

#[tokio::test]
async fn the_command_can_be_called_as_the_command_line_calls_it() {
    let w = world();
    w.live(None, sel(&["web1"]), json!({}));
    let (_server, names) = w.sends(None, up_line());
    let out = Arc::new(Text::default());
    let io = Io {
        stdout: out.clone(),
        stderr: out.clone(),
    };
    let rest = ["web1".to_owned()];
    let asked = Reconnect {
        project: None,
        named: false,
        rest: &rest,
    };
    let code = within(reconnect_command(&ksp_kinds::all(), asked, &w.env, &io)).await;
    assert_eq!((code, out.0.lock().unwrap().as_str()), (Ok(0), "ssh web1 UP\n"));
    assert_eq!(taken(&names), ["web1"]);
}
