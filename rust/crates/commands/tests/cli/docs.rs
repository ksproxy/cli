//! The cases of test/examples-doc.test.js and test/agent-setup-doc.test.js that need the list of kinds: the pages under
//! docs/ are true to the program. The verdicts of their examples are in other.rs.

use std::sync::Arc;

use ksp_base::js;
use ksp_base::traits::{Kind, Kinds, TunnelWay, cli_name};
use serde_json::Value;

use crate::common::kinds;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
const WORKED: [(&str, &str); 2] = [
    ("Example: logs of a service on a server", "ssh"),
    ("Example: a database behind a bastion server", "postgres"),
];

fn read(name: &str) -> String {
    std::fs::read_to_string(format!("{ROOT}/{name}")).unwrap()
}

fn all() -> Vec<Arc<dyn Kind>> {
    let Kinds(list) = &*kinds();
    list.clone()
}

fn setup() -> String {
    read("docs/AGENT-SETUP.md")
}

// The lines of the "## " section of this heading; a heading inside a fenced block is none.
fn section(page: &str, heading: &str) -> Vec<String> {
    let (mut fence, mut inside, mut lines) = (false, false, Vec::new());
    for line in page.lines() {
        if line.starts_with("```") {
            fence = !fence;
        }
        if let Some(found) = line.strip_prefix("## ").filter(|_| !fence) {
            inside = found == heading;
        } else if inside {
            lines.push(line.to_owned());
        }
    }
    assert!(!lines.is_empty(), "{heading}");
    lines
}

// The text of the block that the prompt is, its lines joined by single spaces.
fn prompt() -> String {
    let page = setup();
    let block = page
        .split_once("```text\nYou help")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let words: Vec<&str> = block.split([' ', '\n']).filter(|word| !word.is_empty()).collect();
    format!("You help{}", words.join(" "))
}

// The first json block of a section.
fn entry(lines: &[String]) -> Value {
    let start = lines.iter().position(|line| line == "```json").unwrap() + 1;
    let block = lines[start..].iter().take_while(|line| *line != "```");
    js::parse(&block.map(String::as_str).collect::<Vec<_>>().join("\n")).unwrap()
}

#[test]
fn every_kind_has_its_page_and_no_page_names_a_kind_that_does_not_exist() {
    let mut pages: Vec<String> = std::fs::read_dir(format!("{ROOT}/docs/kinds"))
        .unwrap()
        .filter_map(|one| {
            one.unwrap()
                .file_name()
                .to_str()?
                .strip_suffix(".md")
                .map(str::to_owned)
        })
        // The page of the kinds of the owner, which are no kinds of ksproxy (tests/cli/own.rs checks it).
        .filter(|name| name != "own")
        .collect();
    pages.sort();
    let mut keys: Vec<String> = all().iter().map(|kind| kind.names().key.to_owned()).collect();
    keys.sort();
    assert_eq!(pages, keys);
}

#[test]
fn the_table_of_examples_has_the_kinds_in_order_each_with_a_link() {
    let rows: Vec<(String, String)> = read("docs/EXAMPLES.md")
        .lines()
        .filter_map(|line| line.strip_prefix("| ["))
        .map(|row| {
            let (name, rest) = row.split_once("](").expect(row);
            let (link, _) = rest.split_once(") |").expect(row);
            (name.to_owned(), link.to_owned())
        })
        .collect();
    let want: Vec<(String, String)> = all()
        .iter()
        .map(|kind| kind.names().key)
        .map(|key| (key.to_owned(), format!("kinds/{key}.md#examples")))
        .collect();
    assert_eq!(rows, want);
}

#[test]
fn every_kind_page_has_one_examples_section_that_opens_with_a_read_only_and_a_read_and_write_example() {
    for kind in all() {
        let key = kind.names().key;
        let page = read(&format!("docs/kinds/{key}.md"));
        let (mut fence, mut inside, mut sections) = (false, false, 0);
        let (mut labels, mut names) = (Vec::new(), Vec::new());
        let mut block: Option<String> = None;
        for line in page.lines() {
            if line.starts_with("```") {
                fence = !fence;
                if fence && inside && js::trim(line) == "```json" && names.len() < labels.len() {
                    block = Some(String::new());
                } else if let Some(json) = block.take() {
                    names.push(js::to_text(&js::parse(&json).unwrap()["name"]));
                }
                continue;
            }
            if fence {
                if let Some(json) = &mut block {
                    json.push_str(line);
                    json.push('\n');
                }
                continue;
            }
            if let Some(heading) = line.strip_prefix("## ") {
                inside = js::trim(heading) == "Examples";
                sections += u32::from(inside);
                continue;
            }
            for label in ["Read-only", "Read and write", "Another example"] {
                if line.starts_with(&format!("**{label}:**")) {
                    assert!(inside, "{key}: an example outside the Examples section: {line}");
                    labels.push(label);
                }
            }
        }
        assert_eq!(sections, 1, "{key}: one \"## Examples\" section");
        assert_eq!(labels[..2], ["Read-only", "Read and write"], "{key}");
        assert!(labels[2..].iter().all(|label| *label == "Another example"), "{key}");
        assert_eq!(names.len(), labels.len(), "{key}");
        let different: std::collections::BTreeSet<&String> = names.iter().collect();
        assert_eq!(different.len(), names.len(), "{key}: {names:?}");
    }
}

// Every command of the setup page that starts ksproxy doctor or ksproxy start, from code blocks and from inline code.
fn command_lines(page: &str) -> Vec<String> {
    let starts = |text: &str| {
        ["ksproxy doctor", "ksproxy start"].iter().any(|command| {
            text.strip_prefix(command)
                .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
        })
    };
    let mut lines: Vec<String> = page.lines().filter(|line| starts(line)).map(str::to_owned).collect();
    for (at, _) in page.match_indices("`ksproxy ") {
        let code = page[at + 1..].split_once('`').map_or("", |(code, _)| code);
        if starts(code) {
            lines.push(code.to_owned());
        }
    }
    lines
}

#[test]
fn every_doctor_and_start_command_of_the_setup_page_uses_real_flags_and_the_names_of_the_page() {
    let page = setup();
    let kinds = kinds();
    let entries: Vec<(String, String)> = WORKED
        .iter()
        .map(|(heading, key)| ((*key).to_owned(), js::to_text(&entry(&section(&page, heading))["name"])))
        .collect();
    // A name that is no entry of the page: the target of the mcp example, and the placeholder of a project.
    let other = ["jira", "NAME"];
    let lines = command_lines(&page);
    assert!(lines.len() >= 10, "the page has commands to check");
    for line in lines {
        let mut words = line.strip_suffix("...").unwrap_or(&line).split(' ').skip(1);
        let command = words.next().unwrap();
        assert!(command == "doctor" || command == "start", "{line}");
        while let Some(word) = words.next() {
            if word == "--all" || word.is_empty() {
                continue;
            }
            if word == "--project" {
                let name = words.next().unwrap();
                assert!(other.contains(&name), "{name} is no project name of the page: {line}");
            } else if let Some(kind) = word.strip_prefix("--").and_then(|flag| kinds.by_flag(flag)) {
                let name = words.next().unwrap();
                let entry = (kind.names().key.to_owned(), name.to_owned());
                assert!(entries.contains(&entry) || other.contains(&name), "{name}: {line}");
            } else {
                // Only doctor takes target names as plain words; start takes none.
                assert!(!word.starts_with('-'), "{word} is no flag of {command}: {line}");
                assert_eq!(
                    command, "doctor",
                    "{word} is neither a flag nor the value of one: {line}"
                );
                assert!(
                    entries.iter().any(|(_, name)| name == word) || other.contains(&word),
                    "{word} is no name of the page: {line}"
                );
            }
        }
    }
}

#[test]
fn the_prompt_keeps_its_rules_and_the_rules_section_keeps_the_agent_from_start_and_doctor() {
    let prompt = prompt();
    let never = prompt.split_once("Never run ").unwrap().1.split('.').next().unwrap();
    for command in ["ksproxy start", "ksproxy doctor", "ksproxy init", "ksproxy token"] {
        assert!(
            never.contains(&format!("`{command}`")),
            "the Never run sentence names {command}"
        );
    }
    for name in [
        "KSPROXY_CONFIG_DIR",
        "XDG_CONFIG_HOME",
        "KSPROXY_STATE_DIR",
        "MCP client configuration",
    ] {
        assert!(prompt.contains(name), "{name}");
    }
    let reads = prompt.split("Never read ").skip(1);
    let mut reads = reads.map(|rest| rest.split(['.', ':']).next().unwrap());
    assert!(reads.any(|sentence| sentence.contains("any file that holds a secret")));
    assert!(prompt.contains("Never edit the inventory file"));
    let rules = section(&setup(), "The rules that keep you in control").join(" ");
    assert!(rules.contains("never runs `ksproxy start`"));
    assert!(rules.contains("does not run `ksproxy doctor`"));
    assert!(!rules.contains("may run") && !rules.contains("can run"));
    for name in ["KSPROXY_CONFIG_DIR", "XDG_CONFIG_HOME", "KSPROXY_STATE_DIR"] {
        assert!(rules.contains(name), "{name}");
    }
}

#[test]
fn the_prompt_names_pages_that_exist() {
    let page = setup();
    let block = page.split_once("```text\n").unwrap().1.split_once("```").unwrap().0;
    let pages: Vec<&str> = block
        .split("https://github.com/ksproxy/cli/blob/main/")
        .skip(1)
        .map(|rest| rest.split([' ', '\n']).next().unwrap())
        .collect();
    assert_eq!(pages, ["docs/kinds/LIST.md", "docs/RULES.md"]);
    let exists = |name: &str| std::path::Path::new(&format!("{ROOT}/docs/{name}")).exists();
    assert!(exists("RULES.md"));
    for name in ["SERVICES.md", "TUNNELS.md"] {
        assert!(block.contains(name) && exists(name), "{name}");
    }
}

#[test]
fn the_prompt_lists_the_kind_words_and_the_inventory_lists() {
    let prompt = prompt();
    let after = |start: &str| {
        let list = prompt.split_once(start).unwrap().1.split(". ").next().unwrap();
        list.split(',')
            .flat_map(|part| part.split(" or "))
            .map(|word| js::trim(word).trim_end_matches('.').to_owned())
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
    };
    let words: Vec<&str> = all().iter().map(|kind| cli_name(&**kind)).collect();
    assert_eq!(after("KIND is one of: "), words);
    let keys: Vec<&str> = all().iter().map(|kind| kind.names().key).collect();
    assert_eq!(after("the inventory it goes in: "), keys);
}

// The table of every kind: one row for each kind, as the cells of its line.
fn rows() -> Vec<Vec<String>> {
    let rows: Vec<Vec<String>> = section(&setup(), "Every kind")
        .iter()
        .filter(|line| line.starts_with("| `"))
        .map(|line| line.split('|').map(|cell| js::trim(cell).to_owned()).collect())
        .collect();
    assert_eq!(rows.len(), all().len());
    rows
}

#[test]
fn the_table_of_every_kind_has_the_real_key_flag_and_tunnel_of_each() {
    for (row, kind) in rows().iter().zip(all()) {
        let names = kind.names();
        let key = names.key;
        assert_eq!(row[1], format!("`{key}`"));
        assert_eq!(row[2], format!("`\"{key}\"`"), "{key}");
        match names.flag {
            None => assert!(row[3].starts_with("none"), "{key}"),
            Some(flag) => assert_eq!(row[3], format!("`--{flag}`"), "{key}"),
        }
        assert!(row[7].contains(&format!("(kinds/{key}.md#examples)")), "{key}");
        let tunnel = if key == "kubernetes" {
            "its own"
        } else if kind.tunnel_way() == TunnelWay::None {
            "no"
        } else {
            "yes"
        };
        assert!(row[5].starts_with(tunnel), "{key}: {}", row[5]);
    }
}

// The fields of an entry that name an environment variable: every key that ends in Env, at any depth.
fn env_fields(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            for (key, inner) in object {
                if key.ends_with("Env") {
                    found.push(key.clone());
                }
                env_fields(inner, found);
            }
        }
        Value::Array(list) => list.iter().for_each(|inner| env_fields(inner, found)),
        _ => {}
    }
}

#[test]
fn the_secret_column_names_the_secret_fields_of_each_kind() {
    // The sources of the kinds: a field that the table names is one that the code knows.
    let mut sources = String::new();
    for part in [
        "base", "kinds", "ssh", "kube", "http", "sql", "data", "mcpkind", "local",
    ] {
        let mut folders = vec![std::path::PathBuf::from(format!("{ROOT}/rust/crates/{part}/src"))];
        while let Some(folder) = folders.pop() {
            for one in std::fs::read_dir(folder).unwrap() {
                let path = one.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    sources.push_str(&std::fs::read_to_string(path).unwrap_or_default());
                }
            }
        }
    }
    for (row, kind) in rows().iter().zip(all()) {
        let key = kind.names().key;
        let cell = &row[4];
        let named: Vec<&str> = cell
            .split('`')
            .skip(1)
            .step_by(2)
            .filter(|word| word.ends_with("Env"))
            .collect();
        let sample = kind.sample().into_iter().next().unwrap_or_default();
        let mut fields = Vec::new();
        env_fields(&Value::Object(sample.clone()), &mut fields);
        for field in fields {
            assert!(named.contains(&field.as_str()), "{key}: {field}");
        }
        // A kind that holds no secret variable: its cell says none.
        if ["local", "sqlite"].contains(&key) {
            assert!(cell.starts_with("none") && named.is_empty(), "{key}: {cell}");
        }
        for field in named {
            assert!(sources.contains(field), "{key}: {field} is no field");
        }
    }
}

#[test]
fn the_setup_page_says_how_to_stop_the_session_and_what_a_kind_without_a_flag_has() {
    let prompt = prompt();
    let item = prompt.split_once("2. Keep it read-only").unwrap().1;
    let item = item.split_once(" 3. Never write").unwrap().0;
    let classes: Vec<&str> = item
        .split('[')
        .skip(1)
        .filter_map(|rest| rest.split_once(']').map(|(class, _)| class))
        .collect();
    assert!(classes.len() >= 3, "item 2 shows word classes");
    for class in classes {
        assert!(!class.contains(['.', '/']), "[{class}] must hold no . and no /");
    }
    let without: Vec<&str> = all()
        .iter()
        .filter(|kind| kind.names().flag.is_none())
        .map(|kind| kind.names().key)
        .collect();
    assert!(!without.is_empty());
    for key in without {
        assert!(prompt.contains(&format!("{key} has none")), "{key}");
    }
    let page = setup();
    for (heading, _) in WORKED {
        let text = section(&page, heading).join("\n");
        let stop = text.find("stop it with Ctrl-C").expect(heading);
        let doctor = text.find("\nksproxy doctor ").expect(heading);
        assert!(stop < doctor, "{heading}");
    }
}
