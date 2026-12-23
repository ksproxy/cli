//! The cases of test/projects-hints.test.js, projects-secrets.test.js and projects-ports.test.js that run `start`.
//!
//! Not here: the cases of `ksproxy check` and of the usage, which are of the part commands (the `check` lines inside the
//! cases that are here too), and the cases of the functions that read the other inventory files, which are those of the
//! parts inventory and base.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kubectl_rows.rs"]
mod kubectl;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::net::TcpStream;
use std::time::Duration;

use ksp_base::{Env, js, paths};
use ksp_start::start::{Host, StartOptions};
use serde_json::{Value, json};

use said_support::*;
use session::{Running, World};
use term::project;

const HOLDS: &str = "folder contains a file that ksproxy keeps from local targets (a kubeconfig, key, CA or client file named in an inventory, or the --tls-key file of ksproxy expose)";

fn made() -> World {
    let mut world = world(json!({}));
    echo_ssh(&mut world);
    let mut env = world.env.clone();
    kubectl::with_kubectl(&world.folder, &mut env);
    // No health round runs during these tests.
    env.insert("KSPROXY_HEALTH_MS".into(), "60000".into());
    world.env = env;
    world
}

// The inventory of this project; None is the default.
fn write(world: &World, name: Option<&str>, inventory: &Value) {
    match name {
        Some(name) => project(world, name, inventory),
        None => std::fs::write(world.folder.at("c/inventory.json"), js::stringify(inventory)).expect("written"),
    }
}

fn file_of(world: &World, name: Option<&str>) -> String {
    match name {
        Some(name) => world.folder.at(&format!("c/projects/{name}.json")),
        None => world.folder.at("c/inventory.json"),
    }
}

fn write_raw(world: &World, name: &str, text: &str) {
    std::fs::create_dir_all(world.folder.at("c/projects")).expect("the folder");
    std::fs::write(file_of(world, Some(name)), text).expect("written");
}

fn env_of(world: &World, name: Option<&str>) -> Env {
    paths::with_project(&world.env, name)
}

fn start(world: &World, name: Option<&str>) -> Running {
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    session::run(&env_of(world, name), options, |host: &mut Host| {
        host.limits.follow = Duration::from_millis(50);
    })
}

async fn started(world: &World, name: Option<&str>) -> Running {
    let run = start(world, name);
    run.ready().await;
    run
}

async fn stop(run: Running) {
    let (code, _, err) = run.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}

fn skipped(run: &Running) -> Vec<String> {
    let mut lines = rows(&run.err.text());
    lines.retain(|line| line.contains("SKIPPED"));
    lines
}

fn session_of(world: &World, name: Option<&str>) -> Value {
    let dir = paths::session_dir(&env_of(world, name)).expect("the folder");
    let text = std::fs::read_to_string(format!("{dir}/session.json")).expect("the session");
    js::parse(&text).expect("JSON")
}

fn states(world: &World, name: Option<&str>) -> Vec<String> {
    let session = session_of(world, name);
    let of = |t: &Value| [&t["kind"], &t["name"], &t["state"]].map(js::to_text).join(":");
    session["targets"].as_array().expect("targets").iter().map(of).collect()
}

async fn exec(world: &World, name: Option<&str>, target: &str, command: &str) -> (bool, String) {
    let args = json!({"target": target, "command": command});
    call(&env_of(world, name), &ksp_kinds::all(), "local_exec", args).await
}

fn folder(world: &World, name: &str) -> String {
    let folder = world.folder.at(name);
    std::fs::create_dir_all(&folder).expect("the folder");
    folder
}

fn local(name: &str, cwd: &str) -> Value {
    json!({"name": name, "cwd": cwd, "allow": ["cat *", "cat deploy/ops-agent.yaml"]})
}

// --- test/projects-hints.test.js ---

#[tokio::test(flavor = "multi_thread")]
async fn a_call_of_a_project_whose_folder_is_no_longer_acceptable_names_the_check_command_of_that_project() {
    let world = made();
    let proj = folder(&world, "proj");
    std::fs::write(format!("{proj}/a.txt"), "a\n").expect("written");
    let inventory = json!({"local": [local("infra", &proj)]});
    write(&world, None, &inventory);
    write(&world, Some("shop"), &inventory);
    let runs = [
        (None, started(&world, None).await),
        (Some("shop"), started(&world, Some("shop")).await),
    ];
    // The folder is now a link to the filesystem root, which is too broad.
    std::fs::rename(&proj, format!("{proj}-old")).expect("renamed");
    std::os::unix::fs::symlink("/", &proj).expect("a link");
    for (name, run) in runs {
        let (failed, text) = exec(&world, name, "infra", "cat a.txt").await;
        assert!(failed, "{text}");
        let command = match name {
            None => "ksproxy check local infra",
            Some(_) => "ksproxy check --project shop local infra",
        };
        let want =
            format!("REFUSED (local infra): this target's folder is not acceptable; ask the user to run \"{command}\"");
        assert!(text.starts_with(&want), "{text}");
        stop(run).await;
    }
}

// --- test/projects-secrets.test.js ---

struct Held {
    world: World,
    repo: String,
    kubeconfig: String,
    client: String,
    elsewhere: String,
}

// A repo folder that holds the kubeconfig of ops and the Kafka client file of the default inventory.
fn held() -> Held {
    let world = made();
    let repo = folder(&world, "repo");
    folder(&world, "repo/deploy");
    let kubeconfig = format!("{repo}/deploy/ops-agent.yaml");
    std::fs::write(&kubeconfig, "token: OPS-MADE-UP-TOKEN-0000\n").expect("written");
    let client = format!("{repo}/deploy/client.properties");
    std::fs::write(&client, "sasl.password=MADE-UP-0000\n").expect("written");
    let elsewhere = folder(&world, "elsewhere");
    std::fs::write(format!("{elsewhere}/a.txt"), "a\n").expect("written");
    Held {
        world,
        repo,
        kubeconfig,
        client,
        elsewhere,
    }
}

fn ssh_web1() -> Value {
    json!({"name": "web1", "host": "web1.example.com", "allow": ["uptime"]})
}

impl Held {
    fn kafka(&self) -> Value {
        json!({"name": "events", "bootstrap": "kafka1.example:9093", "clientConfig": self.client,
            "allow": ["topics --list"]})
    }

    fn lab(&self) -> Value {
        json!({"name": "lab", "kubeconfig": self.kubeconfig, "proxyPort": free_port(), "allow": ["get ..."]})
    }
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    listener.local_addr().expect("a port").port()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_target_never_opens_on_a_folder_that_holds_a_file_another_inventory_file_names() {
    let held = held();
    let world = &held.world;
    write(world, None, &json!({"ssh": [ssh_web1()], "kafka": [held.kafka()]}));
    write(world, Some("ops"), &json!({"kubernetes": [held.lab()]}));
    write(
        world,
        Some("shop"),
        &json!({"ssh": [ssh_web1()], "local": [local("infra", &held.repo)]}),
    );
    let refused_folder = [format!("loc SKIPPED infra {HOLDS}")];

    let shop = started(world, Some("shop")).await;
    assert_eq!(skipped(&shop), refused_folder);
    let (failed, text) = exec(world, Some("shop"), "infra", "cat deploy/ops-agent.yaml").await;
    assert!(failed && !text.contains("OPS-MADE-UP-TOKEN"), "{text}");
    stop(shop).await;

    // The Kafka client file of the default inventory alone keeps the folder closed too.
    write(world, Some("ops"), &json!({"ssh": [ssh_web1()]}));
    let again = started(world, Some("shop")).await;
    assert_eq!(skipped(&again), refused_folder);
    stop(again).await;

    // And the other way round: the default start never opens a folder that holds a file a project file names.
    write(
        world,
        None,
        &json!({"ssh": [ssh_web1()], "local": [local("infra", &held.repo)]}),
    );
    write(world, Some("ops"), &json!({"kafka": [held.kafka()]}));
    let own = started(world, None).await;
    assert_eq!(skipped(&own), refused_folder);
    stop(own).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_session_of_a_local_target_records_the_files_that_every_inventory_file_names() {
    let held = held();
    let world = &held.world;
    write(world, None, &json!({"kafka": [held.kafka()]}));
    write(world, Some("ops"), &json!({"kubernetes": [held.lab()]}));
    write(
        world,
        Some("shop"),
        &json!({"local": [local("infra", &held.elsewhere)]}),
    );
    let shop = started(world, Some("shop")).await;
    let session = session_of(world, Some("shop"));
    let protected: Vec<String> = session["targets"][0]["protected"]
        .as_array()
        .expect("a list")
        .iter()
        .map(js::to_text)
        .collect();
    assert!(protected.contains(&held.kubeconfig), "{protected:?}");
    assert!(protected.contains(&held.client), "{protected:?}");
    let ok = exec(world, Some("shop"), "infra", "cat a.txt").await;
    assert_eq!(ok, (false, "exit code: 0\n--- stdout ---\na".to_owned()));
    stop(shop).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_inventory_file_that_cannot_be_read_skips_every_local_target_of_this_start() {
    let held = held();
    let world = &held.world;
    write(
        world,
        Some("shop"),
        &json!({"ssh": [ssh_web1()], "local": [local("infra", &held.elsewhere), local("docs", &held.repo)]}),
    );
    std::fs::remove_file(file_of(world, None)).expect("removed");
    // A text that is not JSON gives no reason; a folder is not a regular file, and the refusal says so.
    for not_json in [true, false] {
        let problem = if not_json {
            write_raw(world, "ops", "{\"kubernetes\": [");
            format!("{} to protect the files it names", file_of(world, Some("ops")))
        } else {
            std::fs::remove_file(file_of(world, Some("ops"))).expect("removed");
            std::fs::create_dir_all(file_of(world, None)).expect("the folder");
            format!(
                "{} to protect the files it names: is not a regular file",
                file_of(world, None)
            )
        };
        let shop = started(world, Some("shop")).await;
        let message = format!("cannot read {problem}");
        assert_eq!(
            skipped(&shop),
            [
                format!("loc SKIPPED infra {message}"),
                format!("loc SKIPPED docs {message}")
            ]
        );
        stop(shop).await;
    }
}

// --- test/projects-ports.test.js ---

struct Ports {
    world: World,
    kubeconfig: String,
}

fn ports() -> Ports {
    let world = made();
    let kubeconfig = world.folder.at("kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("a kubeconfig");
    Ports { world, kubeconfig }
}

fn web_of(who: &str) -> Value {
    json!({"name": "web1", "host": format!("web1.{who}.example"), "allow": ["uptime"]})
}

impl Ports {
    fn cluster(&self, name: &str, port: u16) -> Value {
        json!({"name": name, "kubeconfig": self.kubeconfig, "proxyPort": port, "allow": ["get ..."]})
    }

    fn tunnelled(&self, name: &str, port: u16, local_port: u16) -> Value {
        let mut cluster = self.cluster(name, port);
        cluster["tunnel"] = json!({"host": "bastion1", "localPort": local_port, "remote": "127.0.0.1:6443"});
        cluster
    }

    fn proxy_file(&self, name: Option<&str>) -> String {
        let folder = paths::socket_dir(&env_of(&self.world, name)).expect("the folder");
        format!("{folder}/kube-lab.pid")
    }

    fn has_proxy(&self, name: Option<&str>) -> bool {
        std::fs::metadata(self.proxy_file(name)).is_ok()
    }
}

fn listening(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).is_ok()
}

fn also_used(target: &str, port: u16, by: &str) -> String {
    format!("kube SKIPPED {target} port {port} is also used by project {by}; give each project its own port")
}

#[tokio::test(flavor = "multi_thread")]
async fn two_projects_that_name_one_proxy_port_started_at_the_same_moment_open_neither_cluster() {
    let made = ports();
    let world = &made.world;
    let port = free_port();
    for who in ["shop", "ops"] {
        let inventory = json!({"ssh": [web_of(who)], "kubernetes": [made.cluster("lab", port)]});
        write(world, Some(who), &inventory);
    }
    let (shop, ops) = (start(world, Some("shop")), start(world, Some("ops")));
    shop.ready().await;
    ops.ready().await;
    assert_eq!(skipped(&shop), [also_used("lab", port, "ops")]);
    assert_eq!(skipped(&ops), [also_used("lab", port, "shop")]);
    for who in ["shop", "ops"] {
        assert_eq!(states(world, Some(who)), ["ssh:web1:up"]);
        assert!(!made.has_proxy(Some(who)), "{who} never started a proxy");
    }
    assert!(!listening(port));
    stop(shop).await;
    stop(ops).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn after_the_proxy_of_a_running_project_died_another_project_with_that_port_is_refused() {
    let made = ports();
    let world = &made.world;
    let port = free_port();
    let shop_has = json!({"ssh": [web_of("shop")], "kubernetes": [made.cluster("lab", port)]});
    write(world, Some("shop"), &shop_has);
    let shop = started(world, Some("shop")).await;
    assert_eq!(states(world, Some("shop")), ["ssh:web1:up", "kubernetes:lab:up"]);
    let text = std::fs::read_to_string(made.proxy_file(Some("shop"))).expect("the pid file");
    let proxy = js::parse(&text).expect("JSON")["pid"].as_i64().expect("a pid");
    let proxy = i32::try_from(proxy).expect("a pid");
    // SAFETY: the pid is that of the proxy that this start made a moment ago.
    unsafe { libc::kill(proxy, libc::SIGKILL) };
    until("the port of the dead proxy to be free", || !listening(port)).await;

    let ops_has = json!({"ssh": [web_of("ops")], "kubernetes": [made.cluster("lab", port)]});
    write(world, Some("ops"), &ops_has);
    let ops = started(world, Some("ops")).await;
    assert_eq!(skipped(&ops), [also_used("lab", port, "shop")]);
    assert!(!made.has_proxy(Some("ops")));
    stop(ops).await;

    // The file of shop no longer names the port, as when it was edited after shop started: its live session still does.
    write(world, Some("shop"), &json!({"ssh": [web_of("shop")]}));
    let ops = started(world, Some("ops")).await;
    assert_eq!(skipped(&ops), [also_used("lab", port, "shop")]);
    assert!(!made.has_proxy(Some("ops")));
    assert!(!listening(port), "nothing answers on the port");
    let (_, listed) = call(
        &env_of(world, Some("shop")),
        &ksp_kinds::all(),
        "list_targets",
        json!({}),
    )
    .await;
    let listed = js::parse(&listed).expect("JSON");
    let shown: Vec<String> = listed["targets"]
        .as_array()
        .expect("targets")
        .iter()
        .map(|t| format!("{} {}", js::to_text(&t["name"]), js::to_text(&t["state"])))
        .collect();
    assert_eq!(shown, ["web1 up", "lab down"]);
    stop(ops).await;
    stop(shop).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_port_named_in_another_file_is_refused_the_same_way_in_both_directions() {
    let made = ports();
    let world = &made.world;
    let [a, b, c, d, e, f] = [(); 6].map(|()| free_port());
    let shop = json!({"kubernetes": [made.tunnelled("lab", a, b), made.tunnelled("lab2", d, e)]});
    write(world, Some("shop"), &shop);
    let ops = json!({"ssh": [web_of("ops")],
        "kubernetes": [made.tunnelled("lab", c, b), made.cluster("lab2", e), made.cluster("lab3", f)]});
    write(world, Some("ops"), &ops);
    let run = started(world, Some("ops")).await;
    assert_eq!(
        skipped(&run),
        [also_used("lab", b, "shop"), also_used("lab2", e, "shop")]
    );
    assert_eq!(states(world, Some("ops")), ["ssh:web1:up", "kubernetes:lab3:up"]);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_inventory_file_that_cannot_be_read_refuses_every_cluster_and_the_other_targets_open() {
    let made = ports();
    let world = &made.world;
    let (port, other) = (free_port(), free_port());
    let shop = json!({"ssh": [web_of("shop")], "kubernetes": [made.cluster("lab", port), made.cluster("lab2", other)]});
    write(world, Some("shop"), &shop);
    let ops = file_of(world, Some("ops"));
    let cannot = |name: &str, problem: &str| format!("kube SKIPPED {name} cannot read {problem}");
    // A folder is not a regular file, and the refusal says so; a text that is not JSON gives no reason.
    for case in 0..3 {
        let problem = match case {
            0 => {
                std::fs::create_dir_all(&ops).expect("the folder");
                format!("{ops} to check its ports: is not a regular file")
            }
            1 => {
                std::fs::remove_dir(&ops).expect("removed");
                write_raw(world, "ops", "{\"kubernetes\": [");
                format!("{ops} to check its ports")
            }
            _ => {
                std::fs::remove_file(&ops).expect("removed");
                std::fs::write(file_of(world, None), "not json").expect("written");
                format!("{} to check its ports", file_of(world, None))
            }
        };
        let run = started(world, Some("shop")).await;
        assert_eq!(
            skipped(&run),
            [cannot("lab", &problem), cannot("lab2", &problem)],
            "{case}"
        );
        assert_eq!(states(world, Some("shop")), ["ssh:web1:up"]);
        assert!(!made.has_proxy(Some("shop")));
        stop(run).await;
    }
    // For the default start the projects folder itself is read: one that cannot be listed refuses its clusters too.
    let own = json!({"ssh": [web_of("default")], "kubernetes": [made.cluster("lab", port)]});
    write(world, None, &own);
    let folder = world.folder.at("c/projects");
    std::fs::remove_dir_all(&folder).expect("removed");
    std::os::unix::fs::symlink("projects", &folder).expect("a link");
    let run = started(world, None).await;
    assert_eq!(skipped(&run), [cannot("lab", &format!("{folder} to check its ports"))]);
    assert_eq!(states(world, None), ["ssh:web1:up"]);
    stop(run).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_default_user_with_one_inventory_file_opens_the_cluster_as_before() {
    let made = ports();
    let world = &made.world;
    let inventory = json!({"ssh": [web_of("default")], "kubernetes": [made.cluster("lab", free_port())]});
    write(world, None, &inventory);
    let run = started(world, None).await;
    assert_eq!(skipped(&run), Vec::<String>::new());
    assert_eq!(states(world, None), ["ssh:web1:up", "kubernetes:lab:up"]);
    stop(run).await;
    // A file named projects, where the folder would be, holds no project file.
    std::fs::write(world.folder.at("c/projects"), "").expect("written");
    let run = started(world, None).await;
    assert_eq!(skipped(&run), Vec::<String>::new());
    stop(run).await;
}
