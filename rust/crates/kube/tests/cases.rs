//! Cases of the JavaScript tests that no recording reaches (CASES.md names each): they call cluster.js on folders that
//! are gone at a replay, or `validate` through the inventory.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::js;
use ksp_base::traits::{Kind, ValidateCtx};
use ksp_base::{Env, Object};
use ksp_kube::gate::{self, Gate, KubeReach, Options};
use ksp_kube::{KubeKind, lock};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;

fn object(value: Value) -> Object {
    value.as_object().cloned().expect("an object")
}

fn validate(extra: Value) -> Result<Object, String> {
    let mut entry = object(json!({
        "name": "shop", "kubeconfig": "/srv/kube/shop.yaml", "proxyPort": 18001, "allow": ["get ..."],
    }));
    entry.extend(object(extra));
    let mut seen_ports = BTreeSet::new();
    let mut ctx = ValidateCtx {
        reviewers: &Object::new(),
        seen_ports: &mut seen_ports,
    };
    KubeKind
        .validate(&entry, "kubernetes \"shop\"", &mut ctx)
        .map_err(|e| e.0)
}

#[test]
fn the_reject_paths_of_a_proxy_that_opens_none_are_the_exact_text() {
    assert_eq!(
        lock::reject_paths_all(),
        "^/api/.*/pods/.*/exec,^/api/.*/pods/.*/attach,^/api/.*/pods/.*/portforward,^/api/.*/secrets,^/api/.*/serviceaccounts/.*/token"
    );
}

#[test]
fn block_is_a_key_of_the_kind() {
    let block = |extra| validate(extra).map(|target| target["block"].clone());
    assert_eq!(block(json!({})), Ok(json!([])));
    assert_eq!(block(json!({ "block": [] })), Ok(json!([])));
    let rules = json!(["delete ...", "regex(.*kube-system.*)"]);
    assert_eq!(block(json!({ "block": rules })), Ok(rules));
    assert_eq!(
        block(json!({ "block": ["get pods +body"] })),
        Ok(json!(["get pods +body"]))
    );
    for wrong in [json!("any"), json!("get ...")] {
        assert_eq!(
            block(json!({ "block": wrong })),
            Err("kubernetes \"shop\": block: must be an array of rule strings".into())
        );
    }
    assert_eq!(
        block(json!({ "block": [5] })),
        Err("kubernetes \"shop\": block[0]: rule must be a string".into())
    );
    assert!(block(json!({ "block": ["get ...", "regex(a(b)"] })).is_err_and(|e| e.contains("block[1]")));
    assert!(block(json!({ "block": [""] })).is_err_and(|e| e.contains("block[0]")));
}

fn target(extra: Value) -> Object {
    let mut target = object(json!({
        "kind": "kubernetes", "name": "lab", "description": "", "allow": ["get ..."], "manifestRoots": [], "state": "up",
    }));
    target.extend(object(extra));
    target
}

fn notes(extra: Value) -> Vec<String> {
    let text = KubeKind.agent_section(&target(extra));
    text.split('\n').map(str::to_owned).collect()
}

#[test]
fn the_notes_have_one_line_for_a_block_list_after_the_allowed_line() {
    let plain = notes(json!({}));
    assert!(!plain.iter().any(|line| line.contains("Blocked commands")));
    assert_eq!(notes(json!({ "block": [] })), plain);
    let blocked = notes(json!({ "block": ["get secrets ...", "regex(.*kube-system.*)"] }));
    let at = blocked
        .iter()
        .position(|line| line.starts_with("- Allowed commands: "))
        .expect("the line");
    assert_eq!(
        blocked[at + 1],
        "- Blocked commands: get secrets ...; regex(.*kube-system.*) (refused whatever is allowed, and never sent to a reviewer)"
    );
    let mut without = blocked.clone();
    without.remove(at + 1);
    assert_eq!(without, plain);
}

#[test]
fn the_notes_say_what_from_file_takes_or_that_it_is_refused() {
    let refused = "- `--from-file` is refused: this cluster has no file folders configured.";
    let lines = notes(json!({}));
    let at = lines
        .iter()
        .position(|line| line.starts_with("- File flags ("))
        .expect("the line");
    assert_eq!(lines[at + 1], refused);
    assert!(notes(json!({ "fileRoots": [] })).iter().any(|line| line == refused));
    let with_roots = notes(json!({
        "fileRoots": ["/srv/shop/config", "/srv/shop/more"], "manifestRoots": ["/srv/shop/manifests"],
    }));
    let at = with_roots
        .iter()
        .position(|line| line.starts_with("- `-f` and `--patch-file`"))
        .expect("the line");
    assert_eq!(
        with_roots[at + 1],
        "- `--from-file` (only with `create configmap`, unless a rule writes `--from-file`) takes the absolute path of one file, or of one folder for the regular files directly in it, inside: /srv/shop/config, /srv/shop/more"
    );
    assert!(!with_roots.iter().any(|line| line == refused));
}

/// The folders of test/kube-from-file.test.js.
struct Folders(String);

impl Folders {
    fn new(name: &str) -> Folders {
        let tmp = fs::canonicalize("/tmp").expect("/tmp");
        let base = format!("{}/ksp-kube-from-file-{}-{name}", tmp.display(), tmp_names::tag());
        for folder in ["config/web", "st", "cfg"] {
            fs::create_dir_all(format!("{base}/{folder}")).expect("a folder");
        }
        for file in ["config/app.properties", "config/web/nginx.conf", "outside.txt"] {
            fs::write(format!("{base}/{file}"), "x\n").expect("a file");
        }
        Folders(base)
    }

    fn gate(&self, args: &[String], file_roots: &[String]) -> Value {
        let env: Env = [("KSPROXY_STATE_DIR", "st"), ("KSPROXY_CONFIG_DIR", "cfg")]
            .into_iter()
            .map(|(name, folder)| (name.to_owned(), format!("{}/{folder}", self.0)))
            .collect();
        let (manifest, files) = (json!([]), json!(file_roots));
        let options = Options {
            manifest_roots: &manifest,
            file_roots: &files,
            protected: Some(&[]),
            protected_problem: false,
            env: &env,
        };
        let reach = KubeReach::new(&env).expect("the folders of ksproxy");
        let found = gate::hard_refusal(args, &[], None, &options, &reach);
        found.map_or(Value::Null, |Gate { refusal, .. }| {
            json!([refusal.reason, refusal.short])
        })
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_owned()).collect()
}

fn create(extra: &[&str]) -> Vec<String> {
    words(&[&["create", "configmap", "x"], extra].concat())
}

const NEEDS: [&str; 2] = ["the flag --from-file needs a path", "--from-file needs a path"];
const ONLY: [&str; 2] = [
    "--from-file is only allowed here as: create configmap NAME --from-file=PATH, or where a rule writes --from-file: no rule of this target names it",
    "--from-file: only create configmap",
];
const FORM: [&str; 2] = ["--from-file takes PATH or KEY=PATH", "--from-file: PATH or KEY=PATH"];
const OUTSIDE: [&str; 2] = [
    "--from-file path is outside the configured fileRoots",
    "--from-file: outside fileRoots",
];
const COMMA: [&str; 2] = [
    "--from-file takes one path: a comma or a double quote is not allowed in it",
    "--from-file: comma or quote",
];
const NOT_ABSOLUTE: [&str; 2] = [
    "--from-file needs an absolute path without a \"..\" part",
    "--from-file: not an absolute path",
];

#[test]
fn the_gate_refuses_a_from_file_without_a_path_outside_create_configmap_or_in_another_form() {
    let folders = Folders::new("forms");
    let base = &folders.0;
    let (root, file) = (format!("{base}/config"), format!("{base}/config/app.properties"));
    let (outside, nope) = (format!("{base}/outside.txt"), format!("{root}/nope.txt"));
    let roots = [root.clone()];
    let one = format!("--from-file={file}");
    let rows: Vec<(Vec<String>, [&str; 2])> = vec![
        (create(&["--from-file"]), NEEDS),
        (create(&["--from-file="]), NEEDS),
        (words(&["get", "pods", "--from-file"]), NEEDS),
        (create(&[&format!("--from-file=={file}")]), FORM),
        (create(&["--from-file=app.properties="]), FORM),
        (create(&[&format!("--from-file=a=b={file}")]), FORM),
        (create(&["--from-file", &format!("={file}")]), FORM),
        (create(&["--from-file=="]), FORM),
        (words(&["apply", &one]), ONLY),
        (words(&["create", "deployment", "x", &one]), ONLY),
        (words(&["get", "configmap", &one]), ONLY),
        (words(&["create", "-n", "shop", "configmap", "x", &one]), ONLY),
        (create(&[&one, &format!("--from-file={outside}")]), OUTSIDE),
        (create(&[&one, "--from-file"]), NEEDS),
        (create(&["--from-file=a=b=c"]), FORM),
    ];
    for (args, expected) in rows {
        assert_eq!(folders.gate(&args, &roots), json!(expected), "{args:?}");
    }
    let missing = [
        format!("--from-file path does not exist: {nope}"),
        "--from-file: not found".to_owned(),
    ];
    assert_eq!(
        folders.gate(&create(&[&format!("--from-file={nope}")]), &roots),
        json!(missing)
    );
}

#[test]
fn a_comma_or_a_quote_is_refused_before_the_form_and_a_relative_path_after_it() {
    let folders = Folders::new("comma");
    let base = &folders.0;
    let (root, file) = (format!("{base}/config"), format!("{base}/config/app.properties"));
    let outside = format!("{base}/outside.txt");
    let roots = [root.clone()];
    let rows = [
        (format!("--from-file={outside},{file}"), COMMA),
        (format!("--from-file=k={outside},{file}"), COMMA),
        (format!("--from-file={file},"), COMMA),
        (format!("--from-file=\"{file}\""), COMMA),
        ("--from-file=a=b=c,d".to_owned(), COMMA),
        ("--from-file=app.properties".to_owned(), NOT_ABSOLUTE),
        ("--from-file=./app.properties".to_owned(), NOT_ABSOLUTE),
        ("--from-file=k=x/../y".to_owned(), NOT_ABSOLUTE),
        (format!("--from-file={root}/web/../app.properties"), NOT_ABSOLUTE),
        (format!("--from-file={root}/web/.."), NOT_ABSOLUTE),
    ];
    for (flag, expected) in rows {
        assert_eq!(folders.gate(&create(&[&flag]), &roots), json!(expected), "{flag}");
    }
    let deployment = words(&["create", "deployment", "x", "--from-file=a,b"]);
    assert_eq!(folders.gate(&deployment, &roots), json!(ONLY));
    assert_eq!(folders.gate(&create(&["--from-file", "a,b"]), &[]), json!(COMMA));
}

#[test]
fn the_gate_accepts_a_from_file_in_every_form_that_kubectl_reads() {
    let folders = Folders::new("accepted");
    let root = format!("{}/config", folders.0);
    let (file, folder) = (format!("{root}/app.properties"), format!("{root}/web"));
    let roots = [root.clone()];
    let one = format!("--from-file={file}");
    let rows = [
        create(&["--from-file", &file]),
        create(&["--from-file", &format!("app={file}")]),
        create(&[&format!("--from_file={file}")]),
        words(&["create", "cm", "x", &format!("--from-file={folder}")]),
        create(&[
            "-n",
            "shop",
            &one,
            "--from-file",
            &folder,
            "--dry-run=client",
            "-o",
            "yaml",
        ]),
        create(&[&format!("--from-file={root}"), "--from-literal=mode=test"]),
    ];
    for args in rows {
        assert_eq!(folders.gate(&args, &roots), Value::Null, "{args:?}");
    }
    // The form is checked before the path: a bad form never looks at the file system.
    assert_eq!(folders.gate(&create(&["--from-file=a=b=c"]), &[]), json!(FORM));
    let no_roots = [
        "--from-file is refused because this target has no fileRoots configured",
        "no fileRoots",
    ];
    assert_eq!(folders.gate(&create(&["--from-file=a=b"]), &[]), json!(no_roots));
}

// rust/DIFFERENCES.md, the proxy lock: a sample that cannot be made keeps the path closed.
#[test]
fn a_rule_whose_sample_cannot_be_made_opens_no_path() {
    let env = Env::from_process();
    let secrets = "^/api/.*/secrets";
    let kept = |rule: &str| lock::reject_paths(&json!([rule]), &[], &env).contains(secrets);
    assert!(!kept("regex(get secrets)"));
    assert!(kept("regex(get secrets 😀?)"), "half of a surrogate pair");
    assert!(kept("regex(get secrets ((a{1000}){1000}){2})"), "too long");
}

fn manifest_gate(env: &Env, roots: &[String], file: &str) -> Value {
    let (manifest, files) = (json!(roots), json!([]));
    let options = Options {
        manifest_roots: &manifest,
        file_roots: &files,
        protected: Some(&[]),
        protected_problem: false,
        env,
    };
    let reach = KubeReach::new(env).expect("the folders of ksproxy");
    let args = words(&["apply", "-f", file]);
    let found = gate::hard_refusal(&args, &[], None, &options, &reach);
    found.map_or(Value::Null, |Gate { refusal, .. }| json!(refusal.short))
}

/// A root is a folder, not the start of a name, and the state folder of ksproxy stays closed under a root above it.
#[test]
fn a_manifest_root_is_a_folder_and_never_opens_the_state_folder_of_ksproxy() {
    let folders = Folders::new("manifests");
    let base = &folders.0;
    for folder in ["roots", "roots-x", "st/session"] {
        fs::create_dir_all(format!("{base}/{folder}")).expect("a folder");
    }
    for file in ["roots/a.yaml", "roots-x/a.yaml", "st/session/key"] {
        fs::write(format!("{base}/{file}"), "x").expect("a file");
    }
    let env: Env = [("KSPROXY_STATE_DIR", "st"), ("KSPROXY_CONFIG_DIR", "cfg")]
        .into_iter()
        .map(|(name, folder)| (name.to_owned(), format!("{base}/{folder}")))
        .collect();
    let gate = |root: &str, file: &str| manifest_gate(&env, &[format!("{base}{root}")], &format!("{base}/{file}"));
    assert_eq!(gate("/roots", "roots/a.yaml"), Value::Null);
    assert_eq!(gate("/roots", "roots-x/a.yaml"), json!("-f: outside manifestRoots"));
    assert_eq!(gate("", "outside.txt"), Value::Null);
    assert_eq!(gate("", "st/session/key"), json!("-f: ksproxy files"));
}

/// `config` reads no resource, so a rule that names one behind it is said to keep its path closed, as Node says it.
#[test]
fn a_config_rule_that_names_secrets_is_warned_about() {
    let env: Env = [("KSPROXY_STATE_DIR".to_owned(), "/nonexistent/st".to_owned())].into();
    let warnings = lock::lock_warnings(&json!(["config secrets"]), &[], &env);
    assert!(
        warnings
            .iter()
            .any(|w| w.starts_with("allow[0]: this rule names \"secrets\", but not as a resource")),
        "{warnings:?}"
    );
    assert!(lock::lock_warnings(&json!(["get secrets"]), &[], &env).is_empty());
}

#[tokio::test]
async fn what_the_kind_says_of_a_target_that_lacks_a_field_or_has_an_empty_one() {
    // As `join` of JavaScript, which writes nothing for a null.
    let edited = notes(json!({ "manifestRoots": ["/srv/shop", null] }));
    assert!(
        edited.iter().any(|line| line.ends_with("inside: /srv/shop, ")),
        "{edited:?}"
    );
    let env: Env = [("KSPROXY_STATE_DIR".to_owned(), "/nonexistent/st".to_owned())].into();
    assert_eq!(
        KubeKind.state(&target(json!({})), &env).await,
        "down",
        "no port is no proxy"
    );
    let port = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let up = target(json!({ "proxyPort": port.local_addr().expect("a port").port() }));
    assert_eq!(KubeKind.state(&up, &env).await, "up");
    let without = [target(json!({})), target(json!({ "proxyPort": "16443" }))];
    let said = "127.0.0.1:16443".to_owned();
    assert_eq!(KubeKind.scrub_text(said.clone(), &without), said);
    assert_eq!(KubeKind.check_input(&words(&["get", "pods"])), json!(["get", "pods"]));
}

/// A path from the folder that kubectl runs in, down through /tmp, which on a Mac is a link to /private/tmp, and on
/// its file system also in capitals.
#[test]
fn a_relative_path_into_the_state_folder_is_refused_however_it_is_written() {
    let name = format!("ksp-kube-relative-{}", tmp_names::tag());
    let base = Folders(format!("/tmp/{name}"));
    let session = format!("{}/st/session/private", base.0);
    fs::create_dir_all(&session).expect("a folder");
    fs::create_dir_all(format!("{}/cfg", base.0)).expect("a folder");
    fs::write(format!("{session}/web1.identityFile"), "x").expect("a file");
    let env: Env = [("KSPROXY_STATE_DIR", "st"), ("KSPROXY_CONFIG_DIR", "cfg")]
        .into_iter()
        .map(|(name, folder)| (name.to_owned(), format!("{}/{folder}", base.0)))
        .collect();
    let up = "../".repeat(std::env::current_dir().expect("a folder").components().count());
    let real = fs::canonicalize(&session)
        .expect("the real folder")
        .display()
        .to_string();
    let plain = format!("{session}/web1.identityFile");
    let mut spellings = vec![plain.clone(), format!("{real}/web1.identityFile")];
    // A Mac takes the other case of a name for the same file.
    if cfg!(target_os = "macos") {
        spellings.push(js::upper(&plain).replacen("/TMP/", "/tmp/", 1));
    }
    let (manifest, files) = (json!([]), json!([]));
    let options = Options {
        manifest_roots: &manifest,
        file_roots: &files,
        protected: Some(&[]),
        protected_problem: false,
        env: &env,
    };
    let reach = KubeReach::new(&env).expect("the folders of ksproxy");
    for path in spellings {
        let relative = format!("{up}{}", path.trim_start_matches('/'));
        let args = words(&["get", "pods", &relative]);
        let refused = gate::hard_refusal(&args, &[], None, &options, &reach).map(|found| found.refusal.short);
        assert_eq!(refused.as_deref(), Some("ksproxy files"), "{relative}");
    }
}

// src/kinds/kubernetes/cluster.js, manifestRefusal: the state folder and each manifestRoot go to realpathOrNull as they
// are written, so ".." after a link goes where the link leads, and an empty root is no folder.

/// A folder W where `link` leads to `real/x`, so that `W/link/../st` is `real/st`, beside `st`; and the environment
/// whose state folder is written that way.
struct Linked(String, Env);

impl Linked {
    fn new(name: &str) -> Linked {
        let base = std::env::temp_dir().join(format!("ksp-kube-{name}-{}", tmp_names::tag()));
        for folder in ["real/x", "real/st", "st"] {
            fs::create_dir_all(base.join(folder)).expect("a folder");
        }
        std::os::unix::fs::symlink(base.join("real/x"), base.join("link")).expect("a link");
        for file in ["real/st/key", "st/x"] {
            fs::write(base.join(file), "x\n").expect("a file");
        }
        let base = fs::canonicalize(&base).expect("its real path");
        let w = base.to_str().expect("UTF-8").to_owned();
        let env = Env::from([
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
            ("KSPROXY_STATE_DIR".to_owned(), format!("{w}/link/../st")),
        ]);
        Linked(w, env)
    }

    /// The short text of `apply -f FILE` on a target with that one root.
    fn said(&self, root: &str, file: &str) -> String {
        let target = json!({ "kind": "kubernetes", "name": "lab", "allow": ["apply -f *"], "manifestRoots": [root] });
        let target = target.as_object().expect("an object");
        let got = KubeKind
            .decide(target, &json!(["apply", "-f", file]), &self.1)
            .to_json();
        got["short"].as_str().unwrap_or("allowed").to_owned()
    }
}

impl Drop for Linked {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_state_folder_written_through_a_link_is_off_limits_and_no_rule_lifts_it() {
    let at = Linked::new("state");
    let (w, env) = (&at.0, &at.1);
    let key = format!("{w}/real/st/key");
    let target =
        json!({ "kind": "kubernetes", "name": "lab", "allow": [format!("apply -f {key}")], "manifestRoots": [w] });
    let target = target.as_object().expect("an object");
    let got = KubeKind.decide(target, &json!(["apply", "-f", &key]), env).to_json();
    assert_eq!(got["short"], "-f: ksproxy files", "{got}");
    // The warnings of start say of such a rule that it never allows anything, which holds only for a refusal that no
    // rule lifts.
    let warnings = KubeKind.rule_warnings(target).expect("warnings");
    let options = Options {
        manifest_roots: &json!([w]),
        file_roots: &json!([]),
        protected: None,
        protected_problem: false,
        env,
    };
    let reach = KubeReach::new(env).expect("a reach");
    let words = ["apply".to_owned(), "-f".to_owned(), key];
    let found = gate::hard_refusal(&words, &[true; 3], None, &options, &reach).expect("a refusal");
    assert!(found.never, "{} {warnings:?}", found.refusal.reason);
}

#[test]
fn a_manifest_root_written_through_a_link_is_the_folder_that_the_link_leads_to() {
    let at = Linked::new("root");
    let w = &at.0;
    assert_eq!(
        at.said(&format!("{w}/link/../st"), &format!("{w}/st/x")),
        "-f: outside manifestRoots"
    );
    // The file of that folder is allowed where it is not the state folder.
    let mut elsewhere = Linked::new("root-elsewhere");
    elsewhere
        .1
        .insert("KSPROXY_STATE_DIR".into(), format!("{}/st", elsewhere.0));
    let v = &elsewhere.0;
    assert_eq!(
        elsewhere.said(&format!("{v}/link/../st"), &format!("{v}/real/st/key")),
        "allowed"
    );
}

#[test]
fn an_empty_manifest_root_is_no_folder() {
    let at = Linked::new("empty");
    // A file of the folder that the test runs in.
    assert_eq!(at.said("", "Cargo.toml"), "-f: outside manifestRoots");
}

// test/private-files-protect.test.js: a kubernetes target refuses the private files of a session in --from-file and -f,
// whatever its fileRoots and manifestRoots.
#[test]
fn the_private_files_of_a_session_are_refused_in_from_file_and_f_whatever_the_roots() {
    let dir = std::env::temp_dir().join(format!("ksp-kube-private-{}", tmp_names::tag()));
    fs::remove_dir_all(&dir).ok();
    fs::create_dir_all(dir.join("state/session/private")).unwrap();
    fs::create_dir_all(dir.join("proj")).unwrap();
    let base = fs::canonicalize(&dir).unwrap().to_str().unwrap().to_owned();
    let (state, proj) = (format!("{base}/state"), format!("{base}/proj"));
    let folder = format!("{state}/session/private");
    let key = format!("{folder}/web1.identityFile");
    fs::write(&key, "made-up\n").unwrap();
    fs::write(format!("{proj}/plain.txt"), "a\n").unwrap();
    std::os::unix::fs::symlink(&key, format!("{proj}/link")).unwrap();
    std::os::unix::fs::symlink(&folder, format!("{proj}/dirlink")).unwrap();
    let env = Env::from([
        ("KSPROXY_STATE_DIR".to_owned(), state.clone()),
        ("KSPROXY_CONFIG_DIR".to_owned(), format!("{base}/cfg")),
    ]);
    let protected = ksp_base::local_folder::session_protected(&[], &env).unwrap();
    let decide = |target: &Object, words: &[&str]| KubeKind.decide(target, &json!(words), &env).is_allowed();
    let spellings = [
        key.clone(),
        format!("{proj}/link"),
        format!("{proj}/dirlink/web1.identityFile"),
    ];
    for root in [&proj, &base, &state, "/"] {
        let target = object(
            json!({"kind": "kubernetes", "name": "k", "kubeconfig": "/k", "proxyPort": 18001,
            "fileRoots": [root], "manifestRoots": [root], "allow": ["create ...", "apply ..."],
            "protected": protected}),
        );
        for file in &spellings {
            let from = format!("--from-file={file}");
            assert!(!decide(&target, &["create", "configmap", "x", &from]), "{root} {from}");
            assert!(!decide(&target, &["apply", "-f", file]), "{root} -f {file}");
            // Where the root holds the file, the layer of the files of ksproxy answers; else that of the roots.
            let decided = KubeKind.decide(&target, &json!(["apply", "-f", file]), &env).to_json();
            let want = if root == proj {
                "-f: outside manifestRoots"
            } else {
                "-f: ksproxy files"
            };
            assert_eq!(decided["short"], want, "{root} -f {file}");
            let long = format!("--filename={file}");
            assert!(!decide(&target, &["apply", &long]), "{root} {long}");
        }
    }
    let target = validate(json!({"manifestRoots": [base], "allow": ["apply ..."]})).unwrap();
    assert!(decide(&target, &["apply", "-f", &format!("{proj}/plain.txt")]));
    fs::remove_dir_all(&dir).ok();
}
