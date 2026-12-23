// test/listener-lines.test.js, and the recorded answers of projectUrl.

use super::*;
use crate::testing::Dir;
use crate::token::revoke_token;
use ksp_base::answers;
use serde_json::{Value, json};
use std::fs;
use std::sync::Mutex;

// 2026-11-22T10:00:00.000Z
const T0: i64 = 1_795_341_600_000;

fn bound() -> Vec<String> {
    vec!["127.0.0.1:7443".to_owned()]
}

struct World {
    env: Env,
    shown: Arc<Mutex<Vec<String>>>,
    complained: Arc<Mutex<Vec<String>>>,
    _dir: Dir,
}

impl World {
    fn new() -> World {
        let dir = Dir::new("lines");
        World {
            env: dir.env(),
            shown: Arc::default(),
            complained: Arc::default(),
            _dir: dir,
        }
    }

    fn lines(&self, terminal: bool) -> TerminalLines {
        let into = |list: &Arc<Mutex<Vec<String>>>| -> Hook {
            let list = list.clone();
            Arc::new(move |line: &str| list.lock().unwrap().push(line.to_owned()))
        };
        TerminalLines {
            env: self.env.clone(),
            now: Arc::new(|| T0),
            terminal,
            scheme: "http",
            projects: vec![None, Some("shop".to_owned())],
            show: into(&self.shown),
            complain: into(&self.complained),
        }
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.shown.lock().unwrap())
    }
}

#[test]
fn the_recorded_answers() {
    answers::check("listener-lines", "projectUrl", |args| {
        let bound: Vec<String> = args[1]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        Ok(project_url(args[0].as_str().unwrap(), &bound, args[2].as_str()).into())
    });
}

#[test]
fn the_url_of_a_project_is_on_the_first_address_without_a_zone() {
    let both = vec!["[fe80::1%en0]:1".to_owned(), "127.0.0.1:2".to_owned()];
    assert_eq!(project_url("http", &both, None), "http://127.0.0.1:2/mcp");
    assert_eq!(
        project_url("https", &both[..1], Some("shop")),
        "https://[fe80::1%25en0]:1/p/shop/mcp"
    );
}

fn is_add_line(line: &str) -> bool {
    let start = "claude mcp add --transport http ksproxy-";
    line.strip_prefix(start).is_some_and(|rest| {
        (rest.starts_with("default http://127.0.0.1:7443/mcp ")
            || rest.starts_with("shop http://127.0.0.1:7443/p/shop/mcp "))
            && rest.contains("--header \"Authorization: Bearer ksp_")
            && rest.ends_with('"')
    })
}

#[test]
fn a_new_token_is_shown_once_and_then_its_dates_and_addresses() {
    let world = World::new();
    let lines = world.lines(true);
    lines.listening(&["127.0.0.1:7443".to_owned(), "[::1]:7443".to_owned()]);
    assert_eq!(
        world.take(),
        ["[listen] listening on 127.0.0.1:7443, [::1]:7443 (http)"]
    );
    assert_eq!(lines.token(&bound(), false), Ok(true));
    let shown = world.take();
    assert_eq!(shown[0], "[listen] a new token was made; it is shown only now");
    assert!(
        shown.len() == 3 && shown[1..].iter().all(|line| is_add_line(line)),
        "{}",
        shown.len()
    );
    assert_eq!(lines.token(&bound(), false), Ok(true));
    assert_eq!(
        world.take(),
        [
            "[listen] token from 2026-11-22, expires 2027-11-22",
            "[listen] default: http://127.0.0.1:7443/mcp",
            "[listen] shop: http://127.0.0.1:7443/p/shop/mcp",
        ]
    );
    assert_eq!(lines.token(&bound(), true), Ok(true));
    assert_eq!(world.take().len(), 3);
}

#[test]
fn a_new_token_is_not_made_without_a_terminal() {
    let world = World::new();
    assert_eq!(world.lines(false).token(&bound(), false), Ok(false));
    assert!(world.take().is_empty() && !fs::exists(token_path(&world.env).unwrap()).unwrap());
}

#[test]
fn a_typed_line_asks_for_a_new_token() {
    let world = World::new();
    let lines = world.lines(true);
    lines.typed(&bound(), "  ");
    assert!(world.take().is_empty());
    lines.typed(&bound(), "hello");
    assert_eq!(world.take(), ["[listen] type new-token to replace the token"]);
    lines.typed(&bound(), " new-token ");
    assert_eq!(world.take()[0], "[listen] a new token was made; it is shown only now");
    world.lines(false).typed(&bound(), "new-token");
    assert_eq!(
        std::mem::take(&mut *world.complained.lock().unwrap()),
        ["[listen] a new token is shown only on a terminal"]
    );
    // A folder in the place of the token file: no token can be written.
    let file = token_path(&world.env).unwrap();
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    lines.typed(&bound(), "new-token");
    let complained = world.complained.lock().unwrap().clone();
    assert!(
        complained[0].starts_with("[listen] cannot make a new token: "),
        "{complained:?}"
    );
    assert!(lines.token(&bound(), true).is_err());
}

#[test]
fn the_events_of_the_listener() {
    let world = World::new();
    let lines = world.lines(true);
    lines.on_event(&Event::Connected {
        from: "192.0.2.31".into(),
        client: "claude-code 2.1".into(),
        project: "default".into(),
    });
    for count in [1, 3] {
        lines.on_event(&Event::Refused {
            from: "192.0.2.31".into(),
            count,
        });
    }
    assert_eq!(
        world.take(),
        [
            "[listen] 192.0.2.31 claude-code 2.1 connected",
            "[listen] refused 1 wrong token from 192.0.2.31",
            "[listen] refused 3 wrong tokens from 192.0.2.31",
        ]
    );
}

#[tokio::test]
async fn the_expiry_warning_comes_at_the_start_and_on_each_tick() {
    assert_eq!(WARN_EVERY, Duration::from_secs(86_400));
    let world = World::new();
    drop(world.lines(true).watch_expiry(Duration::from_secs(10)));
    assert!(world.take().is_empty(), "no token, no warning");
    new_token(&world.env, T0 - 363 * 86_400_000).unwrap();
    let watch = world.lines(true).watch_expiry(Duration::from_millis(5));
    let started = std::time::Instant::now();
    while world.shown.lock().unwrap().len() < 3 {
        assert!(started.elapsed() < Duration::from_secs(20), "no tick");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    drop(watch);
    tokio::time::sleep(Duration::from_millis(20)).await;
    let count = world.shown.lock().unwrap().len();
    tokio::time::sleep(Duration::from_millis(30)).await;
    let shown = world.take();
    assert_eq!(shown.len(), count, "it ends with its drop");
    assert_eq!(
        shown[0],
        "[listen] the token expires on 2026-11-24; type new-token to replace it"
    );
}

#[test]
fn the_checks_before_it_listens_come_in_order() {
    let world = World::new();
    let plan = |listen: &str, tls: Option<(String, String)>, new: bool| Plan {
        listen: vec![listen.to_owned()],
        tls,
        new_token: new,
    };
    let why = |plan: &Plan, terminal: bool| check_listen(plan, &world.env, T0, terminal).err();
    let fine = plan("127.0.0.1:7443", None, false);
    let (addresses, tls) = check_listen(&fine, &world.env, T0, true).unwrap();
    assert!(
        addresses
            == [Address {
                host: "127.0.0.1".into(),
                port: 7443
            }]
            && tls.is_none()
    );
    assert!(
        why(&plan("web1:1", None, false), true)
            .unwrap()
            .contains("HOST must be an IP address")
    );
    let missing = Some(("/nonexistent/c".to_owned(), "/nonexistent/k".to_owned()));
    assert_eq!(
        why(&plan("127.0.0.1:7443", missing, false), true).unwrap(),
        "--tls-cert: cannot read /nonexistent/c"
    );
    let folder = Some(("/".to_owned(), "/".to_owned()));
    assert_eq!(
        why(&plan("127.0.0.1:7443", folder, false), true).unwrap(),
        "--tls-cert: cannot read /: is not a regular file"
    );
    let text = world._dir.path("not-pem");
    fs::write(&text, "no certificate").unwrap();
    let not_tls = Some((text.clone(), text));
    assert!(
        why(&plan("127.0.0.1:7443", not_tls, false), true)
            .unwrap()
            .starts_with("--tls-cert and --tls-key cannot be used together: ")
    );
    assert_eq!(why(&fine, false).unwrap(), NO_TERMINAL_START);
    new_token(&world.env, T0).unwrap();
    assert_eq!(why(&fine, false), None);
    assert_eq!(
        why(&plan("127.0.0.1:7443", None, true), false).unwrap(),
        NO_TERMINAL_START
    );
    revoke_token(&world.env, T0).unwrap();
    assert_eq!(why(&fine, false).unwrap(), NO_TERMINAL_START);
    fs::write(token_path(&world.env).unwrap(), "not json").unwrap();
    assert_eq!(
        why(&fine, true).unwrap(),
        format!(
            "cannot read {}: run expose with --new-token to replace it",
            token_path(&world.env).unwrap()
        )
    );
    // Another listener that is live comes before the token.
    let listen = world._dir.path("st/listen");
    fs::create_dir_all(&listen).unwrap();
    let pid = std::os::unix::process::parent_id();
    let record = json!({"version": 1, "pid": pid, "addresses": [], "clients": Value::Array(vec![])});
    fs::write(format!("{listen}/listen.json"), js::stringify(&record)).unwrap();
    assert_eq!(
        why(&fine, true).unwrap(),
        format!("another ksproxy expose is listening (pid {pid})")
    );
}

// The certificate and key of the tests of the part base.
fn material() -> (String, String) {
    let all = js::parse(include_str!("../../../base/tests/data/tls-cases.json")).unwrap();
    let part = |key: &str| all["certificates"]["direct"][key].as_str().unwrap().to_owned();
    (part("pem"), part("key"))
}

// `--tls-key <(pass show x)`: the path of the pipe of a process substitution.
#[test]
fn a_tls_key_may_come_from_the_pipe_of_a_process_substitution() {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    let world = World::new();
    let (pem, key) = material();
    let cert = world._dir.path("cert.pem");
    fs::write(&cert, pem).unwrap();
    let (read, mut write) = std::io::pipe().unwrap();
    // A key is far smaller than the buffer of a pipe.
    write.write_all(key.as_bytes()).unwrap();
    drop(write);
    let files = (cert, format!("/dev/fd/{}", read.as_raw_fd()));
    let tls = read_tls(Some(&files)).map(|tls| tls.map(|tls| tls.key));
    assert_eq!(tls.ok(), Some(Some(key.into_bytes())));
}

#[test]
fn the_tls_files_are_looked_at_before_another_listener_and_the_token() {
    let world = World::new();
    let listen = world._dir.path("st/listen");
    fs::create_dir_all(&listen).unwrap();
    let pid = std::os::unix::process::parent_id();
    let record = json!({"version": 1, "pid": pid, "addresses": [], "clients": []});
    fs::write(format!("{listen}/listen.json"), js::stringify(&record)).unwrap();
    fs::write(token_path(&world.env).unwrap(), "not json").unwrap();
    let plan = Plan {
        listen: vec!["127.0.0.1:7443".to_owned()],
        tls: Some(("/nonexistent/c".to_owned(), "/nonexistent/k".to_owned())),
        new_token: false,
    };
    assert_eq!(
        check_listen(&plan, &world.env, T0, false).err().as_deref(),
        Some("--tls-cert: cannot read /nonexistent/c")
    );
}

#[tokio::test]
async fn the_expiry_warning_does_not_wait_for_the_first_tick() {
    let world = World::new();
    new_token(&world.env, T0 - 363 * 86_400_000).unwrap();
    let watch = world.lines(true).watch_expiry(WARN_EVERY);
    assert_eq!(world.take().len(), 1);
    drop(watch);
}
