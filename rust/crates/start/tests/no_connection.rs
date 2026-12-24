//! test/start-no-connection.test.js: the screen of `start` shows no host, user, database or port of a target; neither
//! do the WARN, UP, REVIEW and SKIPPED entries of the audit log, whose OPENING entries keep them. Each test is one
//! whole start of one kind, as the cases of the JavaScript test have it: made-up markers in every field that can hold
//! them, and each warning that start can show for the kind. The stand-ins are the programs and fixtures of the
//! JavaScript tests.

#[path = "support/auth.rs"]
mod auth;
#[path = "support/fake.rs"]
mod fake;
#[path = "../../mcpkind/tests/common/http.rs"]
mod http;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "../../mcpkind/tests/common/mcp.rs"]
mod mcp;
#[path = "support/ports.rs"]
mod pick;
#[path = "support/session.rs"]
mod session;
mod support;

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ksp_base::http::{Fetch, FetchError, FetchRequest, Reply};
use ksp_base::opening_line::Exclusive;
use ksp_base::traits::{Boxed, Hook, Kinds, OwnerTerminal, Stop, Turn, Typed};
use ksp_base::{checks, exec, js};
use ksp_mcpkind::kind::McpKind;
use ksp_secrets::vault_access::VaultAccess;
use ksp_start::io::Stream;
use ksp_start::start::StartOptions;
use serde_json::{Value, json};
use session::{World, run};

const HOST: &str = "marker-host.example.com";
const USER: &str = "marker-user";
const DB: &str = "marker-db";
const PORT: u16 = 45454;
const SECRET: &str = "made-up-password-0042";
const LOGIN_LINE: &str = "open this address in a browser to log in:";
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../test/fixtures");

// The markers in any letter case; the port only as a number of its own, never inside a longer one such as a pid.
fn marked(text: &str) -> bool {
    let low = js::lower(text);
    let port = PORT.to_string();
    ["marker-host", "marker-user", "marker-db"]
        .iter()
        .any(|marker| low.contains(marker))
        || low.match_indices(&port).any(|(at, _)| {
            let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
            !digit(low[..at].chars().next_back()) && !digit(low[at + port.len()..].chars().next())
        })
}

fn jump() -> String {
    format!("ssh -p {PORT} {USER}@{HOST}")
}

// The stand-ins of the servers: the Node ones in a process of their own, the MCP ones here.
struct Services {
    child: Child,
    http: u16,
    redis: u16,
    redis_tls: u16,
    line: u16,
}

impl Drop for Services {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// The world of one case. `dir` is a folder whose path holds every marker.
struct Case {
    world: World,
    dir: String,
    services: Services,
    inventory: serde_json::Map<String, Value>,
}

impl Case {
    fn new() -> Case {
        let mut world = World::new(&json!({}));
        let dir = world.folder.at(&format!("{HOST}-{PORT}/{USER}/{DB}"));
        std::fs::create_dir_all(&dir).expect("made");
        for name in ["id_route", "id_ssh", "id_kube"] {
            write(&format!("{dir}/{name}"), "made-up key\n", 0o600);
        }
        write(&format!("{dir}/client.properties"), "security.protocol=SSL\n", 0o644);
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/no_connection_standins.mjs");
        let mut child = exec::command("node", &std::env::vars().collect())
            .args([script, FIXTURES, &dir, HOST])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("node");
        let mut said = String::new();
        BufReader::new(child.stdout.take().expect("piped"))
            .read_line(&mut said)
            .expect("the ports");
        let mut ports = words(&said).into_iter().map(|port| port.parse().expect("a port"));
        let mut port = || ports.next().expect("four ports");
        let services = Services {
            http: port(),
            redis: port(),
            redis_tls: port(),
            line: port(),
            child,
        };
        // The kubeconfig names the markers too: its server, its user and its context.
        let kubeconfig = [
            "apiVersion: v1".to_owned(),
            "kind: Config".to_owned(),
            format!(r#"clusters: [{{name: {DB}, cluster: {{server: "https://{HOST}:{PORT}"}}}}]"#),
            format!("users: [{{name: {USER}, user: {{token: made-up}}}}]"),
            format!("contexts: [{{name: {DB}, context: {{cluster: {DB}, user: {USER}}}}}]"),
            format!("current-context: {DB}\n"),
        ];
        write(&world.folder.at("kube.yaml"), &kubeconfig.join("\n"), 0o600);
        let own = [
            ("PATH", std::env::var("PATH").expect("a PATH")),
            ("HOME", world.folder.at("")),
            ("NO_COLOR", "1".to_owned()),
            ("KSPROXY_HEALTH_MS", "600000".to_owned()),
            ("KSPROXY_SSH", format!("{FIXTURES}/fake-ssh.js")),
            ("KSPROXY_KUBECTL", format!("{FIXTURES}/fake-kubectl.js")),
            ("KSPROXY_SECURITY", format!("{FIXTURES}/fake-security.js")),
            ("KSPROXY_SECRET_TOOL", format!("{FIXTURES}/fake-secret-tool.js")),
            ("FAKE_KEYCHAIN_FILE", world.folder.at("items.json")),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus".to_owned()),
            ("KSPROXY_FAKE_SSH_STREAM_PORT", services.http.to_string()),
        ];
        world
            .env
            .extend(own.into_iter().map(|(name, value)| (name.to_owned(), value)));
        Case {
            world,
            dir,
            services,
            inventory: serde_json::Map::new(),
        }
    }

    fn set(&mut self, name: &str, value: impl Into<String>) {
        self.world.env.insert(name.to_owned(), value.into());
    }

    fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.dir)
    }

    // Every stream of a tunnel reaches the service on this port.
    fn streams_to(&mut self, port: u16) {
        self.set("KSPROXY_FAKE_SSH_STREAM_PORT", port.to_string());
    }

    // The route of a tunnel, with the markers in its first server, its settings, its key file and its jump.
    fn route(&self) -> Value {
        json!({ "host": format!("{USER}@{HOST}"), "jumps": [jump()], "identityFile": self.at("id_route"),
            "options": [format!("Port={PORT}")] })
    }

    fn put(&mut self, key: &str, value: Value) {
        self.inventory.insert(key.to_owned(), value);
    }
}

fn write(file: &str, text: &str, mode: u32) {
    let path = std::path::Path::new(file);
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
    std::fs::write(path, text).expect("written");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("set");
}

/// What a case must show besides the warnings of its rules.
#[derive(Default)]
struct Expect {
    shows: Vec<&'static str>,
    /// The targets with an UP row; None: all of them.
    up: Option<Vec<&'static str>>,
    /// The targets whose OPENING entry keeps the connection.
    opening: Vec<&'static str>,
    /// The ports of the owner that are UP.
    ports: Vec<&'static str>,
    kinds: Option<Arc<Kinds>>,
    open_browser: Option<Hook>,
    opened: Option<Arc<Mutex<Vec<String>>>>,
}

// A terminal far wider than any row, so that no row is cut.
#[derive(Default)]
struct Wide(support::Kept);

impl Stream for Wide {
    fn write(&self, text: &str) -> std::io::Result<()> {
        self.0.write(text)
    }
    fn is_tty(&self) -> bool {
        true
    }
    fn columns(&self) -> Option<u64> {
        Some(100_000)
    }
    fn rows(&self) -> Option<u64> {
        Some(50)
    }
    fn device(&self) -> Option<u64> {
        None
    }
}

// A terminal that could ask: a browser login needs one. Nothing is ever typed; what is noted on it is on the screen.
#[derive(Default)]
struct Quiet(Arc<Wide>);

struct QuietTurn(Arc<Wide>);

impl Turn for QuietTurn {
    fn ask<'a>(&'a mut self, _: &'a str, stop: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            if let Some(mut stop) = stop {
                stop.wait_for(|stop| *stop).await.ok();
                return Typed::Cancelled;
            }
            std::future::pending().await
        })
    }
    fn note(&mut self, text: &str) {
        self.0.write(&format!("{text}\n")).expect("kept");
    }
    fn ended(&self) -> bool {
        false
    }
}

impl Exclusive for Quiet {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move { work(false) })
    }
}

impl OwnerTerminal for Quiet {
    fn can_ask(&self) -> bool {
        true
    }
    fn exclusive(&self, _: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        Box::pin(async { Box::new(QuietTurn(self.0.clone())) as Box<dyn Turn> })
    }
    fn note(&self, text: &str) {
        self.0.write(&format!("{text}\n")).expect("kept");
    }
    fn ctrl_c_cancels<'a>(
        &'a self,
        _: Option<Stop>,
        _: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        work
    }
    fn stop(&self) {}
    fn stopped(&self) -> bool {
        false
    }
}

// The lines of the screen that hold a marker, after taking out exactly the login addresses that the browser was given,
// each on the line after the login line, and the line of an extra CA, which names its file as the inventory writes it
// and whose folder holds the markers here. It is not the connection of a target.
fn markers_on(screen: &str, addresses: &[String], extra_ca: &str) -> Vec<String> {
    let mut lines: Vec<&str> = screen.split('\n').collect();
    for address in addresses {
        let at = lines
            .iter()
            .position(|line| line == address)
            .unwrap_or_else(|| panic!("the login address is on the screen: {screen}"));
        assert!(lines[at - 1].ends_with(LOGIN_LINE), "{}", lines[at - 1]);
        lines.remove(at);
    }
    let trust = |line: &str| {
        line.starts_with("[trust] extra CA: Proxy Root CA, until ") && line.contains(&format!("(from {extra_ca})"))
    };
    lines
        .into_iter()
        .filter(|line| marked(line) && !trust(line))
        .map(str::to_owned)
        .collect()
}

fn marked_entries(world: &World) -> Vec<String> {
    let audited = ["target_warn", "target_up", "target_review", "target_skipped"];
    world
        .log()
        .iter()
        .filter(|entry| audited.iter().any(|event| entry["event"] == *event))
        .map(js::stringify)
        .filter(|text| marked(text))
        .collect()
}

fn words(line: &str) -> Vec<&str> {
    let words = js::split_space(line).into_iter();
    words.filter(|word| !word.is_empty()).collect()
}

fn row(screen: &str, label: &str, status: &str, name: &str) -> bool {
    screen.lines().any(|line| {
        let words: Vec<&str> = words(line);
        words.len() >= 3 && words[0] == label && words[1] == status && words[2] == name
    })
}

async fn check(kind_key: &str, case: Case, expect: Expect) {
    let kinds = expect.kinds.clone().unwrap_or_else(|| Arc::new(ksp_kinds::all()));
    let raw = Value::Object(case.inventory.clone());
    std::fs::write(case.world.folder.at("c/inventory.json"), js::stringify(&raw)).expect("written");
    let validated = ksp_inventory::inventory::validate_inventory(&raw, &kinds).expect("a sound inventory");
    let kind = kinds
        .0
        .iter()
        .find(|kind| kind.names().key == kind_key)
        .expect("the kind")
        .clone();
    let targets = validated.targets()[kind_key].as_array().expect("targets").clone();

    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let (used, open_browser) = (kinds.clone(), expect.open_browser.clone());
    let (out, err) = (Arc::new(Wide::default()), Arc::new(Wide::default()));
    let (stdout, stderr) = (out.clone(), err.clone());
    let terminal = Arc::new(Quiet(err.clone()));
    let running = run(&case.world.env, options, |host| {
        host.kinds = used;
        host.io.stdout = stdout;
        host.io.stderr = stderr;
        if open_browser.is_some() {
            host.terminal = Some(terminal);
            host.hooks.open_browser = open_browser;
        }
    });
    let began = Instant::now();
    while !out.0.text().contains("Ctrl-C closes every connection.") {
        assert!(began.elapsed() < Duration::from_secs(60), "{}", err.0.text());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let screen = format!("{}\n{}", err.0.text(), out.0.text());
    assert!(!screen.contains('…'), "no row is cut: {screen}");
    assert!(!screen.contains("SKIPPED"), "{screen}");
    let label = kind.names().label;
    for target in &targets {
        let target = target.as_object().expect("a target");
        let name = target["name"].as_str().expect("a name");
        if expect.up.as_ref().is_none_or(|up| up.contains(&name)) {
            assert!(row(&screen, label, "UP", name), "{name}: {screen}");
        }
        for warning in checks::target_warnings(kind.rule_warnings(target), target) {
            let there = screen
                .lines()
                .any(|line| row(line, label, "WARN", name) && line.ends_with(&warning));
            assert!(there, "{warning}\n{screen}");
        }
    }
    for text in &expect.shows {
        assert!(screen.contains(text), "{text}\n{screen}");
    }
    for name in &expect.ports {
        assert!(row(&screen, "fwd", "UP", name), "{name}: {screen}");
    }
    let addresses = expect
        .opened
        .as_ref()
        .map(|opened| opened.lock().expect("a lock").clone())
        .unwrap_or_default();
    assert_eq!(addresses.len(), usize::from(expect.open_browser.is_some()));
    let extra_ca = case.at("extra-ca.pem");
    assert_eq!(
        markers_on(&screen, &addresses, &extra_ca),
        Vec::<String>::new(),
        "{screen}"
    );
    assert_eq!(marked_entries(&case.world), Vec::<String>::new());
    let log = case.world.log();
    for name in &expect.opening {
        let message = log
            .iter()
            .find(|e| e["event"] == "target_opening" && e["target"] == *name)
            .and_then(|e| e["message"].as_str())
            .unwrap_or_else(|| panic!("no OPENING of {name}"));
        assert!(marked(message), "{name}: {message}");
    }
    let (code, _, _) = running.stop().await;
    assert_eq!(code, Ok(0), "{}", err.0.text());
    // The closing lines show no marker either.
    let screen = format!("{}\n{}", err.0.text(), out.0.text());
    assert_eq!(
        markers_on(&screen, &addresses, &extra_ca),
        Vec::<String>::new(),
        "{screen}"
    );
    assert_eq!(marked_entries(&case.world), Vec::<String>::new());
}

// The rules of the kinds on the http engine that give every warning of their rules.
const SLOW_HTTP: &str = "regex(GET /(a+)+)";

fn http_rules(target: &mut Value) {
    target["allow"] = json!([SLOW_HTTP, "GET /x", "GET /y"]);
    target["block"] = json!(["GET /y", "regex(.*\\+key:a.*)", SLOW_HTTP, "regex(get /x)", "GET /a;b"]);
}

fn sql_rules(target: &mut Value) {
    target["allow"] = json!([
        "select ...",
        "regex(select .*.*.*.*.*.*.*.*.*.*.*.*y)",
        "select * from users",
        "delete from x",
        "regex(select '.*' from t)"
    ]);
    target["block"] = json!(["delete ...", "regex((a+)+)", "regex(DROP .*)", "drop table *"]);
}

fn with(mut target: Value, rules: fn(&mut Value)) -> Value {
    rules(&mut target);
    target
}

// Each kind that there is has a case here: a new one fails this until it has its own.
#[test]
fn every_kind_has_a_case() {
    let kinds: Vec<&str> = ksp_kinds::all().0.iter().map(|kind| kind.names().key).collect();
    let cases = [
        "ssh",
        "kubernetes",
        "local",
        "http",
        "command",
        "elasticsearch",
        "rabbitmq",
        "redis",
        "postgres",
        "mysql",
        "sqlite",
        "oracle",
        "mongodb",
        "kafka",
        "cassandra",
        "mcp",
        "mssql",
    ];
    assert_eq!(kinds, cases);
}

#[tokio::test(flavor = "multi_thread")]
async fn ssh() {
    let mut case = Case::new();
    case.put(
        "ssh",
        json!([
            { "name": "web1", "host": format!("{USER}@{HOST}"),
                "options": [format!("Port={PORT}"), format!("User={USER}"), format!("ProxyJump={USER}@{HOST}:{PORT}"),
                    format!("HostKeyAlias={DB}")],
                "jumps": [jump()],
                "allow": ["uptime", "regex(cat .*.*.*.*.*.*.*.*.*.*.*.*y)", "echo a$b", "regex(echo \"x\")", "cat \u{1}", "rm *"],
                "block": ["rm ...", "regex((a+)+)", "regex( ls)"] },
            // A target with a key file and init, which changes the user on the server.
            { "name": "web2", "host": HOST, "identityFile": case.at("id_ssh"),
                "init": [format!("sudo -u {USER} -i"), format!("cd /srv/{DB}")], "allow": ["uptime"] },
        ]),
    );
    let expect = Expect {
        opening: vec!["web1", "web2"],
        ..Expect::default()
    };
    check("ssh", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn kubernetes_through_a_tunnel() {
    let mut case = Case::new();
    let kubeconfig = case.world.folder.at("kube.yaml");
    let [proxy, local, proxy2, local2] = [(); 4].map(|()| pick::free_port());
    let manifests = case.at("manifests");
    std::fs::create_dir_all(&manifests).expect("made");
    case.put(
        "kubernetes",
        json!([
            { "name": "lab", "kubeconfig": kubeconfig, "proxyPort": proxy,
                "tunnel": { "host": HOST, "localPort": local, "remote": format!("{HOST}:{PORT}"),
                    "options": [format!("User={USER}"), format!("Port={PORT}")] },
                "allow": ["get ...", "apply -f *", "config view", "regex(a(b+)+)", "delete pods *",
                    "create configmap * --from-file *"],
                "block": ["delete ...", "regex((a+)+)", "kubectl delete ..."] },
            { "name": "lab2", "kubeconfig": kubeconfig, "proxyPort": proxy2,
                "tunnel": { "host": format!("{USER}@{HOST}"), "localPort": local2, "remote": format!("{HOST}:{PORT}"),
                    "identityFile": case.at("id_kube") },
                "manifestRoots": [manifests], "allow": ["apply -f *"] },
        ]),
    );
    check("kubernetes", case, Expect::default()).await;
}

// A cluster that refuses the token, and one that does not answer: a WARN row takes the place of UP.
async fn cluster_that_answers(status: &str, shown: &'static str) {
    let mut case = Case::new();
    case.set("KSPROXY_FAKE_KUBECTL_STATUS", status);
    let kubeconfig = case.world.folder.at("kube.yaml");
    case.put(
        "kubernetes",
        json!([{ "name": "lab", "kubeconfig": kubeconfig, "proxyPort": pick::free_port(), "allow": ["get ..."] }]),
    );
    let expect = Expect {
        up: Some(Vec::new()),
        shows: vec![shown],
        ..Expect::default()
    };
    check("kubernetes", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn kubernetes_that_rejects_the_token() {
    cluster_that_answers("401", "token rejected by the cluster").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn kubernetes_that_does_not_answer() {
    cluster_that_answers("500", "cluster did not answer, see kube-lab.log").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn local() {
    let mut case = Case::new();
    write(&case.at("docs/a.txt"), "made-up text\n", 0o644);
    write(&case.at(".env"), "MADE_UP=1\n", 0o644);
    case.put(
        "local",
        json!([{ "name": "here", "cwd": case.dir, "allow": ["cat *", "regex(cat .*.*.*.*.*.*.*.*.*.*.*.*y)", "rm *"],
            "block": ["rm ...", "regex((a+)+)"], "paths": ["docs"], "programs": ["grep", "env"] }]),
    );
    let expect = Expect {
        opening: vec!["here"],
        ..Expect::default()
    };
    check("local", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn http() {
    let mut case = Case::new();
    for (name, value) in [
        ("NC_USER", USER.to_owned()),
        ("NC_PASSWORD", "pw".to_owned()),
        ("NC_HEADER", "ab        ".to_owned()),
        ("NC_REVIEW_KEY", format!("{USER}-review-key-0042")),
    ] {
        case.set(name, value);
    }
    case.put(
        "reviewers",
        json!({
            "checker": { "baseUrl": format!("http://{HOST}:{PORT}/{DB}/v1"), "model": "made-up-model",
                "keyEnv": "NC_REVIEW_KEY" },
            "keyless": { "baseUrl": format!("https://{HOST}:{PORT}/v1"), "model": "made-up-model",
                "keyEnv": "NC_MISSING_KEY" },
        }),
    );
    let route = case.route();
    case.put(
        "http",
        json!([
            with(json!({ "name": "api", "baseUrl": format!("http://{HOST}:{PORT}/{DB}/"),
                "auth": { "basicUserEnv": "NC_USER", "basicPasswordEnv": "NC_PASSWORD" }, "tunnel": route }), http_rules),
            { "name": "api2", "baseUrl": format!("https://{HOST}:{PORT}/{DB}/"),
                "auth": { "headerName": "X-Marker-User", "headerEnv": "NC_HEADER" }, "allow": ["GET /x"],
                "review": { "reviewer": "checker", "policy": "read only requests" } },
            { "name": "api3", "baseUrl": format!("https://{HOST}:{PORT}/{DB}/"), "allow": ["GET /x"],
                "review": { "reviewer": "keyless", "policy": "read only requests" } },
        ]),
    );
    let expect = Expect {
        shows: vec![
            "reviewer checker, accepts sure",
            "review is off: NC_MISSING_KEY is not set",
        ],
        opening: vec!["api", "api2"],
        ..Expect::default()
    };
    check("http", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn command() {
    let mut case = Case::new();
    case.set("NC_PASSWORD", SECRET);
    let program = case.world.folder.at(&format!("{HOST}/fake-client.js"));
    let text = std::fs::read_to_string(format!("{FIXTURES}/fake-client.js")).expect("the fixture");
    write(&program, &text, 0o755);
    case.put(
        "command",
        json!([
            { "name": "cmd", "program": program,
                "args": ["--host", HOST, "--port", PORT.to_string(), "--user", USER, "--db", DB],
                "env": { "PGPASSWORD": { "fromEnv": "NC_PASSWORD" } },
                "allow": ["summary *", "regex(usage .*.*.*.*.*.*.*.*.*.*.*.*y)", "drop *"],
                "block": ["drop ...", "regex((a+)+)", "fake-client.js ..."] },
            { "name": "none", "program": program, "args": [format!("--host={HOST}")], "allow": [] },
        ]),
    );
    let expect = Expect {
        shows: vec!["allowlist is empty, every command will be refused"],
        opening: vec!["cmd"],
        ..Expect::default()
    };
    check("command", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn elasticsearch() {
    let mut case = Case::new();
    case.set("NC_USER", USER);
    case.set("NC_PASSWORD", SECRET);
    let route = case.route();
    case.put(
        "elasticsearch",
        json!([with(
            json!({ "name": "es", "url": format!("http://{HOST}:{PORT}/{DB}"), "userEnv": "NC_USER",
            "passwordEnv": "NC_PASSWORD", "tunnel": route }),
            http_rules
        )]),
    );
    let expect = Expect {
        opening: vec!["es"],
        ..Expect::default()
    };
    check("elasticsearch", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rabbitmq() {
    let mut case = Case::new();
    case.set("NC_USER", USER);
    case.set("NC_PASSWORD", SECRET);
    let route = case.route();
    case.put(
        "rabbitmq",
        json!([{ "name": "mq", "url": format!("http://{HOST}:{PORT}/{DB}"), "userEnv": "NC_USER",
            "passwordEnv": "NC_PASSWORD",
            "allow": ["regex(GET /api/(a+)+)", "GET /api/x", "GET /api/y"],
            "block": ["GET /api/y", "regex(.*\\+key:a.*)", SLOW_HTTP, "regex(get /x)", "GET /api/a;b",
                "regex(GET /api/vhosts/%2f)"],
            "tunnel": route }]),
    );
    let expect = Expect {
        opening: vec!["mq"],
        ..Expect::default()
    };
    check("rabbitmq", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn redis() {
    let mut case = Case::new();
    case.set("NC_USER", USER);
    case.set("NC_PASSWORD", SECRET);
    case.streams_to(case.services.redis);
    let route = case.route();
    case.put(
        "redis",
        json!([{ "name": "cache", "host": HOST, "port": PORT, "db": 3, "userEnv": "NC_USER",
            "passwordEnv": "NC_PASSWORD", "allow": ["GET *", "regex(GET (a+)+)", "KEYS *", "SET * *"],
            "block": ["SET ...", "regex((a+)+)", "regex(set .*)"], "tunnel": route }]),
    );
    let expect = Expect {
        opening: vec!["cache"],
        ..Expect::default()
    };
    check("redis", case, expect).await;
}

// Through a route, with a certificate for the marker host that is signed by an extra CA of the inventory, in a file
// whose folder holds the markers. The extra CAs can be set once in a process: this is the one case.
#[tokio::test(flavor = "multi_thread")]
async fn redis_over_tls_with_an_extra_ca() {
    let mut case = Case::new();
    case.set("NC_PASSWORD", SECRET);
    case.streams_to(case.services.redis_tls);
    let route = case.route();
    case.put("extraCaFiles", json!([case.at("extra-ca.pem")]));
    case.put(
        "redis",
        json!([{ "name": "cache", "host": HOST, "port": PORT, "tls": true, "passwordEnv": "NC_PASSWORD",
            "allow": ["GET *"], "tunnel": route }]),
    );
    let expect = Expect {
        shows: vec!["[trust] extra CA: Proxy Root CA, until "],
        opening: vec!["cache"],
        ..Expect::default()
    };
    check("redis", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn redis_from_one_string() {
    let mut case = Case::new();
    case.set(
        "NC_URI",
        format!("redis://{USER}:{SECRET}@{HOST}:{PORT}/3?connect_timeout=5"),
    );
    case.streams_to(case.services.redis);
    let route = case.route();
    case.put(
        "redis",
        json!([{ "name": "caches", "uriEnv": "NC_URI", "allow": ["GET *"], "tunnel": route }]),
    );
    let expect = Expect {
        shows: vec!["NC_URI: not used: connect_timeout"],
        opening: vec!["caches"],
        ..Expect::default()
    };
    check("redis", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn postgres() {
    let mut case = Case::new();
    case.set("NC_PASSWORD", SECRET);
    case.set("KSPROXY_PSQL", format!("{FIXTURES}/fake-psql.js"));
    let route = case.route();
    let base = |name: &str| json!({ "name": name, "host": HOST, "port": PORT, "database": DB, "user": USER, "passwordEnv": "NC_PASSWORD" });
    let mut pg = with(base("pg"), sql_rules);
    pg["tunnel"] = route.clone();
    let mut verified = base("pgv");
    verified["tls"] = json!("verify");
    verified["caFile"] = json!(case.at("ca.pem"));
    verified["allow"] = json!(["select ..."]);
    let mut writes = base("pgw");
    writes["tls"] = json!("require");
    writes["readOnly"] = json!(false);
    writes["allow"] = json!(["select ...", "delete from x"]);
    case.put("postgres", json!([pg, verified, writes]));
    let expect = Expect {
        opening: vec!["pg", "pgv", "pgw"],
        ..Expect::default()
    };
    check("postgres", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cassandra() {
    let mut case = Case::new();
    case.set("NC_PASSWORD", SECRET);
    case.set("KSPROXY_CQLSH", format!("{FIXTURES}/fake-cqlsh.js"));
    let route = case.route();
    let base = |name: &str| json!({ "name": name, "host": HOST, "port": PORT, "keyspace": DB, "user": USER, "passwordEnv": "NC_PASSWORD", "allow": ["select ..."] });
    let mut reads = base("cass");
    reads["tunnel"] = route;
    let mut writes = base("cassw");
    writes["readOnly"] = json!(false);
    writes["allow"] = json!(["select ...", "delete from x"]);
    case.put("cassandra", json!([reads, writes]));
    let expect = Expect {
        opening: vec!["cass", "cassw"],
        ..Expect::default()
    };
    check("cassandra", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn mysql() {
    let mut case = Case::new();
    case.set("NC_PASSWORD", SECRET);
    case.set("KSPROXY_MYSQL", format!("{FIXTURES}/fake-mysql.js"));
    let route = case.route();
    let base = |name: &str| json!({ "name": name, "host": HOST, "port": PORT, "database": DB, "user": USER, "passwordEnv": "NC_PASSWORD" });
    let mut my = with(base("my"), sql_rules);
    my["tunnel"] = route;
    let mut writes = base("myw");
    writes["tls"] = json!("require");
    writes["readOnly"] = json!(false);
    writes["allow"] = json!(["select ...", "delete from x"]);
    case.put("mysql", json!([my, writes]));
    let expect = Expect {
        opening: vec!["my", "myw"],
        ..Expect::default()
    };
    check("mysql", case, expect).await;
}

// The whole connection from a variable, with and without a route, and only the user from one. The password of one string
// is short, and an option of it is not used.
#[tokio::test(flavor = "multi_thread")]
async fn mssql() {
    let mut case = Case::new();
    case.set("NC_PASSWORD", SECRET);
    case.set("KSPROXY_SQLCMD", format!("{FIXTURES}/fake-sqlcmd.js"));
    let ms = with(
        json!({ "name": "ms", "host": HOST, "port": PORT, "database": DB, "user": USER, "passwordEnv": "NC_PASSWORD", "tunnel": case.route() }),
        sql_rules,
    );
    let writes = json!({ "name": "msw", "host": HOST, "port": PORT, "database": DB, "user": USER, "passwordEnv": "NC_PASSWORD",
        "tls": "require", "readOnly": false, "allow": ["select ...", "delete from x"] });
    case.put("mssql", json!([ms, writes]));
    let expect = Expect {
        opening: vec!["ms", "msw"],
        ..Expect::default()
    };
    check("mssql", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn postgres_from_one_string() {
    let mut case = Case::new();
    for (name, value) in [
        (
            "NC_URI",
            format!("postgres://{USER}:pw@{HOST}:{PORT}/{DB}?application_name={USER}&channel_binding=require"),
        ),
        (
            "NC_URI2",
            format!("jdbc:postgresql://{HOST}:{PORT}/{DB}?user={USER}&password={SECRET}"),
        ),
        ("NC_USER", USER.to_owned()),
        ("NC_PASSWORD", SECRET.to_owned()),
        ("KSPROXY_PSQL", format!("{FIXTURES}/fake-psql.js")),
    ] {
        case.set(name, value);
    }
    let route = case.route();
    case.put(
        "postgres",
        json!([
            with(json!({ "name": "pgs", "uriEnv": "NC_URI", "tunnel": route }), sql_rules),
            { "name": "pgj", "uriEnv": "NC_URI2", "allow": ["select ..."] },
            { "name": "pgb", "uriEnv": "NC_URI2", "userEnv": "NC_USER", "passwordEnv": "NC_PASSWORD", "tls": "verify",
                "caFile": case.at("ca.pem"), "allow": ["select ..."] },
            { "name": "pgu", "host": HOST, "port": PORT, "database": DB, "userEnv": "NC_USER",
                "passwordEnv": "NC_PASSWORD", "allow": ["select ..."] },
        ]),
    );
    let expect = Expect {
        shows: vec!["NC_URI: not used: application_name"],
        opening: vec!["pgs", "pgu"],
        ..Expect::default()
    };
    check("postgres", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn mysql_from_one_string() {
    let mut case = Case::new();
    for (name, value) in [
        (
            "NC_URI",
            format!("mysql://{USER}:{SECRET}@{HOST}:{PORT}/{DB}?charset=utf8mb4"),
        ),
        ("NC_USER", USER.to_owned()),
        ("NC_PASSWORD", SECRET.to_owned()),
        ("KSPROXY_MYSQL", format!("{FIXTURES}/fake-mysql.js")),
    ] {
        case.set(name, value);
    }
    let route = case.route();
    case.put(
        "mysql",
        json!([
            with(json!({ "name": "mys", "uriEnv": "NC_URI", "tunnel": route }), sql_rules),
            { "name": "myu", "host": HOST, "port": PORT, "database": DB, "userEnv": "NC_USER",
                "passwordEnv": "NC_PASSWORD", "allow": ["select ..."] },
        ]),
    );
    let expect = Expect {
        shows: vec!["NC_URI: not used: charset"],
        opening: vec!["mys", "myu"],
        ..Expect::default()
    };
    check("mysql", case, expect).await;
}

// The MariaDB client, found as mariadb on PATH, with verify and a CA file whose folder holds the markers.
#[tokio::test(flavor = "multi_thread")]
async fn mysql_with_the_mariadb_client() {
    let mut case = Case::new();
    case.set("NC_PASSWORD", SECRET);
    let bin = case.world.folder.at("bin");
    std::fs::create_dir_all(&bin).expect("made");
    std::os::unix::fs::symlink(format!("{FIXTURES}/fake-mysql.js"), format!("{bin}/mariadb")).expect("a link");
    let path = format!("{bin}:{}", case.world.env["PATH"]);
    case.set("PATH", path);
    case.put(
        "mysql",
        json!([{ "name": "maria", "client": "mariadb", "host": HOST, "port": PORT, "database": DB, "user": USER,
            "passwordEnv": "NC_PASSWORD", "tls": "verify", "caFile": case.at("ca.pem"), "allow": ["select ..."] }]),
    );
    let expect = Expect {
        opening: vec!["maria"],
        ..Expect::default()
    };
    check("mysql", case, expect).await;
}

// The route and the address from port forwards: one that a target uses and that is a port of the owner too, and a port
// of the owner alone. The rows of a port show the local address, and nothing of its entry.
#[tokio::test(flavor = "multi_thread")]
async fn a_target_and_the_ports_of_the_owner_through_port_forwards() {
    let mut case = Case::new();
    case.set("NC_PASSWORD", SECRET);
    case.set("KSPROXY_PSQL", format!("{FIXTURES}/fake-psql.js"));
    let port = |name: &str| {
        let mut port = case.route();
        port["name"] = json!(name);
        port["to"] = json!(format!("{HOST}:{PORT}"));
        port["localPort"] = json!(pick::free_port());
        port
    };
    let mut way = port("pg-way");
    way["description"] = json!("made-up port");
    let ports = json!([way, port("web-ui")]);
    case.put("portforwards", json!({ "ssh": ports }));
    case.put(
        "postgres",
        json!([{ "name": "pgf", "portforward": "pg-way", "database": DB, "user": USER, "passwordEnv": "NC_PASSWORD",
            "allow": ["select ..."] }]),
    );
    let expect = Expect {
        opening: vec!["pgf"],
        ports: vec!["pg-way", "web-ui"],
        ..Expect::default()
    };
    check("postgres", case, expect).await;
}

// A file on this machine in a folder named by the markers, and a file on the last server of a route.
#[tokio::test(flavor = "multi_thread")]
async fn sqlite() {
    let mut case = Case::new();
    let file = case.at(&format!("{DB}.db"));
    write(&file, "made-up database bytes\n", 0o644);
    let version = "3.45.1 2024-01-30 16:01:20 0123456789abcdef (64-bit)\n";
    let here = kinds::Client::new(&case.world.folder, "sqlite3", version, "1\n");
    let server = kinds::Client::new(&case.world.folder, "server-sqlite3", version, "1\n");
    case.set("KSPROXY_SQLITE3", here.program);
    case.set("KSPROXY_FAKE_SSH_RUN_PROGRAM", server.program);
    let route = case.route();
    case.put(
        "sqlite",
        json!([
            with(json!({ "name": "here", "file": file }), sql_rules),
            { "name": "herew", "file": file, "readOnly": false, "allow": ["select ...", "delete from x"] },
            with(json!({ "name": "there", "file": format!("/srv/{HOST}/{PORT}/{USER}/{DB}.db"), "tunnel": route }),
                sql_rules),
        ]),
    );
    let expect = Expect {
        opening: vec!["here", "herew", "there"],
        ..Expect::default()
    };
    check("sqlite", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn oracle() {
    let mut case = Case::new();
    case.set("NC_PASSWORD", SECRET);
    case.set("NC_USER", USER);
    case.set("KSPROXY_SQLPLUS", format!("{FIXTURES}/fake-sqlplus.js"));
    let route = case.route();
    let base =
        |name: &str| json!({ "name": name, "host": HOST, "port": PORT, "service": DB, "passwordEnv": "NC_PASSWORD" });
    let mut ora = with(base("ora"), sql_rules);
    ora["user"] = json!(USER);
    ora["tunnel"] = route;
    let mut from_variable = base("orau");
    from_variable["userEnv"] = json!("NC_USER");
    from_variable["readOnly"] = json!(false);
    from_variable["allow"] = json!(["select ...", "delete from x"]);
    case.put("oracle", json!([ora, from_variable]));
    let expect = Expect {
        opening: vec!["ora", "orau"],
        ..Expect::default()
    };
    check("oracle", case, expect).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn mongodb() {
    let mut case = Case::new();
    case.set("NC_URI", format!("mongodb://{USER}:{SECRET}@{HOST}:{PORT}/{DB}"));
    let mode = case.world.folder.at("mongosh.mode");
    write(&mode, "tunnel", 0o644);
    let program = case.world.folder.at("bin/mongosh");
    let log = case.world.folder.at("mongosh.log");
    let text = format!(
        "#!/bin/sh\nexport FAKE_MONGOSH_LOG='{log}'\nexport FAKE_MONGOSH_MODE_FILE='{mode}'\n\
         exec node '{FIXTURES}/fake-mongosh.js' \"$@\"\n"
    );
    write(&program, &text, 0o755);
    case.set("KSPROXY_MONGOSH", program);
    case.streams_to(case.services.line);
    let route = case.route();
    case.put(
        "mongodb",
        json!([{ "name": "mongo", "uriEnv": "NC_URI", "database": DB,
            "allow": ["find ...", "insert orders", "aggregate orders +key:$out",
                "regex(count .*.*.*.*.*.*.*.*.*.*.*.*x)", "count *"],
            "block": ["count *", "regex((a+)+)", "regex(find \\+key:x)"], "tunnel": route }]),
    );
    let expect = Expect {
        opening: vec!["mongo"],
        ..Expect::default()
    };
    check("mongodb", case, expect).await;
}

// Only kafka-topics is in the folder of the clients: the others are named in a note. A second target writes, with a
// client configuration file whose folder holds the markers.
#[tokio::test(flavor = "multi_thread")]
async fn kafka() {
    let mut case = Case::new();
    let bin = case.world.folder.at(&format!("{HOST}-{PORT}/kafka"));
    let text = format!("#!/bin/sh\nexec node '{FIXTURES}/fake-kafka.js' kafka-topics \"$@\"\n");
    write(&format!("{bin}/kafka-topics"), &text, 0o755);
    case.put(
        "kafka",
        json!([
            { "name": "kfk", "bootstrap": format!("{HOST}:{PORT}"), "binDir": bin,
                "allow": ["topics --describe --topic *", "topics --create --topic *",
                    "regex(topics .*.*.*.*.*.*.*.*.*.*.*.*y)", "groups --list"],
                "block": ["groups ...", "regex((a+)+)", "regex( topics)"] },
            { "name": "kfw", "bootstrap": format!("{HOST}:{PORT},{USER}.{HOST}:{PORT}"), "binDir": bin,
                "clientConfig": case.at("client.properties"), "writes": true,
                "allow": ["topics --create --topic *"] },
        ]),
    );
    let expect = Expect {
        shows: vec!["kafka-consumer-groups was not found: calls that need it are refused"],
        opening: vec!["kfk", "kfw"],
        ..Expect::default()
    };
    check("kafka", case, expect).await;
}

fn tool(name: &str, schema: Value) -> Value {
    json!({ "name": name, "description": format!("made-up tool {name}"), "inputSchema": schema })
}

fn plain_schema() -> Value {
    json!({ "type": "object", "properties": { "body": { "type": "string" } } })
}

// node through a link and a copy of the MCP stand-in, each with a short name that holds no marker: the OPENING entry of
// a local MCP server is its command line, cut in the log, and its arguments are in it then.
fn short_command(case: &Case) -> [String; 2] {
    let node = case.world.folder.at("n");
    let server = case.world.folder.at("s.mjs");
    let path = std::env::var("PATH").expect("a PATH");
    let real = path
        .split(':')
        .map(|dir| format!("{dir}/node"))
        .find(|file| std::path::Path::new(file).exists())
        .expect("node");
    std::os::unix::fs::symlink(real, &node).expect("a link");
    std::fs::copy(format!("{FIXTURES}/mcp-server.js"), &server).expect("copied");
    [node, server]
}

// A local MCP server whose command line, variables and fixed arguments hold the markers, and the notes of its tools and
// of its block rules.
#[tokio::test(flavor = "multi_thread")]
async fn mcp_server_here() {
    let mut case = Case::new();
    let options = case.at("mcp.json");
    let mut tools: Vec<Value> = ["get_issue", "add_comment", "drop_all", "twice", "twice"]
        .iter()
        .map(|name| tool(name, plain_schema()))
        .collect();
    tools.push(tool("bad", json!({ "type": "string" })));
    write(
        &options,
        &js::stringify(&json!({ "era": "legacy", "tools": tools })),
        0o644,
    );
    let [node, server] = short_command(&case);
    case.put(
        "mcp",
        json!([{ "name": "tools",
            "command": [node, server, format!("@{options}"), format!("--db-url=postgres://{USER}:pw@{HOST}:{PORT}/{DB}"),
                "--api-token=made-up", "Authorization: Bearer made-up", "API_TOKEN=made-up", format!("--host={HOST}"),
                format!("--port={PORT}")],
            "env": { "DB_HOST": HOST, "DB_PORT": PORT.to_string(), "DB_USER": USER, "DB_NAME": DB,
                "DB_PASSWORD": "made-up-plain-text" },
            "arguments": { "body": DB },
            "allow": ["get_issue", { "tool": "add_comment", "arguments": { "body": "regex((a+)+)", "nothere": "x" } },
                "missing_tool", "drop_all", "twice", "bad"],
            "block": ["drop_all", { "tool": "x", "arguments": { "k": "regex((a+)+)" } },
                { "tool": "get_issue", "arguments": { "gone": "x" } }] }]),
    );
    let expect = Expect {
        shows: vec![
            "allow[2]: the MCP server does not list the tool missing_tool",
            "allow[1]: the tool add_comment declares no argument nothere",
            "tool twice is not exported: the MCP server lists it more than once",
            "tool bad is not exported: its input schema does not have type \"object\" at the top",
            "block[1]: the MCP server does not list the tool x",
            "block[2]: the tool get_issue declares no argument gone",
        ],
        opening: vec!["tools"],
        ..Expect::default()
    };
    check("mcp", case, expect).await;
}

// More tools than start reads, more allowed tools than a target exports, and tools whose schemas take more than the
// 1 MiB of a session.
#[tokio::test(flavor = "multi_thread")]
async fn mcp_server_with_very_many_tools() {
    let mut case = Case::new();
    let big =
        json!({ "type": "object", "properties": { "body": { "type": "string", "description": "x".repeat(6000) } } });
    let tools: Vec<Value> = (0..2001)
        .map(|i| tool(&format!("t{i}"), if i < 210 { big.clone() } else { plain_schema() }))
        .collect();
    let options = case.at("many.json");
    write(
        &options,
        &js::stringify(&json!({ "era": "legacy", "tools": tools })),
        0o644,
    );
    let [node, server] = short_command(&case);
    let allow: Vec<String> = (0..205).map(|i| format!("t{i}")).collect();
    case.put(
        "mcp",
        json!([{ "name": "many", "command": [node, server, format!("@{options}"), format!("--host={HOST}")],
            "allow": allow }]),
    );
    let expect = Expect {
        shows: vec![
            "the MCP server lists more than 2000 tools; only the first 2000 were read",
            "5 more tools that the rules name are not exported: a target exports at most 200",
            "more tools are not exported: the tools of a session take at most 1 MiB",
        ],
        opening: vec!["many"],
        ..Expect::default()
    };
    check("mcp", case, expect).await;
}

/// The network of the mcp kind: each address of the marker host is sent to the stand-in that its host and path name, on
/// 127.0.0.1, as no test reaches the network.
struct Routed {
    plain: String,
    oauth: String,
    auth: String,
    /// Who serves the resource metadata.
    about: String,
    there: http::Loopback,
}

fn routed(address: &str, plain: &str, oauth: &str, auth: &str) -> String {
    if let Some(rest) = address.strip_prefix(&format!("http://auth.{HOST}:{PORT}")) {
        return format!("{auth}{rest}");
    }
    match address.strip_prefix(&format!("http://{HOST}:{PORT}")) {
        // A url with a query has it for its warning only: the stand-in answers on /mcp.
        Some(rest) => match rest.strip_prefix("/plain") {
            Some(rest) => format!("{plain}{rest}"),
            None => format!("{oauth}{rest}"),
        },
        None => address.to_owned(),
    }
}

impl Fetch for Routed {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        Box::pin(async move {
            let url = match request.url.strip_suffix(mcp::METADATA_PATH) {
                Some(_) => format!("{}{}", self.about, mcp::METADATA_PATH),
                None => routed(request.url, &self.plain, &self.oauth, &self.auth),
            };
            let request = FetchRequest { url: &url, ..request };
            self.there.fetch(request).await
        })
    }
}

fn mcp_kinds(network: Routed) -> Arc<Kinds> {
    let mut kinds = ksp_kinds::all();
    kinds.0.retain(|kind| kind.names().key != "mcp");
    kinds.0.push(Arc::new(McpKind::new(Arc::new(network))));
    Arc::new(kinds)
}

fn listed() -> Value {
    let tools: Vec<Value> = ["get_issue", "add_comment", "drop_all"]
        .iter()
        .map(|name| tool(name, plain_schema()))
        .collect();
    json!(tools)
}

// Remote MCP servers in plain http: basic auth with a query that looks like a secret, a token, and no login.
#[tokio::test(flavor = "multi_thread")]
async fn mcp_servers_in_plain_http() {
    let plain = mcp::McpHttp::new(json!({ "tools": listed() })).await;
    let mut case = Case::new();
    case.set("NC_USER", USER);
    case.set("NC_PASSWORD", SECRET);
    case.set("NC_TOKEN", format!("{USER}-token-0042"));
    case.put(
        "mcp",
        json!([
            { "name": "remote", "url": format!("http://{HOST}:{PORT}/plain/mcp?api_key=1&{DB}=2"), "login": "basic",
                "userEnv": "NC_USER", "tokenEnv": "NC_PASSWORD", "allow": ["get_issue"] },
            { "name": "tokened", "url": format!("http://{HOST}:{PORT}/plain/mcp"), "login": "token",
                "tokenEnv": "NC_TOKEN", "allow": ["get_issue"] },
            { "name": "open", "url": format!("http://{HOST}:{PORT}/plain/mcp?{USER}=1"), "allow": ["get_issue"] },
        ]),
    );
    let expect = Expect {
        opening: vec!["remote", "tokened", "open"],
        kinds: Some(mcp_kinds(Routed {
            plain: plain.base.clone(),
            oauth: String::new(),
            auth: String::new(),
            about: String::new(),
            there: http::Loopback::default(),
        })),
        ..Expect::default()
    };
    check("mcp", case, expect).await;
}

fn get(address: &str) -> Option<String> {
    let rest = address.strip_prefix("http://")?;
    let (host, path) = rest.split_once('/')?;
    let mut connection = std::net::TcpStream::connect(host).expect("the server");
    write!(
        connection,
        "GET /{path} HTTP/1.1\r\nHost: {host}\r\nconnection: close\r\n\r\n"
    )
    .expect("asked");
    let mut answer = Vec::new();
    connection.read_to_end(&mut answer).ok();
    String::from_utf8_lossy(&answer).lines().find_map(|line| {
        let (name, value) = line.split_once(": ")?;
        name.eq_ignore_ascii_case("location").then(|| value.to_owned())
    })
}

// A remote MCP server with a browser login whose addresses are all on the marker host, in plain http: the address to
// open in the browser is the only place where the host may show. The place of the login in the store is taken by a
// folder before the login ends, so it is not remembered.
#[tokio::test(flavor = "multi_thread")]
async fn mcp_server_with_a_browser_login() {
    let base = format!("http://auth.{HOST}:{PORT}");
    let auth = auth::AuthServer::new(json!({ "iss": false, "metadata": {
        "issuer": base, "authorization_endpoint": format!("{base}/authorize"),
        "token_endpoint": format!("{base}/token"), "registration_endpoint": format!("{base}/register"),
        "revocation_endpoint": format!("{base}/revoke") } }))
    .await;
    // The document that says who logs in for the server: the stand-in would name its own address in it.
    let resource = format!("http://{HOST}:{PORT}/mcp");
    let document = js::stringify(&json!({ "resource": resource, "authorization_servers": [base] }));
    let about = http::Server::new(move |_, steps| {
        for step in http::reply(200, &[("content-type", "application/json")], &document) {
            steps.send(step).ok();
        }
    })
    .await;
    let pointer = format!("http://{HOST}:{PORT}{}", mcp::METADATA_PATH);
    let server = mcp::McpHttp::new(json!({ "tools": listed(),
        "oauth": { "authServer": base, "challenge": { "resourceMetadata": pointer } } }))
    .await;
    let given = auth.giver();
    server.tokens.lock().expect("a lock").accept =
        Some(Box::new(move |token: &str| given().iter().any(|one| one == token)));
    let mut case = Case::new();
    case.put(
        "mcp",
        json!([{ "name": "cloud", "url": format!("http://{HOST}:{PORT}/mcp"), "login": "oauth",
            "scopes": [format!("{DB}.read")], "callbackPort": pick::free_port(), "allow": ["get_issue"] }]),
    );
    let opened: Arc<Mutex<Vec<String>>> = Arc::default();
    let player: Hook = {
        let (opened, env, auth) = (opened.clone(), case.world.env.clone(), auth.base.clone());
        let handle = tokio::runtime::Handle::current();
        Arc::new(move |address: &str| {
            opened.lock().expect("a lock").push(address.to_owned());
            let (address, env, auth, handle) = (address.to_owned(), env.clone(), auth.clone(), handle.clone());
            std::thread::spawn(move || {
                let store = VaultAccess::new(env, Arc::new(Quiet::default())).expect("a store");
                let place = handle
                    .block_on(store.item_path("login", "default/cloud"))
                    .expect("a place");
                std::fs::create_dir_all(place).expect("taken");
                if let Some(back) = get(&routed(&address, "", "", &auth)) {
                    get(&back);
                }
            });
        })
    };
    let expect = Expect {
        shows: vec![
            LOGIN_LINE,
            "the login was not remembered: the file is not a regular file",
        ],
        opening: vec!["cloud"],
        kinds: Some(mcp_kinds(Routed {
            plain: String::new(),
            oauth: server.base.clone(),
            auth: auth.base.clone(),
            about: about.base.clone(),
            there: http::Loopback::default(),
        })),
        open_browser: Some(player),
        opened: Some(opened),
        ..Expect::default()
    };
    check("mcp", case, expect).await;
}
