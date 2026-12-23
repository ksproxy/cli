// test/portforward-inventory.test.js, the refusals of the section itself and of an entry, and
// test/portforward-texts.test.js. What needs the whole file is played again against Node in tests/replay.rs.

use super::*;
use ksp_base::Env;
use ksp_base::checks::ssh_connection;
use ksp_base::credentials::CredentialRefs;
use ksp_base::stand_ins::EchoKind;
use ksp_base::traits::{Boxed, Decided, Names, OpenCtx, OpenFailed, Opened, RecordCtx, Tool};
use ksp_base::{Object, js};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const KEYS: [&str; 4] = ["ssh", "kubernetes", "local", "postgres"];
const SSH_WAYS: &str = "either \"target\", the name of an ssh target of this file, or a new server: \"host\", with optional \"credentials\", \"options\" and \"jumps\"";
const KUBE_WAYS: &str = "either \"target\", the name of a kubernetes target of this file, or a new cluster: \"credentials\" with a \"kubeconfig\", and an optional \"tunnel\"";

fn object(value: Value) -> Object {
    value.as_object().cloned().unwrap()
}

fn kube() -> Value {
    json!({"name": "k8s-dev", "kubeconfig": "/home/me/.kube/dev.yaml", "proxyPort": 8011})
}

fn web() -> Value {
    json!({"name": "web1", "host": "deploy@web1.example.com"})
}

// A new entry: `base` with the fields of `more`; a field that is "-" is left out.
fn with(base: Value, more: Value) -> Value {
    let mut out = object(base);
    for (key, value) in object(more) {
        if value == "-" {
            out.shift_remove(&key);
        } else {
            out.insert(key, value);
        }
    }
    out.into()
}

fn ssh_forward() -> Value {
    json!({"name": "billing-pg", "to": "db1.example.com:5432", "host": "bastion1", "jumps": ["ssh ops@192.0.2.10"]})
}

fn plain() -> Value {
    json!({"name": "f", "to": "db1.example.com:5432", "host": "bastion1"})
}

fn via_web() -> Value {
    json!({"name": "cache-route", "target": "web1", "to": "192.0.2.30:6379"})
}

fn kube_forward() -> Value {
    json!({"name": "billing-k8s", "target": "k8s-dev", "to": "postgres.billing.svc:5432"})
}

fn new_kube() -> Value {
    json!({"name": "reports", "kubeconfig": "/home/me/.kube/reports.yaml", "to": "reports.reports.svc:8080",
        "localPort": 18080, "tunnel": {"host": "bastion2.example.com", "localPort": 16443, "remote": "127.0.0.1:6443"}})
}

// The section of a file whose targets are `lists`, settled against the connections of its ssh targets.
fn section(lists: Value, forwards: Value) -> Checked<Section<'static>> {
    // Kept for the life of the test program: the section points into it.
    let lists: &'static Object = Box::leak(Box::new(object(lists)));
    let held = held_by_targets(lists, &KEYS);
    let (mut names, mut ports) = (BTreeMap::new(), BTreeSet::new());
    let mut credentials = CredentialRefs::new(Vec::new());
    let mut section = check_section(Some(&forwards), &mut names, &mut ports, &held, &mut credentials)?;
    let ssh: Vec<Value> = lists
        .get("ssh")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|target| {
            let mut own = object(target.clone());
            own.shift_remove("name");
            let mut checked = object(json!({"name": target["name"]}));
            checked.extend(ssh_connection(&own, "ssh").unwrap());
            checked.into()
        })
        .collect();
    settle_forwards(&mut section, &ssh, &mut SharedRoutes::default())?;
    Ok(section)
}

fn refused(lists: Value, forwards: Value) -> String {
    match section(lists, forwards) {
        Err(error) => error.0,
        Ok(_) => panic!("was accepted"),
    }
}

fn both() -> Value {
    json!({"ssh": [web()], "kubernetes": [kube()]})
}

fn one_ssh(entry: Value) -> String {
    refused(both(), json!({"ssh": [entry]}))
}

fn one_kube(entry: Value) -> String {
    refused(both(), json!({"kubernetes": [entry]}))
}

#[test]
fn the_section_its_keys_and_its_lists() {
    let object = "inventory: portforwards: must be an object with the lists ssh and kubernetes";
    assert_eq!(refused(json!({}), json!([])), object);
    assert_eq!(refused(json!({}), json!(7)), object);
    assert_eq!(refused(json!({}), Value::Null), object);
    assert_eq!(
        refused(json!({}), json!({"http": []})),
        "inventory: portforwards: unknown key \"http\""
    );
    assert_eq!(
        refused(json!({}), json!({"ssh": {}})),
        "inventory: portforwards.ssh: must be an array"
    );
    assert_eq!(
        refused(json!({}), json!({"kubernetes": "x"})),
        "inventory: portforwards.kubernetes: must be an array"
    );
    for empty in [json!({}), json!({"ssh": [], "kubernetes": []})] {
        assert!(section(json!({}), empty).unwrap().entries.is_empty());
    }
}

#[test]
fn every_refusal_of_an_entry() {
    let ssh = |more: Value| one_ssh(with(ssh_forward(), more));
    let said = |text: &str| format!("portforwards.ssh \"billing-pg\": {text}");
    assert_eq!(one_ssh(json!(7)), "portforwards.ssh #0: must be an object");
    assert_eq!(one_kube(Value::Null), "portforwards.kubernetes #0: must be an object");
    assert_eq!(
        ssh(json!({"name": "Bad"})),
        "portforwards.ssh #0: name: must match /^[a-z0-9][a-z0-9-]{0,30}$/"
    );
    assert_eq!(ssh(json!({"port": 1})), said("unknown key \"port\""));
    assert_eq!(ssh(json!({"tunnel": {"host": "x"}})), said("unknown key \"tunnel\""));
    assert_eq!(
        one_kube(with(new_kube(), json!({"host": "x"}))),
        "portforwards.kubernetes \"reports\": unknown key \"host\""
    );
    assert_eq!(ssh(json!({"description": 1})), said("description: must be a string"));
    let address = "the service address must be host:port or [IPv6]:port";
    assert_eq!(ssh(json!({"to": "-"})), said(&format!("to: {address}")));
    assert_eq!(
        one_ssh(with(via_web(), json!({"to": "db1.example.com"}))),
        format!("portforwards.ssh \"cache-route\": to: {address}")
    );
    assert_eq!(
        ssh(json!({"to": "[2001:db8::5]:5432"})),
        said("to: an IPv6 service address cannot be used with jumps")
    );
    for (entry, name) in [
        (
            with(kube_forward(), json!({"to": "db1.example.com:5432"})),
            "billing-k8s",
        ),
        (with(new_kube(), json!({"to": "-"})), "reports"),
    ] {
        assert_eq!(
            one_kube(entry),
            format!("portforwards.kubernetes \"{name}\": to: {BAD_CLUSTER_TO}")
        );
    }
    let cache = |target: Value| one_ssh(with(via_web(), json!({"target": target})));
    let cluster = |target: Value| one_kube(with(kube_forward(), json!({"target": target})));
    let (c, k) = (
        "portforwards.ssh \"cache-route\": target:",
        "portforwards.kubernetes \"billing-k8s\": target:",
    );
    assert_eq!(
        cache(json!(3)),
        format!("{c} must be the name of an ssh target of this file")
    );
    assert_eq!(
        cluster(json!([])),
        format!("{k} must be the name of a kubernetes target of this file")
    );
    assert_eq!(
        cache(json!("web9")),
        format!("{c} there is no ssh target \"web9\" in this file")
    );
    assert_eq!(
        cluster(json!("k8s-prod")),
        format!("{k} there is no kubernetes target \"k8s-prod\" in this file")
    );
    assert_eq!(
        cache(json!("k8s-dev")),
        format!("{c} \"k8s-dev\" is not an ssh target: its kind is kubernetes")
    );
    assert_eq!(
        cluster(json!("web1")),
        format!("{k} \"web1\" is not a kubernetes target: its kind is ssh")
    );
    assert_eq!(
        refused(
            json!({"postgres": [{"name": "db"}]}),
            json!({"kubernetes": [with(kube_forward(), json!({"target": "db"}))]})
        ),
        format!("{k} \"db\" is not a kubernetes target: its kind is postgres")
    );
    // Another entry is no target.
    assert_eq!(
        refused(
            both(),
            json!({"ssh": [ssh_forward(), with(via_web(), json!({"target": "billing-pg"}))]})
        ),
        format!("{c} there is no ssh target \"billing-pg\" in this file")
    );
    for port in [
        json!(0),
        json!(1023),
        json!(65536),
        json!("3000"),
        json!(3000.5),
        Value::Null,
    ] {
        assert_eq!(
            ssh(json!({"localPort": port})),
            said("localPort: must be an integer between 1024 and 65535")
        );
    }
}

#[test]
fn one_way_of_exactly_two() {
    for field in ["host", "identityFile", "options", "jumps"] {
        let value = ssh_forward().get(field).cloned().unwrap_or(json!("x"));
        assert_eq!(
            one_ssh(with(via_web(), json!({field: value}))),
            format!("portforwards.ssh \"cache-route\": give one way, not both: {SSH_WAYS}")
        );
    }
    for field in ["kubeconfig", "tunnel"] {
        assert_eq!(
            one_kube(with(kube_forward(), json!({field: new_kube()[field]}))),
            format!("portforwards.kubernetes \"billing-k8s\": give one way, not both: {KUBE_WAYS}")
        );
    }
    assert_eq!(
        one_ssh(json!({"name": "f", "to": "db1.example.com:5432"})),
        format!("portforwards.ssh \"f\": needed: {SSH_WAYS}")
    );
    assert_eq!(
        one_kube(json!({"name": "f", "to": "a.b.svc:1", "localPort": 3000})),
        format!("portforwards.kubernetes \"f\": needed: {KUBE_WAYS}")
    );
    assert_eq!(
        one_ssh(json!({"name": "f", "to": "db1.example.com:5432", "jumps": ["ssh a@b"]})),
        "portforwards.ssh \"f\": host: must match /^[A-Za-z0-9][A-Za-z0-9._@-]*$/ (no leading \"-\")"
    );
    assert_eq!(
        one_kube(json!({"name": "f", "to": "a.b.svc:1", "tunnel": new_kube()["tunnel"]})),
        "portforwards.kubernetes \"f\": credentials.kubeconfig is needed: { from, key }"
    );
}

#[test]
fn the_fields_of_an_agent_are_refused_each_with_its_own_text() {
    let fields = [
        ("allow", json!(["uptime"])),
        ("block", json!(["rm"])),
        ("review", json!("r1")),
        ("init", json!(["true"])),
        ("manifestRoots", json!(["/srv"])),
        ("fileRoots", json!(["/srv"])),
        ("maxOutputKiB", json!(64)),
        ("allow", json!("any")),
    ];
    let none = "a port forward has no rules, since the agent cannot use it";
    for (key, value) in fields {
        assert_eq!(
            one_ssh(with(via_web(), json!({key: value}))),
            format!("portforwards.ssh \"cache-route\": {key}: {none}")
        );
        assert_eq!(
            one_kube(with(new_kube(), json!({key: value}))),
            format!("portforwards.kubernetes \"reports\": {key}: {none}")
        );
    }
    let port = "a port forward needs none, since no agent uses it";
    assert_eq!(
        one_kube(with(new_kube(), json!({"proxyPort": 18001}))),
        format!("portforwards.kubernetes \"reports\": proxyPort: {port}")
    );
    // Before any other key.
    assert_eq!(
        one_ssh(with(ssh_forward(), json!({"zzz": 1, "allow": []}))),
        format!("portforwards.ssh \"billing-pg\": allow: {none}")
    );
}

#[test]
fn one_set_of_names() {
    assert_eq!(
        refused(both(), json!({"ssh": [ssh_forward(), ssh_forward()]})),
        "portforwards.ssh \"billing-pg\": name: duplicate name"
    );
    assert_eq!(
        refused(
            both(),
            json!({"ssh": [ssh_forward()], "kubernetes": [with(new_kube(), json!({"name": "billing-pg"}))]})
        ),
        "portforwards.kubernetes \"billing-pg\": name: duplicate name: portforwards.ssh already has an entry of this name"
    );
    assert_eq!(
        one_ssh(with(ssh_forward(), json!({"name": "k8s-dev"}))),
        "portforwards.ssh \"k8s-dev\": name: duplicate name: \"kubernetes\" already has a target of this name"
    );
    assert_eq!(
        one_kube(with(new_kube(), json!({"name": "web1"}))),
        "portforwards.kubernetes \"web1\": name: duplicate name: \"ssh\" already has a target of this name"
    );
}

#[test]
fn local_ports_and_tunnel_ports_share_one_set_with_the_targets() {
    let used = |place: &str, port: u16| format!("{place}: port {port} is already used elsewhere in the inventory");
    let pg = "portforwards.ssh \"billing-pg\": localPort";
    let tunnel = "portforwards.kubernetes \"reports\": tunnel.localPort";
    let local = "portforwards.kubernetes \"reports\": localPort";
    let at = |port: u16| with(ssh_forward(), json!({"localPort": port}));
    assert_eq!(one_ssh(at(8011)), used(pg, 8011));
    let tunnelled = json!({"kubernetes": [with(kube(), json!({"tunnel": {"localPort": 16443}}))]});
    assert_eq!(refused(tunnelled.clone(), json!({"ssh": [at(16443)]})), used(pg, 16443));
    assert_eq!(
        refused(tunnelled, json!({"kubernetes": [new_kube()]})),
        used(tunnel, 16443)
    );
    assert_eq!(
        refused(
            json!({"kubernetes": [with(kube(), json!({"proxyPort": 18080}))]}),
            json!({"kubernetes": [new_kube()]})
        ),
        used(local, 18080)
    );
    assert_eq!(
        refused(json!({}), json!({"ssh": [at(16443)], "kubernetes": [new_kube()]})),
        used(tunnel, 16443)
    );
    assert_eq!(
        refused(
            json!({}),
            json!({"kubernetes": [with(new_kube(), json!({"localPort": 16443}))]})
        ),
        used(local, 16443)
    );
    assert_eq!(
        refused(
            json!({}),
            json!({"ssh": [at(3000), with(at(3000), json!({"name": "f2"}))]})
        ),
        used("portforwards.ssh \"f2\": localPort", 3000)
    );
    // A target that is no object, or has no port, leaves its refusal to its kind.
    for lists in [
        json!({"kubernetes": [7]}),
        json!({"kubernetes": [with(kube(), json!({"proxyPort": "-"}))]}),
    ] {
        assert!(section(lists, json!({"ssh": [at(3000)]})).is_ok());
    }
}

#[test]
fn two_new_entries_with_the_same_kubeconfig_share_one_cluster() {
    let second = with(
        new_kube(),
        json!({"name": "reports-ui", "to": "ui.reports.svc:80", "localPort": 18081,
            "kubeconfig": "/home/me/.kube/../.kube/reports.yaml"}),
    );
    let two = |first: Value, second: Value| json!({"kubernetes": [first, second]});
    let section_of = section(json!({}), two(new_kube(), second.clone())).unwrap();
    assert_eq!(section_of.clusters.len(), 1);
    let second_entry = &section_of.entries[1];
    let text = |object: &Option<Object>| object.clone().map(|object| js::stringify(&object.into()));
    assert_eq!(
        text(&Some(second_entry.route.clone())).unwrap(),
        r#"{"host":"kubernetes:reports","jumps":[]}"#
    );
    assert_eq!(
        text(&second_entry.cluster).unwrap(),
        r#"{"kubernetes":"reports","namespace":"reports","service":"ui","port":80}"#
    );
    assert_eq!(
        refused(
            json!({}),
            json!({"kubernetes": [new_kube(), second], "ssh": [with(ssh_forward(), json!({"localPort": 16443}))]})
        ),
        "portforwards.kubernetes \"reports\": tunnel.localPort: port 16443 is already used elsewhere in the inventory"
    );
    assert_eq!(
        refused(
            json!({}),
            two(new_kube(), with(second.clone(), json!({"localPort": 16443})))
        ),
        "portforwards.kubernetes \"reports-ui\": localPort: port 16443 is already used elsewhere in the inventory"
    );
    let differs = "portforwards.kubernetes \"reports-ui\": tunnel: must be the one of portforwards.kubernetes \"reports\", which has the same kubeconfig: they share one cluster";
    let tunnel = |more: Value| {
        with(
            second.clone(),
            json!({"tunnel": with(new_kube()["tunnel"].clone(), more)}),
        )
    };
    let none = |entry: Value| with(entry, json!({"tunnel": "-"}));
    for other in [
        tunnel(json!({"remote": "127.0.0.1:443"})),
        tunnel(json!({"localPort": 16444})),
        none(second.clone()),
    ] {
        assert_eq!(refused(json!({}), two(new_kube(), other)), differs);
    }
    assert_eq!(refused(json!({}), two(none(new_kube()), second.clone())), differs);
    let other = with(none(second), json!({"kubeconfig": "/home/me/.kube/other.yaml"}));
    assert_eq!(section(json!({}), two(new_kube(), other)).unwrap().clusters.len(), 2);
}

#[test]
fn a_new_cluster_with_the_kubeconfig_of_a_target_is_refused() {
    let said = "portforwards.kubernetes \"reports\": kubeconfig: it is the one of the kubernetes target \"k8s-dev\": write \"target\": \"k8s-dev\"";
    let same = with(
        new_kube(),
        json!({"kubeconfig": "/home/me/.kube/./dev.yaml", "tunnel": "-"}),
    );
    assert_eq!(one_kube(same), said);
    let tunnelled = json!({"kubernetes": [with(kube(), json!({"tunnel": new_kube()["tunnel"]}))]});
    let copied = with(new_kube(), json!({"kubeconfig": "/home/me/.kube/dev.yaml"}));
    assert_eq!(refused(tunnelled, json!({"kubernetes": [copied]})), said);
    // A target without a name, or whose kubeconfig is no path, is said by its own check.
    for target in [json!({"name": 5}), json!({"kubeconfig": "dev.yaml"})] {
        let lists = json!({"kubernetes": [with(kube(), target)]});
        let entry = with(
            new_kube(),
            json!({"kubeconfig": "/home/me/.kube/dev.yaml", "tunnel": "-"}),
        );
        assert!(section(lists, json!({"kubernetes": [entry]})).is_ok());
    }
}

#[test]
fn the_same_server_rule() {
    let keyed = with(plain(), json!({"identityFile": "/home/me/.ssh/a"}));
    let said = "portforwards.ssh \"f2\": every port forward and every tunnel through one first server must give the same identityFile, options and passwordEnv, or none (they share one connection)";
    for second in [
        with(plain(), json!({"name": "f2"})),
        with(keyed.clone(), json!({"name": "f2", "options": ["Port=2"]})),
    ] {
        assert_eq!(refused(json!({}), json!({"ssh": [keyed.clone(), second]})), said);
    }
    let shared = |more: Value| json!({"ssh": [with(web(), with(json!({"host": "bastion1"}), more))]});
    assert_eq!(
        refused(
            shared(json!({"identityFile": "/home/me/.ssh/b"})),
            json!({"ssh": [keyed.clone(), via_web()]})
        ),
        "portforwards.ssh \"cache-route\": target: the ssh target \"web1\" gives other identityFile, options or passwordEnv than another port forward or tunnel through its first server; they share one connection, so give them the same ones"
    );
    let same = shared(json!({"identityFile": "/home/me/.ssh/a"}));
    assert!(section(same, json!({"ssh": [keyed.clone(), via_web()]})).is_ok());
    // A target that no entry uses is not part of the rule.
    let unused = shared(json!({"identityFile": "/home/me/.ssh/b"}));
    assert!(section(unused, json!({"ssh": [keyed]})).is_ok());
}

// The old field reads the variable first, a secret never does: the two are not one password.
#[test]
fn an_old_password_field_and_the_secret_of_its_name_are_not_the_same() {
    let old = with(plain(), json!({"passwordEnv": "BASTION_PW"}));
    let new = with(
        plain(),
        json!({"name": "f2", "credentials": {"password": {"from": "secret", "key": "BASTION_PW"}}}),
    );
    for (first, second, names) in [
        (old.clone(), new.clone(), "identityFile, options and passwordEnv"),
        (
            with(new, json!({"name": "f"})),
            with(old, json!({"name": "f2"})),
            "identityFile, options and passwordEnv",
        ),
    ] {
        assert_eq!(
            refused(json!({}), json!({"ssh": [first, second]})),
            format!(
                "portforwards.ssh \"f2\": every port forward and every tunnel through one first server must give the same {names}, or none (they share one connection). The old field with \"BASTION_PW\" and the secret \"BASTION_PW\" are not the same: the old field reads the variable first"
            )
        );
    }
}

#[test]
fn to_through_a_cluster() {
    let place = |to: &str| cluster_to(&json!(to)).map(|place| js::stringify(&place.to_object().into()));
    assert_eq!(
        place("postgres-0.postgres.billing.svc.cluster.local:5432"),
        Ok(r#"{"namespace":"billing","service":"postgres","pod":"postgres-0","port":5432}"#.into())
    );
    let long = "a".repeat(63);
    assert!(place(&format!("{long}.{long}.svc:65535")).is_ok());
    for bad in [
        "Postgres.billing.svc:5432",
        &format!("{long}a.billing.svc:5432"),
        "postgres..billing.svc:5432",
        "-x.billing.svc:5432",
        "x-.billing.svc:5432",
        "postgres.billing.svc.:5432",
        "svc:5432",
        "billing.svc:5432",
        "postgres.billing.svc",
        "postgres.billing.svc:0",
        "postgres.billing.svc:65536",
        "postgres.billing.svc:05432",
        "postgres.billing.svc:port",
        "a.b.c.d.svc:1",
        "postgres.billing.cluster.local:5432",
        "postgres.billing.svc.cluster:5432",
        "po_stgres.billing.svc:5432",
        "../x.billing.svc:1",
        "postgres.billing.svc:5432 ",
        ":1",
    ] {
        assert_eq!(place(bad), Err(BAD_CLUSTER_TO), "{bad}");
    }
}

#[test]
fn hide_route_hides_hosts_addresses_and_paths() {
    let cases = [
        (
            "ssh: connect to host bastion1.example.com port 22: Connection refused",
            "ssh: connect to <hidden> port 22: Connection refused",
        ),
        (
            "ssh: Could not resolve hostname bastion1: Name or service not known",
            "ssh: Could not resolve <hidden> Name or service not known",
        ),
        (
            "identity file not found: /home/someone/.ssh/id_bastion",
            "identity file not found: <hidden>",
        ),
        (
            "ssh tunnel: Permission denied (publickey) for opsuser@192.0.2.10",
            "ssh tunnel: Permission denied (publickey) for <hidden>",
        ),
        (
            "kex_exchange_identification: read: Connection reset by peer",
            "kex_exchange_identification: read: Connection reset by <hidden>",
        ),
        (
            "Warning: Permanently added 'bastion1' (ED25519) to the list of known hosts.",
            "Warning: Permanently added <hidden> (ED25519) to the list of known hosts.",
        ),
        (
            "Connection closed by bastion1 port 22",
            "Connection closed by <hidden> port 22",
        ),
        ("dial tcp [2001:db8::1]:6443: i/o timeout", "dial tcp <hidden> timeout"),
        (
            "bastion1 at  192.0.2.30:6379 via\tjump",
            "bastion1 at <hidden> via <hidden>",
        ),
        (
            "channel 0: open failed: connect failed: Connection refused",
            "channel 0: open failed: connect failed: Connection refused",
        ),
        (
            "its address is not the one of portforward admin-ui",
            "its address is not the one of portforward admin-ui",
        ),
        (
            "port 18080 is also used by project ops; give each project its own port",
            "port 18080 is also used by project ops; give each project its own port",
        ),
        ("", ""),
        (
            "see docs/TUNNELS.md, then docs/kinds/ssh.md.",
            "see docs/TUNNELS.md, then docs/kinds/ssh.md.",
        ),
        ("see /etc/docs/TUNNELS.md", "see <hidden>"),
        (
            "did not start: error: dial tcp 192.0.2.5:443 | refused | Unauthorized",
            "did not start: error: dial tcp <hidden> | refused | Unauthorized",
        ),
        (
            "cannot read /cfg/projects/ops.json to check its ports",
            "cannot read <hidden> to check its ports",
        ),
        (
            "cannot read /cfg/projects/ops.json to protect the files it names",
            "cannot read <hidden> to protect the files it names",
        ),
        ("see /var/fwd-k8s-dev.log", "see <hidden>"),
        (
            "the forwards of k8s-dev: the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log",
            "the forwards of k8s-dev: the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log",
        ),
    ];
    for (text, shown) in cases {
        assert_eq!(hide_route(text), shown, "{text}");
    }
    for text in [
        "credentials.identityFile: secrets PFKEY is not set; run ksproxy secrets set PFKEY --from-file PATH",
        "the forwards of api: credentials.kubeconfig: secrets LAB is not set; run ksproxy secrets set LAB --from-file PATH",
        "ssh tunnel: tunnel.credentials.identityFile: env HOP_KEY is not set",
    ] {
        assert_eq!(hide_route(text), text);
    }
    assert!(!hide_route("ssh: connect to host db1.example.com port 22: PFKEY is not set").contains("db1"));
}

#[test]
fn route_said_hides_only_for_the_route_of_a_port_forward() {
    let text = "ssh: connect to host bastion1.example.com port 22: Connection refused";
    let mut route = object(json!({"host": "bastion1.example.com", "jumps": []}));
    assert_eq!(route_said(&route, text), text);
    route.insert("forward".into(), "orders".into());
    assert_eq!(route_said(&route, text), hide_route(text));
}

// src/portforward.js validateForwarded: a refusal of the host or the port names the entry, any other stays. No real kind
// refuses a port that "to" can give, so a kind of the test does.
#[test]
fn a_refusal_of_host_or_port_names_the_entry() {
    let forwards = json!({"ssh": [plain()]});
    let section = section(json!({}), forwards).unwrap();
    let forward = section.entry("f");
    for (field, renamed) in [("host", true), ("port", true), ("database", false)] {
        let (reviewers, mut seen) = (Object::new(), BTreeSet::new());
        let mut ctx = ValidateCtx {
            reviewers: &reviewers,
            seen_ports: &mut seen,
        };
        let refused = validate_forwarded(&Refusing(field), &Object::new(), "echo \"t\"", &mut ctx, forward);
        let own = format!("echo \"t\": {field}: no");
        let said = if renamed {
            format!("echo \"t\": portforward f: its \"to\" cannot be used by this kind: {field}: no")
        } else {
            own
        };
        assert_eq!(refused.unwrap_err().0, said);
    }
}

// The kind echo, but that it refuses one field of every entry.
struct Refusing(&'static str);

impl Kind for Refusing {
    fn names(&self) -> &'static Names {
        EchoKind.names()
    }
    fn tool(&self) -> &'static Tool {
        EchoKind.tool()
    }
    fn definition(&self) -> Value {
        EchoKind.definition()
    }
    fn tool_bullet(&self) -> &'static str {
        ""
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, _: &Object, place: &str, _: &mut ValidateCtx<'_>) -> Checked<Object> {
        Err(InventoryError(format!("{place}: {}: no", self.0)))
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        String::new()
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        EchoKind.open(target, ctx)
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        EchoKind.record(opened, ctx)
    }
    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        String::new()
    }
    fn back_message(&self) -> &'static str {
        ""
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        EchoKind.decide(target, input, env)
    }
    fn agent_section(&self, _: &Object) -> String {
        String::new()
    }
}

// Only a name of ksproxy's own head is taken off before the text of a missing secret is known: a text that names a place
// there is judged word for word.
#[test]
fn only_a_plain_name_of_port_forwards_stands_before_a_missing_secret() {
    let missing = "secrets PFKEY is not set; run ksproxy secrets set PFKEY";
    let shown = format!("the forwards of k8s-dev_1: {missing}");
    assert_eq!(hide_route(&shown), shown);
    for name in ["db1.example.com", ""] {
        let said = hide_route(&format!("the forwards of {name}: {missing}"));
        assert!(said.contains("<hidden>") && !said.contains("db1"), "{said}");
    }
}

#[test]
fn nothing_written_holds_no_old_field() {
    assert!(!wrote_old(None));
    assert!(wrote_old(Some(&json!({"passwordEnv": "P"}))));
    assert!(wrote_old(Some(&json!({"identityFile": "/k"}))));
    assert!(!wrote_old(Some(&json!({"options": []}))));
}
