//! The two cases of test/private-files-protect.test.js on the rules of command and kubernetes with the names that a Mac
//! takes for one file. A rule takes the platform of the program, so the answers of a Mac are asserted on a Mac, on its
//! own file system, and those of Node on Linux for the same words on Linux.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::collections::BTreeSet;

use ksp_base::traits::ValidateCtx;
use ksp_base::{Env, Object};
use serde_json::{Value, json};

const MAC: bool = cfg!(target_os = "macos");

// `macWorld`: a state folder with a private file, and a folder of the project beside it.
struct World {
    base: String,
    key: String,
    plain: String,
    env: Env,
}

impl World {
    fn new(name: &str) -> World {
        let base = std::env::temp_dir().join(format!("ksp-mac-{name}-{}", tmp_names::tag()));
        std::fs::create_dir_all(&base).expect("the folder");
        let base = base.canonicalize().expect("the path").to_string_lossy().into_owned();
        let key = format!("{base}/{name}/session/private/web1.identityFile");
        let plain = format!("{base}/proj/plain.txt");
        for (file, text) in [(&key, "made-up\n"), (&plain, "a\n")] {
            std::fs::create_dir_all(std::path::Path::new(file).parent().expect("a folder")).expect("made");
            std::fs::write(file, text).expect("written");
        }
        let env = Env::from([
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
            ("KSPROXY_STATE_DIR".to_owned(), format!("{base}/{name}")),
            ("KSPROXY_CONFIG_DIR".to_owned(), format!("{base}/cfg")),
        ]);
        World { base, key, plain, env }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.base).ok();
    }
}

// What a rule of this target says of the input: "yes", or the short reason.
fn short(key: &str, entry: Value, input: &Value, env: &Env) -> String {
    let kinds = ksp_kinds::all();
    let kind = kinds.by_key(key).expect("a kind");
    let entry: Object = entry.as_object().expect("an entry").clone();
    let ctx = &mut ValidateCtx {
        reviewers: &Object::new(),
        seen_ports: &mut BTreeSet::new(),
    };
    let target = kind.validate(&entry, key, ctx).expect("a target");
    let decided = kind.decide(&target, input, env);
    if decided.is_allowed() {
        "yes".to_owned()
    } else {
        decided.to_json()["short"].as_str().unwrap_or_default().to_owned()
    }
}

fn every_word(word: &str, env: &Env) -> String {
    let entry = json!({"name": "c", "program": "/bin/cat", "allow": ["*"]});
    short("command", entry, &json!(word), env)
}

fn env_file(word: &str, env: &Env) -> String {
    let entry = json!({"name": "k", "kubeconfig": "/k", "proxyPort": 18001,
        "allow": ["create configmap * --from-env-file *"]});
    short(
        "kubernetes",
        entry,
        &json!(["create", "configmap", "x", "--from-env-file", word]),
        env,
    )
}

// "the rules of command and kubernetes keep every such name out"
#[test]
fn the_rules_of_command_and_kubernetes_keep_every_name_of_a_private_file_out() {
    let w = World::new("State");
    let rows = [
        (w.key.clone(), "ksproxy files", "ksproxy files"),
        (w.key.replace("State", "STATE"), "ksproxy files", "yes"),
        (format!("/System/Volumes/Data{}", w.key), "ksproxy files", "yes"),
        (format!("/.nofollow{}", w.key), "system path", "yes"),
        (w.plain.clone(), "yes", "yes"),
    ];
    for (word, mac, linux) in &rows {
        let want = if MAC { *mac } else { *linux };
        assert_eq!(every_word(word, &w.env), want, "command {word}");
        assert_eq!(env_file(word, &w.env), want, "kubernetes {word}");
    }
    // A program may read a whole folder.
    let want = if MAC { "ksproxy files" } else { "yes" };
    assert_eq!(every_word(&ksp_base::js::upper(&w.base), &w.env), want);
}

// "a manifest is never one of them, also when a rule writes it under another name"
#[test]
fn a_manifest_is_never_a_private_file_whatever_name_a_rule_writes() {
    let w = World::new("St\u{e0}te");
    let rows = [
        (w.key.clone(), "-f: ksproxy files", "-f: ksproxy files"),
        (
            w.key.replace("St\u{e0}te", "ST\u{c0}TE"),
            "-f: ksproxy files",
            "-f: file not found",
        ),
        (
            w.key.replace("St\u{e0}te", "Sta\u{300}te"),
            "-f: ksproxy files",
            "-f: file not found",
        ),
        (
            format!("/System/Volumes/Data{}", w.key),
            "-f: ksproxy files",
            "-f: file not found",
        ),
        (w.plain.replace("plain", "PLAIN"), "yes", "-f: file not found"),
        (
            format!("/.nofollow{}", w.key),
            "-f: file not found",
            "-f: file not found",
        ),
    ];
    let allow: Vec<String> = rows.iter().map(|(word, _, _)| format!("apply -f {word}")).collect();
    for (word, mac, linux) in &rows {
        let entry = json!({"name": "k", "kubeconfig": "/k", "proxyPort": 18001, "manifestRoots": ["/"],
            "allow": allow});
        let got = short("kubernetes", entry, &json!(["apply", "-f", word]), &w.env);
        assert_eq!(got, if MAC { *mac } else { *linux }, "{word}");
    }
}
