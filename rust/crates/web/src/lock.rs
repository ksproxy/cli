//! The lock of the page process. What the page may read is named here and nowhere else.

use ksp_base::Env;
use ksp_base::js::path;
use ksp_base::local_folder::{is_inside, realish};
use ksp_base::paths::{self, PLATFORM};

/// What the page may do, as paths of the system.
pub(crate) struct Wish {
    /// Folders that may be read, with all in them, a folder made later too.
    pub folders: Vec<String>,
    /// Single files that may be read.
    pub files: Vec<String>,
}

// What Node takes no escape for in a flag of its permissions. The lock takes any name, but the page is refused as there.
fn unsafe_name(path: &str) -> bool {
    path.contains([',', '*'])
}

/// The wish of the page for this environment; None where a folder of it cannot be said.
pub(crate) fn wish(env: &Env) -> Option<Wish> {
    let config = path::resolve(&[&paths::config_dir(env).ok()?]).ok()?;
    let state = path::resolve(&[&paths::root_state_dir(env).ok()?]).ok()?;
    let mut folders = vec![path::join(&[&config, "projects"])];
    folders.extend(["session", "logs", "p", "listen"].map(|name| path::join(&[&state, name])));
    Some(Wish {
        folders,
        files: vec![path::join(&[&config, "inventory.json"])],
    })
}

/// Why the page may not have this wish, or None: the reasons of src/web/process.js. `code` is the folder of the code of a
/// Node of which `src` and `package.json` were read, None for a program file.
pub(crate) fn refusal(env: &Env, code: Option<&str>) -> Option<&'static str> {
    const STORE: &str = "the store would be readable";
    let (Some(wish), Ok(vault)) = (
        wish(env),
        paths::vault_dir(env).and_then(|dir| path::resolve(&[&dir]).map_err(|e| e.to_string())),
    ) else {
        // A folder that cannot be said is a folder that cannot be kept out.
        return Some(STORE);
    };
    let in_code = |name: &str| code.map(|code| path::join(&[code, name]));
    let folders: Vec<String> = in_code("src").into_iter().chain(wish.folders).collect();
    let files: Vec<String> = in_code("package.json").into_iter().chain(wish.files).collect();
    if folders.iter().chain(&files).any(|path| unsafe_name(path)) {
        return Some("a folder name holds a comma or a star");
    }
    // Each path as written and as it really is.
    let spell = |p: &str| -> Vec<String> { std::iter::once(p.to_owned()).chain(realish(p, PLATFORM)).collect() };
    let store = spell(&vault);
    let folded = paths::is_case_insensitive(PLATFORM);
    let near = |p: &str, folder: bool| {
        spell(p).iter().any(|one| {
            store
                .iter()
                .any(|s| is_inside(one, s, folded) || (folder && is_inside(s, one, folded)))
        })
    };
    let readable = folders.iter().any(|dir| near(dir, true)) || files.iter().any(|file| near(file, false));
    readable.then_some(STORE)
}

#[cfg(test)]
#[path = "lock_tests.rs"]
mod tests;
