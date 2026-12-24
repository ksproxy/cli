//! Command lines made at random, against what the Node version answered to each: the two streams, the exit code and
//! the files that the command changed. tests/random/make.mjs makes the cases.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::common::{RECORDED, Screen, World, run_on};
use ksp_base::js;
use serde_json::Value;

const SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/fake-ssh.sh");
// The one that also makes the shared connections that doctor opens.
const MASTER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cli/ssh-master.sh");

// `\d` of the pattern at the start of `text`, where `#` is a digit: the length that matches.
fn matches(text: &[char], pattern: &str) -> Option<usize> {
    let fits = |(at, want): (usize, char)| {
        text.get(at)
            .is_some_and(|c| if want == '#' { c.is_ascii_digit() } else { *c == want })
    };
    pattern.chars().enumerate().all(fits).then_some(pattern.len())
}

// What differs from run to run, as `steady` of make.mjs.
fn steady(text: &str, base: &str) -> String {
    let pid = format!("session pid {},", std::process::id());
    let running = format!("(pid {})", std::process::id());
    let text = text.replace(base, "@BASE@").replace(&pid, "session pid @PID@,");
    let text = text.replace(&running, "(pid @PID@)");
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    while at < chars.len() {
        let rest = &chars[at..];
        if let Some(length) = matches(rest, "####-##-##") {
            out.push_str("@DATE@");
            at += length;
            continue;
        }
        let boundary = at == 0 || !chars[at - 1].is_ascii_digit();
        if let Some(mut length) = matches(rest, "##:##:##").filter(|_| boundary) {
            let digits = rest[length..].iter().skip(1).take_while(|c| c.is_ascii_digit()).count();
            if rest.get(length) == Some(&'.') && digits > 0 && rest.get(length + 1 + digits) == Some(&'Z') {
                length += digits + 2;
            }
            out.push_str("@TIME@");
            at += length;
            continue;
        }
        // The name of a temporary file: the pid and twelve hex digits.
        if chars[at] == '.' {
            let pid = rest[1..].iter().take_while(|c| c.is_ascii_digit()).count();
            let hex = rest
                .get(pid + 2..pid + 14)
                .is_some_and(|name| name.iter().all(char::is_ascii_hexdigit));
            if pid > 0
                && rest.get(pid + 1) == Some(&'.')
                && hex
                && matches(&rest[(pid + 14).min(rest.len())..], ".tmp").is_some()
            {
                out.push_str(".@TMP@");
                at += pid + 18;
                continue;
            }
        }
        out.push(chars[at]);
        at += 1;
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
        // A file that all may write is made writable by others only: the group of a Mac user has members, so Node
        // there would name the group too, and the answers were recorded on Linux.
        let mode = u32::try_from(one["mode"].as_u64().unwrap_or(0o644)).unwrap();
        world.chmod(at, if mode & 0o002 != 0 { mode & !0o020 } else { mode });
        for folder in Path::new(at)
            .ancestors()
            .skip(1)
            .filter(|folder| !folder.as_os_str().is_empty())
        {
            world.chmod(folder.to_str().unwrap(), 0o755);
        }
    }
}

fn snapshot(folder: &Path, base: &str, into: &mut BTreeMap<String, String>) {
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
            snapshot(&path, base, into);
        } else {
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            into.insert(key, format!("{mode:o} {}", steady(&text, base)));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn command_lines_made_at_random_answer_as_node() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/random/cli.jsonl.gz");
    let reader = BufReader::new(flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap()));
    let mut lines = reader.lines().map(|line| js::parse(&line.unwrap()).unwrap());
    let head = lines.next().unwrap();
    let worlds = head["worlds"].as_array().unwrap();
    let mut wrong = Vec::new();
    let mut count = 0;
    for case in lines {
        count += 1;
        let world = World::new();
        let index = usize::try_from(case["world"].as_u64().unwrap()).unwrap();
        build(worlds[index].as_array().unwrap(), &world);
        let mut env = world.env.clone();
        let ssh = if case["opens"] == true { MASTER } else { SSH };
        env.insert("KSPROXY_SSH".into(), ssh.into());
        for (name, value) in case["env"].as_object().unwrap() {
            env.insert(name.clone(), value.as_str().unwrap().to_owned());
        }
        let args: Vec<&str> = case["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|word| word.as_str().unwrap())
            .collect();
        let screen = Screen {
            tty: case["tty"] == true,
            columns: case["columns"].as_u64(),
            stdin: case["stdin"] == true,
        };
        let mut before = BTreeMap::new();
        snapshot(Path::new(&world.base), &world.base, &mut before);
        let ran = run_on(&args, &env, screen).await;
        let mut after = BTreeMap::new();
        snapshot(Path::new(&world.base), &world.base, &mut after);
        let mut changed = serde_json::Map::new();
        for key in before.keys().chain(after.keys()) {
            if before.get(key) != after.get(key) {
                changed.insert(
                    key.clone(),
                    after.get(key).map_or(Value::Null, |text| text.clone().into()),
                );
            }
        }
        let got = (
            ran.code,
            steady(&ran.out, &world.base),
            steady(&ran.err, &world.base),
            Value::from(changed),
        );
        let want = (
            i32::try_from(case["code"].as_i64().unwrap()).unwrap(),
            // What --version printed is the version of the package.
            match case["out"].as_str().unwrap() {
                out if out == format!("{RECORDED}\n") => format!("{}\n", env!("CARGO_PKG_VERSION")),
                out => out.to_owned(),
            },
            case["err"].as_str().unwrap().to_owned(),
            case["changed"].clone(),
        );
        if got != want {
            wrong.push(format!(
                "world {index} {args:?} {}\n  Node {want:?}\n  Rust {got:?}",
                case["env"]
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {count} differ\n{}",
        wrong.len(),
        wrong.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(count >= 3000, "{count}");
}
