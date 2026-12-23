//! The routes of a run (`ksp_start::routes`).

#[path = "support/fake.rs"]
mod fake;

use std::sync::{Arc, Mutex};

use fake::Folder;
use ksp_base::password_login::{Found, NotFound};
use ksp_base::{Env, Object, paths};
use ksp_inventory::inventory::{Inventory, validate_inventory};
use ksp_kube::routes::{Cluster, ClusterOf, Passwords};
use ksp_start::routes::{
    Logins, RouteList, Routes, RoutesSetup, check_route_sockets, clusters_of, first_server_label, open_first_servers,
    route_masters, route_text, routes_of,
};
use ksp_start::targets::Selection;
use serde_json::{Value, json};

fn object(value: Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn inventory_of(raw: &Value) -> Inventory {
    validate_inventory(raw, &ksp_kinds::all()).expect("a valid inventory")
}

fn with_tunnels() -> Inventory {
    inventory_of(&json!({ "targets": {
        "postgres": [
            { "name": "db1", "database": "app", "user": "app", "allow": ["select"], "credentials": { "password": { "from": "env", "key": "DB_PASSWORD" } },
              "host": "10.0.0.5", "tunnel": { "host": "bastion1" } },
            { "name": "db2", "database": "app", "user": "app", "allow": ["select"], "credentials": { "password": { "from": "env", "key": "DB_PASSWORD" } },
              "host": "10.0.0.6", "tunnel": { "host": "bastion1", "jumps": ["ssh user@192.0.2.10"] } }
        ],
        "ssh": [{ "name": "web1", "host": "web1.example.com", "allow": ["uptime"] }]
    } }))
}

fn selection_of(inventory: &Inventory) -> Selection {
    let kinds = ksp_kinds::all();
    let mut selection = Selection::default();
    for kind in kinds.iter() {
        let key = kind.names().key;
        let list = inventory.targets().get(key).and_then(Value::as_array);
        for target in list.into_iter().flatten().filter_map(Value::as_object) {
            selection
                .targets
                .push((kinds.shared(key).expect("the kind"), target.clone()));
        }
    }
    selection
}

fn route_of(host: &str, extra: Value) -> Object {
    let mut route = object(json!({ "host": host, "jumps": [] }));
    route.extend(object(extra));
    route
}

fn no_cluster() -> ClusterOf {
    Arc::new(|_, _| Cluster {
        target: Object::new(),
        open: false,
        own: false,
        problem: None,
    })
}

fn setup(env: Env, folder: &Folder, routes: RouteList, logins: Option<Arc<Logins>>) -> Routes {
    paths::ensure_dir(&paths::socket_dir(&env).expect("a folder")).expect("made");
    route_masters(RoutesSetup {
        env,
        session_dir: folder.at("session"),
        logins,
        routes,
        cluster: no_cluster(),
        stop: None,
        own_tunnel: false,
        start_ms: None,
    })
}

#[test]
fn routes_of_gives_the_route_of_each_selected_target_that_has_one_in_the_order_start_opens_them() {
    let inventory = with_tunnels();
    let kinds = ksp_kinds::all();
    let routes = routes_of(&kinds, &inventory, &selection_of(&inventory));
    let keys: Vec<&str> = routes.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, ["postgres:db1", "postgres:db2"]);
    assert_eq!(routes[0].1["host"], "bastion1");
    assert!(clusters_of(&inventory, &routes).is_empty());
}

#[test]
fn the_texts_of_a_route_and_the_label_of_a_first_server() {
    assert_eq!(route_text(&route_of("bastion1", json!({}))), "through bastion1");
    assert_eq!(
        route_text(&route_of("bastion1", json!({ "jumps": ["a"] }))),
        "through bastion1, then 1 jump"
    );
    assert_eq!(
        route_text(&route_of("bastion1", json!({ "jumps": ["a", "b"] }))),
        "through bastion1, then 2 jumps"
    );
    assert_eq!(
        route_text(&route_of("bastion1", json!({ "forward": "db-port" }))),
        "through portforward db-port"
    );
    assert_eq!(first_server_label("postgres:db1"), "the tunnel of db1");
    assert_eq!(first_server_label("portforward:db-port"), "portforward db-port");
}

#[test]
fn check_route_sockets_checks_the_socket_of_every_first_server_before_anything_opens() {
    let folder = Folder::new();
    let env = folder.env_with_ssh();
    let routes: RouteList = vec![("postgres:db1".into(), route_of("bastion1", json!({})))];
    let masters = setup(env.clone(), &folder, routes.clone(), None);
    assert_eq!(check_route_sockets(&routes, &masters), Ok(()));
    // A state folder whose socket paths are too long for the system.
    let mut long = env;
    long.insert("KSPROXY_STATE_DIR".into(), folder.at(&"x".repeat(120)));
    let masters = setup(long, &folder, routes.clone(), None);
    let error = check_route_sockets(&routes, &masters).expect_err("too long");
    assert!(error.contains("socket path"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn open_first_servers_opens_each_first_server_once_in_order_and_stops_when_asked() {
    let folder = Folder::new();
    let env = folder.env_with_ssh();
    let routes: RouteList = vec![
        ("postgres:db1".into(), route_of("bastion1", json!({}))),
        ("postgres:db2".into(), route_of("bastion1", json!({}))),
        ("postgres:db3".into(), route_of("bastion2", json!({}))),
        (
            "postgres:db4".into(),
            route_of("kubernetes:k1", json!({ "kubernetes": "k1" })),
        ),
    ];
    let masters = setup(env, &folder, routes.clone(), None);
    open_first_servers(&routes, &masters, &|| false).await;
    let opened = || {
        let log = folder.read("ssh.log");
        let hosts = log.lines().filter(|line| line.starts_with("-M|"));
        hosts
            .filter_map(|line| line.trim_end_matches('|').rsplit('|').next())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(opened(), ["bastion1", "bastion2"]);
    masters.close_all().await;

    let folder = Folder::new();
    let env = folder.env_with_ssh();
    let masters = setup(env, &folder, routes.clone(), None);
    open_first_servers(&routes, &masters, &|| true).await;
    assert_eq!(folder.read("ssh.log"), "");
    masters.close_all().await;
}

type Said = Arc<Mutex<Vec<(String, String)>>>;

fn logins(said: &Said, lookup: bool) -> Logins {
    let into = said.clone();
    Logins {
        lookup: lookup.then(|| {
            Arc::new(|name: &str, label: &str| {
                let found = Found {
                    value: format!("{name} for {label}"),
                    from: "env".to_owned(),
                };
                Box::pin(async move { Ok::<_, NotFound>(found) }) as ksp_base::traits::Boxed<'static, _>
            }) as ksp_start::routes::LoginLookup
        }),
        remember: None,
        private_files: None,
        askpass: Arc::new(|| None),
        say: Arc::new(move |line: &str, label: &str| {
            into.lock().expect("a lock").push((line.to_owned(), label.to_owned()));
        }),
        stopped: Arc::new(|| true),
    }
}

#[tokio::test]
async fn the_logins_pass_every_question_and_line_on() {
    let said = Said::default();
    let both = logins(&said, true);
    let got = ksp_ssh::shared::Access::lookup(&both, "B1_PASSWORD", "the tunnel of db1").await;
    assert_eq!(
        got.map(|found| found.value).ok(),
        Some("B1_PASSWORD for the tunnel of db1".to_owned())
    );
    let got = ksp_kube::routes::Access::lookup(&both, "B1_PASSWORD", "k1").await;
    assert_eq!(got.map(|found| found.value).ok(), Some("B1_PASSWORD for k1".to_owned()));
    ksp_ssh::shared::Access::say(&both, "one", "a");
    ksp_kube::routes::Access::say(&both, "two", "b");
    assert_eq!(said.lock().expect("a lock").len(), 2);
    assert!(ksp_ssh::shared::Passwords::askpass(&both).is_none());
    assert!(Passwords::askpass(&both).is_none());
    assert!(ksp_ssh::shared::Passwords::private_files(&both).is_none());
    assert!(Passwords::private_files(&both).is_none());
    assert!(ksp_ssh::shared::Passwords::stopped(&both));
    // Without a store to write to, nothing is remembered.
    ksp_ssh::shared::Passwords::remember(&both, &["B1_PASSWORD".to_owned()]).await;
    Passwords::remember(&both, &["B1_PASSWORD".to_owned()]).await;

    // Without a lookup no value is found, and the reason names the variable.
    let none = logins(&said, false);
    let got = ksp_ssh::shared::Access::lookup(&none, "B1_PASSWORD", "x").await;
    let Err(not) = got else { panic!("nothing is looked up") };
    assert!(not.error.contains("B1_PASSWORD"), "{}", not.error);
}
