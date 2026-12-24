//! The port forward cases of test/private-files-start.test.js as whole runs of `ksproxy portforward`: the key of a new
//! server and the kubeconfig of a port forward, from a source, are private files for their ssh and proxy and go at the end.
//! And the case of `doctor` of that file, which the same stand-ins serve.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use ksp_base::stand_ins::StandInStore;
use ksp_base::{js, started};
use ksp_commands::portforward_cli::LEAVE_RUNNING;
use ksp_commands::run_with;
use ksp_start::signals::{ProcessSignals, Signal};
use serde_json::json;

use crate::common::{Keep, World, host};
use crate::doctor::until;
use crate::vault::lock;

const SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/ssh-master.sh");
const KEY: &str = "made-up-key-line-one\nmade-up-key-line-two";

/// Not a test: the made-up kubectl of this file, the proxy of the forwards on its socket or that of a cluster on its
/// port. Nothing without its variable.
#[test]
fn fake_kubectl() {
    if std::env::var_os("KSP_EXE").is_none() {
        return;
    }
    if let Some(port) = std::env::args().find_map(|word| word.strip_prefix("--port=")?.parse::<u16>().ok()) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", port)).expect("the port");
        for stream in listener.incoming() {
            answer(stream.expect("a connection"));
        }
        return;
    }
    let socket = std::env::args()
        .find_map(|word| word.strip_prefix("--unix-socket=").map(str::to_owned))
        .expect("a socket");
    let listener = std::os::unix::net::UnixListener::bind(socket).expect("the socket");
    for stream in listener.incoming() {
        answer(stream.expect("a connection"));
    }
}

// One answer for a version and for a service alike.
fn answer(mut stream: impl Read + Write) {
    let _ = stream.read(&mut [0; 4096]);
    let body = r#"{"major":"1","minor":"31","gitVersion":"v1.31.2","kind":"Service","spec":{"ports":[{"port":80}]}}"#;
    let _ = write!(
        stream,
        "HTTP/1.1 200 x\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn script(world: &World, name: &str, text: &str) -> String {
    let file = world.at(name);
    started::spawn_alone(|| {
        std::fs::write(&file, text).expect("written");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("runnable");
    });
    file
}

// Keeps the mode, path and text of the file `$file` in a new folder under `log`.
fn record(log: &str) -> String {
    format!(
        r#"mkdir -p '{log}'; n=1; while ! mkdir '{log}'/$n 2>/dev/null; do n=$((n+1)); done
ls -l "$file" | cut -c1-10 > '{log}'/$n/mode
printf %s "$file" > '{log}'/$n/file
cat "$file" > '{log}'/$n/content"#
    )
}

struct Given {
    mode: String,
    file: String,
    content: String,
}

fn given(log: &str) -> Vec<Given> {
    let read = |n: usize, name: &str| std::fs::read_to_string(format!("{log}/{n}/{name}"));
    (1..)
        .map_while(|n| {
            Some(Given {
                mode: js::trim(&read(n, "mode").ok()?).to_owned(),
                file: read(n, "file").ok()?,
                content: read(n, "content").ok()?,
            })
        })
        .collect()
}

fn kubeconfig() -> String {
    js::stringify(&json!({
        "current-context": "lab",
        "contexts": [{ "name": "lab", "context": { "cluster": "lab", "user": "lab" } }],
        "clusters": [{ "name": "lab", "cluster": { "server": "https://192.0.2.1:6443" } }],
        "users": [{ "name": "lab", "user": { "token": "made-up-kube-token" } }],
    }))
}

// An ssh and a kubectl that keep the private file of each run that is given one.
fn recording(world: &World, keys: &str, configs: &str) -> (String, String) {
    let ssh = script(
        world,
        "recording-ssh",
        &format!(
            "#!/bin/sh\nbefore=\nfor word in \"$@\"; do\n  if [ \"$before\" = -i ]; then file=$word; {}; fi\n  before=$word\ndone\nexec /bin/sh '{SSH}' \"$@\"\n",
            record(keys)
        ),
    );
    let own = std::env::current_exe().expect("this program");
    let own = own.to_str().expect("UTF-8");
    let kubectl = script(
        world,
        "recording-kubectl",
        &format!(
            "#!/bin/sh\nfile= before=\nfor word in \"$@\"; do\n  [ \"$before\" = --kubeconfig ] && file=$word\n  case \"$word\" in --kubeconfig=*) file=${{word#--kubeconfig=}} ;; esac\n  before=$word\ndone\n[ \"$1 $2\" != 'config view' ] || exec cat \"$file\"\n{}\nKSP_EXE='{own}' exec '{own}' --quiet --exact portforward_private::fake_kubectl --nocapture -- \"$@\"\n",
            record(configs)
        ),
    );
    (ssh, kubectl)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_and_a_kubeconfig_from_a_source_are_private_files_of_their_ssh_and_proxy_and_go_at_the_end() {
    let mut world = World::new();
    let (keys, configs) = (world.at("keys"), world.at("configs"));
    let (ssh, kubectl) = recording(&world, &keys, &configs);
    let ports: Vec<u16> = {
        let held: Vec<std::net::TcpListener> = (0..2)
            .map(|_| std::net::TcpListener::bind("127.0.0.1:0").expect("a port"))
            .collect();
        held.iter()
            .map(|one| one.local_addr().expect("a port").port())
            .collect()
    };
    world.inventory(json!({ "portforwards": {
        "ssh": [{ "name": "orders", "host": "bastion1.example.com", "to": "db1.example.com:5432", "localPort": ports[0],
            "credentials": { "identityFile": { "from": "env", "key": "HOP_KEY" } } }],
        "kubernetes": [{ "name": "api", "to": "web.shop.svc:80", "localPort": ports[1],
            "credentials": { "kubeconfig": { "from": "env", "key": "LAB_KUBECONFIG" } } }],
    } }));
    for (name, value) in [
        ("KSPROXY_SSH", ssh.as_str()),
        ("KSPROXY_KUBECTL", kubectl.as_str()),
        ("HOP_KEY", KEY),
        ("LAB_KUBECONFIG", &kubeconfig()),
        ("NO_COLOR", "1"),
    ] {
        world.env.insert(name.to_owned(), value.to_owned());
    }

    let (out, err) = (Arc::new(Keep::default()), Arc::new(Keep::default()));
    let signals = ProcessSignals::listen().expect("signals");
    let mut made = host(out.clone(), err.clone());
    made.read_store = Some(Arc::new(StandInStore::default()));
    made.signals = Some(signals.clone());
    made.input_tty = Some(true);
    let env = world.env.clone();
    let words = vec!["portforward".to_owned(), "--all".to_owned()];
    let done = tokio::spawn(async move { run_with(words, env, made).await });
    until("the ports to be open", || {
        assert!(!done.is_finished(), "{}", lock(&err.text));
        lock(&out.text).contains(LEAVE_RUNNING)
    })
    .await;

    let key = given(&keys);
    let config = given(&configs);
    assert!(!key.is_empty() && !config.is_empty(), "{}", lock(&err.text));
    assert_eq!(
        (key[0].mode.as_str(), key[0].content.as_str()),
        ("-rw-------", format!("{KEY}\n").as_str())
    );
    assert_eq!(
        (config[0].mode.as_str(), config[0].content.as_str()),
        ("-rw-------", format!("{}\n", kubeconfig()).as_str())
    );
    let (key_file, config_file) = (key[0].file.clone(), config[0].file.clone());
    for file in [&key_file, &config_file] {
        assert!(
            file.starts_with(&world.at("st/f-")) && file.contains("/private/"),
            "{file}"
        );
        assert!(std::path::Path::new(file).exists(), "{file}");
    }
    assert!(config_file.ends_with(".kubeconfig"), "{config_file}");

    signals.send(Signal::Interrupt);
    let code = done.await.expect("it ends");
    let said = format!("{}{}", lock(&out.text), lock(&err.text));
    assert_eq!(code, 0, "{said}");
    assert!(!std::path::Path::new(&key_file).exists() && !std::path::Path::new(&config_file).exists());
    let log = std::fs::read_to_string(world.at("st/logs/audit.log")).expect("the log");
    for text in [said, log] {
        for part in [
            "made-up-key",
            "made-up-kube-token",
            key_file.as_str(),
            config_file.as_str(),
        ] {
            assert!(!text.contains(part), "{part} in {text}");
        }
    }
    let left = std::fs::read_dir(world.at("st")).into_iter().flatten().flatten();
    assert!(
        left.filter(|entry| entry.file_name().to_string_lossy().starts_with("f-"))
            .count()
            == 0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_without_a_value_skips_its_port_without_a_path_and_leaves_no_file() {
    let mut world = World::new();
    let ports = {
        let held = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        held.local_addr().expect("a port").port()
    };
    world.inventory(
        json!({ "portforwards": { "ssh": [{ "name": "orders", "host": "bastion1.example.com",
        "to": "db1.example.com:5432", "localPort": ports,
        "credentials": { "identityFile": { "from": "env", "key": "NOT_SET_HERE" } } }] } }),
    );
    for (name, value) in [("KSPROXY_SSH", SSH), ("NO_COLOR", "1")] {
        world.env.insert(name.to_owned(), value.to_owned());
    }
    let (out, err) = (Arc::new(Keep::default()), Arc::new(Keep::default()));
    let mut made = host(out.clone(), err.clone());
    made.read_store = Some(Arc::new(StandInStore::default()));
    made.input_tty = Some(true);
    let words = vec!["portforward".to_owned(), "--all".to_owned()];
    let code = run_with(words, world.env.clone(), made).await;
    let said = lock(&err.text).clone();
    assert_eq!(code, 1, "{said}");
    assert!(
        said.contains("credentials.identityFile: env NOT_SET_HERE is not set"),
        "{said}"
    );
    assert!(!said.contains("/private/"), "{said}");
    let left = std::fs::read_dir(world.at("st")).into_iter().flatten().flatten();
    assert!(
        left.filter(|entry| entry.file_name().to_string_lossy().starts_with("f-"))
            .count()
            == 0
    );
}

// "doctor: writes its private files in its own folder, removes them, and says when a start left some"
#[tokio::test(flavor = "multi_thread")]
async fn doctor_writes_its_private_files_in_a_folder_of_its_own_removes_them_and_says_what_a_start_left() {
    let mut world = World::new();
    let (keys, configs) = (world.at("keys"), world.at("configs"));
    let (ssh, kubectl) = recording(&world, &keys, &configs);
    let port = {
        let held = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        held.local_addr().expect("a port").port()
    };
    let env = |key: &str| json!({ "identityFile": { "from": "env", "key": key } });
    world.inventory(json!({ "targets": {
        "ssh": [{ "name": "web1", "host": "web1.example.com", "allow": ["uptime"], "credentials": env("SHOP_KEY") }],
        "kubernetes": [{ "name": "lab", "proxyPort": port, "allow": ["get ..."],
            "credentials": { "kubeconfig": { "from": "env", "key": "LAB_KUBECONFIG" } } }],
    } }));
    for (name, value) in [
        ("KSPROXY_SSH", ssh.as_str()),
        ("KSPROXY_KUBECTL", kubectl.as_str()),
        ("SHOP_KEY", KEY),
        ("LAB_KUBECONFIG", &kubeconfig()),
        ("NO_COLOR", "1"),
    ] {
        world.env.insert(name.to_owned(), value.to_owned());
    }
    world.put("st/session/private/web1.identityFile", "left");

    let (out, err) = (Arc::new(Keep::default()), Arc::new(Keep::default()));
    let mut made = host(out.clone(), err.clone());
    made.read_store = Some(Arc::new(StandInStore::default()));
    let code = run_with(vec!["doctor".to_owned()], world.env.clone(), made).await;
    let said = format!("{}{}", lock(&out.text), lock(&err.text));
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("private files of an earlier ksproxy start are left in its session folder"),
        "{said}"
    );
    let (key, config) = (given(&keys), given(&configs));
    assert!(!key.is_empty() && !config.is_empty(), "{said}");
    assert_eq!(
        (key[0].mode.as_str(), key[0].content.as_str()),
        ("-rw-------", format!("{KEY}\n").as_str())
    );
    assert_eq!(config[0].mode, "-rw-------");
    for file in [&key[0].file, &config[0].file] {
        // Under the state folder, and not where a session keeps its own.
        assert!(
            file.starts_with(&world.at("st/d-")) && file.contains("/private/"),
            "{file}"
        );
        assert!(!std::path::Path::new(file).exists(), "{file}");
        assert!(!said.contains(file.as_str()), "{file} in {said}");
    }
    assert!(
        !said.contains("made-up-key") && !said.contains("made-up-kube-token"),
        "{said}"
    );
    // What was left stays for the next start.
    let left = std::fs::read_dir(world.at("st/session/private")).expect("the folder");
    let left: Vec<String> = left
        .map(|e| e.expect("a file").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, ["web1.identityFile"]);
}
