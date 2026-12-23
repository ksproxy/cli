//! Random files listen.json against the answers of Node (`tests/random/listen-status.mjs`).

mod common;

use ksp_base::{Env, js, paths};
use ksp_wire::listen_status::{listener_lines, read_listener};
use std::fs;

#[test]
fn random_files_are_shown_as_node_shows_them() {
    if !common::in_utc("random_files_are_shown_as_node_shows_them") {
        return;
    }
    let dir = format!(
        "{}/kw-status-{}",
        fs::canonicalize("/tmp").unwrap().display(),
        paths::random_hex(4).unwrap()
    );
    let env = Env::from([("KSPROXY_STATE_DIR".into(), dir.clone())]);
    fs::create_dir_all(format!("{dir}/listen")).unwrap();
    let (mut shown, mut none) = (0, 0);
    for line in common::random_lines("listen-status") {
        let text = line["file"].as_str().unwrap();
        fs::write(format!("{dir}/listen/listen.json"), text).unwrap();
        assert_eq!(
            js::stringify(&listener_lines(&env, 0).into()),
            js::stringify(&line["lines"]),
            "{text}"
        );
        let read = read_listener(&env, |_| true).is_some();
        assert_eq!(read, line["read"], "{text}");
        *(if read { &mut shown } else { &mut none }) += 1;
    }
    assert!(shown > 1000 && none > 1000, "{shown} {none}");
    fs::remove_dir_all(dir).unwrap();
}
