//! `standIn` of test/inventory-access.test.js: a file system made of a tree that maps a path to its node.

use ksp_base::js;
use ksp_inventory::inventory_access::{FileSystem, FsError, Stat};
use serde_json::Value;

/// `tree`: path to `{ uid, gid?, mode, dir?, to? }`, in the order that gives the inodes; `failures`: a call and a path
/// to `{ code }` or `{ message }`; `files`: path to text.
pub struct StandIn {
    pub tree: Value,
    pub failures: Value,
    pub files: Value,
}

fn error(code: &str) -> FsError {
    FsError {
        code: Some(code.to_owned()),
        message: String::new(),
    }
}

impl StandIn {
    fn failure(&self, call: &str, path: &str) -> Result<(), FsError> {
        let Some(failure) = self.failures[call].get(path) else {
            return Ok(());
        };
        Err(FsError {
            code: failure["code"].as_str().map(str::to_owned),
            message: failure["message"].as_str().unwrap_or_default().to_owned(),
        })
    }

    fn resolve(&self, name: &str, seen: u32) -> Result<String, FsError> {
        if seen > 8 {
            return Err(error("ELOOP"));
        }
        let parts: Vec<&str> = name.split('/').filter(|part| !part.is_empty()).collect();
        let mut at = String::new();
        for (i, part) in parts.iter().enumerate() {
            at = format!("{at}/{part}");
            let Some(node) = self.tree.get(&at) else {
                return Err(error("ENOENT"));
            };
            if let Some(to) = node["to"].as_str() {
                let target = js::path::resolve_in("/", &[&js::path::dirname(&at), to]);
                let mut joined = vec![target.as_str()];
                joined.extend(parts.get(i + 1..).unwrap_or_default());
                return self.resolve(&js::path::join(&joined), seen + 1);
            }
        }
        Ok(if at.is_empty() { "/".to_owned() } else { at })
    }

    // The name of a node: itself when the tree has it, else through the links of the folders above.
    fn node_of(&self, name: &str) -> Result<String, FsError> {
        let folder = self.resolve(&js::path::dirname(name), 0)?;
        let real = js::path::join(&[&folder, &js::path::basename(name, None)]);
        Ok(if self.tree.get(name).is_some() {
            name.to_owned()
        } else {
            real
        })
    }

    fn stat_of(&self, name: &str) -> Result<Stat, FsError> {
        let Some(node) = self.tree.get(name) else {
            return Err(error("ENOENT"));
        };
        let ino = self
            .tree
            .as_object()
            .and_then(|tree| tree.keys().position(|key| key == name));
        let number = |value: &Value, or: u32| value.as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(or);
        Ok(Stat {
            uid: number(&node["uid"], 0),
            gid: number(&node["gid"], 1000),
            mode: number(&node["mode"], 0),
            dev: 1,
            ino: ino.map_or(0, |at| at as u64 + 1),
            is_dir: node["dir"] == true,
            is_link: node.get("to").is_some(),
        })
    }
}

impl FileSystem for StandIn {
    fn realpath(&self, path: &str) -> Result<String, FsError> {
        self.failure("realpath", path)?;
        self.resolve(path, 0)
    }

    fn lstat(&self, path: &str) -> Result<Stat, FsError> {
        self.failure("lstat", path)?;
        self.stat_of(&self.node_of(path)?)
    }

    fn stat(&self, path: &str) -> Result<Stat, FsError> {
        self.failure("stat", path)?;
        self.stat_of(&self.resolve(path, 0)?)
    }

    fn readlink(&self, path: &str) -> Result<String, FsError> {
        self.failure("readlink", path)?;
        let node = self.node_of(path)?;
        let to = self.tree.get(&node).and_then(|node| node["to"].as_str());
        to.map(str::to_owned).ok_or_else(|| error("EINVAL"))
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, FsError> {
        let text = self.files.get(path).and_then(Value::as_str);
        text.map(|text| text.as_bytes().to_vec()).ok_or_else(|| error("ENOENT"))
    }
}
