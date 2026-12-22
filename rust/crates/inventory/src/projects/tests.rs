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

// A file that names a variable names it also when it has a reviewer, whose address cannot be read yet, and when it
// holds half a surrogate pair, which the reader of JSON does not take.
#[test]
fn no_variable_of_another_project_gets_through() {
    let world = World::new("variables");
    world.write(
        "ops",
        r#"{"reviewers":{"r":{"baseUrl":"https://review.example.com/v1","model":"m","keyEnv":"OPS_REVIEW_KEY"}}}"#,
    );
    world.write(
        "web",
        r#"{"reviewers":{"r":{"baseUrl":"https://review.example.com/v1","model":"m","keyEnv":"WEB_REVIEW_KEY"}},
            "ssh":[{"name":"web1","description":"\ud800"}]}"#,
    );
    let env = world.of("shop");
    let others = other_inventories(&env).unwrap();
    assert_eq!(others.unreadable, Some(world.file("web")));
    let names = every_credential(&env, &others, &kinds()).unwrap();
    assert_eq!(names, ["OPS_REVIEW_KEY", "WEB_REVIEW_KEY"]);
}

#[test]
fn a_project_value_that_breaks_the_rule_is_an_error() {
    let mut env = World::new("rule").env.clone();
    env.insert(paths::PROJECT_KEY.into(), "No Project".into());
    assert!(other_inventories(&env).is_err() && readable_inventories(&env).is_err());
    assert!(used_ports(&env, &Others::default(), &kinds()).is_err());
}
