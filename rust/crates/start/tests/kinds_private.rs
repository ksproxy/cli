//! The sessions of test/identity-file-start.test.js, test/private-files-start.test.js and test/credentials-start.test.js:
//! the key, kubeconfig, client file and values of an entry, given to the programs and never to a line or the agent.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/kubectl.rs"]
mod kubectl;
#[path = "support/ports.rs"]
mod pick;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kinds::{all, call, inventory, ready, rows, stop};
use ksp_base::{js, paths};
use ksp_wire::broker;
use ksp_wire::control::{Asked, Message};
use serde_json::{Value, json};
use session::{Running, World, run};

#[test]
fn fake_kubectl() {
    kubectl::proxy();
}

const KEY: &str = "made-up-key-line-one\nmade-up-key-line-two";
const PASSWORD: &str = "made-up-client-password";

fn has(lines: &[String], wanted: &str) {
    assert!(lines.iter().any(|line| line == wanted), "{wanted}: {lines:?}");
}

fn begins(lines: &[String], wanted: &str) {
    assert!(lines.iter().any(|line| line.starts_with(wanted)), "{wanted}: {lines:?}");
}

// What the agent can read: the files of the session folder but the private ones, and the list of the targets.
async fn agent_texts(world: &World) -> Vec<String> {
    let mut texts = Vec::new();
    for entry in std::fs::read_dir(world.state("session")).expect("the folder").flatten() {
        if entry.path().is_file() {
            texts.push(std::fs::read_to_string(entry.path()).unwrap_or_default());
        }
    }
    assert!(texts.iter().any(|text| text.contains("\"targets\"")));
    texts.push(call(&world.env, "list_targets", json!({})).await.1);
    texts
}

fn not_in(texts: &[String], parts: &[&str]) {
    for text in texts {
        for part in parts {
            assert!(!text.contains(part), "{part} in {}", &text[..text.len().min(600)]);
        }
    }
}

fn shown(world: &World, running: &Running) -> Vec<String> {
    let log = std::fs::read_to_string(world.state("logs/audit.log")).unwrap_or_default();
    vec![running.out.text(), running.err.text(), log]
}

async fn reconnect(world: &World, name: &str) -> String {
    let socket = paths::control_socket_path(&world.env).expect("a socket");
    crate::session::control_up(&socket).await;
    let said = Mutex::new(Vec::new());
    let end = ksp_wire::control::ask_control(&socket, name, |message| {
        if let Message::Line(text) | Message::Error(text) = message {
            said.lock().expect("a lock").push(text);
        }
        true
    })
    .await;
    assert_eq!(end, Asked::End(true), "{said:?}");
    said.into_inner().expect("a lock").join("\n")
}

async fn brokered(world: &World, kind: &str, name: &str, input: Value) -> (bool, String) {
    let socket = paths::call_socket_path(&world.env).expect("a socket");
    let request = json!({ "kind": kind, "name": name, "input": input, "timeoutSeconds": 20 });
    let answer = broker::ask_call(&socket, &request, Duration::from_secs(60), Default::default()).await;
    (answer.answer.is_error, answer.answer.text)
}

// ---------- identityFile and options of an entry ----------

const OPTION: &str = "Port=2299";
const WARN: &str = "WarnWeakCrypto=no-pq-kex";
const LEAKS: [&str; 6] = [
    "shop_key",
    "gone_key",
    OPTION,
    "IdentitiesOnly=yes",
    "identityFile",
    WARN,
];

struct Keys {
    world: World,
    key: String,
    gone: String,
}

fn keys() -> Keys {
    let world = World::new(&json!({}));
    let (key, gone) = (world.folder.at("shop_key"), world.folder.at("gone_key"));
    std::fs::write(&key, "not a key\n").expect("written");
    Keys { world, key, gone }
}

// The words of each ssh that opened a shared connection, each word followed by `|`.
fn masters(world: &World) -> Vec<String> {
    let log = world.folder.read("ssh.log");
    log.lines()
        .filter(|line| line.starts_with("-M|"))
        .map(str::to_owned)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_opens_with_its_key_and_settings_and_a_missing_key_skips_its_target() {
    let k = keys();
    inventory(
        &k.world,
        &json!({ "targets": { "ssh": [
            { "name": "web1", "host": "deploy@192.0.2.10", "identityFile": k.key, "options": [OPTION, WARN], "allow": ["uptime"] },
            { "name": "web2", "host": "web2.example.com", "identityFile": k.gone, "allow": ["uptime"] },
            { "name": "web3", "host": "web3.example.com", "allow": ["uptime"] },
        ] } }),
    );
    let running = run(&k.world.env, all(), |_| {});
    ready(&running).await;
    has(
        &rows(&running.err.text()),
        &format!("ssh SKIPPED web2 identity file not found: {}", k.gone),
    );
    let session = k.world.session().expect("a session");
    let names: Vec<&str> = session["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(names, ["web1", "web3"]);
    let opened = masters(&k.world);
    assert_eq!(opened.len(), 2);
    let words = format!("|-o|{OPTION}|-o|{WARN}|-i|{}|-o|IdentitiesOnly=yes|", k.key);
    assert!(
        opened[0].contains(&words) && opened[0].ends_with("|--|deploy@192.0.2.10|"),
        "{}",
        opened[0]
    );
    for part in ["|-i|", OPTION, WARN] {
        assert!(!opened[1].contains(part), "{}", opened[1]);
    }
    not_in(&agent_texts(&k.world).await, &LEAKS);
    stop(running).await;
}

fn with_kubectl(world: &mut World) {
    let script = world.folder.script("kubectl", kubectl::SCRIPT);
    let own = std::env::current_exe().expect("this program");
    for (name, value) in [
        ("KSPROXY_KUBECTL", script.as_str()),
        ("KSP_EXE", own.to_str().expect("UTF-8")),
    ] {
        world.env.insert(name.to_owned(), value.to_owned());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_of_a_cluster_opens_with_its_key_and_settings_and_a_missing_key_skips_the_cluster() {
    let mut k = keys();
    with_kubectl(&mut k.world);
    let kubeconfig = k.world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("a kubeconfig");
    let cluster = |name: &str, tunnel: Value| {
        json!({ "name": name, "kubeconfig": kubeconfig, "proxyPort": pick::free_port(), "description": "lab cluster",
            "allow": ["get ..."], "tunnel": tunnel })
    };
    inventory(
        &k.world,
        &json!({ "targets": { "kubernetes": [
            cluster("lab", json!({ "host": "tunhost", "localPort": pick::free_port(), "remote": "127.0.0.1:6443",
                "identityFile": k.key, "options": [OPTION, WARN] })),
            cluster("gone", json!({ "host": "tunhost", "localPort": pick::free_port(), "remote": "127.0.0.1:6443",
                "identityFile": k.gone })),
        ] } }),
    );
    let running = run(&k.world.env, all(), |_| {});
    ready(&running).await;
    has(
        &rows(&running.err.text()),
        &format!(
            "kube SKIPPED gone lab cluster ssh tunnel: identity file not found: {}",
            k.gone
        ),
    );
    let session = k.world.session().expect("a session");
    let targets = session["targets"].as_array().expect("targets");
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0]["name"], "lab");
    let fields: Vec<&str> = targets[0]["tunnel"]
        .as_object()
        .expect("a tunnel")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(fields, ["host", "socket", "pid"]);
    let opened = masters(&k.world);
    let words = format!("|-o|{OPTION}|-o|{WARN}|-i|{}|-o|IdentitiesOnly=yes|", k.key);
    assert!(
        opened[0].contains(&words) && opened[0].ends_with("|tunhost|"),
        "{}",
        opened[0]
    );
    not_in(&agent_texts(&k.world).await, &LEAKS);
    stop(running).await;
}

// ---------- private files ----------

// The stand-in ssh, which first records the mode, path and text of each key file it is given.
fn recording_ssh(world: &mut World) -> String {
    let real = world.env["KSPROXY_SSH"].clone();
    let log = world.folder.at("keys");
    std::fs::create_dir_all(&log).expect("made");
    let script = world.folder.script(
        "recording-ssh",
        &format!(
            r#"#!/bin/sh
before=
for word in "$@"; do
  if [ "$before" = -i ] && [ -f "$word" ]; then
    n=1; while ! mkdir '{log}'/$n 2>/dev/null; do n=$((n+1)); done
    ls -l "$word" | cut -c1-10 > '{log}'/$n/mode
    printf %s "$word" > '{log}'/$n/file
    cat "$word" > '{log}'/$n/content
  fi
  before=$word
done
exec '{real}' "$@"
"#
        ),
    );
    world.env.insert("KSPROXY_SSH".into(), script);
    log
}

/// The key files ssh was given: mode, path, text.
fn given(log: &str) -> Vec<(String, String, String)> {
    let read = |n: usize, name: &str| std::fs::read_to_string(format!("{log}/{n}/{name}"));
    (1..)
        .map_while(|n| {
            let mode = read(n, "mode").ok()?;
            Some((
                js::trim(&mode).to_owned(),
                read(n, "file").ok()?,
                read(n, "content").ok()?,
            ))
        })
        .collect()
}

fn private_names(world: &World) -> Vec<String> {
    let found = std::fs::read_dir(world.state("session/private"))
        .into_iter()
        .flatten()
        .flatten();
    let mut names: Vec<String> = found
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_from_a_variable_is_a_private_file_while_open_and_written_again_at_a_reconnect() {
    use std::os::unix::fs::PermissionsExt;
    let mut world = World::new(&json!({}));
    let log = recording_ssh(&mut world);
    inventory(
        &world,
        &json!({ "targets": { "ssh": [
            { "name": "web1", "host": "web1.example.com", "allow": ["uptime"],
              "credentials": { "identityFile": { "from": "env", "key": "SHOP_KEY" } } },
            { "name": "web2", "host": "web2.example.com", "allow": ["uptime"],
              "credentials": { "identityFile": { "from": "env", "key": "NOT_SET_HERE" } } },
        ] } }),
    );
    world.env.insert("SHOP_KEY".into(), KEY.into());
    // What a killed start left goes at the next one.
    let private = world.state("session/private");
    std::fs::create_dir_all(&private).expect("made");
    std::fs::write(format!("{private}/left.identityFile"), "old").expect("written");
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    begins(
        &rows(&running.err.text()),
        "ssh SKIPPED web2 credentials.identityFile: env NOT_SET_HERE is not set",
    );
    let first = given(&log);
    assert_eq!(
        first[0],
        (
            "-rw-------".to_owned(),
            format!("{private}/web1.identityFile"),
            format!("{KEY}\n")
        )
    );
    let mode = std::fs::metadata(&private).expect("there").permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    assert_eq!(private_names(&world), ["web1.identityFile"]);
    not_in(
        &agent_texts(&world).await,
        &["made-up-key", "web1.identityFile", "session/private"],
    );
    assert!(reconnect(&world, "web1").await.contains("web1 UP"));
    let again = given(&log);
    assert!(again.len() >= 2, "{again:?}");
    assert_eq!(again.last().expect("one").2, format!("{KEY}\n"));
    let said = shown(&world, &running);
    stop(running).await;
    assert!(!std::path::Path::new(&private).exists());
    not_in(&said, &["made-up-key"]);
}

fn kubeconfig(user: Value) -> String {
    let mut fields = json!({ "token": "made-up-kube-token" });
    for (key, value) in user.as_object().into_iter().flatten() {
        fields[key] = value.clone();
    }
    js::stringify(&json!({
        "current-context": "lab",
        "contexts": [{ "name": "lab", "context": { "cluster": "lab", "user": "lab" } }],
        "clusters": [{ "name": "lab", "cluster": { "server": "https://192.0.2.1:6443" } }],
        "users": [{ "name": "lab", "user": fields }],
    }))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kubeconfig_and_a_tunnel_key_from_a_source_are_checked_first_and_a_relative_path_is_refused() {
    let mut world = World::new(&json!({}));
    let ssh_log = recording_ssh(&mut world);
    with_kubectl(&mut world);
    let proxy_log = world.folder.at("proxies");
    let wrapped = world.env["KSPROXY_KUBECTL"].clone();
    // `config view` prints the file as it is; a proxy first records the mode, path and text of its kubeconfig.
    let script = world.folder.script(
        "recording-kubectl",
        &format!(
            r#"#!/bin/sh
file= before=
for word in "$@"; do
  [ "$before" = --kubeconfig ] && file=$word
  case "$word" in --kubeconfig=*) file=${{word#--kubeconfig=}} ;; esac
  before=$word
done
[ "$1 $2" != 'config view' ] || exec cat "$file"
mkdir -p '{proxy_log}'
n=1; while ! mkdir '{proxy_log}'/$n 2>/dev/null; do n=$((n+1)); done
ls -l "$file" | cut -c1-10 > '{proxy_log}'/$n/mode
printf %s "$file" > '{proxy_log}'/$n/file
cat "$file" > '{proxy_log}'/$n/content
exec '{wrapped}' "$@"
"#
        ),
    );
    world.env.insert("KSPROXY_KUBECTL".into(), script);
    let env = |key: &str| json!({ "from": "env", "key": key });
    inventory(
        &world,
        &json!({ "targets": { "kubernetes": [
            { "name": "lab", "proxyPort": pick::free_port(), "allow": ["get ..."], "credentials": { "kubeconfig": env("LAB_KUBECONFIG") },
              "tunnel": { "host": "tunhost", "localPort": pick::free_port(), "remote": "127.0.0.1:6443",
                "credentials": { "identityFile": { "from": "bash", "args": "printf made-up-tunnel-key" } } } },
            { "name": "bad", "proxyPort": pick::free_port(), "allow": ["get ..."], "credentials": { "kubeconfig": env("BAD_KUBECONFIG") } },
        ] } }),
    );
    world.env.insert("LAB_KUBECONFIG".into(), kubeconfig(json!({})));
    world
        .env
        .insert("BAD_KUBECONFIG".into(), kubeconfig(json!({ "client-key": "key.pem" })));
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let private = world.state("session/private");
    let proxy = given(&proxy_log);
    let text = format!("{}\n", kubeconfig(json!({})));
    assert_eq!(
        proxy[0],
        (
            "-rw-------".to_owned(),
            format!("{private}/lab.kubeconfig"),
            text.clone()
        )
    );
    assert_eq!(given(&ssh_log)[0].2, "made-up-tunnel-key\n");
    begins(
        &rows(&running.err.text()),
        "kube SKIPPED bad BAD_KUBECONFIG: users[0].user.client-key is a relative path",
    );
    let names = ["lab.kubeconfig", "lab.tunnel.identityFile"];
    assert_eq!(private_names(&world), names);
    not_in(
        &agent_texts(&world).await,
        &["made-up-kube-token", "made-up-tunnel-key", "session/private"],
    );
    assert!(reconnect(&world, "lab").await.contains("lab UP"));
    assert_eq!(given(&proxy_log).last().expect("one").2, text);
    assert_eq!(private_names(&world), names);
    let said = shown(&world, &running);
    stop(running).await;
    assert!(!std::path::Path::new(&private).exists());
    not_in(&said, &["made-up-kube-token"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kafka_client_file_from_a_variable_and_the_passwords_of_one_given_as_a_path_are_hidden() {
    let mut world = World::new(&json!({}));
    let bin = world.folder.at("bin");
    std::fs::create_dir_all(&bin).expect("made");
    // Prints its arguments, then the file of --command-config, as a client that names both in an error would.
    world.folder.script(
        "bin/kafka-topics",
        "#!/bin/sh\necho \"$@\"\ncat \"$4\"\necho \"$4\" >&2\necho 'Invalid value made-up-client-password for sasl.password'\n",
    );
    let client = format!("security.protocol=SASL_SSL\nsasl.password={PASSWORD}");
    let file = world.folder.at("client.properties");
    std::fs::write(&file, format!("{client}\n")).expect("written");
    let target = |name: &str, more: Value| {
        let mut target = json!({ "name": name, "bootstrap": "kafka1:9092", "binDir": bin, "allow": ["topics --list"] });
        for (key, value) in more.as_object().into_iter().flatten() {
            target[key] = value.clone();
        }
        target
    };
    inventory(
        &world,
        &json!({ "targets": { "kafka": [
            target("logs", json!({ "credentials": { "clientConfig": { "from": "env", "key": "CLIENT_FILE" } } })),
            target("new", json!({ "credentials": { "clientConfig": { "from": "file", "key": file } } })),
            target("old", json!({ "clientConfig": file })),
        ] } }),
    );
    world.env.insert("CLIENT_FILE".into(), client);
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    assert_eq!(private_names(&world), ["logs.clientConfig"]);
    let list = async || brokered(&world, "kafka", "logs", "topics --list".into()).await;
    let (is_error, answer) = list().await;
    assert!(!is_error, "{answer}");
    let private = world.state("session/private");
    not_in(
        std::slice::from_ref(&answer),
        &[PASSWORD, "logs.clientConfig", &private, "session/private"],
    );
    assert!(answer.contains("--command-config [hidden]"), "{answer}");
    assert!(reconnect(&world, "logs").await.contains("logs UP"));
    assert!(list().await.1.contains("--command-config [hidden]"));
    for name in ["new", "old"] {
        let answer = brokered(&world, "kafka", name, "topics --list".into()).await.1;
        assert!(
            answer.contains("Invalid value [hidden] for sasl.password"),
            "{name}: {answer}"
        );
    }
    stop(running).await;
    assert!(!std::path::Path::new(&private).exists());
}

// ---------- credentials ----------

#[tokio::test(flavor = "multi_thread")]
async fn a_command_takes_env_file_and_bash_sources_which_are_hidden_also_at_a_reconnect() {
    let (from_env, from_file, from_bash) = ("made-up-from-env-1", "made-up-from-file-2", "made-up-from-bash-3");
    let mut world = World::new(&json!({}));
    let file = world.folder.at("value");
    std::fs::write(&file, format!("{from_file}\n")).expect("written");
    let bash = format!("printf %s {}\"\"{}", &from_bash[..8], &from_bash[8..]);
    inventory(
        &world,
        &json!({ "targets": { "command": [{ "name": "report", "program": "printenv", "allow": ["A", "B", "C", "SRC_ENV"],
            "env": {
                "A": { "from": "env", "key": "SRC_ENV" },
                "B": { "from": "file", "key": file },
                "C": { "from": "bash", "args": bash },
            } }] } }),
    );
    world.env.insert("SRC_ENV".into(), from_env.into());
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let hidden = (false, "exit code: 0\n--- stdout ---\n[hidden]".to_owned());
    for name in ["A", "B", "C"] {
        assert_eq!(
            brokered(&world, "command", "report", name.into()).await,
            hidden,
            "{name}"
        );
    }
    // The variable of an env source is a credential: the program never gets it under its own name.
    let own = brokered(&world, "command", "report", "SRC_ENV".into()).await.1;
    assert!(own.starts_with("exit code: 1"), "{own}");
    std::fs::write(&file, format!("{from_file}-again\n")).expect("written");
    assert!(reconnect(&world, "report").await.contains("UP"));
    assert_eq!(brokered(&world, "command", "report", "B".into()).await, hidden);
    let said = shown(&world, &running);
    stop(running).await;
    not_in(&said, &[from_env, from_file, from_bash, "is old"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_http_target_logs_in_with_the_user_of_its_own_credentials() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("a port");
    let url = format!("http://{}/", listener.local_addr().expect("a port"));
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let into = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut got = [0; 4096];
            let length = socket.read(&mut got).await.unwrap_or(0);
            let head = String::from_utf8_lossy(&got[..length]).into_owned();
            let basic = head
                .split("\r\n")
                .find_map(|line| {
                    line.split_once(": ")
                        .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                })
                .map(|(_, value)| value.to_owned());
            into.lock().expect("a lock").push(basic.unwrap_or_default());
            let reply = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok";
            socket.write_all(reply.as_bytes()).await.ok();
        }
    });
    let mut world = World::new(&json!({}));
    let target = |name: &str, user: &str| {
        json!({ "name": name, "baseUrl": url, "allow": ["GET /..."],
            "credentials": { "user": user, "password": { "from": "env", "key": "WEB_PASSWORD" } } })
    };
    inventory(
        &world,
        &json!({ "targets": { "http": [target("web-a", "viewer"), target("web-b", "root")] } }),
    );
    world.env.insert("WEB_PASSWORD".into(), "made-up-from-env-1".into());
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    for name in ["web-a", "web-b"] {
        let (is_error, text) = brokered(&world, "http", name, json!({ "method": "GET", "path": "/who" })).await;
        assert!(!is_error, "{text}");
    }
    // base64 of `viewer:` and of `root:` with the password.
    assert_eq!(
        seen.lock().expect("a lock").as_slice(),
        [
            "Basic dmlld2VyOm1hZGUtdXAtZnJvbS1lbnYtMQ==",
            "Basic cm9vdDptYWRlLXVwLWZyb20tZW52LTE="
        ]
    );
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_without_a_value_skips_the_target_with_its_key_and_source() {
    let world = World::new(&json!({}));
    let with =
        |name: &str, source: Value| json!({ "name": name, "program": "true", "allow": ["x"], "env": { "A": source } });
    inventory(
        &world,
        &json!({ "targets": { "command": [
            with("no-env", json!({ "from": "env", "key": "NOT_SET_HERE" })),
            with("no-file", json!({ "from": "file", "key": "/no/such/file" })),
            with("no-bash", json!({ "from": "bash", "args": "exit 3" })),
            with("no-secret", json!({ "from": "secret", "key": "NOT_REMEMBERED" })),
            { "name": "fine", "program": "true", "allow": ["x"] },
        ] } }),
    );
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let lines = rows(&running.err.text());
    for (name, why) in [
        ("no-env", "env NOT_SET_HERE is not set"),
        ("no-file", "the file cannot be read (ENOENT)"),
        ("no-bash", "bash: the command failed (exit code 3)"),
        (
            "no-secret",
            "secrets NOT_REMEMBERED is not set; run ksproxy secrets set NOT_REMEMBERED",
        ),
    ] {
        let start = format!("cmd SKIPPED {name} ");
        let end = format!("env[\"A\"]: {why}");
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with(&start) && line.ends_with(&end)),
            "{name}: {lines:?}"
        );
    }
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn old_fields_are_warned_about_once_also_of_a_reviewer_and_of_a_port_forward() {
    let mut world = World::new(&json!({}));
    inventory(
        &world,
        &json!({
            "targets": { "command": [{ "name": "report", "program": "true", "allow": ["x"],
                "env": { "A": { "fromEnv": "OLD_A" } }, "review": { "reviewer": "r1", "policy": "reads only" } }] },
            "reviewers": { "r1": { "baseUrl": "https://web1.example.com", "model": "m", "keyEnv": "OLD_KEY" } },
            "portforwards": { "ssh": [{ "name": "pf1", "to": "127.0.0.1:5432", "localPort": pick::free_port(),
                "host": "web1.example.com", "identityFile": "/keys/none" }] },
        }),
    );
    world.env.insert("OLD_A".into(), "made-up-from-env-1".into());
    world.env.insert("OLD_KEY".into(), "made-up-from-file-2".into());
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let said = reconnect(&world, "report").await;
    assert!(!said.contains("is old"), "{said}");
    let started = format!("{}{}", running.out.text(), running.err.text());
    for wanted in [
        r#"env["A"].fromEnv is old; write "env": { "A": { "from": "secret", "key": "OLD_A" } }"#,
        r#"reviewer "r1": keyEnv is old; write "credentials": { "apiKey": "#,
        r#"portforward "pf1": identityFile is old; write "credentials": "#,
    ] {
        let count = started
            .lines()
            .filter(|line| line.contains("WARN") && line.contains(wanted))
            .count();
        assert_eq!(count, 1, "{wanted} in {started}");
    }
    stop(running).await;
}

// What the start says when it ends before it opens anything.
async fn refused(world: &World, extra: &[&str]) -> String {
    let files = extra.iter().map(|path| ksp_base::trust::CaFile {
        written: (*path).to_owned(),
        path: (*path).to_owned(),
    });
    let files: Vec<_> = files.collect();
    let running = run(&world.env, all(), |host| host.extra_ca_files = files);
    assert!(!running.ready_or_ended().await, "it opened: {}", running.err.text());
    let (code, out, err) = running.ended().await;
    assert_eq!((code, out.as_str()), (Ok(1), ""), "{err}");
    assert!(!std::path::Path::new(&world.state("session/session.json")).exists());
    err
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inventory_or_a_named_file_that_others_can_write_opens_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &str, mode: u32| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("set");
    };
    let mut world = World::new(&json!({}));
    let log = recording_ssh(&mut world);
    let hosts = world.folder.at("web1.hosts");
    std::fs::write(&hosts, "").expect("written");
    mode(&hosts, 0o600);
    inventory(
        &world,
        &json!({ "targets": { "ssh": [
            { "name": "web1", "host": "web1.example.com", "options": [format!("UserKnownHostsFile={hosts}")],
              "allow": ["uptime"] },
        ] } }),
    );
    let file = paths::inventory_path(&world.env).expect("a path");
    // The inventory, then a file that it names.
    for open in [&file, &hosts] {
        mode(open, 0o666);
        let err = refused(&world, &[]).await;
        assert!(err.contains(open.as_str()) && err.contains("chmod"), "{err}");
        mode(open, 0o600);
    }
    assert!(given(&log).is_empty() && !std::path::Path::new(&world.folder.at("ssh.log")).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_extra_ca_file_that_cannot_be_read_opens_nothing() {
    let world = World::new(&json!({}));
    inventory(
        &world,
        &json!({ "targets": { "ssh": [
            { "name": "web1", "host": "web1.example.com", "allow": ["uptime"] },
        ] } }),
    );
    let missing = world.folder.at("no-such-ca.pem");
    let err = refused(&world, &[&missing]).await;
    assert!(err.contains("no-such-ca.pem"), "{err}");
    assert!(!std::path::Path::new(&world.folder.at("ssh.log")).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_a_killed_start_left_is_ended_and_the_owner_is_told() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;

    let world = World::new(&json!({}));
    inventory(
        &world,
        &json!({ "targets": { "ssh": [
            { "name": "web1", "host": "web1.example.com", "allow": ["uptime"] },
        ] } }),
    );
    let mut command = ksp_base::exec::command("/bin/sh", &world.env);
    command.args(["-c", "echo up; read line"]).process_group(0);
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut left = ksp_base::started::spawn_alone(|| command.spawn()).expect("a program");
    let mut up = String::new();
    BufReader::new(left.stdout.take().expect("piped"))
        .read_line(&mut up)
        .expect("up");
    // The list of a ksproxy that is gone: its process ended and was waited for.
    let mut gone =
        ksp_base::started::spawn_alone(|| ksp_base::exec::command("/usr/bin/true", &world.env).spawn()).expect("true");
    gone.wait().expect("it ended");
    let pid = i32::try_from(left.id()).expect("a pid");
    let list = ksp_base::started::List::open(&world.env, i32::try_from(gone.id()).expect("a pid")).expect("a list");
    let program = ksp_base::started::Program {
        program: "/bin/sh",
        group: true,
        started_at: None,
        socket: None,
    };
    list.noted(pid, &program);

    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let err = running.err.text();
    assert!(err.contains(&format!("sh (pid {pid})")), "{err}");
    assert!(err.find(&format!("sh (pid {pid})")) < err.find("OPENING"), "{err}");
    let started = std::time::Instant::now();
    while left.try_wait().expect("asked").is_none() {
        assert!(started.elapsed() < Duration::from_secs(20), "it still runs");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_that_a_killed_doctor_left_is_closed_with_a_line_and_its_folder_goes() {
    use std::os::unix::process::CommandExt;

    let world = World::new(&json!({}));
    inventory(
        &world,
        &json!({ "targets": { "ssh": [
            { "name": "web1", "host": "web1.example.com", "allow": ["uptime"] },
        ] } }),
    );
    // A program that a list of processes shows as `kubectl proxy`, which waits.
    let kubectl = world.folder.script("kubectl", "#!/bin/sh\nread line\n");
    let mut command = ksp_base::exec::command(&kubectl, &world.env);
    command
        .args(["proxy", "--port=1"])
        .process_group(0)
        .stdin(std::process::Stdio::piped());
    let mut left = ksp_base::started::spawn_alone(|| command.spawn()).expect("a program");
    let pid = i32::try_from(left.id()).expect("a pid");
    // The folder of a doctor that is gone, with the pid file of its proxy.
    let folder = world.state("d-gone01");
    std::fs::create_dir_all(format!("{folder}/s")).expect("made");
    std::fs::write(
        format!("{folder}/owner.json"),
        r#"{"pid": 1073741824, "processStartedAt": null}"#,
    )
    .expect("written");
    let record = json!({ "pid": pid, "startedAt": ksp_base::session::process_start_time(pid), "program": "kubectl" });
    std::fs::write(format!("{folder}/s/kube-lab.pid"), record.to_string()).expect("written");

    // The program is waited for while the start runs, so that the start sees it gone.
    // Its input stays open here: a wait closes it, and the program would end by itself.
    let input = left.stdin.take();
    let waited = std::thread::spawn(move || left.wait().expect("it ends"));
    let running = run(&world.env, all(), |_| {});
    ready(&running).await;
    let err = running.err.text();
    assert!(
        err.contains("closed 1 proxy process(es) left by an earlier run"),
        "{err}"
    );
    assert!(!std::path::Path::new(&folder).exists());
    assert!(!waited.join().expect("waited").success());
    drop(input);
    stop(running).await;
}
