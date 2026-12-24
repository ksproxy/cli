//! Lines of `ksproxy expose` made at random, against what the Node version did with each: the two streams, the exit
//! code, the files that changed, and what an expose that listens answers. tests/random/expose.mjs makes the cases.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ksp_base::{Env, js};
use ksp_commands::run_with;
use ksp_start::io::Io;
use ksp_start::signals::{ProcessSignals, Signal};
use serde_json::{Map, Value, json};
use tokio::task::JoinSet;

use crate::common::{RECORDED, World, host};
use crate::expose_more::{Out, post, words};
use crate::ports::free_port;

const SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/expose-ssh.sh");

// The length of `pattern` when `text` starts with it, where `#` is a digit.
fn matches(text: &[char], pattern: &str) -> Option<usize> {
    let fits = |(at, want): (usize, char)| {
        text.get(at)
            .is_some_and(|c| if want == '#' { c.is_ascii_digit() } else { *c == want })
    };
    pattern.chars().enumerate().all(fits).then_some(pattern.len())
}

fn run_of(text: &[char], is: impl Fn(char) -> bool) -> usize {
    text.iter().take_while(|c| is(**c)).count()
}

// What differs from run to run, as `steady` of expose.mjs.
fn steady(text: &str, base: &str, port: u16) -> String {
    let text = text
        .replace(base, "@BASE@")
        .replace(&format!("127.0.0.1:{port}"), "127.0.0.1:@PORT@")
        .replace(&format!("(pid {})", std::process::id()), "(pid @PID@)");
    let chars: Vec<char> = text.chars().collect();
    let token = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    let mut out = String::new();
    let mut at = 0;
    while at < chars.len() {
        let rest = &chars[at..];
        let boundary = at == 0 || !chars[at - 1].is_ascii_digit();
        let (length, shown) = if matches(rest, "ksp_").is_some() && run_of(&rest[4..], token) >= 43 {
            (47, "@TOKEN@")
        } else if run_of(&rest[..rest.len().min(64)], hex) == 64 {
            (64, "@HASH@")
        } else if let Some(length) = matches(rest, "####-##-##") {
            (length, "@DATE@")
        } else if let Some(mut length) = matches(rest, "##:##:##").filter(|_| boundary) {
            if rest.get(length) == Some(&'.') {
                let digits = run_of(&rest[length + 1..], |c| c.is_ascii_digit());
                if digits > 0 && rest.get(length + 1 + digits) == Some(&'Z') {
                    length += digits + 2;
                }
            }
            (length, "@TIME@")
        } else {
            out.push(chars[at]);
            at += 1;
            continue;
        };
        out.push_str(shown);
        at += length;
    }
    out
}

fn build(files: &[Value], world: &World) {
    for one in files {
        let at = one["at"].as_str().unwrap();
        let text = one["text"].as_str().unwrap();
        let text = text
            .replace("@BASE@", &world.base)
            .replace("@PID@", &std::process::id().to_string());
        world.put(at, text);
        world.chmod(at, u32::try_from(one["mode"].as_u64().unwrap_or(0o644)).unwrap());
        for folder in Path::new(at)
            .ancestors()
            .skip(1)
            .filter(|folder| !folder.as_os_str().is_empty())
        {
            world.chmod(folder.to_str().unwrap(), 0o755);
        }
    }
}

// Of a log, what a line says that does not differ from run to run.
fn rows(text: &str) -> String {
    let lines = text.split('\n').filter(|line| !line.is_empty()).map(|line| {
        let entry = js::parse(line).unwrap();
        ["event", "message", "tool", "target", "decision", "from"]
            .map(|field| entry[field].as_str().unwrap_or_default().to_owned())
            .join("|")
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn snapshot(folder: &Path, base: &str, port: u16, into: &mut BTreeMap<String, String>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let found = std::fs::symlink_metadata(&path).unwrap();
        let mode = found.permissions().mode() & 0o777;
        let key = path
            .to_str()
            .unwrap()
            .strip_prefix(&format!("{base}/"))
            .unwrap()
            .to_owned();
        if found.is_dir() {
            into.insert(key, format!("dir {mode:o}"));
            snapshot(&path, base, port, into);
        } else {
            let mut text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            if key.ends_with("audit.log") {
                text = rows(&text);
            }
            into.insert(key, format!("{mode:o} {}", steady(&text, base, port)));
        }
    }
}

fn files_of(world: &World, port: u16) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    snapshot(Path::new(&world.base), &world.base, port, &mut files);
    files
}

// Whether the lines of the token are there, the last one whole.
fn listening(out: &str) -> bool {
    let dated = out.contains("[listen] token from ") && out.ends_with("/mcp\n");
    let made = out.contains("it is shown only now\nclaude mcp add ") && out.ends_with("\"\n");
    dated || made
}

async fn replay(world: &World, case: &Value, port: u16) -> Value {
    let mut env: Env = world.env.clone();
    env.insert("KSPROXY_SSH".into(), SSH.into());
    env.insert("NO_COLOR".into(), "1".into());
    env.insert("SHOP_CACHE_PASSWORD".into(), "made-up".into());
    let args: Vec<String> = case["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_str().unwrap().replace("@BASE@", &world.base))
        .map(|word| word.replace("@PORT@", &port.to_string()))
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let tty = case["tty"] == true;
    let before = files_of(world, port);
    let (out, err) = (Out::new(tty), Out::new(tty));
    let signals = ProcessSignals::listen().unwrap();
    let mut host = host(Arc::default(), Arc::default());
    host.io = Io {
        stdout: out.clone(),
        stderr: err.clone(),
    };
    host.signals = Some(signals.clone());
    host.input_tty = Some(false);
    let args = words(&args);
    let task = tokio::spawn(async move { run_with(args, env, host).await });
    for _ in 0..4000 {
        if task.is_finished() || listening(&out.get()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let mut sent = Vec::new();
    if !task.is_finished() {
        let text = out.get();
        let token = text.split_once("Bearer ").and_then(|(_, rest)| rest.split('"').next());
        for one in case["sent"].as_array().unwrap() {
            let path = one["path"].as_str().unwrap();
            let message = json!({"jsonrpc": "2.0", "id": sent.len(), "method": one["method"], "params": one["params"]});
            let answered = post(port, path, token.unwrap_or("ksp_none"), &message).await;
            let (status, body) = answered.unwrap_or_default();
            let mut got = one.clone();
            got["status"] = status.into();
            got["body"] = steady(&body, &world.base, port).into();
            sent.push(got);
        }
        signals.send(Signal::Interrupt);
    }
    let ended = tokio::time::timeout(Duration::from_secs(20), task).await;
    let code = ended.expect("it ends").expect("no panic");
    let after = files_of(world, port);
    let mut changed = Map::new();
    for key in before.keys().chain(after.keys()) {
        if before.get(key) != after.get(key) {
            let now = after.get(key).map_or(Value::Null, |text| text.clone().into());
            changed.insert(key.clone(), now);
        }
    }
    json!({
        "code": code,
        "out": steady(&out.get(), &world.base, port),
        "err": steady(&err.get(), &world.base, port),
        "changed": changed,
        "sent": sent,
    })
}

// The ports of the cases that are done. `free_port` holds a file open for each port it gives until the program ends, so
// a new one for each case would take more open files than a user may have: there are never more ports here than cases
// run beside each other.
static DONE_WITH: Mutex<Vec<u16>> = Mutex::new(Vec::new());

// The recorded version, where it stands as that of ksproxy, is that of the package.
fn this_version(value: &mut Value) {
    match value {
        Value::String(text) => {
            let form = |version: &str| format!(r#""version":"{version}""#);
            *text = text.replace(&form(RECORDED), &form(env!("CARGO_PKG_VERSION")));
        }
        Value::Array(items) => items.iter_mut().for_each(this_version),
        Value::Object(object) => object.values_mut().for_each(this_version),
        _ => {}
    }
}

// The difference of one case, or None. A port that was free a moment ago can be taken by a case beside it: once more.
async fn checked(number: usize, world_files: Arc<Value>, case: Value) -> Option<String> {
    let mut want = json!({
        "code": case["code"], "out": case["out"], "err": case["err"],
        "changed": case["changed"], "sent": case["sent"],
    });
    this_version(&mut want);
    let index = usize::try_from(case["world"].as_u64().unwrap()).unwrap();
    let mut got = Value::Null;
    for _ in 0..2 {
        let world = World::new();
        build(world_files[index].as_array().unwrap(), &world);
        let kept = DONE_WITH.lock().unwrap().pop();
        let port = kept.unwrap_or_else(free_port);
        got = replay(&world, &case, port).await;
        if !got["err"].as_str().unwrap_or_default().contains("EADDRINUSE") {
            DONE_WITH.lock().unwrap().push(port);
            break;
        }
    }
    (got != want).then(|| {
        format!(
            "{number}: world {index} {} tty {}\n  Node {}\n  Rust {}",
            case["args"],
            case["tty"],
            js::stringify(&want),
            js::stringify(&got)
        )
    })
}

// How many cases run beside each other.
const BESIDE: usize = 16;

#[tokio::test(flavor = "multi_thread")]
async fn lines_of_expose_made_at_random_do_as_node() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/random/expose.jsonl.gz");
    let reader = BufReader::new(flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap()));
    let mut lines = reader.lines().map(|line| js::parse(&line.unwrap()).unwrap());
    let head = lines.next().unwrap();
    let worlds = Arc::new(head["worlds"].clone());
    let mut running = JoinSet::new();
    let mut wrong = Vec::new();
    let mut count = 0;
    for case in lines {
        count += 1;
        if running.len() == BESIDE {
            wrong.extend(running.join_next().await.unwrap().unwrap());
        }
        running.spawn(checked(count, worlds.clone(), case));
    }
    while let Some(done) = running.join_next().await {
        wrong.extend(done.unwrap());
    }
    assert_eq!(count, 3000);
    assert!(
        wrong.is_empty(),
        "{} of {count} differ\n{}",
        wrong.len(),
        wrong.iter().take(6).cloned().collect::<Vec<_>>().join("\n")
    );
}
