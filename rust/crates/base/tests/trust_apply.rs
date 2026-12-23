//! `applyExtraCas` of src/trust.js on a real file. A test binary of its own: the extra CAs of a process are set once.

use ksp_base::Env;
use ksp_base::trust::{CaFile, apply_extra_cas};
use std::cell::RefCell;

#[test]
fn the_extra_cas_of_the_inventory_are_said_and_added_once() {
    let cases = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/certificates/cases.json")).unwrap();
    let cases = ksp_base::js::parse(&cases).unwrap();
    let pem = cases
        .as_array()
        .unwrap()
        .iter()
        .find_map(|case| case["result"][0]["pem"].as_str())
        .unwrap();
    let path = std::env::temp_dir().join(format!("ksp-trust-apply-{}.pem", std::process::id()));
    std::fs::write(&path, pem).unwrap();
    let files = [CaFile {
        written: "ca.pem".into(),
        path: path.to_str().unwrap().into(),
    }];
    let said = RefCell::new(Vec::new());
    let say = |line: &str| said.borrow_mut().push(line.to_owned());
    let trusted = apply_extra_cas(&files, &Env::new(), &say).unwrap().unwrap();
    assert_eq!(trusted.certificates, [pem]);
    assert!(
        said.borrow()[0].starts_with("extra CA: ") && said.borrow()[0].contains(" (from ca.pem)"),
        "{said:?}"
    );
    let again = apply_extra_cas(&files, &Env::new(), &say).unwrap_err();
    assert_eq!(again.message, "extra CAs were already set");
    std::fs::remove_file(path).unwrap();
}
