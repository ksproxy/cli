// What ksproxy inherited must not go on to the programs that it starts. A test of its own binary: the marks are those
// of the whole process.
mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::{Env, exec};
use std::process::Stdio;

const INSIDE: &str = "KSP_TEST_INHERITED";

// What `sh` reads from descriptor 9, when it has one.
fn read_by_a_program() -> String {
    let out = exec::command("/bin/sh", &Env::new())
        .args(["-c", "cat <&9"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_descriptor_that_ksproxy_inherited_goes_to_no_program() {
    if std::env::var_os(INSIDE).is_some() {
        // As `main` does before anything else.
        exec::keep_inherited_from_programs();
        // ksproxy itself still reads it.
        let own = std::fs::read_to_string("/dev/fd/9").unwrap();
        println!("\nown [{own}] program [{}]", read_by_a_program());
        return;
    }
    let file = std::env::temp_dir().join(format!("ksp-inherited-{}", tmp_names::tag()));
    std::fs::write(&file, "handed to ksproxy").unwrap();
    let env: Env = [(INSIDE.to_owned(), "1".to_owned())].into_iter().collect();
    let test = std::env::current_exe().unwrap();
    // The shell opens the file as descriptor 9, as `ksproxy ... 9<file` does, and becomes this test.
    let script = r#"exec "$0" --exact a_descriptor_that_ksproxy_inherited_goes_to_no_program --nocapture 9<"$1""#;
    let out = exec::command("/bin/sh", &env)
        .args(["-c", script, test.to_str().unwrap(), file.to_str().unwrap()])
        .output()
        .unwrap();
    std::fs::remove_file(&file).unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("own [handed to ksproxy] program []"), "{said}");
}
