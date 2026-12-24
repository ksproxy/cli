//! The program itself, with a proxy address that Node does not start with.

use ksp_base::{Env, exec};

#[test]
fn a_bad_proxy_address_ends_the_program_before_it_runs_a_command() {
    let mut env = Env::default();
    env.insert("NODE_USE_ENV_PROXY".to_owned(), "1".to_owned());
    env.insert("HTTP_PROXY".to_owned(), "proxy.example.com:3128".to_owned());
    let out = exec::command(env!("CARGO_BIN_EXE_ksproxy"), &env)
        .args(["--version"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "ksproxy: Invalid URL protocol: the URL must start with `http:` or `https:`.\n"
    );
}
