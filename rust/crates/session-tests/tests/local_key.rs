//! The key file of a listener is off limits to the real local kind: `call_tool` of the part agent, the listen.json that
//! the part wire reads, and ksp-local.

use ksp_agent::tools::{CallContext, call_tool};
use ksp_base::traits::Kinds;
use ksp_base::{Env, js, paths, session};
use ksp_local::LocalKind;
use ksp_wire::broker::Link;
use ksp_wire::listen_status::key_file;
use serde_json::json;
use std::sync::Arc;

struct Root(String);

impl Drop for Root {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cat_of_the_key_of_a_listener_outside_the_folder_is_refused_as_a_file_of_ksproxy() {
    let made = format!("/tmp/ksk-{}", paths::random_hex(5).expect("random bytes"));
    std::fs::create_dir_all(format!("{made}/work")).expect("the folder");
    // macOS has /tmp below /private.
    let root = Root(std::fs::canonicalize(&made).expect("the folder").display().to_string());
    let (work, key) = (format!("{}/work", root.0), format!("{}/serverkey", root.0));
    std::fs::write(&key, "made up").expect("the key");
    let path = std::env::var("PATH").expect("PATH");
    let env: Env = [
        ("PATH", path.clone()),
        ("HOME", root.0.clone()),
        ("KSPROXY_STATE_DIR", format!("{}/st", root.0)),
        ("KSPROXY_CONFIG_DIR", format!("{}/cfg", root.0)),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .collect();
    let dir = paths::session_dir(&env).expect("the folder");
    std::fs::create_dir_all(paths::log_dir(&env).expect("the folder")).expect("the folder");
    std::fs::create_dir_all(&dir).expect("the folder");
    let target = json!({"kind": "local", "name": "work", "description": "", "cwd": work, "path": path,
        "allow": [format!("regex(cat {key})")], "protected": [], "state": "up"});
    let written = json!({"version": 1, "pid": std::process::id(), "startedAt": "2026-12-23T10:00:00.000Z",
        "targets": [target]});
    session::write_session(&dir, &written).expect("the session");
    let kinds = Kinds(vec![Arc::new(LocalKind)]);
    let ask = async || {
        let ctx = CallContext::new(&kinds, &Link, &env, &|_| {}, &key_file);
        let args = json!({"target": "work", "command": format!("cat {key}")});
        let answer = call_tool("local_exec", &args, &ctx).await;
        assert!(answer.is_error, "{}", answer.text);
        let log = std::fs::read_to_string(paths::audit_log_path(&env).expect("the log")).expect("the log");
        let entry = js::parse(log.lines().last().expect("an entry")).expect("JSON");
        js::to_text(&entry["short"])
    };
    // Without a listener the file is only outside the folder of the target.
    assert_eq!(ask().await, "outside the folder");
    let listen = paths::listen_dir(&env).expect("the folder");
    std::fs::create_dir_all(&listen).expect("the folder");
    let record = json!({"version": 1, "pid": std::process::id(), "addresses": ["127.0.0.1:1"], "tls": true, "keyFile": key,
        "clients": []});
    std::fs::write(format!("{listen}/listen.json"), js::stringify(&record)).expect("listen.json");
    assert_eq!(ask().await, "ksproxy files");
}
