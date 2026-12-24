//! The version of the program is that of package.json: a release with Cargo.toml forgotten fails here. The tests run
//! from a checkout of the repository, so package.json is always there.

use serde_json::Value;

#[test]
#[allow(clippy::disallowed_methods)]
fn the_program_has_the_version_of_package_json() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../package.json");
    let package: Value = serde_json::from_slice(&std::fs::read(file).expect(file)).expect("JSON");
    let version = package["version"].as_str().expect("a version");
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_ksproxy"))
        .arg("--version")
        .output()
        .expect("ksproxy runs");
    assert_eq!(String::from_utf8_lossy(&run.stdout), format!("{version}\n"));
}
