//! test/portforwards-start.test.js: a real start of the four forms of a port forward, through the stand-in ssh in stream
//! mode and the stand-in kubectl with its API: through an existing ssh target, a new ssh server, an existing kubernetes
//! target that is not picked, and a new cluster (two entries of one kubeconfig, which share it). The cases of `doctor`
//! are in crates/ksproxy/tests/forwards_doctor.rs.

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

use std::sync::Arc;

use forwards::{forward_pid, gone, kill, leftovers, ping, ports, rows};
use ksp_base::{Env, js};
use serde_json::{Value, json};
use session::World;
use term::{Term, env_of, project};

// What may never show of the entries: their "to", their servers, the kubeconfig of the new cluster and its tunnel.
const HIDDEN: [&str; 8] = [
    "192.0.2.",
    "bastion1",
    "bastion2",
    "web1.example.com",
    "reports.yaml",
    ".svc",
    "billing-db",
    "127.0.0.1:6443",
];

struct Made {
    world: World,
    env: Env,
    /// The local ports of the five entries, of the tunnel of the new cluster and of the proxy of k8s-dev.
    ports: Vec<u16>,
    kubeconfig: String,
}

impl Made {
    /// As `forwardWorld`; `change` sees the inventory and the stand-in API before they are written.
    fn new(extra: &[(&str, &str)], change: impl FnOnce(&mut Value, &mut Value, &[u16], &str)) -> Made {
        let mut world = World::new(&json!({}));
        let kubeconfig = world.folder.at("kube.yaml");
        let reports = world.folder.at("reports.yaml");
        for file in [&kubeconfig, &reports] {
            std::fs::write(file, "apiVersion: v1\n").expect("written");
        }
        let ports = ports(7);
        let tunnel = json!({"host": "bastion2.example.com", "localPort": ports[5], "remote": "127.0.0.1:6443"});
        let mut inventory = json!({
            "ssh": [{"name": "web1", "host": "web1.example.com", "description": "web box", "allow": ["uptime"]}],
            "kubernetes": [{"name": "k8s-dev", "kubeconfig": kubeconfig, "proxyPort": ports[6],
                "description": "dev cluster", "allow": ["get pods"]}],
            "portforwards": {
                "ssh": [
                    {"name": "cache-route", "target": "web1", "to": "192.0.2.30:6379", "localPort": ports[0],
                        "description": "the cache"},
                    {"name": "orders", "host": "bastion1.example.com", "to": "192.0.2.20:5432", "localPort": ports[1]},
                ],
                "kubernetes": [
                    {"name": "billing", "target": "k8s-dev", "to": "billing-db.billing.svc:5432", "localPort": ports[2]},
                    {"name": "reports", "kubeconfig": reports, "tunnel": tunnel, "to": "reports.reports.svc:8080",
                        "localPort": ports[3], "description": "the reports page"},
                    {"name": "reports-api", "kubeconfig": reports, "tunnel": tunnel,
                        "to": "reports-api.reports.svc:8080", "localPort": ports[4]},
                ],
            },
        });
        let service = forwards::pong();
        let mut api = forwards::api(service);
        change(&mut inventory, &mut api, &ports, &reports);
        std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");
        forwards::with_stand_ins(&mut world, &api);
        let port = service.to_string();
        let mut with: Vec<(&str, &str)> = vec![("KSPROXY_FAKE_SSH_STREAM_PORT", &port)];
        with.extend_from_slice(extra);
        let env = env_of(&world, &with);
        Made {
            world,
            env,
            ports,
            kubeconfig: reports,
        }
    }

    fn begin(&self, ports: &[&str], kinds: &[(&str, &str)]) -> Term {
        forwards::begin(&self.env, ports, kinds, false, |_| {})
    }

    async fn reconnect(&self, name: &str) -> (i32, String, String) {
        forwards::reconnect(&self.env, name).await
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.world.state(&format!("session/{name}"))).expect(name)
    }

    fn session(&self) -> Value {
        self.world.session().expect("a session")
    }
}

fn row(err: &str, status: &str, name: &str) -> String {
    rows(err, "fwd", status, name)
}

fn hidden_from(text: &str) {
    for part in HIDDEN {
        assert!(!text.contains(part), "{part} in {text}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_of_the_four_forms_opens_its_port_and_the_agent_sees_none() {
    let made = Made::new(&[], |_, _, _, _| {});
    let names = ["cache-route", "orders", "billing", "reports", "reports-api"];
    let run = made.begin(&names, &[]);
    run.begun().await;
    let err = run.err.text();
    assert!(!err.contains("SKIPPED") && !err.contains("not picked"), "{err}");
    let at = |i: usize| format!("127.0.0.1:{}", made.ports[i]);
    assert_eq!(row(&err, "UP", "cache-route"), format!("the cache {}", at(0)));
    assert_eq!(row(&err, "UP", "orders"), at(1));
    assert_eq!(row(&err, "UP", "billing"), at(2));
    assert_eq!(row(&err, "UP", "reports"), format!("the reports page {}", at(3)));
    assert_eq!(row(&err, "UP", "reports-api"), at(4));
    // No row of a target: neither the ssh target nor the cluster of the ports was picked.
    assert!(
        !err.lines().any(|l| l.starts_with("ssh ") || l.starts_with("kube ")),
        "{err}"
    );
    for port in &made.ports[..5] {
        assert_eq!(ping(*port), "PONG\n", "port {port}");
    }
    // The two entries of one kubeconfig share one cluster: one proxy of the forwards, one tunnel.
    assert_eq!(
        leftovers(&made.env),
        [
            "fwd-k8s-dev.pid",
            "fwd-reports.pid",
            "kfw-k8s-dev",
            "kfw-reports",
            "tun-reports"
        ]
    );
    hidden_from(&err);
    let log = js::stringify(&Value::Array(made.world.log()));
    hidden_from(&log);
    assert!(forwards::openings(&made.world, "k8s-dev").is_empty());
    assert!(forwards::openings(&made.world, "web1").is_empty());
    // The proxy of the agent is not open.
    assert!(forwards::ask(made.ports[6], b"PING\n").is_err());

    let session = made.session();
    assert_eq!(session["targets"], json!([]));
    let listed: Vec<String> = session["forwards"]
        .as_array()
        .expect("forwards")
        .iter()
        .map(|f| js::to_text(&f["name"]))
        .collect();
    assert_eq!(listed, names);
    let mut sent: Vec<i64> = session["forwardPorts"]
        .as_array()
        .expect("ports")
        .iter()
        .filter_map(Value::as_i64)
        .collect();
    let mut all: Vec<i64> = made.ports[..6].iter().map(|p| i64::from(*p)).collect();
    sent.sort_unstable();
    all.sort_unstable();
    assert_eq!(sent, all);
    let list = agent::call(&made.env, "list_targets", json!({})).await.text;
    for text in [made.file("kubeconfig"), made.file("AGENT.md"), list] {
        for name in names.iter().chain(&["k8s-dev", "web1"]) {
            assert!(!text.contains(name), "{name} in {text}");
        }
        hidden_from(&text);
    }
    hidden_from(&js::stringify(&session));
    let pids = made.world.folder.pids();
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(leftovers(&made.env).is_empty());
    for pid in pids {
        assert!(gone(pid), "ssh {pid} is left");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_killed_run_left_of_a_new_cluster_is_closed_and_the_reconnect_of_its_port_opens_it_again() {
    let mut made = Made::new(&[], |_, _, _, _| {});
    let ssh_log = made.world.folder.at("tunnel.log");
    made.env.insert("KSPROXY_FAKE_SSH_LOG".into(), ssh_log.clone());
    // Each open of the tunnel of the new cluster, as whether it may ask a question.
    let tunnel_opens = || -> Vec<bool> {
        let text = std::fs::read_to_string(&ssh_log).unwrap_or_default();
        text.lines()
            .filter_map(|line| js::parse(line).ok())
            .filter_map(|argv| {
                let words: Vec<String> = argv.as_array()?.iter().map(js::to_text).collect();
                let tunnel =
                    words.iter().any(|w| w == "-M") && words.iter().any(|w| w.ends_with("bastion2.example.com"));
                tunnel.then(|| words.iter().any(|w| w == "BatchMode=yes"))
            })
            .collect()
    };
    // A killed run left the proxy of the forwards of the new cluster.
    let target = json!({"name": "reports", "kubeconfig": made.kubeconfig});
    let place = ksp_kube::forward::Place {
        namespace: "reports".into(),
        service: "reports".into(),
        pod: None,
        port: 8080,
    };
    let folder = made.world.folder.at("left");
    ksp_base::paths::ensure_dir(&folder).expect("a folder");
    let options = ksp_kube::forward::ForwardOptions {
        session_dir: folder,
        own_tunnel: false,
        version: false,
        start_ms: 30000,
        stop: tokio::sync::watch::channel(false).1,
        again: false,
        password: None,
        keys: None,
    };
    let ssh: Arc<dyn ksp_base::traits::SshConnections> = Arc::new(ksp_ssh::master::Masters);
    let target = target.as_object().expect("a target");
    let left = ksp_kube::forward::open_forward(target, &[place], &options, &ssh, &made.env).await;
    let handle = left.handle.unwrap_or_else(|| panic!("{}", left.error));
    let stale = forward_pid(&made.env, "reports");
    // Never dropped: the run that made it was killed.
    std::mem::forget(handle);

    let run = made.begin(&["reports"], &[]);
    run.begun().await;
    let said = format!("{}{}", run.out.text(), run.err.text());
    assert!(
        said.contains("closed 1 proxy process(es) left by an earlier run"),
        "{said}"
    );
    run.until("the old proxy to be gone", |_| gone(stale)).await;
    assert_eq!(ping(made.ports[3]), "PONG\n");
    kill(forward_pid(&made.env, "reports"));
    let down = "its cluster does not answer: if it stays down, run ksproxy reconnect reports or ksproxy start again";
    run.until("the DOWN line", |t| t.err.text().contains(down)).await;
    let state = |s: &str| json!([{"name": "reports", "description": "the reports page", "state": s}]);
    assert_eq!(made.session()["forwards"], state("down"));
    assert_eq!(
        tunnel_opens(),
        [false],
        "the first open may ask, as start shows its line first"
    );
    let (code, out, err) = made.reconnect("reports").await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, format!("fwd reports UP on 127.0.0.1:{}\n", made.ports[3]));
    assert_eq!(
        tunnel_opens(),
        [false, true],
        "at a reconnect the ssh of its tunnel cannot ask"
    );
    assert_eq!(ping(made.ports[3]), "PONG\n");
    assert_eq!(made.session()["forwards"], state("up"));
    hidden_from(&run.err.text());
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(leftovers(&made.env).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redis_target_through_a_new_cluster_comes_back_with_a_reconnect_of_the_target() {
    const VAR: &str = "PFS_REDIS_PASSWORD";
    const PASSWORD: &str = "pw-N3W-CLU5TER-unmistakable";
    let redis = forwards::redis();
    let made = Made::new(&[(VAR, PASSWORD)], |inventory, api, _, reports| {
        inventory["portforwards"] =
            json!({"kubernetes": [{"name": "cache-new", "kubeconfig": reports, "to": "cache.billing.svc:6379"}]});
        inventory["redis"] = json!([{"name": "cache", "portforward": "cache-new", "passwordEnv": VAR,
            "allow": ["GET *", "PING"]}]);
        forwards::service_of(api, "billing", "cache", 6379);
        api["ports"]["6379"] = json!(redis);
    });
    let run = made.begin(&[], &[("redis", "cache")]);
    run.begun().await;
    let err = run.err.text();
    assert_eq!(rows(&err, "rds", "UP", "cache"), "2 rules");
    assert!(
        !err.contains("SKIPPED") && !err.contains("kube ") && !err.contains("move the service"),
        "{err}"
    );
    let opened = forwards::openings(&made.world, "cache");
    assert!(
        opened.len() == 1 && opened[0].ends_with(", through portforward cache-new"),
        "{opened:?}"
    );
    let mut agent_env = made.env.clone();
    agent_env.remove(VAR);
    let get = |key: &str| json!({"target": "cache", "command": format!("get {key}")});
    let answer = agent::call(&agent_env, "redis_command", get("k1")).await;
    assert_eq!(
        (answer.text.as_str(), answer.is_error),
        ("exit code: 0\n--- stdout ---\n\"value-of-k1\"", false)
    );
    let list = agent::call(&agent_env, "list_targets", json!({})).await.text;
    for text in [
        made.file("session.json"),
        made.file("AGENT.md"),
        list,
        answer.text,
        run.err.text(),
    ] {
        for part in ["cache-new", "reports.yaml", "kfw-", PASSWORD] {
            assert!(!text.contains(part), "{part} in {text}");
        }
    }
    // The cluster goes: the target is down with the reconnect of the target, which opens the cluster again.
    kill(forward_pid(&made.env, "cache-new"));
    let down = "its cluster does not answer: if it stays down, run ksproxy reconnect cache or ksproxy start again";
    run.until("the DOWN line", |t| t.err.text().contains(down)).await;
    let (code, out, err) = made.reconnect("cache").await;
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("rds cache UP"), "{out}");
    let back = agent::call(&agent_env, "redis_command", get("k2")).await;
    assert!(!back.is_error, "{}", back.text);
    assert_eq!(run.stop().await.0, Ok(0));
    assert!(leftovers(&made.env).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_port_and_a_tunnel_port_that_another_project_names_are_skipped_with_the_reason() {
    let made = Made::new(&[], |_, _, _, _| {});
    project(
        &made.world,
        "ops",
        &json!({"portforwards": {"kubernetes": [{"tunnel": {"localPort": made.ports[5]}}],
            "ssh": [{"localPort": made.ports[1]}]}}),
    );
    let run = made.begin(&["orders", "reports", "cache-route"], &[]);
    run.begun().await;
    let err = run.err.text();
    let used = |i: usize| {
        format!(
            "port {} is also used by project ops; give each project its own port",
            made.ports[i]
        )
    };
    assert_eq!(row(&err, "SKIPPED", "orders"), used(1));
    assert_eq!(
        row(&err, "SKIPPED", "reports"),
        format!("the reports page the forwards of reports: {}", used(5))
    );
    row(&err, "UP", "cache-route");
    assert!(!leftovers(&made.env).iter().any(|n| n.contains("reports")));
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_of_a_port_reads_the_ports_of_the_other_projects_again() {
    let made = Made::new(&[], |_, _, _, _| {});
    let run = made.begin(&["orders"], &[]);
    run.begun().await;
    row(&run.err.text(), "UP", "orders");
    project(
        &made.world,
        "ops",
        &json!({"portforwards": {"ssh": [{"localPort": made.ports[1]}]}}),
    );
    let (code, out, _) = made.reconnect("orders").await;
    assert_eq!(code, 1, "{out}");
    assert_eq!(
        out,
        format!(
            "fwd orders SKIPPED port {} is also used by project ops; give each project its own port\n",
            made.ports[1]
        )
    );
    assert_eq!(run.stop().await.0, Ok(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_cluster_that_answers_keeps_its_tunnel_and_one_that_is_gone_reads_the_ports_again() {
    let made = Made::new(&[], |_, _, _, _| {});
    let run = made.begin(&["reports"], &[]);
    run.begun().await;
    row(&run.err.text(), "UP", "reports");
    project(
        &made.world,
        "ops",
        &json!({"kubernetes": [{"tunnel": {"localPort": made.ports[5]}}]}),
    );
    let (code, out, _) = made.reconnect("reports").await;
    assert_eq!(code, 0, "{out}");
    assert_eq!(out, format!("fwd reports UP on 127.0.0.1:{}\n", made.ports[3]));
    kill(forward_pid(&made.env, "reports"));
    run.until("the DOWN line", |t| {
        t.err.text().lines().any(|l| {
            let words: Vec<&str> = l.split(' ').filter(|w| !w.is_empty()).collect();
            words.windows(3).any(|w| w == ["fwd", "reports", "DOWN"])
        })
    })
    .await;
    let (code, out, _) = made.reconnect("reports").await;
    assert_eq!(code, 1, "{out}");
    assert_eq!(
        out,
        format!(
            "fwd reports SKIPPED the forwards of reports: port {} is also used by project ops; give each project its own port\n",
            made.ports[5]
        )
    );
    assert_eq!(run.stop().await.0, Ok(0));
}
