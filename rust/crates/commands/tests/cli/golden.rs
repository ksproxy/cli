//! test/golden/usage.txt to the letter: the inputs of the last-but-one test of test/golden.test.js.

use crate::common::{Ran, World, run};
use ksp_base::{Env, js};
use serde_json::{Value, json};

const GOLDEN: &str = include_str!("../../../../../test/golden/usage.txt");

// "### label" and what follows it.
fn sections() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in GOLDEN.split_inclusive('\n') {
        match line.strip_prefix("### ") {
            Some(label) => out.push((js::trim_end(label).to_owned(), String::new())),
            None => out.last_mut().unwrap().1.push_str(line),
        }
    }
    out
}

fn shown(ran: &Ran) -> String {
    format!("code: {}\n--- stdout\n{}--- stderr\n{}", ran.code, ran.out, ran.err)
}

#[track_caller]
fn same(label: &str, got: &str) {
    let all = sections();
    let at = all
        .iter()
        .position(|(name, _)| name == label)
        .unwrap_or_else(|| panic!("no section {label}"));
    let mut want = all[at].1.clone();
    // The file ends each record with a newline of its own.
    if want.ends_with("\n\n") && at + 1 < all.len() {
        want.pop();
    }
    assert_eq!(got.trim_end_matches('\n'), want.trim_end_matches('\n'), "### {label}");
}

async fn record(label: &str, args: &[&str], env: &Env) {
    same(label, &shown(&run(args, env).await));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_usage_and_the_usage_errors() {
    let env = Env::new();
    record("--help", &["--help"], &env).await;
    record("help is not a command", &["help"], &env).await;
    record("start --bogus", &["start", "--bogus"], &env).await;
    record("start --ssh without a list", &["start", "--ssh"], &env).await;
    record("start --kube without a list", &["start", "--kube"], &env).await;
    record("start --local without a list", &["start", "--local"], &env).await;
    record("log -n 0", &["log", "-n", "0"], &env).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn check_answers_as_the_file_says() {
    let world = World::new();
    let base = &world.base;
    for folder in ["work/sub", "work/vault", "kubedir"] {
        world.dir(folder);
    }
    for (name, text) in [
        ("work/a.txt", "a\n"),
        ("kube.yaml", "apiVersion: v1\n"),
        ("kubedir/kube2.yaml", "apiVersion: v1\n"),
    ] {
        world.put(name, text);
    }
    let work = world.at("work");
    let review = json!({"reviewer": "r1", "policy": "read-only"});
    let mut narrow = review.clone();
    narrow["programs"] = json!(["ls"]);
    let host = |name: &str, host: &str, allow: Value| json!({"name": name, "host": host, "allow": allow});
    let mut web1 = host("web1", "web1.example.com", json!(["uptime", "df -h"]));
    web1["review"] = review.clone();
    let mut jmp = host("jmp", "jmp.example.com", json!(["uptime"]));
    jmp["jumps"] = json!(["ssh -i .ssh/key user@bastion"]);
    let kube = |name: &str, file: String, port: u16| json!({"name": name, "kubeconfig": file, "proxyPort": port, "allow": ["get ..."]});
    let mut lab = kube("lab", world.at("kube.yaml"), 18001);
    lab["review"] = review.clone();
    world.inventory(json!({
        "reviewers": {"r1": {"baseUrl": "http://127.0.0.1:9/v1/", "model": "m"}},
        "ssh": [web1, host("web2", "web2.example.com", json!(["uptime"])), jmp, host("anyx", "any.example.com", json!("any"))],
        "kubernetes": [lab, kube("plain", world.at("kubedir/kube2.yaml"), 18002)],
        "local": [
            {"name": "infra", "cwd": work, "allow": ["cat *", "ls ..."], "review": narrow, "protect": ["vault"]},
            {"name": "bad", "cwd": world.at("kubedir"), "allow": ["ls"]},
            {"name": "broad", "cwd": "/", "allow": ["ls"]},
            {"name": "plainl", "cwd": work, "allow": ["pwd", "cat *"]},
        ],
    }));
    let labels: Vec<String> = sections().into_iter().map(|(label, _)| label).collect();
    let mut checked = 0;
    for label in &labels {
        let Some(words) = label.strip_prefix("check ") else {
            continue;
        };
        if words.starts_with("with") {
            continue;
        }
        let words = words.replace("<tmp>", base);
        let args: Vec<&str> = std::iter::once("check").chain(words.split(' ')).collect();
        let ran = run(&args, &world.env).await;
        same(label, &shown(&ran).replace(&work, "<folder>").replace(base, "<tmp>"));
        checked += 1;
    }
    assert_eq!(checked, 31);
    record("check without arguments", &["check"], &world.env).await;
    record("check with an unknown kind", &["check", "db", "x", "ls"], &world.env).await;
    record("check without a command", &["check", "ssh", "web1"], &world.env).await;
}

// The time of the day 09:05:07 of this machine, as `new Date(2026, 10, 21, 9, 5, 7)` of golden-entries.js.
fn morning() -> String {
    let local = jiff::tz::TimeZone::system()
        .to_ambiguous_timestamp(jiff::civil::date(2026, 11, 21).at(9, 5, 7, 0))
        .compatible()
        .unwrap();
    local.strftime("%Y-%m-%dT%H:%M:%S.000Z").to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn status_answers_as_the_file_says() {
    let world = World::new();
    let work = world.at("work");
    world.dir("work");
    world.put("st/s/ssh-web1", "");
    let pid = format!("session pid {},", std::process::id());
    let ran = async |env: &Env| shown(&run(&["status"], env).await).replace(&pid, "session pid <pid>,");
    same("status without a session", &ran(&world.env).await);
    let target = |mut extra: Value| {
        extra["allow"] = json!([]);
        extra["state"] = json!("up");
        extra
    };
    let web = |name: &str| {
        target(
            json!({"kind": "ssh", "name": name, "host": format!("{name}.example.com"), "socket": world.at(&format!("st/s/ssh-{name}"))}),
        )
    };
    let dead = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    world.session(
        "st/session",
        json!([
            web("web1"),
            web("web2"),
            target(json!({"kind": "kubernetes", "name": "lab", "proxyPort": dead})),
            target(json!({"kind": "local", "name": "infra", "cwd": work})),
            target(json!({"kind": "local", "name": "gone", "cwd": world.at("missing")})),
        ]),
    );
    same("status with a session", &ran(&world.env).await);
    let ts = morning();
    let line = |mut entry: Value| {
        let mut all = json!({"ts": ts});
        all.as_object_mut().unwrap().append(entry.as_object_mut().unwrap());
        all
    };
    world.log(
        "st/logs/audit.log",
        &[
            line(json!({"event": "session_start"})),
            line(json!({"event": "call", "tool": "ssh_exec", "kind": "ssh", "target": "web1", "command": "uptime", "decision": "allowed", "exitCode": 0})),
            line(json!({"event": "call", "tool": "kubectl", "kind": "kube", "target": "lab", "args": ["get", "pods"], "decision": "refused", "short": "x"})),
            line(json!({"event": "list"})),
        ],
    );
    same("status with a log", &ran(&world.env).await);
    let other = World::new();
    other.put("st/s/ssh-web1", "");
    other.dir("work");
    other.session(
        "st/session",
        json!([
            target(
                json!({"kind": "ssh", "name": "web1", "host": "web1.example.com", "socket": other.at("st/s/ssh-web1")})
            ),
            target(json!({"kind": "local", "name": "infra", "cwd": other.at("work")})),
        ]),
    );
    same("status with everything up", &ran(&other.env).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn list_answers_as_the_file_says() {
    let world = World::new();
    let sample = |key: &str, name: &str| -> Value {
        let mut entry = crate::common::kinds().by_key(key).unwrap().sample()[0].clone();
        entry.insert("name".into(), name.into());
        entry.into()
    };
    world.put(
        "cfg3/inventory.json",
        js::stringify(&json!({"ssh": [sample("ssh", "web1")]})),
    );
    world.put(
        "cfg3/projects/shop.json",
        js::stringify(&json!({
            "kubernetes": [sample("kubernetes", "lab")],
            "postgres": [sample("postgres", "orders-db")],
            "mcp": [sample("mcp", "cloudflare"), sample("mcp", "jira")],
        })),
    );
    world.put("cfg3/projects/empty.json", "{}");
    let mut env = world.env.clone();
    env.insert("KSPROXY_CONFIG_DIR".into(), world.at("cfg3"));
    for args in [
        &["list"][..],
        &["list", "--project", "shop"],
        &["list", "--project", "default"],
        &["list", "kube"],
        &["list", "postgres"],
        &["list", "mongo"],
        &["list", "db"],
        &["list", "ssh", "kube"],
        &["list", "--all"],
        &["list", "--project", "nope"],
    ] {
        let ran = run(args, &env).await;
        same(&args.join(" "), &shown(&ran).replace(&world.base, "<tmp>"));
    }
    env.insert("KSPROXY_CONFIG_DIR".into(), world.at("cfg4"));
    record("list without an inventory", &["list"], &env).await;
}
