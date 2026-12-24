//! What the tests of this crate share.

use crate::fields::Item;
use ksp_base::js;
use ksp_inventory::inventory::validate_inventory;
use serde_json::Value;
use std::path::PathBuf;

/// The inventories of test/web-fixtures.js, as they are exported to tests/data.
pub fn fixtures() -> Value {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/fixtures.json");
    js::parse(&std::fs::read_to_string(file).unwrap()).unwrap()
}

/// `targetsOf` of test/web-fixtures.js: the items of a valid inventory, each with "kind name".
pub fn items_of(raw: &Value) -> Vec<(String, Item)> {
    let kinds = ksp_kinds::all();
    let inventory = validate_inventory(raw, &kinds).unwrap();
    let mut out = Vec::new();
    for kind in kinds.iter() {
        let key = kind.names().key;
        for target in inventory.targets()[key].as_array().unwrap() {
            let name = target["name"].as_str().unwrap();
            let item = Item {
                kind: key.into(),
                base: None,
                target: target.as_object().cloned(),
                raw: None,
                forward: inventory.forward_of_target(key, name).map(str::to_owned),
            };
            out.push((format!("{key} {name}"), item));
        }
    }
    out
}

/// A folder of its own under /tmp, removed when it is dropped. Its real path, and a short one: the temporary folder of
/// a Mac leaves too little of the limit of a socket's path.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> TempDir {
        let name = format!("kw-{}", ksp_base::paths::random_hex(6).unwrap());
        let dir = std::path::Path::new("/tmp").join(name);
        std::fs::create_dir(&dir).unwrap();
        TempDir(dir.canonicalize().unwrap())
    }

    pub fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }

    pub fn join(&self, more: &str) -> String {
        format!("{}/{more}", self.path())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}
