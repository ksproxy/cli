//! list. From test/list-command, unique-names-cli and json-place-cli.

use crate::common::{Ran, World, is_root, kinds};
use serde_json::{Value, json};

// A valid target of a kind: its sample, with another name.
fn entry(key: &str, name: &str) -> Value {
    let mut entry = kinds().by_key(key).unwrap().sample()[0].clone();
    entry.insert("name".into(), name.into());
    entry.into()
}

fn shop() -> World {
    let world = World::new();
    world.inventory(json!({"ssh": [entry("ssh", "web1")]}));
    world.project(
        "shop",
        json!({"mcp": [entry("mcp", "cloudflare"), entry("mcp", "jira")],
        "postgres": [entry("postgres", "orders-db")], "kubernetes": [entry("kubernetes", "lab")]}),
    );
    world.project(
        "ops",
        json!({"ssh": [entry("ssh", "bastion1"), entry("ssh", "web2")], "redis": [entry("redis", "cache")]}),
    );
    world
}

#[track_caller]
fn said(ran: &Ran, code: i32, out: &str, err: &str) {
    assert_eq!((ran.code, ran.out.as_str(), ran.err.as_str()), (code, out, err));
}

const ALL: &str = "project default\n  ssh\n    web1\nproject ops\n  ssh\n    bastion1\n    web2\n  redis\n    cache\nproject shop\n  kubernetes\n    lab\n  postgres\n    orders-db\n  mcp\n    cloudflare\n    jira\n";
const WEB1: &str = "project default\n  ssh\n    web1\n";
const OPS: &str = "project ops\n  ssh\n    bastion1\n    web2\n  redis\n    cache\n";

#[tokio::test(flavor = "multi_thread")]
async fn list_shows_the_default_then_each_project_by_name_each_by_kind() {
    said(&shop().run(&["list"]).await, 0, ALL, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn list_shows_the_names_of_the_targets_only() {
    let world = World::new();
    world.inventory(
        json!({"ssh": [entry("ssh", "web1")], "postgres": [entry("postgres", "orders-db")],
        "http": [entry("http", "grafana")], "mcp": [entry("mcp", "jira")]}),
    );
    let ran = world.run(&["list"]).await;
    for word in [
        "web1.example.com",
        "production web box",
        "db.internal",
        "SHOP_DB_PASSWORD",
        "agent_ro",
        "GRAFANA_TOKEN",
        "JIRA_TOKEN",
        "dashboards",
        "allow",
        "systemctl",
    ] {
        assert!(!ran.out.contains(word), "{word}");
    }
    said(
        &ran,
        0,
        "project default\n  ssh\n    web1\n  http\n    grafana\n  postgres\n    orders-db\n  mcp\n    jira\n",
        "",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_leaves_out_what_is_no_project() {
    let world = World::new();
    world.project("shop", json!({"ssh": [entry("ssh", "web1")]}));
    said(&world.run(&["list"]).await, 0, "project shop\n  ssh\n    web1\n", "");
    let world = World::new();
    world.inventory(json!({"ssh": [entry("ssh", "web1")]}));
    world.project("default", json!({"ssh": [entry("ssh", "old1")]}));
    world.project("Bad Name", json!({"ssh": [entry("ssh", "bad1")]}));
    world.put("cfg/projects/notes.txt", "hello");
    said(&world.run(&["list"]).await, 0, WEB1, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn list_shows_a_project_without_a_target_as_no_targets() {
    let world = World::new();
    world.inventory(json!({}));
    world.project("empty", json!({"ssh": []}));
    said(
        &world.run(&["list"]).await,
        0,
        "project default\n  (no targets)\nproject empty\n  (no targets)\n",
        "",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_shows_the_port_forwards_without_a_kind_word_only() {
    let world = World::new();
    world.inventory(json!({"ssh": [entry("ssh", "web1")], "portforwards": {"ssh": [
        {"name": "db", "target": "web1", "to": "db.internal:5432", "localPort": 15432, "description": "the database"},
        {"name": "cache", "target": "web1", "to": "cache.internal:6379", "localPort": 16379},
    ]}}));
    said(
        &world.run(&["list"]).await,
        0,
        "project default\n  ssh\n    web1\n  portforwards\n    db - the database\n    cache\n",
        "",
    );
    said(&world.run(&["list", "ssh"]).await, 0, WEB1, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn list_of_one_project() {
    let world = shop();
    said(&world.run(&["list", "--project", "ops"]).await, 0, OPS, "");
    said(&world.run(&["list", "--project=ops"]).await, 0, OPS, "");
    said(&world.run(&["list", "--project", "default"]).await, 0, WEB1, "");
    said(&world.run(&["list", "--project=default"]).await, 0, WEB1, "");
    let kind = world.run(&["list", "--project", "ops", "ssh"]).await;
    said(&kind, 0, "project ops\n  ssh\n    bastion1\n    web2\n", "");
    assert_eq!(world.run(&["list", "ssh", "--project", "ops"]).await, kind);
    let many = world.run(&["list", "--project", "ops,shop"]).await;
    assert!(
        many.code == 2
            && many.out.is_empty()
            && many
                .err
                .starts_with("a list of projects works only with start\nUsage: ksproxy <command>"),
        "{many:?}"
    );
    let bad = world.run(&["list", "--project", "Bad"]).await;
    assert!(
        bad.code == 2 && bad.err.starts_with("--project: a project name is 1 to 24 characters"),
        "{bad:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_of_a_project_without_a_good_file_says_what_the_inventory_says() {
    let world = shop();
    let nope = world.at("cfg/projects/nope.json");
    said(
        &world.run(&["list", "--project", "nope"]).await,
        1,
        "",
        &format!("inventory not found: {nope}; run: ksproxy init --project nope\n"),
    );
    let world = World::new();
    world.project("shop", json!({"ssh": [entry("ssh", "web1")]}));
    let none = world.at("cfg/inventory.json");
    said(
        &world.run(&["list", "--project", "default"]).await,
        1,
        "",
        &format!("inventory not found: {none}; run: ksproxy init\n"),
    );
    world.put("cfg/projects/shop.json", "{ not json");
    let file = world.at("cfg/projects/shop.json");
    said(
        &world.run(&["list", "--project", "shop", "ssh"]).await,
        1,
        "",
        &format!("inventory {file} is not valid JSON at line 1, column 3\n"),
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_with_no_inventory_file_says_to_run_init() {
    let world = World::new();
    let none = "no inventory — run: ksproxy init\n";
    said(&world.run(&["list"]).await, 1, "", none);
    said(&world.run(&["list", "ssh"]).await, 1, "", none);
    world.dir("cfg/projects");
    said(&world.run(&["list"]).await, 1, "", none);
}

#[tokio::test(flavor = "multi_thread")]
async fn list_says_it_when_the_projects_folder_cannot_be_read() {
    let world = World::new();
    world.inventory(json!({"ssh": [entry("ssh", "web1")]}));
    world.put("cfg/projects", "not a folder");
    said(&world.run(&["list"]).await, 0, WEB1, "");
    std::fs::remove_file(world.at("cfg/projects")).unwrap();
    world.link("projects", "cfg/projects");
    let ran = world.run(&["list"]).await;
    assert!(
        ran.code == 1 && ran.out == WEB1 && ran.err.starts_with("cannot read ") && ran.err.contains("projects: "),
        "{ran:?}"
    );
    std::fs::remove_file(world.at("cfg/inventory.json")).unwrap();
    let ran = world.run(&["list"]).await;
    assert!(
        ran.code == 1 && ran.out.is_empty() && ran.err.starts_with("cannot read ") && ran.err.lines().count() == 1,
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_shows_the_good_projects_and_a_line_for_each_broken_file() {
    let world = shop();
    world.put("cfg/projects/aaa.json", "{ not json");
    world.project("zzz", json!({"ssh": [{"name": "x"}]}));
    let ran = world.run(&["list"]).await;
    assert_eq!((ran.code, ran.out.as_str()), (1, ALL));
    let lines: Vec<&str> = ran.err.lines().collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[0],
        format!(
            "project aaa: inventory {} is not valid JSON at line 1, column 3",
            world.at("cfg/projects/aaa.json")
        )
    );
    assert!(lines[1].starts_with("project zzz: "));
    let world = World::new();
    world.put("cfg/inventory.json", "[1]");
    world.project("shop", json!({"ssh": [entry("ssh", "web1")]}));
    said(
        &world.run(&["list"]).await,
        1,
        "project shop\n  ssh\n    web1\n",
        "project default: inventory: top level must be an object\n",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_with_a_kind_shows_that_kind_only() {
    let world = shop();
    world.project(
        "lab",
        json!({"kubernetes": [entry("kubernetes", "lab2")], "postgres": [entry("postgres", "pg2")]}),
    );
    for word in ["kubernetes", "kube"] {
        said(
            &world.run(&["list", word]).await,
            0,
            "project lab\n  kubernetes\n    lab2\nproject shop\n  kubernetes\n    lab\n",
            "",
        );
    }
    for word in ["postgres", "pg"] {
        said(
            &world.run(&["list", word]).await,
            0,
            "project lab\n  postgres\n    pg2\nproject shop\n  postgres\n    orders-db\n",
            "",
        );
    }
    said(
        &world.run(&["list", "mcp"]).await,
        0,
        "project shop\n  mcp\n    cloudflare\n    jira\n",
        "",
    );
    let world = World::new();
    world.inventory(json!({}));
    world.project("empty", json!({}));
    world.project("shop", json!({"ssh": [entry("ssh", "web1")]}));
    said(
        &world.run(&["list", "ssh"]).await,
        0,
        "project shop\n  ssh\n    web1\n",
        "",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_with_a_kind_that_no_project_has_says_so() {
    let world = shop();
    for (word, name) in [
        ("mongodb", "mongodb"),
        ("mongo", "mongodb"),
        ("es", "elasticsearch"),
        ("sqlite", "sqlite"),
    ] {
        said(
            &world.run(&["list", word]).await,
            0,
            &format!("no {name} targets\n"),
            "",
        );
    }
    said(
        &world.run(&["list", "--project", "shop", "ssh"]).await,
        0,
        "no ssh targets\n",
        "",
    );
    let world = World::new();
    world.inventory(json!({"ssh": [entry("ssh", "web1")]}));
    world.put("cfg/projects/bad.json", "{ not json");
    let ran = world.run(&["list", "redis"]).await;
    assert!(
        ran.code == 1 && ran.out.is_empty() && ran.err.starts_with("project bad: "),
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn list_refuses_an_unknown_kind_a_second_word_and_an_option() {
    let world = shop();
    for (args, text) in [
        (&["list", "db"][..], "unknown kind: db"),
        (&["list", "ssh", "kube"], "list takes at most one kind"),
        (&["list", "db", "kube"], "list takes at most one kind"),
        (&["list", "--all"], "unknown option: --all"),
        (&["list", "ssh", "-v"], "unknown option: -v"),
        (
            &["list", "--project", "ops", "--bogus", "ssh"],
            "unknown option: --bogus",
        ),
    ] {
        let ran = world.run(args).await;
        assert!(
            ran.code == 2 && ran.out.is_empty() && ran.err.starts_with(&format!("{text}\nUsage: ksproxy <command>\n")),
            "{args:?}: {ran:?}"
        );
    }
}

fn snapshot(dir: &std::path::Path, into: &mut Vec<String>) {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    names.sort();
    for path in names {
        if path.is_dir() {
            into.push(path.display().to_string());
            snapshot(&path, into);
        } else {
            into.push(format!(
                "{}={}",
                path.display(),
                std::fs::read_to_string(&path).unwrap()
            ));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn list_writes_no_file_and_makes_no_folder() {
    let world = shop();
    world.put("cfg/projects/bad.json", "{ not json");
    let taken = || {
        let mut out = Vec::new();
        snapshot(std::path::Path::new(&world.base), &mut out);
        out
    };
    let before = taken();
    for args in [
        &["list"][..],
        &["list", "ssh"],
        &["list", "--project", "ops"],
        &["list", "mongo"],
        &["list", "db"],
    ] {
        world.run(args).await;
    }
    assert_eq!(taken(), before);
    assert!(!world.exists("st"));
}

#[tokio::test(flavor = "multi_thread")]
async fn list_ignores_an_inherited_project_name() {
    let world = shop();
    let mut env = world.env.clone();
    env.insert(ksp_base::paths::PROJECT_KEY.into(), "shop".into());
    said(
        &crate::common::run(&["list", "ssh"], &env).await,
        0,
        "project default\n  ssh\n    web1\nproject ops\n  ssh\n    bastion1\n    web2\n",
        "",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_usage_has_the_list_line_after_the_status_line() {
    let ran = World::new().run(&["--help"]).await;
    let lines = ran.lines();
    let at = lines.iter().position(|line| line.starts_with("  status ")).unwrap();
    assert_eq!(
        lines[at + 1],
        "  list [--project NAME] [KIND]              list every target the inventory files define, by project and kind"
    );
    assert_eq!(lines[at + 1].find("list every"), lines[at].find("show every"));
}

#[tokio::test(flavor = "multi_thread")]
async fn list_names_what_it_cannot_read_and_follows_a_link() {
    let world = World::new();
    world.project("shop", json!({"ssh": [entry("ssh", "web1")]}));
    world.dir("cfg/projects/x.json");
    let ran = world.run(&["list"]).await;
    assert!(
        ran.code == 1
            && ran.out == "project shop\n  ssh\n    web1\n"
            && ran.err.starts_with("project x: ")
            && ran.err.lines().count() == 1,
        "{ran:?}"
    );
    let world = World::new();
    world.put(
        "elsewhere/real.json",
        ksp_base::js::stringify(&json!({"ssh": [entry("ssh", "web1")]})),
    );
    world.dir("cfg/projects");
    world.link(&world.at("elsewhere/real.json"), "cfg/projects/linked.json");
    said(&world.run(&["list"]).await, 0, "project linked\n  ssh\n    web1\n", "");
    if !is_root() {
        world.project("locked", json!({"ssh": [entry("ssh", "web2")]}));
        world.chmod("cfg/projects/locked.json", 0);
        let ran = world.run(&["list"]).await;
        assert!(ran.code == 1 && ran.err.starts_with("project locked: "), "{ran:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn list_shows_the_duplicate_name_and_the_place_of_a_mistake() {
    let world = World::new();
    world.inventory(json!({"ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}]}));
    world.project(
        "shop",
        json!({
            "ssh": [{"name": "web1", "host": "web1.example.com", "allow": ["uptime"]}],
            "local": [{"name": "web1", "cwd": "/srv/web1", "allow": ["git status"]}],
        }),
    );
    said(
        &world.run(&["list"]).await,
        1,
        WEB1,
        "project shop: local \"web1\": name: duplicate name: \"ssh\" already has a target of this name\n",
    );
    let broken = "{\n  \"mcp\": [{ \"env\": s3cr3tVALUE}]\n}";
    world.put("cfg/inventory.json", broken);
    world.put("cfg/projects/shop.json", broken);
    let place = |file: &str| format!("inventory {} is not valid JSON at line 2, column 20", world.at(file));
    said(
        &world.run(&["list"]).await,
        1,
        "",
        &format!(
            "project default: {}\nproject shop: {}\n",
            place("cfg/inventory.json"),
            place("cfg/projects/shop.json")
        ),
    );
    said(
        &world.run(&["list", "--project", "shop"]).await,
        1,
        "",
        &format!("{}\n", place("cfg/projects/shop.json")),
    );
}
