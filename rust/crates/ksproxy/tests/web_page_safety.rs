//! test/web-page-safety.test.js, "no screen holds a host, a port, a user, ...", at the program: what leaves the page
//! process for a browser. "Root": it passes once all four parts of wave 2 are in, and is ignored until then.

mod web;

use web::{Start, World, get};

#[test]
#[ignore = "Root: needs all four parts of wave 2"]
fn the_stream_of_a_start_holds_no_host_user_or_program_of_a_target() {
    let world = World::new(
        r#"{"ssh":[{"name":"web1","host":"zzmarker.example.com","options":["User=zzmarkeruser","Port=2222"],"jumps":["ssh zzmarker@192.0.2.20"],"allow":["uptime"]}],
            "command":[{"name":"tool","program":"/bin/echo","args":["zzmarker-arg"],"allow":["hello"]}]}"#,
    );
    let mut start = Start::new(&world, &["start", "--all", "--view"]);
    let (port, key) = start.page();
    // The picture, once it has both targets and what start says of them.
    let mut got = String::new();
    web::wait(|| {
        got = get(port, "/api/stream", &key, "\"tool\"");
        got.contains("\"web1\"").then_some(())
    })
    .unwrap_or_else(|| panic!("no picture: {got}"));
    assert!(!got.contains("zzmarker"), "{got}");
    assert!(!got.contains("192.0.2.20") && !got.contains("2222"), "{got}");
    start.stop();
}
