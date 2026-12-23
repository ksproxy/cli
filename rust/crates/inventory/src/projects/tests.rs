// test/projects-ports.test.js and test/projects-secrets.test.js: what a random world (tests/worlds.rs) does not make,
// and the exact texts.

use super::*;
use ksp_base::stand_ins::kinds;
use serde_json::json;
use std::os::unix::fs::symlink;

struct World {
    base: String,
    env: Env,
}

impl World {
    fn new(name: &str) -> World {
        let dir = std::env::temp_dir().join(format!("ksp-others-{}-{name}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let base = std::fs::canonicalize(&dir).unwrap().to_str().unwrap().to_owned();
        let env = [("KSPROXY_STATE_DIR", "st"), ("KSPROXY_CONFIG_DIR", "cfg")];
        let env = env.map(|(key, folder)| (key.to_owned(), format!("{base}/{folder}")));
        std::fs::create_dir_all(format!("{base}/cfg/projects")).unwrap();
        World {
            base,
            env: env.into_iter().collect(),
        }
    }

    fn file(&self, project: &str) -> String {
        format!("{}/cfg/projects/{project}.json", self.base)
    }

    fn write(&self, project: &str, text: &str) {
        std::fs::write(self.file(project), text).unwrap();
    }

    fn of(&self, project: &str) -> Env {
        paths::with_project(&self.env, Some(project))
    }
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.base).ok();
    }
}

#[test]
fn a_pipe_a_device_or_a_file_over_4_mib_is_refused_and_the_refusals_say_why() {
    let world = World::new("kinds-of-file");
    std::fs::write(format!("{}/cfg/inventory.json", world.base), r#"{"local":[]}"#).unwrap();
    let ops = world.file("ops");
    let read = || other_inventories(&world.of("shop")).unwrap();
    let check = |reason: &str| {
        let found = read();
        assert_eq!(
            found.others,
            [("the default inventory".to_owned(), json!({"local": []}))]
        );
        assert_eq!(
            (found.unreadable.as_deref(), found.reason.as_deref()),
            (Some(ops.as_str()), Some(reason))
        );
    };
    let name = std::ffi::CString::new(ops.as_str()).unwrap();
    // SAFETY: mkfifo reads the text that the pointer names.
    #[allow(unsafe_code)]
    let made = unsafe { libc::mkfifo(name.as_ptr(), 0o600) };
    assert_eq!(made, 0);
    check("is not a regular file");
    std::fs::remove_file(&ops).unwrap();
    symlink("/dev/zero", &ops).unwrap();
    check("is not a regular file");
    std::fs::remove_file(&ops).unwrap();
    world.write("ops", &" ".repeat(4 * 1024 * 1024 + 1));
    check("is larger than 4 MiB");
    let over = read();
    let ports = used_ports(&world.of("shop"), &over, &kinds()).unwrap();
    assert_eq!(
        port_taken(Some(3000), &ports),
        Some(format!("cannot read {ops} to check its ports: is larger than 4 MiB"))
    );
    assert_eq!(port_taken(None, &ports), None);
    let inventory = crate::inventory::validate_inventory(&json!({}), &kinds()).unwrap();
    let every = every_secret_file(&inventory, &over, &kinds()).unwrap();
    assert_eq!(
        every.problem,
        Some(format!(
            "cannot read {ops} to protect the files it names: is larger than 4 MiB"
        ))
    );
    // No raw file is shown.
    assert!(!format!("{over:?}").contains("local"));
}

#[test]
fn a_projects_folder_that_cannot_be_listed_stops_the_reading() {
    let world = World::new("folder");
    let folder = format!("{}/cfg/projects", world.base);
    std::fs::remove_dir(&folder).unwrap();
    // A link to itself cannot be listed, also by root.
    symlink(&folder, &folder).unwrap();
    let found = other_inventories(&world.env).unwrap();
    assert!(found.others.is_empty() && found.reason.is_none());
    assert_eq!(found.unreadable, Some(folder));
    assert!(readable_inventories(&world.env).unwrap().is_empty());
}

#[test]
fn a_secret_file_of_projects_default_json_is_kept_from_every_command() {
    let world = World::new("default");
    world.write(
        "default",
        r#"{"x":{"credentials":{"a":{"from":"file","key":"/k/old.yaml"}}}}"#,
    );
    for env in [world.env.clone(), world.of("shop"), world.of("default")] {
        let others = other_inventories(&env).unwrap();
        assert_eq!(others.others[0].0, "projects/default.json");
        assert_eq!(other_secret_files(&others, &kinds()).unwrap(), ["/k/old.yaml"]);
    }
}

const OPS_REVIEWER: &str =
    r#"{"reviewers":{"r":{"baseUrl":"https://review.example.com/v1","model":"m","keyEnv":"OPS_REVIEW_KEY"}}}"#;

// Half a surrogate pair, which the reader of JSON does not take, hides no variable.
#[test]
fn a_file_with_half_a_surrogate_pair_names_its_variables() {
    let world = World::new("surrogate");
    world.write("web", r#"{"secrets":{"WEB_TOKEN":{"command":["pass"]}},"ssh":[],"reviewers":{"r":{"baseUrl":"https://review.example.com/v1","model":"m","keyEnv":"WEB_TOKEN"}},"extraCaFiles":["/ca\ud800"]}"#);
    let env = world.of("shop");
    let others = other_inventories(&env).unwrap();
    assert_eq!(others.unreadable, Some(world.file("web")));
    let read = |value: &Value, _: &str| Ok(value.as_str().unwrap_or_default().to_owned());
    let names = every_credential_with(&env, &others, &kinds(), &read).unwrap();
    assert_eq!(names, ["WEB_TOKEN"]);
}

// While an address cannot be read (the package `url`), of a reviewer or of a target, the variables of such a file are
// not known: the caller then runs no credential command.
#[test]
fn a_file_that_waits_for_the_address_reader_refuses_the_names() {
    let world = World::new("waiting");
    world.write("ops", OPS_REVIEWER);
    let env = world.of("shop");
    let others = other_inventories(&env).unwrap();
    let refused = every_credential(&env, &others, &kinds()).unwrap_err();
    assert!(refused.ends_with("(the package for it is not built in)"), "{refused}");
    // The same from a kind: it reads the address of a target with the same function.
    let waits = |value: &Value, at: &str| ksp_base::checks::check_service_url(value, at);
    assert!(every_credential_with(&env, &others, &kinds(), &waits).is_err());
}

// Node reads a number that no f64 holds and 128 levels; here such a file cannot be read, so its variables are not
// known. A file that is no JSON names none in Node either.
#[test]
fn a_file_that_only_node_can_read_refuses_the_names() {
    let deep = format!("{{\"x\":{}{}}}", "[".repeat(200), "]".repeat(200));
    for text in [r#"{"x":1e400}"#, deep.as_str()] {
        for own in [false, true] {
            let world = World::new("beyond");
            world.write(if own { "shop" } else { "ops" }, text);
            let env = world.of("shop");
            let others = other_inventories(&env).unwrap();
            let refused = every_credential(&env, &others, &kinds()).unwrap_err();
            assert!(
                refused.contains(if own { "shop.json" } else { "ops.json" }),
                "{refused}"
            );
        }
    }
    let world = World::new("broken");
    world.write("ops", "{");
    let env = world.of("shop");
    let others = other_inventories(&env).unwrap();
    assert_eq!(every_credential(&env, &others, &kinds()), Ok(Vec::new()));
}

// The session of a running project may hold its ports in a text that only Node can read.
#[test]
fn a_session_that_only_node_can_read_counts_as_unreadable() {
    let world = World::new("session");
    let ops = paths::session_dir(&world.of("ops")).unwrap();
    std::fs::create_dir_all(&ops).unwrap();
    let file = format!("{ops}/session.json");
    std::fs::write(
        &file,
        format!(
            r#"{{"pid":{},"targets":[],"forwardPorts":[3000],"x":1e400}}"#,
            std::process::id()
        ),
    )
    .unwrap();
    let env = world.of("shop");
    let ports = used_ports(&env, &Others::default(), &kinds()).unwrap();
    assert_eq!(
        port_taken(Some(3001), &ports),
        Some(format!("cannot read {file} to check its ports"))
    );
    // Its own session is no other, and a broken file is one that Node passes over too.
    assert_eq!(
        used_ports(&world.of("ops"), &Others::default(), &kinds())
            .unwrap()
            .unreadable,
        None
    );
    std::fs::write(&file, "{").unwrap();
    assert_eq!(used_ports(&env, &Others::default(), &kinds()).unwrap().unreadable, None);
}

// A file that is there and may not be read is never taken for a missing one.
#[test]
fn a_file_that_may_not_be_read_stops_the_reading() {
    let world = World::new("denied");
    let ops = world.file("ops");
    symlink(&ops, &ops).unwrap();
    assert_eq!(
        other_inventories(&world.of("shop")).unwrap().unreadable,
        Some(ops.clone())
    );
    // Root reads every file: the rest runs as an ordinary user.
    // SAFETY: geteuid takes nothing and cannot fail.
    #[allow(unsafe_code)]
    let root = unsafe { libc::geteuid() } == 0;
    std::fs::remove_file(&ops).unwrap();
    world.write("ops", "{}");
    std::fs::set_permissions(&ops, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    if !root {
        let found = other_inventories(&world.of("shop")).unwrap();
        assert_eq!((found.unreadable, found.reason), (Some(ops), None));
    }
}

#[test]
fn the_own_credential_files_are_kept_from_local_targets() {
    let raw = json!({"ssh": [{"name": "web1", "credentials": {"password": {"from": "file", "key": "/k/own-source"}}}]});
    let inventory = crate::inventory::validate_inventory(&raw, &kinds()).unwrap();
    let every = every_secret_file(&inventory, &Others::default(), &kinds()).unwrap();
    assert_eq!(every.files, ["/k/own-source"]);
}

#[test]
fn a_project_value_that_breaks_the_rule_is_an_error() {
    let mut env = World::new("rule").env.clone();
    env.insert(paths::PROJECT_KEY.into(), "No Project".into());
    assert!(other_inventories(&env).is_err() && readable_inventories(&env).is_err());
    assert!(used_ports(&env, &Others::default(), &kinds()).is_err());
}

// Number.isInteger, for a port as a session or a file writes it.
#[test]
fn a_port_is_a_whole_number() {
    for (text, port) in [
        ("3000", Some(3000)),
        ("1e3", Some(1000)),
        ("1e18", Some(1_000_000_000_000_000_000)),
        ("-1", Some(-1)),
    ] {
        assert_eq!(integer(&js::parse(text).unwrap()), port, "{text}");
    }
    for text in ["1.5", "1e300", "\"3000\"", "null"] {
        assert_eq!(integer(&js::parse(text).unwrap()), None, "{text}");
    }
}
