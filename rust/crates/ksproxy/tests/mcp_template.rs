//! `ksproxy mcp-template` of the program itself: it names the file that runs, as `process.execPath` names that of Node.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::{Env, exec, js};

// The program in a folder with a space, started through a symlink to it: the template names the real file, quoted.
#[test]
#[allow(clippy::disallowed_methods)]
fn the_template_names_the_real_file_of_the_program() {
    let folder = format!("/tmp/ke-{}-template", tmp_names::tag());
    let spaced = format!("{folder}/my dir");
    std::fs::create_dir_all(&spaced).unwrap();
    let program = format!("{spaced}/ksproxy");
    // Copied by another process: a file that this one holds open for writing cannot be started.
    let copied = std::process::Command::new("cp")
        .args([env!("CARGO_BIN_EXE_ksproxy"), &program])
        .status()
        .unwrap();
    assert!(copied.success());
    let link = format!("{folder}/link");
    std::os::unix::fs::symlink(&program, &link).unwrap();
    let real = std::fs::canonicalize(&program).unwrap();
    let real = real.to_str().unwrap();
    let said = |agent: &str| {
        let mut env = Env::default();
        env.insert("HOME".to_owned(), folder.clone());
        let out = exec::command(&link, &env)
            .args(["mcp-template", agent])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let json = js::parse(&said("json")).unwrap();
    let line = said("codex");
    std::fs::remove_dir_all(&folder).ok();
    assert_eq!(json["mcpServers"]["ksproxy"]["command"], real);
    assert_eq!(line, format!("codex mcp add ksproxy -- '{real}' mcp\n"));
}
