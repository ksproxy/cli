mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use super::*;
use crate::answers::{self, collection, is_undefined};
use crate::{Env, Object};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

const MODULE: &str = "kinds.local.folder";

fn text(value: &Value) -> &str {
    value.as_str().expect("a text")
}

fn object(value: &Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn env_of(value: Option<&Value>) -> Env {
    value
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .filter(|(_, v)| !is_undefined(v))
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

/// The home folder of the recording: the process of the test had the HOME of its environment.
fn home_of(env: &Env) -> String {
    env.get("HOME").cloned().unwrap_or_else(|| paths::home_dir().unwrap())
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

fn platform_of(value: Option<&Value>) -> &str {
    value.and_then(Value::as_str).unwrap_or("linux")
}

fn problem_json(problem: Option<Problem>) -> Value {
    problem.map_or(Value::Null, |p| json!({"reason": p.reason, "short": p.short}))
}

#[test]
fn the_functions_of_a_word_answer_as_node() {
    answers::check(MODULE, "looksSecret", |a| Ok(looks_secret(text(&a[0])).into()));
    answers::check(MODULE, "plainValues", |a| {
        Ok(plain_values(text(&a[0])).map_or(Value::Null, |v| v.into()))
    });
    answers::check(MODULE, "isInside", |a| {
        let insensitive = a.get(2).and_then(Value::as_bool).unwrap_or(false);
        Ok(is_inside(text(&a[0]), text(&a[1]), insensitive).into())
    });
    answers::check(MODULE, "covers", |a| {
        let parts = strings(&a[1]);
        Ok(covers(text(&a[0]), &parts, a[2] == true).into())
    });
    answers::check(MODULE, "pathsOf", |a| {
        Ok(paths_of(&object(&a[0])).map_or(Value::Null, |v| v.into()))
    });
}

#[test]
fn the_functions_of_a_folder_answer_as_node() {
    answers::check_in_real_tmp(MODULE, "crossesPseudoFs", |a| Ok(crosses_pseudo_fs(text(&a[0])).into()));
    answers::check_in_real_tmp(MODULE, "isPath", |a| Ok(is_path(text(&a[0]), text(&a[1])).into()));
    answers::check_in_real_tmp(MODULE, "realish", |a| {
        let platform = platform_of(a.get(2));
        Ok(realish(text(&a[0]), platform).map_or(Value::Null, Value::from))
    });
    answers::check_in_real_tmp(MODULE, "cleanPath", |a| {
        let value = a[0].as_str().unwrap_or_default();
        Ok(clean_path(value, &strings(&a[1]), platform_of(a.get(2))).into())
    });
    answers::check_in_real_tmp(MODULE, "guardedPaths", |a| {
        Ok(guarded_paths(&object(&a[0]), text(&a[1]), platform_of(a.get(2))).into())
    });
    answers::check_in_real_tmp(MODULE, "protectedPaths", |a| {
        Ok(protected_paths(&object(&a[0]), &env_of(a.get(1)), platform_of(a.get(2)))?.into())
    });
    answers::check_in_real_tmp(MODULE, "sessionProtected", |a| {
        Ok(session_protected(&strings(&a[0]), &env_of(a.get(1)))?.into())
    });
    answers::check_in_real_tmp(MODULE, "localFolderProblem", |a| {
        let env = env_of(a.get(1));
        let protected = a.get(2).map(strings).unwrap_or_default();
        let home = home_of(&env);
        let got = local_folder_problem_at(text(&a[0]), &env, &protected, platform_of(a.get(3)), &home);
        Ok(got.map_or(Value::Null, Value::from))
    });
}

#[test]
fn the_checks_of_a_value_answer_as_node() {
    answers::check_in_real_tmp(MODULE, "localScope", |a| {
        let scope = local_scope(&object(&a[0]), &env_of(a.get(1)), platform_of(a.get(2))).unwrap();
        Ok(json!({
            "platform": scope.platform,
            "cwdReal": scope.cwd_real,
            "protectedList": scope.protected_list,
            "guarded": scope.guarded,
            "checked": collection("map", Vec::new()),
        }))
    });
    // A file system that takes "/TMP" for "/tmp", as that of a Mac does, has another right answer for such a path: it
    // reaches the files of ksproxy. Node compares without the case of letters there too.
    let folds = paths::is_case_insensitive(paths::PLATFORM) && fs::metadata("/TMP").is_ok();
    answers::check_in_real_tmp(MODULE, "valueProblem", |a| {
        let (target, env) = (object(&a[1]), env_of(a.get(2)));
        let scope = local_scope(&target, &env, "linux").unwrap();
        let names = a.get(4).and_then(Value::as_bool).unwrap_or(true);
        let value = text(&a[0]);
        let got = problem_json(value_problem(value, &target, &scope, names));
        if folds && value.starts_with("/TMP/") {
            assert_eq!(
                got,
                json!({"reason": "ksproxy's own files are off limits", "short": "ksproxy files"}),
                "{value}"
            );
            // Checked here; the recording is that of a file system that tells the two apart.
            let reason = format!("the argument {value} points outside this target's folder");
            return Ok(json!({"reason": reason, "short": "outside the folder"}));
        }
        Ok(got)
    });
    answers::check_in_real_tmp(MODULE, "wildcardProblem", |a| {
        let (target, env) = (object(&a[1]), env_of(a.get(2)));
        let mut scope = local_scope(&target, &env, "linux").unwrap();
        let (star, rest) = (strings(&a[0]["star"]), strings(&a[0]["rest"]));
        let words = star.iter().chain(&rest).map(String::as_str);
        Ok(problem_json(wildcard_problem(words, &target, &mut scope)))
    });
    answers::check_in_real_tmp(MODULE, "reviewProblem", |a| {
        let (target, env) = (object(&a[1]), env_of(a.get(2)));
        let mut scope = local_scope(&target, &env, "linux").unwrap();
        Ok(problem_json(review_problem(&strings(&a[0]), &target, &mut scope)))
    });
}

/// A folder of its own for one test, by its real path.
struct Base(String);

impl Base {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ksp-folder-{}-{name}", tmp_names::tag()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).unwrap();
        Base(fs::canonicalize(&dir).unwrap().to_str().unwrap().to_owned())
    }

    fn at(&self, rest: &str) -> String {
        format!("{}/{rest}", self.0)
    }

    fn folder(&self, rest: &str) {
        fs::create_dir_all(self.at(rest)).unwrap();
    }

    fn file(&self, rest: &str) {
        fs::write(self.at(rest), "x\n").unwrap();
    }

    fn link(&self, target: &str, rest: &str) {
        symlink(target, self.at(rest)).unwrap();
    }

    /// The state and config folders of a test, never those of the one who runs it.
    fn env(&self) -> Env {
        Env::from([
            ("KSPROXY_STATE_DIR".into(), self.at("st")),
            ("KSPROXY_CONFIG_DIR".into(), self.at("cfg")),
        ])
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn target(cwd: &str, extra: Value) -> Object {
    let mut t = object(&json!({"cwd": cwd}));
    t.extend(object(&extra));
    t
}

fn short(value: &str, target: &Object, env: &Env) -> Option<String> {
    let scope = local_scope(target, env, "linux").unwrap();
    value_problem(value, target, &scope, true).map(|p| p.short)
}

// test/local-paths.test.js (L1)
#[test]
fn a_padded_argument_is_judged_by_what_it_opens() {
    let base = Base::new("padded");
    let env = base.env();
    base.folder("work/sub");
    base.folder("work/locked");
    base.folder("st/session");
    base.folder("cfg");
    for file in [
        "outside.txt",
        "kube.yaml",
        "work/a.txt",
        "work/sub/b.txt",
        "work/locked/inner",
    ] {
        base.file(file);
    }
    base.link(&base.at("outside.txt"), "work/link");
    base.link(&base.at("kube.yaml"), "work/kclink");
    base.link(".", "work/self");
    base.link("loop-b", "work/loop-a");
    base.link("loop-a", "work/loop-b");
    base.link(&base.at("no-such-bin"), "dangling-bin");
    let cwd = base.at("work");
    let t = target(&cwd, json!({"protected": [base.at("kube.yaml")]}));
    let of = |value: &str| short(value, &t, &env);
    let dots = |n| "./".repeat(n);
    assert_eq!(of(&format!("{}link", dots(250))).as_deref(), Some("outside the folder"));
    assert_eq!(of(&format!("{}kclink", dots(250))).as_deref(), Some("ksproxy files"));
    for name in ["link", "kclink", "a.txt"] {
        assert_eq!(
            of(&format!("{}{name}", dots(497))).as_deref(),
            Some("argument too long"),
            "{name}"
        );
    }
    assert_eq!(
        of(&format!("{}link", "self/".repeat(5))).as_deref(),
        Some("outside the folder")
    );
    let long = of(&format!("{}link", "self/".repeat(200))).unwrap();
    assert!(["argument too long", "outside the folder", "unresolvable link"].contains(&long.as_str()));
    assert!(of(&format!("{}kclink", "self/".repeat(200))).is_some());
    assert_eq!(
        of(&format!("{}y", "x/".repeat(600))).as_deref(),
        Some("argument too long")
    );
    let fill = |n: usize| format!("{}n", &"nnnnnnnnn/".repeat(n.div_ceil(10))[..n - 1]);
    assert_eq!(fill(512).len(), 512);
    assert_eq!(of(&fill(512)), None);
    let scope = local_scope(&t, &env, "linux").unwrap();
    assert_eq!(
        value_problem(&fill(513), &t, &scope, true),
        Some(Problem {
            reason: "the argument is too long to check".into(),
            short: "argument too long".into()
        })
    );
    assert_eq!(of(&format!("/{}", fill(511))).as_deref(), Some("outside the folder"));
    assert_eq!(of(&format!("/{}", fill(512))).as_deref(), Some("argument too long"));
    assert_eq!(of(&"é/".repeat(170)), None);
    assert_eq!(of(&"é/".repeat(171)).as_deref(), Some("argument too long"));
    // a name too long for the system, a dangling link, a loop
    let name = "n".repeat(300);
    assert_eq!(
        value_problem(&name, &t, &scope, true).unwrap().reason,
        format!("the argument {name} cannot be examined")
    );
    let above = target(&base.0, json!({}));
    assert_eq!(
        short("dangling-bin", &above, &env).as_deref(),
        Some("unresolvable link")
    );
    assert_eq!(of("loop-a").as_deref(), Some("unresolvable link"));
    assert_eq!(of("loop-a/x").as_deref(), Some("unresolvable link"));
    // simplifying hides nothing
    assert_eq!(of("./././link").as_deref(), Some("outside the folder"));
    assert_eq!(of("sub/./../x").as_deref(), Some("contains \"..\""));
    assert_eq!(of(".a/./.b"), None);
    for value in ["/./", "//", &base.at("st//session"), &base.at("st/./session/.")] {
        assert_eq!(of(value).as_deref(), Some("ksproxy files"), "{value}");
    }
    for value in [
        "./a.txt",
        "sub//b.txt",
        "././a.txt",
        ".",
        "./",
        "sub/./b.txt",
        "./sub/",
        ".//a.txt",
    ] {
        assert_eq!(of(value), None, "{value}");
    }
}

// test/local-paths.test.js: a directory that cannot be searched. Root can search every folder, so there is nothing to see.
#[test]
fn a_folder_that_cannot_be_searched_cannot_be_examined() {
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let base = Base::new("locked");
    base.folder("work/locked");
    base.file("work/locked/inner");
    fs::set_permissions(base.at("work/locked"), fs::Permissions::from_mode(0o000)).unwrap();
    let got = short("locked/inner", &target(&base.at("work"), json!({})), &base.env());
    fs::set_permissions(base.at("work/locked"), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(got.as_deref(), Some("cannot be examined"));
}

// The same, as a fault of lstat that root gets too.
#[test]
fn realish_is_none_for_every_error_but_a_missing_path() {
    for code in [libc::ENAMETOOLONG, libc::EACCES, libc::ELOOP, libc::EPERM, libc::EIO] {
        let lstat = |_: &str| Err(std::io::Error::from_raw_os_error(code));
        assert!(examine("/x/y", &lstat, "linux").real.is_none(), "{code}");
    }
    for code in [libc::ENOENT, libc::ENOTDIR] {
        let lstat = |_: &str| Err(std::io::Error::from_raw_os_error(code));
        assert_eq!(examine("/x/y/z", &lstat, "linux").real.as_deref(), Some("/x/y/z"));
        assert_eq!(examine("/", &lstat, "linux").real.as_deref(), Some("/"));
    }
}

// test/local.test.js and test/local-paths.test.js: realish
#[test]
fn realish_follows_links_and_appends_what_does_not_exist() {
    let base = Base::new("realish");
    base.folder("work");
    base.folder("outdir");
    base.folder("st/session");
    base.file("work/a.txt");
    base.file("outside.txt");
    base.link(&base.at("outside.txt"), "work/link");
    base.link(&base.at("outdir"), "work/dirlink");
    base.link(&base.at("st"), "work/stlink");
    base.link("nowhere", "work/dangling");
    base.link("loop-b", "work/loop-a");
    base.link("loop-a", "work/loop-b");
    let of = |rest: &str| realish(&base.at(rest), "linux");
    for (rest, want) in [
        ("work/a.txt", "work/a.txt"),
        ("work/link", "outside.txt"),
        ("work/new.txt", "work/new.txt"),
        ("work/x/y/z.txt", "work/x/y/z.txt"),
        ("work/dirlink/new.txt", "outdir/new.txt"),
        ("work/stlink/session", "st/session"),
        ("work/a.txt/x/y", "work/a.txt/x/y"),
        ("work/new/deeper", "work/new/deeper"),
    ] {
        assert_eq!(of(rest), Some(base.at(want)), "{rest}");
    }
    for rest in ["work/dangling", "work/dangling/x", "work/loop-a", "work/loop-a/x"] {
        assert_eq!(of(rest), None, "{rest}");
    }
    assert_eq!(of(&format!("work/{}", "n".repeat(300))), None);
    assert_eq!(of(&["x"; 3000].join("/")), None);
    // B1: on darwin only, the leading /System/Volumes/Data goes.
    assert_eq!(
        realish("/System/Volumes/Data/nope-ksp/x", "darwin").as_deref(),
        Some("/nope-ksp/x")
    );
    assert_eq!(
        realish("/System/Volumes/Data/nope-ksp/x", "linux").as_deref(),
        Some("/System/Volumes/Data/nope-ksp/x")
    );
    let file = base.at("work/a.txt");
    assert_eq!(
        realish(&format!("/System/Volumes/Data{file}"), "darwin"),
        Some(file.clone())
    );
}

// test/local-paths.test.js: cleanPath
#[test]
fn clean_path_drops_relative_entries_and_entries_inside_a_folder() {
    let base = Base::new("clean");
    base.folder("work/tools");
    base.folder("other");
    base.link(&base.at("work/tools"), "toolslink");
    base.link(&base.at("no-such-bin"), "dangling-bin");
    let cwd = base.at("work");
    let clean = |value: &str| clean_path(value, std::slice::from_ref(&cwd), "linux");
    for (value, want) in [
        (".:/usr/bin:/bin".to_owned(), "/usr/bin:/bin"),
        (":/usr/bin".into(), "/usr/bin"),
        ("node_modules/.bin:/usr/bin".into(), "/usr/bin"),
        ("/usr/bin:".into(), "/usr/bin"),
        (format!("{cwd}/bin:/usr/bin"), "/usr/bin"),
        (format!("{cwd}:/usr/bin"), "/usr/bin"),
        (format!("{cwd}/tools:/usr/bin"), "/usr/bin"),
        (format!("{}:/usr/bin", base.at("toolslink")), "/usr/bin"),
        (format!("{}/nowhere/../work/bin:/usr/bin", base.0), "/usr/bin"),
        (format!("{}:/usr/bin", base.at("dangling-bin")), "/usr/bin"),
    ] {
        assert_eq!(clean(&value), want, "{value}");
    }
    let safe = format!("/usr/bin:{}:/bin", base.at("other"));
    assert_eq!(clean(&safe), safe);
    let like = format!("{cwd}2/bin:/usr/bin");
    assert_eq!(clean(&like), like);
    let default = "/usr/bin:/bin";
    for value in ["", ":::", ".", "bin", &format!("{cwd}/bin"), &base.at("dangling-bin")] {
        assert_eq!(clean(value), default, "{value}");
    }
    let dangling = [base.at("dangling-bin")];
    assert_eq!(clean_path("/usr/bin:/bin", &dangling, "linux"), default);
    assert_eq!(
        clean_path(&format!("{}:/opt/x", base.at("other")), &dangling, "linux"),
        default
    );
}

// test/local-paths.test.js (L3): the folders that start recorded stay protected.
#[test]
fn session_protected_lists_the_files_then_the_own_folders_once() {
    let base = Base::new("session");
    base.folder("st");
    base.folder("cfg");
    base.folder("work");
    base.link(&base.at("st"), "state-link");
    let mut env = base.env();
    env.insert("KSPROXY_STATE_DIR".into(), base.at("state-link"));
    let files = ["/k/one.yaml".to_owned(), "/k/one.yaml".to_owned()];
    assert_eq!(
        session_protected(&files, &env).unwrap(),
        [
            "/k/one.yaml".to_owned(),
            base.at("state-link"),
            base.at("st"),
            base.at("cfg")
        ]
    );
    assert_eq!(
        session_protected(&[], &base.env()).unwrap(),
        [base.at("st"), base.at("cfg")]
    );
    let recorded = target(
        &base.at("work"),
        json!({"protected": session_protected(&[], &base.env()).unwrap()}),
    );
    let elsewhere = Env::new();
    for file in ["cfg", "cfg/inventory.json", "st", "st/session/session.json"] {
        assert_eq!(
            short(&base.at(file), &recorded, &elsewhere).as_deref(),
            Some("ksproxy files"),
            "{file}"
        );
    }
    base.link(&base.at("cfg"), "work/cfglink");
    assert_eq!(
        short("cfglink/inventory.json", &recorded, &elsewhere).as_deref(),
        Some("ksproxy files")
    );
    let not_recorded = target(&base.at("work"), json!({}));
    assert_eq!(
        short(&base.at("cfg/x"), &not_recorded, &elsewhere).as_deref(),
        Some("outside the folder")
    );
}

// test/local.test.js and test/local-paths.test.js: localFolderProblem
#[test]
fn a_folder_that_is_too_broad_or_holds_ksproxys_files_is_refused() {
    let base = Base::new("broad");
    for folder in ["home/proj", "work/sub", "st/session", "cfg", "roomy/deep/st"] {
        base.folder(folder);
    }
    base.link(&base.at("st"), "work/stlink");
    base.link("nowhere", "work/dangling");
    base.link("loop-b", "work/loop-a");
    base.link("loop-a", "work/loop-b");
    base.link(&base.at("home"), "home-link");
    let env = base.env();
    let home = base.at("home");
    let at = |cwd: &str, env: &Env| local_folder_problem_at(cwd, env, &[], "linux", &home);
    let ok = |rest: &str| assert_eq!(at(&base.at(rest), &env), None, "{rest}");
    ok("work");
    ok("work/not-yet");
    ok("home/proj");
    let broad = |cwd: &str| Some(format!("folder is too broad: pick a project folder, not {cwd}"));
    for cwd in ["/", &home, &base.0, &base.at("home-link")] {
        assert_eq!(at(cwd, &env), broad(cwd), "{cwd}");
    }
    let overlaps = Some("folder overlaps ksproxy's own files".to_owned());
    for rest in ["st", "st/session", "cfg", "cfg/x", "work/stlink"] {
        assert_eq!(at(&base.at(rest), &env), overlaps, "{rest}");
    }
    let mut roomy = env.clone();
    roomy.insert("KSPROXY_STATE_DIR".into(), base.at("roomy/deep/st"));
    assert_eq!(at(&base.at("roomy"), &roomy), overlaps);
    base.link(&base.at("no-such-state"), "state-dangling");
    let mut dangling = env.clone();
    dangling.insert("KSPROXY_STATE_DIR".into(), base.at("state-dangling"));
    assert_eq!(at(&base.at("work"), &dangling), None);
    let unresolved = Some("folder cannot be resolved".to_owned());
    assert_eq!(at(&base.at("state-dangling"), &dangling), unresolved);
    assert_eq!(at(&base.at("state-dangling/x"), &dangling), unresolved);
    assert_eq!(at(&base.at("work/loop-a"), &env), unresolved);
    assert_eq!(at(&base.at("work/dangling"), &env), unresolved);
    // A home folder that cannot be resolved counts as it is written.
    let odd_home = base.at("state-dangling");
    assert_eq!(
        local_folder_problem_at(&base.at("work"), &env, &[], "linux", &odd_home),
        None
    );
    // 400 bytes fit, 401 do not.
    let folder = |bytes: usize| {
        let mut path = base.0.clone();
        while path.len() + 101 <= bytes {
            path = format!("{path}/{}", "d".repeat(100));
        }
        if bytes > path.len() + 1 {
            path = format!("{path}/{}", "e".repeat(bytes - path.len() - 1));
        }
        path
    };
    assert_eq!(folder(400).len(), 400);
    assert_eq!(at(&folder(400), &env), None);
    assert_eq!(at(&folder(401), &env), Some("folder path is too long".into()));
    // The limit of 1000 bytes on the joined path stays behind it.
    let deep = format!("{}{}", base.0, format!("/{}", "d".repeat(100)).repeat(8));
    let fits = deep.len() + 1;
    let t = target(&deep, json!({}));
    assert_eq!(short(&format!("{}x", "n".repeat(999 - fits)), &t, &env), None);
    assert_eq!(
        short(&format!("{}x", "n".repeat(1000 - fits)), &t, &env).as_deref(),
        Some("argument too long")
    );
}

// test/local-paths.test.js (B1): the Data spelling of macOS
#[test]
fn the_data_spelling_is_judged_like_the_plain_one_on_darwin() {
    let base = Base::new("data");
    for folder in ["home", "work/sub", "st", "cfg"] {
        base.folder(folder);
    }
    let (env, home) = (base.env(), base.at("home"));
    let data = |p: &str| format!("/System/Volumes/Data{p}");
    let at = |cwd: &str, protected: &[String], platform| local_folder_problem_at(cwd, &env, protected, platform, &home);
    let work = base.at("work");
    assert_eq!(at(&data(&work), &[], "darwin"), None);
    let kube = base.at("work/sub/kube.yaml");
    let holds = Some(FOLDER_HOLDS_PROTECTED.to_owned());
    assert_eq!(at(&data(&work), std::slice::from_ref(&kube), "darwin"), holds);
    assert_eq!(at(&work, &[data(&kube)], "darwin"), holds);
    for cwd in [data(&home), data(&base.0)] {
        let got = at(&cwd, &[], "darwin").unwrap();
        assert!(got.starts_with("folder is too broad"), "{got}");
    }
    for cwd in [data(&base.at("st")), data(&base.at("cfg/x"))] {
        assert_eq!(
            at(&cwd, &[], "darwin").as_deref(),
            Some("folder overlaps ksproxy's own files")
        );
    }
    assert_eq!(at(&data(&home), &[], "linux"), None);
}

// test/local-pseudo.test.js
#[test]
fn a_link_into_proc_dev_or_sys_is_refused() {
    let base = Base::new("pseudo");
    base.folder("work/sub");
    base.folder("st");
    base.folder("cfg");
    base.file("work/a.txt");
    base.link("/dev/null", "work/devnull");
    base.link("/dev", "devlink");
    base.link(&base.at("devlink"), "work/viadev");
    base.link("/proc/self/cwd/x", "work/proclink");
    base.link("/sys/x", "work/syslink");
    base.link("a.txt", "work/inner");
    base.link("/devices/x", "work/lookalike");
    base.link("/dev", "devfolder");
    for i in 0..42 {
        base.link(&format!("chain{}", i + 1), &format!("work/chain{i}"));
    }
    base.file("work/chain42");
    base.link("chain38", "work/short");
    let env = base.env();
    let t = target(&base.at("work"), json!({"protected": []}));
    let scope = local_scope(&t, &env, "linux").unwrap();
    assert_eq!(
        value_problem("devnull", &t, &scope, true),
        Some(Problem {
            reason: "the argument devnull goes through a link into /proc, /dev or /sys".into(),
            short: "system link".into()
        })
    );
    for value in ["viadev", "viadev/null", "proclink", "syslink"] {
        assert_eq!(short(value, &t, &env).as_deref(), Some("system link"), "{value}");
    }
    assert_eq!(short("inner", &t, &env), None);
    assert_eq!(short("a.txt", &t, &env), None);
    for (rest, crosses) in [
        ("work/inner", false),
        ("work/lookalike", false),
        ("work/devnull", true),
        ("devlink", true),
        ("devlink/null", true),
        ("work/chain0", true),
        ("work/short", false),
        ("no/such/path", false),
    ] {
        assert_eq!(crosses_pseudo_fs(&base.at(rest)), crosses, "{rest}");
    }
    assert!(!crosses_pseudo_fs("/tmp"));
    let at = |rest: &str| local_folder_problem_at(&base.at(rest), &env, &[], "linux", "/nonexistent-ksp");
    assert_eq!(at("devfolder").as_deref(), Some("folder cannot be resolved"));
    assert_eq!(at("devfolder/sub").as_deref(), Some("folder cannot be resolved"));
    assert_eq!(at("work"), None);
    // A long alias of the folder does not make the joined path pass its limit.
    let name = "n".repeat(100);
    base.link(".", &format!("work/{name}"));
    let alias = format!("{}{}", base.at("work"), format!("/{name}").repeat(8));
    let aliased = target(&alias, json!({}));
    assert_eq!(short(&"d/".repeat(150), &aliased, &env), None);
    assert_eq!(short("a.txt", &aliased, &env), None);
}

// test/protect-local.test.js
#[test]
fn protected_and_secret_looking_paths_are_refused() {
    let base = Base::new("protect");
    for folder in ["src", "secrets/deep", "deploy", ".aws", "apps/api"] {
        base.folder(&format!("work/{folder}"));
    }
    for file in [
        "a.txt",
        "src/main.js",
        "secrets/deep/token",
        "deploy/key.txt",
        "deploy/readme.md",
        ".env",
        ".env.example",
        ".env.production",
        ".aws/credentials",
        "apps/api/.env.local",
        "server.pem",
        "id_rsa",
        "id_rsa.pub",
    ] {
        base.file(&format!("work/{file}"));
    }
    base.link(".env", "work/notes");
    base.link("secrets", "work/pub");
    base.link(&base.at("work/deploy"), "work/d2");
    base.link("/etc", "work/out");
    let env = base.env();
    let dir = base.at("work");
    let t = target(
        &dir,
        json!({"protect": ["secrets", "deploy/key.txt", "later.txt"], "protected": []}),
    );
    let of = |value: &str| short(value, &t, &env).unwrap_or_else(|| "ok".into());
    for value in [
        "secrets/deep/token",
        "secrets",
        "secrets/",
        "deploy/key.txt",
        "deploy",
        ".",
        "./",
        "later.txt",
        "pub/deep/token",
        "pub",
        "d2",
        "d2/key.txt",
        "SECRETS/deep/token",
    ] {
        assert_eq!(of(value), "protected path", "{value}");
    }
    for value in [
        "a.txt",
        "deploy/readme.md",
        "src",
        "secretsauce.txt",
        ".env.example",
        "id_rsa.pub",
        "apps",
    ] {
        assert_eq!(of(value), "ok", "{value}");
    }
    for value in [
        ".env",
        "apps/api/.env.local",
        "server.pem",
        "SERVER.PEM",
        "id_rsa",
        ".aws/credentials",
        ".aws",
        "missing/server.key",
        "notes",
    ] {
        assert_eq!(of(value), "secret file", "{value}");
    }
    assert_eq!(of("out/server.pem"), "outside the folder");
    let plain = target(&dir, json!({}));
    assert_eq!(short(".", &plain, &env), None);
    assert_eq!(short("secrets/deep/token", &plain, &env), None);
    assert_eq!(short(".env", &plain, &env).as_deref(), Some("secret file"));
    let scope = local_scope(&t, &env, "linux").unwrap();
    assert_eq!(
        value_problem("secrets/deep/token", &t, &scope, true).unwrap().reason,
        "the argument secrets/deep/token is, lies inside or contains a path this target protects"
    );
    assert_eq!(
        value_problem(".env", &t, &scope, true).unwrap().reason,
        "the argument .env names a file or folder that usually holds secrets"
    );

    assert!(guarded_paths(&object(&json!({"protect": "secrets"})), &dir, "linux").is_empty());
    let list = guarded_paths(&object(&json!({"protect": [7, "", "secrets", "pub"]})), &dir, "linux");
    assert!(list.contains(&base.at("work/secrets")) && list.contains(&base.at("work/pub")) && !list.contains(&dir));
    base.link("loop", "work/loop");
    assert_eq!(
        guarded_paths(&object(&json!({"protect": ["loop"]})), &dir, "linux"),
        [base.at("work/loop")]
    );

    let review = |target: &Object, words: &[&str]| {
        let mut scope = local_scope(target, &env, "linux").unwrap();
        let words: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
        review_problem(&words, target, &mut scope).map(|p| p.short)
    };
    let mut reviewed = t.clone();
    reviewed.insert("programs".into(), json!(["ls", "sort"]));
    assert_eq!(
        review(&reviewed, &["ls", "-l", "secrets"]).as_deref(),
        Some("protected path")
    );
    assert_eq!(review(&reviewed, &["ls", "."]).as_deref(), Some("protected path"));
    assert_eq!(review(&reviewed, &["ls", ".env"]).as_deref(), Some("secret file"));
    assert_eq!(
        review(&reviewed, &["sort", "-opub", "a.txt"]).as_deref(),
        Some("protected path")
    );
    assert_eq!(review(&reviewed, &["ls", "-l", "src"]), None);
    let glued = target(&dir, json!({"protect": ["newout"], "programs": ["sort"]}));
    assert_eq!(
        review(&glued, &["sort", "-onewout", "a.txt"]).as_deref(),
        Some("protected path")
    );
    assert_eq!(review(&glued, &["sort", "-onewfile", "a.txt"]), None);
}

// writtenValues and writtenProblem: the words that a regex rule writes out.
#[test]
fn a_written_word_is_checked_with_each_value_it_carries() {
    assert_eq!(written_values("-oout"), ["-oout", "out", "ut", "t"]);
    assert_eq!(written_values("--file=a=b"), ["--file=a=b", "--file", "a", "b", "a=b"]);
    assert_eq!(written_values("."), ["."]);
    assert!(written_values("").is_empty());
    let base = Base::new("written");
    base.folder("work/secrets");
    let t = target(&base.at("work"), json!({"protect": ["secrets"]}));
    let scope = local_scope(&t, &base.env(), "linux").unwrap();
    let of = |word: &str| written_problem(&[word.to_owned()], &t, &scope).map(|p| p.short);
    assert_eq!(of("--in=~/x").as_deref(), Some("home folder"));
    assert_eq!(
        written_problem(&["~".to_owned()], &t, &scope).unwrap().reason,
        "the argument ~ starts with \"~\", which a program may read as your home folder: write the path out in full, or use a word rule"
    );
    assert_eq!(of("-osecrets").as_deref(), Some("protected path"));
    // A name that usually holds secrets is the choice of the one who wrote the rule.
    assert_eq!(of(".env"), None);
}

// Review of local_folder: a target that names no folder must not stand for the folder ksproxy runs in.
#[test]
fn a_target_without_a_folder_allows_no_word() {
    let env = Env::from([("KSPROXY_STATE_DIR".into(), "/nonexistent-ksp".into())]);
    for extra in [json!({}), json!({"cwd": ""}), json!({"cwd": 5}), json!({"cwd": null})] {
        let t = object(&extra);
        let scope = local_scope(&t, &env, "linux").unwrap();
        assert_eq!(scope.cwd_real, None, "{extra}");
        // Cargo.toml lies in the folder that the test runs in.
        for word in ["Cargo.toml", ".", "new.txt"] {
            assert_eq!(
                value_problem(word, &t, &scope, true),
                Some(Problem {
                    reason: format!("the argument {word} points outside this target's folder"),
                    short: "outside the folder".into()
                }),
                "{extra} {word}"
            );
        }
        assert!(written_problem(&["Cargo.toml".to_owned()], &t, &scope).is_some());
    }
}

#[test]
fn a_written_word_that_is_too_long_is_refused_before_its_parts_are_made() {
    let base = Base::new("long");
    let t = target(&base.0, json!({}));
    let scope = local_scope(&t, &base.env(), "linux").unwrap();
    let word = format!("-{}", "a=".repeat(20_000));
    let started = std::time::Instant::now();
    let got = written_problem(std::slice::from_ref(&word), &t, &scope).unwrap();
    assert_eq!(got.short, "argument too long");
    // At once here; with the parts made first it takes minutes.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    let home = format!("~{}", "a".repeat(600));
    assert_eq!(written_problem(&[home], &t, &scope).unwrap().short, "home folder");
}

// test/local-programs.test.js: paths, for the values that pass the other checks.
#[test]
fn a_reviewed_command_stays_inside_the_listed_paths() {
    let base = Base::new("listed");
    for folder in ["work/docs", "work/src", "outside"] {
        base.folder(folder);
    }
    for file in ["work/docs/a.md", "work/src/b.js", "work/README.md"] {
        base.file(file);
    }
    base.link("src/b.js", "work/notes");
    let t = target(
        &base.at("work"),
        json!({"paths": ["docs", "README.md", 7], "programs": ["cat", "grep"]}),
    );
    let env = base.env();
    let review = |words: &[&str]| {
        let mut scope = local_scope(&t, &env, "linux").unwrap();
        let words: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
        review_problem(&words, &t, &mut scope)
    };
    assert_eq!(review(&["cat", "docs/a.md", "README.md", "-n"]), None);
    // A word that names nothing in the folder is no path: a search word is free.
    assert_eq!(review(&["grep", "TODO", "docs"]), None);
    for word in ["src/b.js", "notes", "."] {
        assert_eq!(
            review(&["cat", word]),
            Some(Problem {
                reason: format!("the argument {word} is outside the paths this target allows: docs, README.md"),
                short: "outside paths".into()
            }),
            "{word}"
        );
    }
    assert_eq!(
        review(&["ls"]),
        Some(Problem {
            reason: "the program ls is not one the reviewer may approve for this target".into(),
            short: "program not reviewable".into()
        })
    );
    assert_eq!(review(&[]).unwrap().short, "program not reviewable");
    assert_eq!(
        review(&["cat", "a*b"]),
        Some(Problem {
            reason: "the argument a*b is neither a simple flag nor a plain name or path".into(),
            short: "not a plain argument".into()
        })
    );
}

#[test]
fn an_argument_is_checked_once_in_a_decision_and_a_folder_that_cannot_be_resolved_holds_nothing() {
    let base = Base::new("once");
    base.folder("work");
    let env = base.env();
    let t = target(&base.at("work"), json!({}));
    let mut scope = local_scope(&t, &env, "linux").unwrap();
    for _ in 0..2 {
        assert_eq!(wildcard_problem(["a.txt", "a.txt"], &t, &mut scope), None);
        let found = wildcard_problem(["/etc/x", ".env"], &t, &mut scope).unwrap();
        assert_eq!(found.short, "not a plain argument");
        assert_eq!(
            wildcard_problem([".env", ".env"], &t, &mut scope).unwrap().short,
            "secret file"
        );
    }
    assert_eq!(scope.checked.len(), 2);
    base.link("nowhere", "gone");
    let dangling = target(&base.at("gone"), json!({}));
    assert_eq!(short("a.txt", &dangling, &env).as_deref(), Some("unresolvable link"));
    assert_eq!(
        short(&base.at("work/a.txt"), &dangling, &env).as_deref(),
        Some("outside the folder")
    );
}

// A kind asks with "" for a target that names no folder: Node refuses a missing `cwd`, and "" must not stand for the
// folder that ksproxy runs in.
#[test]
fn a_target_without_a_folder_has_a_folder_problem() {
    let env: Env = [("KSPROXY_STATE_DIR".to_owned(), "/nonexistent/state".to_owned())]
        .into_iter()
        .collect();
    assert_eq!(
        local_folder_problem("", &env, &[], paths::PLATFORM).as_deref(),
        Some("folder cannot be resolved")
    );
}

// The folder of test/local.test.js.
fn node_world(name: &str) -> Base {
    let base = Base::new(name);
    for folder in ["home", "work/sub", "st/session", "cfg", "outdir"] {
        base.folder(folder);
    }
    for file in [
        "work/a.txt",
        "work/sub/b.txt",
        "outside.txt",
        "st/session/session.json",
        "kube.yaml",
    ] {
        base.file(file);
    }
    base.link(&base.at("outside.txt"), "work/link");
    base.link(&base.at("outdir"), "work/dirlink");
    base.link(&base.at("nothing-here"), "work/dangling");
    base.link(&base.at("st"), "work/stlink");
    base.link(&base.at("kube.yaml"), "work/kubelink");
    fs::hard_link(base.at("outside.txt"), base.at("work/hard")).unwrap();
    base.link("loop-b", "work/loop-a");
    base.link("loop-a", "work/loop-b");
    base
}

fn problem_of(value: &str, target: &Object, env: &Env) -> Option<Problem> {
    let scope = local_scope(target, env, "linux").unwrap();
    value_problem(value, target, &scope, true)
}

fn problem(reason: String, short: &str) -> Option<Problem> {
    Some(Problem {
        reason,
        short: short.into(),
    })
}

const OVERLAPS: &str = "folder overlaps ksproxy's own files";
const OFF_LIMITS: &str = "ksproxy's own files are off limits";

#[test]
fn a_state_folder_that_is_named_through_a_link_is_found_by_its_real_path() {
    let base = node_world("state-link");
    base.link(&base.at("st"), "state-link");
    let mut env = base.env();
    env.insert("KSPROXY_STATE_DIR".into(), base.at("state-link"));
    for cwd in [base.at("st"), base.at("state-link")] {
        let got = local_folder_problem_at(&cwd, &env, &[], "linux", &base.at("home"));
        assert_eq!(got.as_deref(), Some(OVERLAPS), "{cwd}");
    }
}

#[test]
fn protected_paths_are_the_own_folders_and_the_listed_files() {
    let base = node_world("protected");
    base.link(&base.at("st"), "state-link");
    let (mut linked, env) = (base.env(), base.env());
    linked.insert("KSPROXY_STATE_DIR".into(), base.at("state-link"));
    let set = |protected: Value, env: &Env| {
        let target = object(&json!({"protected": protected}));
        let mut list = protected_paths(&target, env, "linux").unwrap();
        list.sort();
        list.dedup();
        list
    };
    let mut want = [
        base.at("state-link"),
        base.at("st"),
        base.at("cfg"),
        base.at("kube.yaml"),
    ];
    want.sort();
    assert_eq!(set(json!([base.at("kube.yaml"), "", 5, null]), &linked), want);
    let own = [base.at("cfg"), base.at("st")];
    assert_eq!(set(json!(null), &env), own);
    assert_eq!(set(json!("x"), &env), own);
    let listed = set(json!([base.at("work/dangling")]), &env);
    assert!(listed.contains(&base.at("work/dangling")), "{listed:?}");
    assert!(!listed.contains(&base.at("nothing-here")), "{listed:?}");
}

#[test]
fn a_value_is_refused_with_the_reason_and_the_short_form_of_node() {
    let base = node_world("values");
    let env = base.env();
    let t = target(&base.at("work"), json!({}));
    for value in [
        "a.txt",
        "sub/b.txt",
        "./a.txt",
        "new.txt",
        ".",
        "a..",
        "..a",
        "sub/..b",
        "main..dev",
        "hard",
    ] {
        assert_eq!(problem_of(value, &t, &env), None, "{value}");
    }
    assert_eq!(problem_of(&base.at("work/sub/b.txt"), &t, &env), None);
    assert_eq!(
        problem_of("../x", &t, &env),
        problem("the argument ../x contains \"..\"".into(), "contains \"..\"")
    );
    for value in ["..", "sub/..", "sub/../x", "a/b/..", "/etc/../etc/hosts"] {
        assert_eq!(short(value, &t, &env).as_deref(), Some("contains \"..\""), "{value}");
    }
    assert_eq!(
        problem_of("dangling", &t, &env),
        problem(
            "the argument dangling is a link that cannot be resolved".into(),
            "unresolvable link"
        )
    );
    assert_eq!(
        problem_of("link", &t, &env),
        problem(
            "the argument link points outside this target's folder".into(),
            "outside the folder"
        )
    );
    for (value, want) in [
        ("dirlink/x", "outside the folder"),
        ("./dirlink/new.txt", "outside the folder"),
        ("/etc/hosts", "outside the folder"),
        ("dangling/x", "unresolvable link"),
        ("loop-a", "unresolvable link"),
    ] {
        assert_eq!(short(value, &t, &env).as_deref(), Some(want), "{value}");
    }
}

#[test]
fn the_files_of_ksproxy_are_off_limits_before_the_folder_rule() {
    let base = node_world("own-first");
    let env = base.env();
    let t = target(&base.at("work"), json!({"protected": [base.at("kube.yaml")]}));
    assert_eq!(
        problem_of("stlink/x", &t, &env),
        problem(OFF_LIMITS.into(), "ksproxy files")
    );
    for value in [
        "stlink/session/session.json".to_owned(),
        "./stlink/x".to_owned(),
        base.at("st/session/session.json"),
        base.at("st"),
        base.at("cfg/inventory.json"),
        base.at("kube.yaml"),
    ] {
        assert_eq!(short(&value, &t, &env).as_deref(), Some("ksproxy files"), "{value}");
    }
}

// Letters count as the system that ksproxy runs on takes them, as in Node.
#[test]
fn a_state_folder_in_other_letters_is_the_same_where_letters_do_not_count() {
    let base = node_world("letters");
    let t = target(&base.at("work"), json!({}));
    let upper = format!("{}/ST/session/session.json", crate::js::upper(&base.0));
    let want = if paths::is_case_insensitive(paths::PLATFORM) {
        "ksproxy files"
    } else {
        "outside the folder"
    };
    let scope = local_scope(&t, &base.env(), paths::PLATFORM).unwrap();
    let got = value_problem(&upper, &t, &scope, true).map(|p| p.short);
    assert_eq!(got.as_deref(), Some(want));
}

#[test]
fn a_working_folder_that_is_a_link_is_compared_by_its_real_path() {
    let base = node_world("cwd");
    let env = base.env();
    base.link(&base.at("work"), "work-link");
    let t = target(&base.at("work-link"), json!({}));
    for value in ["a.txt", "./sub/b.txt", &base.at("work/a.txt")] {
        assert_eq!(short(value, &t, &env), None, "{value}");
    }
    for value in ["link", &base.at("outside.txt")] {
        assert_eq!(short(value, &t, &env).as_deref(), Some("outside the folder"), "{value}");
    }
    let looped = target(&base.at("work/loop-a"), json!({}));
    assert_eq!(short("x", &looped, &env).as_deref(), Some("unresolvable link"));
    let gone = target(&base.at("no-such-folder"), json!({}));
    assert_eq!(short("a", &gone, &env), None);
}

#[test]
fn a_wildcard_word_is_refused_with_the_words_that_the_agent_sees() {
    let base = node_world("wildcard");
    let env = base.env();
    let t = target(&base.at("work"), json!({}));
    let of = |words: &[&str]| {
        let mut scope = local_scope(&t, &env, "linux").unwrap();
        wildcard_problem(words.iter().copied(), &t, &mut scope)
    };
    assert_eq!(of(&["a.txt", "sub/b.txt", "20"]), None);
    assert_eq!(of(&[]), None);
    let plain = "is not a plain name or path; a wildcard in a local rule only matches those. Flags and anything else must be written into the rule literally";
    assert_eq!(
        of(&["/etc/hosts"]),
        problem(format!("the argument /etc/hosts {plain}"), "not a plain argument")
    );
    for word in ["-n", "--since=2.days", "--x=a=b", "--config=/etc/hosts", &base.at("st")] {
        assert_eq!(of(&[word]).unwrap().short, "not a plain argument", "{word}");
    }
    assert_eq!(of(&["link"]).unwrap().short, "outside the folder");
    assert_eq!(of(&["a.txt", "link"]).unwrap().short, "outside the folder");
}

#[test]
fn a_slash_at_the_end_hides_no_link() {
    let base = node_world("slash");
    let env = base.env();
    let t = target(&base.at("work"), json!({"protected": [base.at("kube.yaml")]}));
    for value in ["sub/", "sub//", "a.txt/"] {
        assert_eq!(problem_of(value, &t, &env), None, "{value}");
    }
    for (value, want) in [
        ("link//", "outside the folder"),
        ("stlink/", "ksproxy files"),
        ("kubelink/", "ksproxy files"),
        (&format!("{}/", base.at("st")), "ksproxy files"),
    ] {
        assert_eq!(short(value, &t, &env).as_deref(), Some(want), "{value}");
    }
    assert_eq!(
        problem_of("link/", &t, &env).unwrap().reason,
        "the argument link/ points outside this target's folder"
    );
    assert_eq!(
        problem_of("dangling/", &t, &env).unwrap().reason,
        "the argument dangling/ is a link that cannot be resolved"
    );
}

#[test]
fn a_folder_that_holds_a_protected_file_is_refused() {
    let base = node_world("holds");
    let env = base.env();
    base.link(&base.at("nowhere-at-all"), "kube-dangling");
    base.link(&base.at("work"), "work-in");
    let of =
        |protected: &[String]| local_folder_problem_at(&base.at("work"), &env, protected, "linux", &base.at("home"));
    let holds = Some(FOLDER_HOLDS_PROTECTED.to_owned());
    for file in [
        "work/sub/k.yaml",
        "work/k.yaml",
        "work/dirlink/k.yaml",
        "work/kubelink",
        "work-in/k.yaml",
    ] {
        assert_eq!(of(&[base.at(file)]), holds, "{file}");
    }
    for file in ["kube.yaml", "outdir/k.yaml", "kube-dangling"] {
        assert_eq!(of(&[base.at(file)]), None, "{file}");
    }
    assert_eq!(of(&[]), None);
    assert_eq!(of(&[String::new(), base.at("kube.yaml")]), None);
    assert_eq!(
        FOLDER_HOLDS_PROTECTED,
        "folder contains a file that ksproxy keeps from local targets (a kubeconfig, key, CA or client file named in an inventory, or the --tls-key file of ksproxy expose)"
    );
}

#[test]
fn a_project_guards_the_root_state_folder_and_the_whole_config_folder() {
    let base = node_world("project");
    for folder in ["st/p/ops/session", "st/p/shop", "cfg/projects"] {
        base.folder(folder);
    }
    base.link(&base.at("st"), "state-link");
    let mut linked = base.env();
    linked.insert("KSPROXY_STATE_DIR".into(), base.at("state-link"));
    let shop = paths::with_project(&base.env(), Some("shop"));
    let through = paths::with_project(&linked, Some("shop"));
    let t = target(&base.at("work"), json!({}));
    let folder = |cwd: &str, env: &Env| local_folder_problem_at(cwd, env, &[], "linux", &base.at("home"));
    for cwd in [
        "st",
        "st/session",
        "st/p",
        "st/p/ops",
        "st/p/ops/session",
        "st/p/shop",
        "cfg/projects",
    ] {
        assert_eq!(folder(&base.at(cwd), &shop).as_deref(), Some(OVERLAPS), "{cwd}");
    }
    for value in [
        base.at("st/p/ops/session/session.json"),
        base.at("st/session/session.json"),
        base.at("st/p"),
        base.at("cfg/projects/ops.json"),
        "stlink/p/ops/session/session.json".to_owned(),
        "stlink/session/session.json".to_owned(),
    ] {
        assert_eq!(
            problem_of(&value, &t, &shop),
            problem(OFF_LIMITS.into(), "ksproxy files"),
            "{value}"
        );
    }
    let own = [base.at("st"), base.at("cfg")];
    let mut seen = protected_paths(&Object::new(), &shop, "linux").unwrap();
    seen.dedup();
    assert_eq!(seen, own);
    assert_eq!(session_protected(&[], &shop).unwrap(), own);
    for cwd in ["st/p/ops", "state-link/p/ops"] {
        assert_eq!(folder(&base.at(cwd), &through).as_deref(), Some(OVERLAPS), "{cwd}");
    }
    for value in ["st/p/ops/x", "state-link/p/ops/x"] {
        assert_eq!(
            short(&base.at(value), &t, &through).as_deref(),
            Some("ksproxy files"),
            "{value}"
        );
    }
    assert_eq!(
        session_protected(&[], &through).unwrap(),
        [base.at("state-link"), base.at("st"), base.at("cfg")]
    );
}
