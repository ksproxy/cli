//! The words of a sample line of a document and what `ksproxy check` says of it: from test/examples-doc and
//! test/agent-setup-doc.

use crate::common::{World, kinds, run};
use ksp_base::traits::cli_name;
use ksp_base::{Env, js};
use serde_json::{Value, json};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
const KAFKA_CLIENTS: [&str; 6] = [
    "kafka-topics",
    "kafka-consumer-groups",
    "kafka-configs",
    "kafka-acls",
    "kafka-log-dirs",
    "kafka-broker-api-versions",
];

// The words of a sample line as a shell would split them.
fn shell_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let (mut word, mut quote) = (None::<String>, None::<char>);
    for c in line.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => word.get_or_insert_default().push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c == ' ' => words.extend(word.take()),
            None => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

struct Example {
    entry: Value,
    // Allowed, the command line, and what stands after it.
    samples: Vec<(bool, String, String)>,
}

fn sample(line: &str) -> Option<(bool, String, String)> {
    let (allowed, rest) = match line.strip_prefix("- **Allowed:** `") {
        Some(rest) => (true, rest),
        None => (false, line.strip_prefix("- **Refused:** `")?),
    };
    let (command, after) = rest.split_once('`')?;
    Some((allowed, command.to_owned(), after.to_owned()))
}

// Each json block of the text that starts after a line that `starts` takes, with the sample lines that follow it.
fn examples(text: &str, starts: impl Fn(&str) -> bool) -> Vec<Example> {
    let mut out: Vec<Example> = Vec::new();
    let (mut armed, mut block) = (false, None::<String>);
    for line in text.lines() {
        if let Some(json) = &mut block {
            if line.starts_with("```") {
                out.push(Example {
                    entry: js::parse(json).unwrap(),
                    samples: Vec::new(),
                });
                block = None;
            } else {
                json.push_str(line);
                json.push('\n');
            }
        } else if starts(line) {
            armed = true;
        } else if armed && js::trim(line) == "```json" {
            armed = false;
            block = Some(String::new());
        } else if let (Some(found), Some(example)) = (sample(line), out.last_mut()) {
            example.samples.push(found);
        }
    }
    out
}

fn program(world: &World, name: &str) -> String {
    let file = format!("bin/{name}");
    world.put(&file, "#!/bin/sh\nexit 1\n");
    world.chmod(&file, 0o755);
    world.at(&file)
}

// A configuration folder whose inventory holds the entry, with what the check of the kind looks up beside it.
fn world_for(key: &str, mut entry: Value) -> (World, Env, Vec<String>) {
    let world = World::new();
    world.dir("bin");
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    if key == "local" {
        world.dir("work");
        entry["cwd"] = world.at("work").into();
    }
    if key == "command" {
        let named = text(&entry["program"]);
        let made = program(&world, named.rsplit('/').next().unwrap());
        if named.starts_with('/') {
            entry["program"] = made.into();
        }
    }
    if key == "kafka" {
        for name in KAFKA_CLIENTS {
            program(&world, name);
        }
        entry["binDir"] = world.at("bin").into();
        world.put("client.properties", "");
        if entry.get("clientConfig").is_some() {
            entry["clientConfig"] = world.at("client.properties").into();
        }
        if entry["credentials"]["clientConfig"]["from"] == "file" {
            entry["credentials"]["clientConfig"] = json!({"from": "file", "key": world.at("client.properties")});
        }
    }
    let roots: Vec<String> = entry["fileRoots"]
        .as_array()
        .map(|roots| roots.iter().map(text).collect())
        .unwrap_or_default();
    if !roots.is_empty() {
        for root in &roots {
            world.dir(root.trim_start_matches('/'));
        }
        entry["fileRoots"] = roots
            .iter()
            .map(|root| Value::from(format!("{}{root}", world.base)))
            .collect::<Vec<_>>()
            .into();
    }
    let mut inventory = json!({});
    inventory[key] = json!([entry]);
    world.inventory(inventory);
    let mut env = Env::new();
    env.insert("PATH".into(), world.at("bin"));
    env.insert("KSPROXY_CONFIG_DIR".into(), world.at("cfg"));
    env.insert("KSPROXY_STATE_DIR".into(), world.at("st"));
    (world, env, roots)
}

// A word of a sample call that names a path in one of the file roots names it below the folder of the test.
fn in_roots(world: &World, roots: &[String], word: &str) -> String {
    for root in roots {
        let Some(at) = word.find(root.as_str()) else { continue };
        let after = word[at + root.len()..].chars().next();
        if after.is_some_and(|c| c != '/') {
            continue;
        }
        let named = format!("{}{}", world.base, &word[at..]);
        if named != format!("{}{root}", world.base) {
            world.put(word[at..].trim_start_matches('/'), "");
        }
        return format!("{}{named}", &word[..at]);
    }
    word.to_owned()
}

async fn decides(key: &str, example: &Example, where_: &str, quotes: bool) {
    let kinds = kinds();
    let kind = kinds.by_key(key).unwrap();
    let name = example.entry["name"].as_str().unwrap().to_owned();
    let (world, env, roots) = world_for(key, example.entry.clone());
    for (allowed, line, after) in &example.samples {
        let words: Vec<String> = shell_words(line)
            .iter()
            .map(|word| in_roots(&world, &roots, word))
            .collect();
        assert_eq!(
            words[..4],
            ["ksproxy", "check", cli_name(kind), &name],
            "{where_}: {line}"
        );
        let args: Vec<&str> = words[1..].iter().map(String::as_str).collect();
        let ran = run(&args, &env).await;
        let said = format!("{where_}: {line}\n{}{}", ran.out, ran.err);
        assert_eq!(ran.code, i32::from(!allowed), "{said}");
        assert!(
            ran.out
                .starts_with(if *allowed { "ALLOWED by rule: " } else { "DENIED: " }),
            "{said}"
        );
        assert_eq!(ran.err, "", "{said}");
        // A refused line of the setup page quotes the refusal.
        if quotes && !allowed {
            let quoted = after
                .split('`')
                .skip(1)
                .step_by(2)
                .find(|quoted| quoted.starts_with("DENIED: "))
                .unwrap();
            assert!(ran.out.starts_with(quoted), "{said}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_example_of_a_kind_page_gets_the_verdicts_of_the_page() {
    let mut count = 0;
    for kind in &kinds().0 {
        let key = kind.names().key;
        let page = std::fs::read_to_string(format!("{ROOT}/docs/kinds/{key}.md")).unwrap();
        let marker = |line: &str| {
            ["**Read-only:**", "**Read and write:**", "**Another example:**"]
                .iter()
                .any(|m| line.starts_with(m))
        };
        let found = examples(&page, marker);
        assert!(found.len() >= 2, "{key}");
        for example in &found {
            assert!(
                example.samples.iter().any(|s| s.0) && example.samples.iter().any(|s| !s.0),
                "{key}"
            );
            decides(key, example, key, false).await;
            count += 1;
        }
    }
    assert!(count >= 28, "{count}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_examples_of_the_setup_page_get_the_verdicts_of_the_page() {
    let page = std::fs::read_to_string(format!("{ROOT}/docs/AGENT-SETUP.md")).unwrap();
    for (heading, key) in [
        ("## Example: logs of a service on a server", "ssh"),
        ("## Example: a database behind a bastion server", "postgres"),
    ] {
        let section = page
            .split_once(&format!("\n{heading}\n"))
            .unwrap()
            .1
            .split("\n## ")
            .next()
            .unwrap()
            .to_owned();
        let found = examples(&format!("x\n{section}"), |line| line == "x");
        let example = &found[0];
        assert!(
            example.samples.iter().filter(|s| s.0).count() >= 2 && example.samples.iter().filter(|s| !s.0).count() >= 2,
            "{heading}"
        );
        decides(key, example, heading, true).await;
    }
}
