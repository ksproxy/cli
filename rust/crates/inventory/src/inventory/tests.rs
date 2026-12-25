// test/inventory.test.js and test/inventory-extra.test.js: what is read of the file itself. The inventories that the
// tests give are played again against Node in tests/replay.rs.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use super::*;
use ksp_base::stand_ins::kinds;

struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let folder = std::env::temp_dir().join(format!("ksp-load-{}-{name}", tmp_names::tag()));
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(&folder).unwrap();
        Folder(std::fs::canonicalize(folder).unwrap())
    }

    fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.0.display())
    }

    fn write(&self, name: &str, text: &[u8]) -> String {
        let file = self.at(name);
        std::fs::write(&file, text).unwrap();
        file
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn refused(file: &str) -> String {
    match load_inventory(file, "ksproxy init --x", &kinds()) {
        Err(error) => error.0,
        Ok(_) => panic!("was accepted"),
    }
}

#[test]
fn only_a_regular_file_of_at_most_4_mib_is_read() {
    let folder = Folder::new("kinds-of-file");
    let none = folder.at("none.json");
    assert_eq!(
        refused(&none),
        format!("inventory not found: {none}; run: ksproxy init --x")
    );
    let cannot = |file: &str, why: &str| assert_eq!(refused(file), format!("cannot read inventory {file}: {why}"));
    let inside = folder.at("inventory.json");
    cannot(folder.0.to_str().unwrap(), "is not a regular file");
    cannot("/dev/zero", "is not a regular file");
    let over = folder.write("over.json", &vec![b' '; 4 * 1024 * 1024 + 1]);
    cannot(&over, "is larger than 4 MiB");
    // A named pipe that nothing writes is refused at once.
    let pipe = folder.at("pipe.json");
    let name = std::ffi::CString::new(pipe.as_str()).unwrap();
    // SAFETY: mkfifo reads the text that the pointer names.
    #[allow(unsafe_code)]
    let made = unsafe { libc::mkfifo(name.as_ptr(), 0o600) };
    assert_eq!(made, 0);
    cannot(&pipe, "is not a regular file");
    folder.write("inventory.json", b"{}");
    let below = format!("{inside}/x");
    cannot(&below, &format!("ENOTDIR: not a directory, open '{below}'"));
    assert!(load_inventory(&inside, "ksproxy init", &kinds()).is_ok());
}

#[test]
fn a_text_that_is_no_json_gives_the_place_and_nothing_of_the_file() {
    let folder = Folder::new("not-json");
    let said = |text: &str| {
        let file = folder.write("inventory.json", text.as_bytes());
        let message = refused(&file);
        message.replace(&file, "@F")
    };
    let at = |column: usize| format!("inventory @F is not valid JSON at line 1, column {column}");
    assert_eq!(
        said("{\n  \"ssh\": [\n    { \"name\": \"web1\" },\n  ]\n}"),
        "inventory @F is not valid JSON at line 4, column 3"
    );
    assert_eq!(
        said(r#"{"a": "\*"}"#),
        format!("{}; in the inventory file a backslash is written twice: \\\\*", at(9))
    );
    // Two backslashes are no lone one.
    assert_eq!(said(r#"{"a": "\\*" x"#), at(13));
    assert_eq!(said(r#"{"a": "\\*"} x"#), at(14));
    let secret = "s3cr3tVALUE";
    let head = r#"{"mcp": [{"name": "m", "env": {"TOKEN": "#;
    for (text, column) in [
        (format!("{head}{secret}, \"OTHER\": \"x\"}}}}]}}"), 41),
        (format!("{head}\"{secret}\" \"OTHER\": \"x\"}}}}]}}"), 55),
        (format!("{head}\"{secret}\",}}}}]}}"), 55),
        (format!("{head}\"{secret}\""), 54),
        (format!("{head}\"{secret}\\q\"}}}}]}}"), 54),
        (format!("{head}{}}}}}]}}", &secret[2..]), 41),
    ] {
        assert_eq!(said(&text), at(column), "{text}");
    }
    // More levels than the reader takes: refused, with no place (DIFFERENCES.md).
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    assert_eq!(said(&deep), "inventory @F is not valid JSON");
}

// src/inventory.js checkReviewers: the address as `new URL` writes it, with "/" at its end.
#[test]
fn the_address_of_a_reviewer_is_kept_as_node_reads_it() {
    let of = |base: &str| serde_json::json!({"reviewers": {"web1": {"baseUrl": base, "model": "m"}}});
    let inventory = validate_inventory(&of("HTTPS://Review.Example.com:443/v1"), &kinds()).unwrap();
    assert_eq!(
        inventory.targets()["reviewers"]["web1"]["baseUrl"],
        "https://review.example.com/v1/"
    );
    let refused = validate_inventory(&of("ftp://review.example.com"), &kinds())
        .err()
        .map(|e| e.0);
    let refused = refused.unwrap_or_default();
    assert!(refused.starts_with("reviewer \"web1\": baseUrl: "), "{refused}");
}

#[test]
fn the_debug_text_holds_nothing_of_the_file() {
    let raw = serde_json::json!({"ssh": [{"name": "web1", "host": "web1.example.com"}]});
    let inventory = validate_inventory(&raw, &kinds()).unwrap();
    assert_eq!(inventory.targets()["ssh"][0]["host"], "web1.example.com");
    let shown = format!("{inventory:?}");
    assert!(!shown.contains("web1") && shown.contains("***"), "{shown}");
}

// src/portforward.js forwardCluster: the new cluster of a name, or the kubernetes target of that name.
#[test]
fn a_cluster_of_the_port_forwards_may_be_a_target() {
    let raw = serde_json::json!({"kubernetes": [{"name": "lab", "proxyPort": 8001}]});
    let inventory = validate_inventory(&raw, &kinds()).unwrap();
    assert_eq!(
        inventory.forward_cluster("lab").and_then(|c| c["proxyPort"].as_u64()),
        Some(8001)
    );
    assert!(inventory.forward_cluster("none").is_none());
}

// test/trust-inventory.test.js, "two entries of extraCaFiles that name the same file are refused": a path after "~/" and
// the same file written whole.
#[test]
fn a_file_of_the_home_folder_written_both_ways_is_one_file() {
    let home = std::env::var("HOME").expect("a home");
    let raw = serde_json::json!({"extraCaFiles": ["/certs/b.pem", "~/certs/a.pem", format!("{home}/certs/a.pem")]});
    let Err(said) = validate_inventory(&raw, &kinds()) else {
        panic!("taken");
    };
    assert_eq!(
        said,
        InventoryError("inventory: extraCaFiles[2]: names the same file as extraCaFiles[1]".into())
    );
}
