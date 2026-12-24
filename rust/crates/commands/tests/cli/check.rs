//! check. From test/cli, cli-inproc, local-cli, rules-cli, review-cli, jumps-cli, json-place-cli, unique-names-cli,
//! protect-cli and projects-cli.

use crate::common::{Ran, World};
use ksp_base::local_folder::FOLDER_HOLDS_PROTECTED;
use serde_json::{Value, json};

const USAGE: &str = "usage: ksproxy check [--project NAME] <ssh|kube|local|http|command|es|mq|redis|pg|mysql|sqlite|oracle|mongo|kafka|cassandra|mcp|mssql> <name> <command...>\nUsage: ksproxy <command>\n";

fn inventory() -> Value {
    json!({
        "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["systemctl status *", "df -h"]}],
        "kubernetes": [{"name": "lab", "kubeconfig": "/tmp/none.yaml", "proxyPort": 18001, "allow": ["get ..."]}],
    })
}

async fn check(world: &World, words: &[&str]) -> Ran {
    let line: Vec<&str> = std::iter::once("check").chain(words.iter().copied()).collect();
    world.run(&line).await
}

#[track_caller]
fn said(ran: &Ran, code: i32, out: &str, err: &str) {
    assert_eq!((ran.code, ran.out.as_str(), ran.err.as_str()), (code, out, err));
}

#[tokio::test(flavor = "multi_thread")]
async fn check_needs_a_kind_a_name_and_a_command() {
    let world = World::new();
    for words in [
        &[][..],
        &["ssh"],
        &["ssh", "web1"],
        &["db", "web1", "ls"],
        &["local", "infra"],
    ] {
        let ran = check(&world, words).await;
        assert_eq!(ran.code, 2, "{words:?}");
        assert!(ran.err.starts_with(USAGE), "{ran:?}");
    }
    let ran = check(&world, &["ssh", "--project=x", "web1", "ls"]).await;
    assert!(
        ran.err.starts_with(
            "--project must come before the kind: ksproxy check --project NAME <kind> <name> <command...>\n"
        ),
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn check_reports_an_inventory_problem_an_unknown_target_and_a_decision() {
    let missing = World::new();
    let ran = check(&missing, &["ssh", "web1", "df"]).await;
    said(
        &ran,
        2,
        "",
        &format!(
            "inventory not found: {}; run: ksproxy init\n",
            missing.at("cfg/inventory.json")
        ),
    );
    let world = World::new();
    world.inventory(inventory());
    said(
        &check(&world, &["ssh", "nope", "df"]).await,
        2,
        "",
        "unknown ssh target \"nope\"; known: web1\n",
    );
    said(
        &check(&world, &["kube", "nope", "get", "pods"]).await,
        2,
        "",
        "unknown kube target \"nope\"; known: lab\n",
    );
    let none = World::new();
    none.inventory(json!({"ssh": [], "kubernetes": []}));
    said(
        &check(&none, &["ssh", "nope", "df"]).await,
        2,
        "",
        "unknown ssh target \"nope\"; known: none\n",
    );
    said(
        &check(&world, &["ssh", "web1", "df", "-h"]).await,
        0,
        "ALLOWED by rule: df -h\n",
        "",
    );
    let no = check(&world, &["ssh", "web1", "rm", "-rf", "/"]).await;
    assert!(no.code == 1 && no.out.starts_with("DENIED: "), "{no:?}");
    said(
        &check(&world, &["kube", "lab", "get", "pods"]).await,
        0,
        "ALLOWED by rule: get ...\n",
        "",
    );
    said(
        &check(&world, &["kube", "lab", "get", "secrets"]).await,
        1,
        "DENIED: a secret resource is not allowed here: no rule of this target names it\n",
        "",
    );
    let status = check(&world, &["ssh", "web1", "systemctl", "status", "nginx"]).await;
    assert!(
        status.code == 0 && status.out.contains("systemctl status *"),
        "{status:?}"
    );
    assert_eq!(check(&world, &["ssh", "web1", "df -h; id"]).await.code, 1);
    assert_eq!(check(&world, &["kube", "lab", "get", "pods", "-A"]).await.code, 0);
    assert!(!world.exists("st/session"), "nothing is opened");
}

fn local_world(local: Value) -> World {
    let world = World::new();
    world.put("proj/a.txt", "a\n");
    let mut entries = local.as_array().unwrap().clone();
    for entry in &mut entries {
        entry["cwd"] = world.at("proj").into();
    }
    world.inventory(json!({"local": entries}));
    world
}

fn infra(allow: Value) -> Value {
    json!([{"name": "infra", "allow": allow}])
}

#[tokio::test(flavor = "multi_thread")]
async fn check_local_says_whether_a_command_would_be_allowed() {
    let world = local_world(infra(json!(["cat *", "ls ..."])));
    said(
        &check(&world, &["local", "infra", "cat", "a.txt"]).await,
        0,
        "ALLOWED by rule: cat *\n",
        "",
    );
    said(
        &check(&world, &["local", "infra", "cat", "/etc/hosts"]).await,
        1,
        "DENIED: the argument /etc/hosts is not a plain name or path; a wildcard in a local rule only matches those. Flags and anything else must be written into the rule literally\n",
        "",
    );
    said(
        &check(&world, &["local", "infra", "rm", "a.txt"]).await,
        1,
        "DENIED: not on the allowlist for this target. Allowed: cat *; ls ...\n",
        "",
    );
    world.dir("st");
    world.link(&world.at("st"), "proj/stlink");
    said(
        &check(&world, &["local", "infra", "cat", "stlink/session/session.json"]).await,
        1,
        "DENIED: ksproxy's own files are off limits\n",
        "",
    );
    let ran = check(&world, &["local", "infra", "ls;", "id"]).await;
    assert!(
        ran.code == 1 && ran.out.starts_with("DENIED: character \";\" is not allowed"),
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn check_refuses_an_inventory_that_the_kind_local_does_not_take() {
    let world = local_world(json!([{"name": "infra", "allow": ["cat *"], "allowOutsidePaths": true}]));
    said(
        &check(&world, &["local", "infra", "cat", "/etc/hosts"]).await,
        2,
        "",
        "local \"infra\": unknown key \"allowOutsidePaths\"\n",
    );
    let world = local_world(infra(json!(["* x"])));
    said(
        &check(&world, &["local", "infra", "ls"]).await,
        2,
        "",
        "local \"infra\": allow[0]: a local rule must start with the program name\n",
    );
    let world = local_world(infra(json!("any")));
    said(
        &check(&world, &["local", "infra", "ls"]).await,
        2,
        "",
        "local \"infra\": allow: \"any\" is not supported for local targets; list the commands\n",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn check_local_allows_exactly_the_outside_file_that_a_literal_rule_names() {
    let world = local_world(infra(json!(["cat /etc/hosts"])));
    said(
        &check(&world, &["local", "infra", "cat", "/etc/hosts"]).await,
        0,
        "ALLOWED by rule: cat /etc/hosts\n",
        "",
    );
    assert_eq!(check(&world, &["local", "infra", "cat", "/etc/passwd"]).await.code, 1);
}

fn add_cluster(world: &World, kubeconfig: &str) {
    let mut inventory = ksp_base::js::parse(&world.read("cfg/inventory.json")).unwrap();
    inventory["kubernetes"] =
        json!([{"name": "lab", "kubeconfig": kubeconfig, "proxyPort": 18991, "allow": ["get ..."]}]);
    world.inventory(inventory);
}

#[tokio::test(flavor = "multi_thread")]
async fn check_local_refuses_the_kubeconfig_of_any_cluster_also_through_a_link() {
    let world = local_world(infra(json!(["cat *"])));
    world.put("kube.yaml", "apiVersion: v1\n");
    add_cluster(&world, &world.at("kube.yaml"));
    let ran = check(&world, &["local", "infra", "cat", &world.at("kube.yaml")]).await;
    assert!(
        ran.code == 1
            && ran.out.starts_with("DENIED: the argument ")
            && ran.out.contains("is not a plain name or path"),
        "{ran:?}"
    );
    world.link(&world.at("kube.yaml"), "proj/kubelink");
    said(
        &check(&world, &["local", "infra", "cat", "kubelink/"]).await,
        1,
        "DENIED: ksproxy's own files are off limits\n",
        "",
    );
    assert_eq!(check(&world, &["local", "infra", "cat", "a.txt"]).await.code, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn check_local_reports_the_folder_refusals_of_start() {
    let world = local_world(infra(json!(["ls ..."])));
    add_cluster(&world, &world.at("proj/kube.yaml"));
    said(
        &check(&world, &["local", "infra", "ls"]).await,
        1,
        &format!("DENIED: {FOLDER_HOLDS_PROTECTED}\n"),
        "",
    );
    let world = local_world(infra(json!(["ls ..."])));
    let point = async |folder: &str| {
        let mut inventory = ksp_base::js::parse(&world.read("cfg/inventory.json")).unwrap();
        inventory["local"][0]["cwd"] = folder.into();
        world.inventory(inventory);
        check(&world, &["local", "infra", "ls"]).await
    };
    let own = "DENIED: folder overlaps ksproxy's own files\n";
    said(&point(&world.base).await, 1, own, "");
    world.dir("st");
    said(&point(&world.at("st")).await, 1, own, "");
    // The home folder of this run: no test changes it.
    let home = std::env::var("HOME").unwrap();
    said(
        &point(&home).await,
        1,
        &format!("DENIED: folder is too broad: pick a project folder, not {home}\n"),
        "",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn check_local_reports_an_unknown_target_and_an_inventory_without_local() {
    let world = local_world(infra(json!(["ls"])));
    said(
        &check(&world, &["local", "nope", "ls"]).await,
        2,
        "",
        "unknown local target \"nope\"; known: infra\n",
    );
    let none = local_world(json!([]));
    said(
        &check(&none, &["local", "x", "ls"]).await,
        2,
        "",
        "unknown local target \"x\"; known: none\n",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn check_prints_the_regex_rule_and_warns_first_about_a_slow_pattern() {
    let world = World::new();
    world.inventory(json!({
        "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["regex(uptime)", "regex((a+)+)", "df -h", "regex(\\1)"]}],
        "kubernetes": [{"name": "lab", "kubeconfig": "/tmp/none.yaml", "proxyPort": 18556, "allow": ["regex(get (pods|nodes))"]}],
    }));
    let slow = "this pattern can be very slow on some inputs";
    let warnings = format!("WARNING: ssh \"web1\": allow[1]: {slow}\nWARNING: ssh \"web1\": allow[3]: {slow}\n");
    said(
        &check(&world, &["ssh", "web1", "uptime"]).await,
        0,
        "ALLOWED by rule: regex(uptime)\n",
        &warnings,
    );
    let no = check(&world, &["ssh", "web1", "uptime", "-a"]).await;
    assert!(
        no.code == 1 && no.out.starts_with("DENIED: not on the allowlist for this target") && no.err == warnings,
        "{no:?}"
    );
    said(
        &check(&world, &["kube", "lab", "get", "nodes"]).await,
        0,
        "ALLOWED by rule: regex(get (pods|nodes))\n",
        "",
    );
    let secret = check(&world, &["kube", "lab", "get", "secrets"]).await;
    assert!(secret.code == 1 && secret.out.starts_with("DENIED: "), "{secret:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn check_says_the_warnings_of_the_port_forwards() {
    let world = World::new();
    let mut with_forward = inventory();
    with_forward["portforwards"] = json!({"ssh": [{"name": "spare", "target": "web1", "to": "db.internal:5432"}]});
    world.inventory(with_forward.clone());
    let ran = check(&world, &["ssh", "web1", "df", "-h"]).await;
    let warning =
        "WARNING: portforwards.ssh \"spare\": no target uses it and it has no localPort, so it does nothing\n";
    said(&ran, 0, "ALLOWED by rule: df -h\n", warning);
}

fn reviewed_world() -> World {
    let world = World::new();
    world.dir("proj");
    let review = json!({"reviewer": "r1", "policy": "read-only"});
    let mut local = review.clone();
    local["programs"] = json!(["ls"]);
    world.inventory(json!({
        "reviewers": {"r1": {"baseUrl": "http://127.0.0.1:9/v1/", "model": "m"}},
        "ssh": [
            {"name": "web1", "host": "web1.example.com", "allow": ["uptime"], "review": review},
            {"name": "web2", "host": "web2.example.com", "allow": ["uptime"]},
        ],
        "kubernetes": [{"name": "lab", "kubeconfig": "/tmp/none.yaml", "proxyPort": 18002, "allow": [], "review": review}],
        "local": [{"name": "loc", "cwd": world.at("proj"), "allow": ["pwd"], "review": local}],
    }));
    world
}

#[tokio::test(flavor = "multi_thread")]
async fn check_says_that_a_running_session_would_ask_the_reviewer() {
    let world = reviewed_world();
    let asks = "NOT ON THE ALLOWLIST: a running session asks reviewer \"r1\"\n";
    said(&check(&world, &["ssh", "web1", "df", "-h"]).await, 1, asks, "");
    said(&check(&world, &["kube", "lab", "get", "pods"]).await, 1, asks, "");
    said(&check(&world, &["local", "loc", "ls", "-a"]).await, 1, asks, "");
    for (words, start) in [
        (&["ssh", "web1", "uptime"][..], "ALLOWED by rule: uptime"),
        (&["local", "loc", "pwd"], "ALLOWED by rule: pwd"),
        (&["ssh", "web2", "df"], "DENIED: not on the allowlist"),
        (&["kube", "lab", "delete", "pod", "x"], "DENIED: "),
        (&["kube", "lab", "get", "secrets"], "DENIED: "),
        (&["local", "loc", "cat", "a.txt"], "DENIED: not on the allowlist"),
    ] {
        let ran = check(&world, words).await;
        assert!(ran.out.starts_with(start), "{words:?}: {ran:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn check_says_why_a_refused_command_would_not_reach_the_reviewer() {
    let world = reviewed_world();
    for (words, why) in [
        (
            &["kube", "lab", "delete", "pod", "x"][..],
            "only read verbs are reviewed, and delete is not one",
        ),
        (
            &["kube", "lab", "get", "pods", "-l", "a\"b"],
            "a word contains a space, a control character or a double quote",
        ),
        (
            &["ssh", "web1", "LD_PRELOAD=x", "uptime"],
            "the first word sets an environment variable on the server",
        ),
        (
            &["local", "loc", "cat", "a.txt"],
            "the program cat is not one the reviewer may approve for this target",
        ),
        (
            &["local", "loc", "ls", "--color=auto"],
            "the argument --color=auto is neither a simple flag nor a plain name or path",
        ),
    ] {
        let ran = check(&world, words).await;
        assert!(
            ran.code == 1
                && ran.out.starts_with("DENIED: ")
                && ran
                    .out
                    .ends_with(&format!(" It was not sent to the reviewer: {why}.\n")),
            "{ran:?}"
        );
    }
    for words in [
        &["ssh", "web2", "LD_PRELOAD=x", "uptime"][..],
        &["kube", "lab", "get", "secrets"],
    ] {
        assert!(!check(&world, words).await.out.contains("reviewer"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn check_shows_what_would_be_sent_to_a_target_with_jumps() {
    let world = World::new();
    world.inventory(json!({"ssh": [
        {"name": "app1", "host": "bastion1", "jumps": ["ssh -i .ssh/app_key opsuser@192.0.2.10"], "allow": ["uptime", "systemctl status *"]},
        {"name": "plain", "host": "web1.example.com", "allow": ["uptime"]},
    ]}));
    said(
        &check(&world, &["ssh", "app1", "systemctl", "status", "nginx"]).await,
        0,
        "ALLOWED by rule: systemctl status *\nsent to app1: ssh -T -e none -o BatchMode=yes -i .ssh/app_key -o ConnectTimeout=10 opsuser@192.0.2.10 -- systemctl status nginx\n",
        "",
    );
    said(
        &check(&world, &["ssh", "plain", "uptime"]).await,
        0,
        "ALLOWED by rule: uptime\n",
        "",
    );
    said(
        &check(&world, &["ssh", "app1", "reboot"]).await,
        1,
        "DENIED: not on the allowlist for this target. Allowed: uptime; systemctl status *\n",
        "",
    );
    said(
        &check(&world, &["ssh", "app1", "systemctl", "status", "=ls"]).await,
        1,
        "DENIED: a word may not start with \"=\" or contain \"==\" or \":=\" on a target with jumps\n",
        "",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn check_shows_the_place_of_a_mistake_and_the_duplicate_name() {
    let world = World::new();
    world.put("cfg/inventory.json", "{\n  \"mcp\": [{ \"env\": s3cr3tVALUE}]\n}");
    let ran = check(&world, &["ssh", "web1", "uptime"]).await;
    said(
        &ran,
        2,
        "",
        &format!(
            "inventory {} is not valid JSON at line 2, column 20\n",
            world.at("cfg/inventory.json")
        ),
    );
    world.inventory(json!({
        "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}],
        "local": [{"name": "web1", "cwd": "/srv/web1", "allow": ["git status"]}],
    }));
    said(
        &check(&world, &["ssh", "web1", "uptime"]).await,
        2,
        "",
        "local \"web1\": name: duplicate name: \"ssh\" already has a target of this name\n",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn check_refuses_a_protected_path_and_a_secret_looking_name() {
    let world = World::new();
    let env_file = [".", "env"].concat();
    for name in ["secrets/token", "a.txt", &env_file] {
        world.put(&format!("proj/{name}"), "x\n");
    }
    world.inventory(
        json!({"local": [{"name": "repo", "cwd": world.at("proj"), "allow": ["cat *"], "protect": ["secrets"]}]}),
    );
    said(
        &check(&world, &["local", "repo", "cat", "secrets/token"]).await,
        1,
        "DENIED: the argument secrets/token is, lies inside or contains a path this target protects\n",
        "",
    );
    said(
        &check(&world, &["local", "repo", "cat", &env_file]).await,
        1,
        &format!("DENIED: the argument {env_file} names a file or folder that usually holds secrets\n"),
        "",
    );
    said(
        &check(&world, &["local", "repo", "cat", "a.txt"]).await,
        0,
        "ALLOWED by rule: cat *\n",
        "",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn check_reads_the_project_file_and_takes_a_flag_after_the_kind_as_a_word() {
    let world = World::new();
    world.project("shop", json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["echo --project x", "echo --all-projects"]}]}));
    said(
        &check(&world, &["--project", "shop", "ssh", "web1", "echo", "--project", "x"]).await,
        0,
        "ALLOWED by rule: echo --project x\n",
        "",
    );
    said(
        &check(&world, &["--project=shop", "ssh", "web1", "echo", "--all-projects"]).await,
        0,
        "ALLOWED by rule: echo --all-projects\n",
        "",
    );
    let ran = check(&world, &["ssh", "web1", "uptime"]).await;
    said(
        &ran,
        2,
        "",
        &format!(
            "inventory not found: {}; run: ksproxy init\n",
            world.at("cfg/inventory.json")
        ),
    );
}
