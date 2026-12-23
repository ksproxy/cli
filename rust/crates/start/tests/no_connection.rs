//! test/start-no-connection.test.js: the screen of `start` shows no host, user or port of a target; the OPENING
//! entries of the audit log keep them. The kinds that open a connection of their own without a server: ssh, with and
//! without a jump, and http.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;

use ksp_start::start::StartOptions;
use serde_json::json;
use session::{World, run};

const MARKERS: [&str; 3] = ["marker-host", "marker-user", "45454"];

#[tokio::test(flavor = "multi_thread")]
async fn no_line_of_the_screen_holds_a_host_a_user_or_a_port() {
    let world = World::new(&json!({ "targets": {
        "ssh": [
            { "name": "web1", "host": "marker-user@marker-host.example.com", "options": ["Port=45454"],
                "allow": ["uptime"] },
            { "name": "web2", "host": "marker-host.example.com",
                "jumps": ["ssh -p 45454 marker-user@marker-host.example.com"], "allow": [] },
        ],
        "http": [{ "name": "api", "baseUrl": "https://marker-host.example.com:45454/base", "allow": ["GET /x"] }],
    } }));
    let options = StartOptions {
        all: true,
        verbose: true,
        ..StartOptions::default()
    };
    let running = run(&world.env, options, |_| {});
    running.ready().await;
    let (code, out, err) = running.stop().await;
    assert_eq!(code, Ok(0), "{err}");
    assert!(err.contains("3 targets: "), "{err}");
    for marker in MARKERS {
        for shown in [&out, &err] {
            assert!(!shown.contains(marker), "{marker}: {shown}");
        }
    }
    let log = world.log();
    for entry in &log {
        let text = ksp_base::js::stringify(entry);
        if entry["event"] != "target_opening" {
            assert!(!MARKERS.iter().any(|marker| text.contains(marker)), "{text}");
        }
    }
    let openings = log.iter().filter(|e| e["event"] == "target_opening");
    let kept: String = openings.map(|e| e["message"].to_string()).collect();
    assert!(MARKERS.iter().all(|marker| kept.contains(marker)), "{kept}");
}
