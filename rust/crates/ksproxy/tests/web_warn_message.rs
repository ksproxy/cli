//! test/warn-message.test.js, what `start` writes. "Root": it passes once all four parts of wave 2 are in, and is
//! ignored until then. That the page reads the record whole is in the tests of ksp-web (read_tests.rs).

mod web;

use ksp_base::js;
use web::{Start, World, wait};

const END: &str = "because each server on the way would read it";

#[test]
#[ignore = "Root: needs all four parts of wave 2"]
fn a_long_warn_of_start_is_kept_whole_in_the_log() {
    let world = World::new(
        r#"{"ssh":[{"name":"web1","host":"web1.example.com","user":"deploy","description":"web box","jumps":["ssh deploy@192.0.2.20"],"allow":["cat /var/log/a$b"]}]}"#,
    );
    let start = Start::new(&world, &["start", "--all"]);
    let warns = || {
        let log = world.log();
        let found: Vec<_> = log
            .lines()
            .filter_map(|line| js::parse(line).ok())
            .filter(|entry| entry["event"] == "target_warn")
            .filter(|entry| entry["message"].as_str().is_some_and(|text| text.contains(END)))
            .collect();
        (!found.is_empty()).then_some(found)
    };
    let found = wait(warns).unwrap_or_else(|| panic!("no warning: {}", start.said()));
    assert_eq!(found.len(), 1);
    let message = found[0]["message"].as_str().unwrap();
    assert!(js::len(message) > 120, "{message}");
    assert!(message.starts_with("allow[0]: this rule never allows anything: a word with characters other than"));
    assert!(message.ends_with(END));
    // The line of the terminal is cut to its width.
    let shown: Vec<String> = start
        .said()
        .lines()
        .filter(|line| line.contains("allow[0]: this rule never allows anything"))
        .map(str::to_owned)
        .collect();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(!shown[0].contains(END), "{}", shown[0]);
}
