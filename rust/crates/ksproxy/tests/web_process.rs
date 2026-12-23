//! test/web-process-real.test.js, with the program itself as the page process. "Root": they pass once all four parts of
//! wave 2 are in, and are ignored until then. What the page process may read, write and start is tried from inside it in
//! the tests of ksp-web (lock_tests.rs), and how start treats a page process that fails in process_tests.rs.

mod web;

use std::io::{BufRead, BufReader};
use std::net::TcpStream;
use std::process::Stdio;

use ksp_base::{exec, js, started};
use web::{Start, World, get, wait};

#[test]
#[ignore = "Root: needs all four parts of wave 2"]
fn the_real_page_gives_its_address_its_page_and_ends_with_its_input() {
    let world = World::new("{}");
    let mut env = world.env.clone();
    env.insert("KSPROXY_PART".into(), "page".into());
    let mut command = exec::command(env!("CARGO_BIN_EXE_ksproxy"), &env);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = started::spawn_alone(|| command.spawn()).unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let ready = js::parse(&line).unwrap();
    let port = u16::try_from(ready["ready"]["port"].as_u64().unwrap()).unwrap();
    let page = get(port, "/", ready["ready"]["key"].as_str().unwrap(), "</html>");
    assert!(page.contains("default-src 'none'"), "{page}");
    drop(child.stdin.take());
    assert!(wait(|| child.try_wait().unwrap()).is_some_and(|status| status.success()));
}

#[test]
#[ignore = "Root: needs all four parts of wave 2"]
fn start_killed_takes_the_real_page_with_it() {
    let world = World::new(r#"{"command":[{"name":"tool","program":"/bin/echo","allow":["hello"]}]}"#);
    let mut start = Start::new(&world, &["start", "--all", "--view"]);
    let (port, key) = start.page();
    get(port, "/", &key, "</html>");
    // kill -9: start can do nothing for its page.
    start.child.kill().unwrap();
    start.child.wait().unwrap();
    let gone = wait(|| TcpStream::connect(("127.0.0.1", port)).is_err().then_some(()));
    assert!(gone.is_some(), "the page outlived start");
}
