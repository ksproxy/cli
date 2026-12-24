//! test/portforward-cluster-start.test.js: a real start of a redis target whose portforward entry goes through a
//! kubernetes target. The stand-in kubectl serves the proxy of the agent on its port and the proxy of the forwards on
//! its socket file, whose pod streams reach a stand-in Redis. Nothing of the entry reaches the agent; the cluster's
//! health and its reconnect carry the target. The cases of `doctor` are in crates/ksproxy/tests/forwards_doctor.rs.

#[path = "support/agent.rs"]
mod agent;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/forwards.rs"]
mod forwards;
#[path = "support/ports.rs"]
mod pick;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::time::Duration;

use forwards::{ask, begin, forward_pid, gone, kill, leftovers, ports, reconnect, row_of, rows};
use ksp_base::{Env, js};
use ksp_start::start::Host;
use serde_json::{Value, json};
use session::World;
use term::{Term, env_of};

const VAR: &str = "PF_CLUSTER_REDIS_PASSWORD";
const PASSWORD: &str = "pw-CLU5TER-7f2e-unmistakable";
const NS: &str = "/api/v1/namespaces/billing";
// The host of the target comes from "to", as it does through ssh; the entry, its socket file and its log never show.
const PARTS: [&str; 3] = ["cache-k8s", "kfw-", "fwd-"];
const FORBIDDEN: &str = "the login of the cluster may not do this; see the role in docs/kinds/kubernetes.md";

struct Made {
    world: World,
    env: Env,
    api: Value,
    kubeconfig: String,
    /// The port of the proxy of the agent, then ports for the ports of the owner.
    ports: Vec<u16>,
}

impl Made {
    fn new(change: impl FnOnce(&mut Value, &mut Value, &[u16])) -> Made {
        let mut world = World::new(&json!({}));
        let kubeconfig = world.folder.at("kube.yaml");
        std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("written");
        let ports = ports(3);
        let redis = forwards::redis();
        let mut inventory = json!({
            "kubernetes": [{"name": "k8s-dev", "kubeconfig": kubeconfig, "proxyPort": ports[0],
                "description": "lab cluster", "allow": ["get pods"]}],
            "portforwards": {"kubernetes": [{"name": "cache-k8s", "to": "cache.billing.svc:6379", "target": "k8s-dev"}]},
            "redis": [{"name": "cache", "portforward": "cache-k8s", "passwordEnv": VAR, "allow": ["GET *", "PING"]}],
        });
        let mut api = json!({"objects": {}, "ports": {"6379": redis}});
        forwards::service_of(&mut api, "billing", "cache", 6379);
        change(&mut inventory, &mut api, &ports);
        std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
        forwards::with_stand_ins(&mut world, &api);
        let env = env_of(&world, &[(VAR, PASSWORD)]);
        Made {
            world,
            env,
            api,
            kubeconfig,
            ports,
        }
    }

    fn start(&self, targets: &[(&str, &str)], ports: &[&str], adjust: impl FnOnce(&mut Host)) -> Term {
        begin(&self.env, ports, targets, false, adjust)
    }

    fn both(&self) -> Term {
        self.start(&[("kubernetes", "k8s-dev"), ("redis", "cache")], &[], |_| {})
    }

    /// The stand-in API with these objects too, for the proxies that start from now on.
    fn write_api(&self, objects: &[(&str, Value)]) {
        let mut api = self.api.clone();
        for (path, answer) in objects {
            api["objects"][*path] = answer.clone();
        }
        std::fs::write(&self.env["KSPROXY_FAKE_KUBECTL_API_FILE"], js::stringify(&api)).expect("written");
    }

    fn agent_env(&self) -> Env {
        let mut env = self.env.clone();
        env.remove(VAR);
        env
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.world.state(&format!("session/{name}"))).expect(name)
    }

    fn forwards(&self) -> Value {
        self.world.session().expect("a session")["forwards"].clone()
    }

    async fn call(&self, key: &str) -> (String, bool) {
        let args = json!({"target": "cache", "command": format!("get {key}")});
        let answer = agent::call(&self.agent_env(), "redis_command", args).await;
        (answer.text, answer.is_error)
    }
}

// A port of the owner through the same cluster.
fn owner_port(inventory: &mut Value, name: &str, to: &str, port: u16) {
    let list = inventory["portforwards"]["kubernetes"]
        .as_array_mut()
        .expect("the list");
    list.push(json!({"name": name, "to": to, "target": "k8s-dev", "localPort": port}));
}

fn has(text: &str, part: &str) -> bool {
    text.contains(part)
}

// An event line of this port or target, which begins with its time: what stands after the status.
fn said(text: &str, kind: &str, name: &str, status: &str, what: &str) -> bool {
    text.lines().any(|line| {
        let words: Vec<&str> = line.split(' ').filter(|w| !w.is_empty()).collect();
        words.len() > 4 && words[1..4] == [kind, name, status] && words[4..].join(" ") == what
    })
}

async fn until_log(made: &Made, run: &Term, what: &str, event: &str, count: usize) {
    run.until(what, |_| {
        made.world.log().iter().filter(|e| e["event"] == event).count() == count
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_trial_and_the_calls_of_a_redis_through_a_cluster_go_over_pod_streams() {
    let made = Made::new(|_, _, _| {});
    let run = made.start(&[("kubernetes", "k8s-dev"), ("redis", "cache")], &[], |host| {
        host.limits.opening_ms = 600_000;
    });
    run.begun().await;
    let err = run.err.text();
    assert!(!has(&err, "SKIPPED"), "{err}");
    // The log names the port forward of the route, never the cluster; the table never shows the address or the route.
    let opened = forwards::openings(&made.world, "cache");
    assert!(
        opened.len() == 1
            && has(&opened[0], "cache.billing.svc:6379")
            && opened[0].ends_with(", through portforward cache-k8s"),
        "{opened:?}"
    );
    for part in [
        "through",
        "billing.svc",
        "6379",
        "the servers on the route can read",
        "move the service",
    ] {
        assert!(!has(&err, part), "{part} in {err}");
    }
    assert!(
        !err.lines().any(|l| l.starts_with("rds ") && has(l, "OPENING")),
        "{err}"
    );
    assert_eq!(rows(&err, "rds", "UP", "cache"), "2 rules");
    assert_eq!(
        made.call("k1").await,
        ("exit code: 0\n--- stdout ---\n\"value-of-k1\"".to_owned(), false)
    );
    let list = agent::call(&made.agent_env(), "list_targets", json!({})).await.text;
    let calls: Vec<Value> = made.world.log().into_iter().filter(|e| e["event"] == "call").collect();
    let calls = js::stringify(&Value::Array(calls));
    for text in [made.file("session.json"), made.file("AGENT.md"), list, calls] {
        for part in PARTS.iter().chain(&[PASSWORD]) {
            assert!(!has(&text, part), "{part} in {text}");
        }
    }
    assert!(std::path::Path::new(&made.world.state("session/fwd-k8s-dev.log")).exists());
    assert_eq!(
        leftovers(&made.env).len(),
        2,
        "the socket file and the pid file of the proxy of the forwards"
    );
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(leftovers(&made.env).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_way_through_a_cluster_shows_an_opening_row_and_one_that_fails_ends_with_skipped() {
    let mut made = Made::new(|inventory, _, ports| {
        inventory["redis"][0]["description"] = json!("the cache");
        owner_port(inventory, "cache-ui", "cache.billing.svc:6379", ports[1]);
        inventory["portforwards"]["kubernetes"][1]["description"] = json!("the cache page");
    });
    // The proxy of the forwards listens after a moment: its start is the slow part of the open of the target.
    made.env.insert("KSPROXY_FAKE_KUBECTL_SLOW".into(), "300".into());
    let run = begin(&made.env, &[], &[], true, |host| host.limits.opening_ms = 20);
    run.begun().await;
    let err = run.err.text();
    assert_eq!(run.stop().await.0, Ok(0));
    assert_eq!(rows(&err, "rds", "OPENING", "cache"), "the cache");
    assert_eq!(rows(&err, "rds", "UP", "cache"), "the cache 2 rules");
    let at = |status: &str| err.lines().position(|l| row_of(l, "rds", status, "cache").is_some());
    assert!(at("OPENING") < at("UP"), "{err}");
    assert_eq!(
        rows(&err, "fwd", "UP", "cache-ui"),
        format!("the cache page 127.0.0.1:{}", made.ports[1])
    );
    assert!(
        !has(&err, "through") && !has(&err, "billing.svc") && !has(&err, "6379"),
        "{err}"
    );

    // A way that does not open: the timer ends with it, and SKIPPED is the last row of the target.
    made.env.insert("KSPROXY_FAKE_KUBECTL_EXIT".into(), "1".into());
    let failed = begin(&made.env, &[], &[], true, |host| host.limits.opening_ms = 1000);
    failed.begun().await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let err = failed.err.text();
    let last = err.lines().rfind(|l| l.starts_with("rds ")).expect("a row");
    let said = row_of(last, "rds", "SKIPPED", "cache").expect("SKIPPED is last");
    assert!(
        said.starts_with("the cache the forwards of k8s-dev: the kubectl proxy of the forwards did not start"),
        "{said}"
    );
    assert!(
        !err.lines().any(|l| row_of(l, "rds", "OPENING", "cache").is_some()),
        "{err}"
    );
    assert_eq!(failed.stop().await.0, Ok(0));
    assert!(leftovers(&made.env).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_whose_rules_write_says_nothing_of_a_moved_service_and_a_refused_login_skips_the_target() {
    let made = Made::new(|inventory, _, ports| {
        inventory["kubernetes"][0]["allow"] = json!(["get pods", "delete pod *"]);
        owner_port(inventory, "cache-ui", "cache.billing.svc:6379", ports[1]);
    });
    let run = made.start(&[("kubernetes", "k8s-dev"), ("redis", "cache")], &["cache-ui"], |_| {});
    run.begun().await;
    rows(&run.err.text(), "rds", "UP", "cache");
    assert!(!has(&run.err.text(), "let an agent move"), "{}", run.err.text());
    assert_eq!(run.stop().await.0, Ok(0));

    let login = Made::new(|_, api, _| {
        api["objects"][format!("{NS}/services/cache")] = json!([401, {"kind": "Status"}]);
    });
    let denied = login.both();
    denied.begun().await;
    assert_eq!(
        rows(&denied.err.text(), "rds", "SKIPPED", "cache"),
        "the forwards of k8s-dev: the login of the cluster was refused or failed"
    );
    assert_eq!(denied.stop().await.0, Ok(0));
    assert!(leftovers(&login.env).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_proxy_of_the_forwards_goes_and_a_reconnect_of_the_cluster_brings_the_target_back() {
    let made = Made::new(|_, _, _| {});
    let run = made.both();
    run.begun().await;
    kill(forward_pid(&made.env, "k8s-dev"));
    let down = "its cluster k8s-dev is down: run ksproxy reconnect k8s-dev";
    run.until("the DOWN line", |t| said(&t.err.text(), "rds", "cache", "DOWN", down))
        .await;
    let (code, _, err) = reconnect(&made.env, "k8s-dev").await;
    assert_eq!(code, 0, "{err}");
    run.until("the target to come back", |t| {
        let text = t.err.text();
        let after = text.rsplit("DOWN").next().unwrap_or_default();
        after.lines().any(|l| {
            let words: Vec<&str> = l.split(' ').filter(|w| !w.is_empty()).collect();
            words.len() > 3 && words[1..4] == ["rds", "cache", "UP"]
        })
    })
    .await;
    let (text, is_error) = made.call("k2").await;
    assert!(!is_error, "{text}");
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(leftovers(&made.env).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_while_the_proxy_of_the_forwards_starts_ends_that_start_at_once() {
    let mut made = Made::new(|_, _, _| {});
    // The proxy would listen after a minute, and its start may take 10 minutes: a stop that waited for that start would
    // not end within the time of `ended`.
    made.env.insert("KSPROXY_FAKE_KUBECTL_SLOW".into(), "600000".into());
    let run = made.start(&[("kubernetes", "k8s-dev"), ("redis", "cache")], &[], |host| {
        host.limits.forward_start_ms = Some(600_000);
    });
    let pid = forward_pid(&made.env, "k8s-dev");
    assert!(run.stop().await.0.is_ok());
    assert!(gone(pid), "the proxy {pid} is left");
}

// Two ports of the owner through one cluster, each in a namespace of its own: the login may not read the second one.
fn ports_world(pods: Option<Value>) -> Made {
    Made::new(|inventory, api, ports| {
        let cache = format!("{NS}/pods?labelSelector=app%3Dcache");
        api["objects"][cache] = json!([200, {"items": pods.unwrap_or_else(|| json!([]))}]);
        api["objects"]["/api/v1/namespaces/web/services/web1"] =
            json!([403, {"kind": "Status", "message": "forbidden: User \"ops@example.com\""}]);
        owner_port(inventory, "cache-ui", "cache.billing.svc:6379", ports[1]);
        owner_port(inventory, "web-ui", "web1.web.svc:80", ports[2]);
    })
}

const RESP_PING: &[u8] = b"*1\r\n$4\r\nPING\r\n";

#[tokio::test(flavor = "multi_thread")]
async fn a_namespace_that_may_not_be_read_skips_the_port_and_a_failed_stream_says_one_warning() {
    let made = ports_world(None);
    let (cache_port, web_port) = (made.ports[1], made.ports[2]);
    let run = made.start(&[("kubernetes", "k8s-dev")], &["cache-ui", "web-ui"], |_| {});
    run.begun().await;
    let err = run.err.text();
    assert_eq!(rows(&err, "fwd", "UP", "cache-ui"), format!("127.0.0.1:{cache_port}"));
    assert_eq!(
        rows(&err, "fwd", "SKIPPED", "web-ui"),
        format!("the forwards of k8s-dev: {FORBIDDEN}")
    );
    assert!(!has(&err, "ops@example.com") && !has(&err, "forbidden:"), "{err}");
    assert!(std::net::TcpStream::connect(("127.0.0.1", web_port)).is_err());
    // The service has no ready pod: each connection is closed, and the reason is said once.
    assert_eq!(ask(cache_port, b"").expect("closed"), "");
    // The time of a line of the table may stand before it.
    let warned = |t: &Term| -> Vec<String> {
        let lines = t.err.text();
        let found = lines
            .lines()
            .filter(|l| has(l, " WARN ") && has(l, "a connection failed: "));
        found.map(str::to_owned).collect()
    };
    run.until("the WARN of the failed stream", |t| warned(t).len() == 1)
        .await;
    let line = warned(&run).remove(0);
    assert!(
        has(&line, "cache-ui") && line.ends_with("a connection failed: the service has no ready pod"),
        "{line}"
    );
    assert_eq!(ask(cache_port, b"").expect("closed"), "");
    until_log(&made, &run, "the second connection in the log", "forward_connection", 2).await;
    assert_eq!(
        warned(&run).len(),
        1,
        "the same reason is not said again within a minute"
    );
    assert_eq!(
        made.forwards(),
        json!([{"name": "cache-ui", "description": "", "state": "up"},
            {"name": "web-ui", "description": "", "state": "skipped"}])
    );
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(leftovers(&made.env).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_that_is_not_picked_opens_for_the_port_only() {
    let pod = json!([{"metadata": {"name": "cache-0"},
        "status": {"phase": "Running", "conditions": [{"type": "Ready", "status": "True"}]}}]);
    let made = ports_world(Some(pod));
    let cache_port = made.ports[1];
    let run = made.start(&[], &["cache-ui"], |_| {});
    run.begun().await;
    let err = run.err.text();
    assert_eq!(rows(&err, "fwd", "UP", "cache-ui"), format!("127.0.0.1:{cache_port}"));
    // No line of the cluster, no opening of it in the log, no proxy of the agent, and nothing for the agent.
    assert!(
        !err.lines().any(|l| l.starts_with("kube ")) && !has(&err, "not picked"),
        "{err}"
    );
    assert!(forwards::openings(&made.world, "k8s-dev").is_empty());
    let kubeconfig = made.file("kubeconfig");
    assert!(
        !has(&kubeconfig, "k8s-dev") && !has(&kubeconfig, "cache-ui"),
        "{kubeconfig}"
    );
    assert!(ask(made.ports[0], RESP_PING).is_err());
    assert_eq!(made.world.session().expect("a session")["targets"], json!([]));
    let list = agent::call(&made.agent_env(), "list_targets", json!({})).await.text;
    for text in [made.file("AGENT.md"), list] {
        assert!(!has(&text, "k8s-dev") && !has(&text, "cache-ui"), "{text}");
    }
    assert_eq!(ask(cache_port, RESP_PING).expect("an answer"), "+PONG\r\n");
    // The proxy goes: the port is down with the reconnect of the port itself, which opens the cluster again.
    kill(forward_pid(&made.env, "k8s-dev"));
    let down = "its cluster does not answer: if it stays down, run ksproxy reconnect cache-ui or ksproxy start again";
    run.until("the DOWN line", |t| has(&t.err.text(), down)).await;
    let (code, out, err) = reconnect(&made.env, "cache-ui").await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, format!("fwd cache-ui UP on 127.0.0.1:{cache_port}\n"));
    assert_eq!(ask(cache_port, RESP_PING).expect("an answer"), "+PONG\r\n");
    // The cluster is not a target of this start.
    assert_ne!(reconnect(&made.env, "k8s-dev").await.0, 0);
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(leftovers(&made.env).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn session_json_follows_the_state_of_a_port_of_the_owner() {
    let made = Made::new(|inventory, _, ports| {
        owner_port(inventory, "cache-ui", "cache.billing.svc:6379", ports[1]);
    });
    let run = made.start(&[("kubernetes", "k8s-dev")], &["cache-ui"], |_| {});
    run.begun().await;
    let state = |s: &str| json!([{"name": "cache-ui", "description": "", "state": s}]);
    assert_eq!(made.forwards(), state("up"));
    kill(forward_pid(&made.env, "k8s-dev"));
    let down = "its cluster k8s-dev is down: run ksproxy reconnect k8s-dev";
    run.until("the DOWN line", |t| {
        said(&t.err.text(), "fwd", "cache-ui", "DOWN", down)
    })
    .await;
    // The record is written just after the line is said.
    run.until("session.json", |_| made.forwards() == state("down")).await;
    let (code, _, err) = reconnect(&made.env, "k8s-dev").await;
    assert_eq!(code, 0, "{err}");
    run.until("the port to come back", |t| {
        said(&t.err.text(), "fwd", "cache-ui", "UP", "its route answers again")
    })
    .await;
    run.until("session.json", |_| made.forwards() == state("up")).await;
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(leftovers(&made.env).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cluster_that_does_not_open_skips_its_targets_and_a_failed_reopen_of_the_forwards_is_a_warning() {
    let shut = Made::new(|_, _, _| {});
    std::fs::remove_file(&shut.kubeconfig).expect("removed");
    let run = shut.both();
    let (code, _, err) = run.ended().await;
    assert_eq!(code, Ok(1), "{err}");
    assert_eq!(rows(&err, "rds", "SKIPPED", "cache"), "its cluster k8s-dev is not open");

    let made = Made::new(|_, _, _| {});
    let live = made.both();
    live.begun().await;
    // The forwards do not open again: the login of the second proxy fails now.
    let service = format!("{NS}/services/cache");
    made.write_api(&[(&service, json!([401, {"kind": "Status"}]))]);
    let (_, out, _) = reconnect(&made.env, "k8s-dev").await;
    assert_eq!(
        out,
        "kube k8s-dev WARN the forwards of k8s-dev: the login of the cluster was refused or failed\n"
    );
    let down = "its cluster k8s-dev is down: run ksproxy reconnect k8s-dev";
    live.until("the DOWN line", |t| said(&t.err.text(), "rds", "cache", "DOWN", down))
        .await;
    made.write_api(&[]);
    let (_, out, _) = reconnect(&made.env, "cache").await;
    assert!(out.starts_with("rds cache UP"), "{out}");
    // Now the cluster itself cannot open again: its target stays down, and no proxy of the forwards is left.
    std::fs::remove_file(&made.kubeconfig).expect("removed");
    let (_, out, _) = reconnect(&made.env, "k8s-dev").await;
    assert!(out.starts_with("kube k8s-dev SKIPPED kubeconfig not found"), "{out}");
    assert!(leftovers(&made.env).is_empty());
    assert_eq!(live.stop().await.0, Ok(0));
}

// Node has no such case: the values of the variables are held no longer once everything is open, so the key of the
// tunnel of a cluster that is not picked, which no selected target lists, has to be kept for a reconnect of its port.
#[tokio::test(flavor = "multi_thread")]
async fn the_key_from_a_variable_of_a_cluster_for_a_port_only_is_there_again_at_a_reconnect() {
    let pod = json!([{"metadata": {"name": "cache-0"},
        "status": {"phase": "Running", "conditions": [{"type": "Ready", "status": "True"}]}}]);
    let pods = pod.clone();
    let mut made = Made::new(|inventory, api, ports| {
        owner_port(inventory, "cache-ui", "cache.billing.svc:6379", ports[1]);
        inventory["kubernetes"][0]["tunnel"] = json!({"host": "tunhost", "localPort": ports[2],
            "remote": "127.0.0.1:6443", "credentials": {"identityFile": {"from": "env", "key": "TUNNEL_KEY"}}});
        api["objects"][format!("{NS}/pods?labelSelector=app%3Dcache")] = json!([200, {"items": pods}]);
    });
    let keys = made.world.folder.at("keys");
    made.env.insert("TUNNEL_KEY".into(), "made-up-tunnel-key".into());
    made.env.insert("KSPROXY_FAKE_SSH_KEY_LOG".into(), keys.clone());
    let run = made.start(&[], &["cache-ui"], |_| {});
    run.begun().await;
    let cache_port = made.ports[1];
    assert_eq!(ask(cache_port, RESP_PING).expect("an answer"), "+PONG\r\n");
    kill(forward_pid(&made.env, "k8s-dev"));
    run.until("the DOWN line", |t| has(&t.err.text(), "its cluster does not answer"))
        .await;
    std::fs::remove_file(&keys).expect("the keys so far");
    let (code, out, err) = reconnect(&made.env, "cache-ui").await;
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    let given = std::fs::read_to_string(&keys).unwrap_or_default();
    assert!(given.contains("made-up-tunnel-key"), "{given}");
    assert!(!has(&run.err.text(), "made-up-tunnel-key"));
    assert_eq!(run.stop().await.0, Ok(0));
}

// test/private-files-start.test.js, "reconnect of a cluster opens its forwards again with a kubeconfig from a source":
// the values that the reconnect looked up reach the forwards too, not only the cluster.
#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_of_a_cluster_opens_its_forwards_again_with_a_kubeconfig_from_a_source() {
    const CONFIG: &str = "LAB_KUBECONFIG";
    let mut made = Made::new(|inventory, _, _| {
        let cluster = inventory["kubernetes"][0].as_object_mut().expect("the cluster");
        cluster.shift_remove("kubeconfig");
        cluster.insert(
            "credentials".to_owned(),
            json!({"kubeconfig": {"from": "env", "key": CONFIG}}),
        );
    });
    let kubeconfig = js::stringify(&json!({
        "current-context": "lab",
        "contexts": [{"name": "lab", "context": {"cluster": "lab", "user": "lab"}}],
        "clusters": [{"name": "lab", "cluster": {"server": "https://192.0.2.1:6443"}}],
        "users": [{"name": "lab", "user": {"token": "made-up-kube-token"}}],
    }));
    made.world.env.insert(CONFIG.to_owned(), kubeconfig.clone());
    made.world
        .env
        .insert("KSPROXY_FAKE_KUBECTL_VIEW".to_owned(), "1".to_owned());
    made.env.insert(CONFIG.to_owned(), kubeconfig);
    made.env.insert("KSPROXY_FAKE_KUBECTL_VIEW".to_owned(), "1".to_owned());
    let private = made.world.state("session/private");
    let names = || -> Vec<String> {
        let entries = std::fs::read_dir(&private).into_iter().flatten().flatten();
        let mut names: Vec<String> = entries.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    };
    let run = made.both();
    run.begun().await;
    let opened = names();
    assert!(
        opened.iter().any(|name| name.starts_with("forward_k8s-dev")),
        "{opened:?}"
    );
    let before = forward_pid(&made.env, "k8s-dev");
    let (code, out, err) = reconnect(&made.env, "k8s-dev").await;
    assert_eq!(code, 0, "{out}{err}");
    let said = format!("{out}{err}");
    assert!(said.contains("k8s-dev UP"), "{said}");
    assert!(!said.contains("was not looked up"), "{said}");
    run.until("the target behind the forwards to come back", |t| {
        let text = t.err.text();
        let after = text.rsplit("DOWN").next().unwrap_or_default();
        after.lines().any(|l| {
            let words: Vec<&str> = l.split(' ').filter(|w| !w.is_empty()).collect();
            words.len() > 3 && words[1..4] == ["rds", "cache", "UP"]
        })
    })
    .await;
    assert_ne!(forward_pid(&made.env, "k8s-dev"), before);
    assert_eq!(names(), opened);
    let (text, is_error) = made.call("k1").await;
    assert!(!is_error, "{text}");
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(!std::path::Path::new(&private).exists());
    for part in ["made-up-kube-token", "session/private"] {
        assert!(!said.contains(part) && !text.contains(part), "{part}");
    }
}
