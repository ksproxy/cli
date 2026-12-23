// What the page may read: permissionFlags of src/web/process.js, whose recorded answers list the same folders.
use super::*;
use ksp_base::answers::{self, is_undefined};
use serde_json::{Value, json};

#[test]
fn the_folders_of_the_wish_are_those_of_the_permission_flags_of_node() {
    let mut replayed = 0;
    answers::check("web.process", "permissionFlags", |a| {
        let asked = &a[0];
        let env: Env = asked["env"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
            .collect();
        let code = asked["codeDir"].as_str().filter(|_| !is_undefined(&asked["codeDir"]));
        let allowed: Vec<&Value> = asked["allowed"]["v"].as_array().unwrap().iter().collect();
        // A system without the lock is no Node without its switch.
        if !allowed.contains(&&json!("--permission")) {
            return Ok(json!({"error": "this Node has no permission switch"}));
        }
        replayed += 1;
        if let Some(reason) = refusal(&env, code) {
            return Ok(json!({"error": reason}));
        }
        let wish = wish(&env).unwrap();
        let mut flags = vec!["--permission".to_string()];
        let in_code = |name: &str| code.map(|code| path::join(&[code, name]));
        flags.extend(in_code("src").map(|dir| format!("--allow-fs-read={dir}/*")));
        flags.extend(wish.folders.iter().map(|dir| format!("--allow-fs-read={dir}/*")));
        flags.extend(in_code("package.json").map(|file| format!("--allow-fs-read={file}")));
        flags.extend(wish.files.iter().map(|file| format!("--allow-fs-read={file}")));
        if allowed.contains(&&json!("--allow-net")) {
            flags.push("--allow-net".into());
        }
        Ok(json!({"flags": flags}))
    });
    assert!(replayed >= 10);
}

#[test]
fn a_store_that_would_be_readable_through_a_link_is_refused() {
    let dir = crate::testing::TempDir::new();
    let (config, state) = (dir.join("config"), dir.join("state"));
    std::fs::create_dir_all(format!("{state}/vault")).unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let env: Env = [
        ("KSPROXY_CONFIG_DIR".to_string(), config.clone()),
        ("KSPROXY_STATE_DIR".to_string(), state.clone()),
    ]
    .into();
    assert_eq!(refusal(&env, None), None);
    // The projects folder is a link into the store.
    std::os::unix::fs::symlink(format!("{state}/vault"), format!("{config}/projects")).unwrap();
    assert_eq!(refusal(&env, None), Some("the store would be readable"));
}
