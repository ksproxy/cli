//! `path` of Node on a POSIX system: `std::path` treats `..`, a slash at the end and an empty path otherwise.

use std::io;

/// `path.join(...parts)`.
pub fn join(parts: &[&str]) -> String {
    let joined = parts
        .iter()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("/");
    normalize(&joined)
}

/// `path.normalize(path)`.
pub fn normalize(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let absolute = is_absolute(path);
    let trailing = path.ends_with('/');
    let mut out = segments(path, absolute).join("/");
    if out.is_empty() && !absolute {
        out = ".".into();
    }
    if trailing && !out.is_empty() {
        out.push('/');
    }
    if absolute { format!("/{out}") } else { out }
}

/// `path.dirname(path)`.
pub fn dirname(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let trimmed = path.trim_end_matches('/');
    // The slash before the last name; one at the very start is the root, not a separator.
    let last = trimmed.rfind('/').filter(|&at| at > 0);
    let root = is_absolute(path);
    match last {
        None if root => "/".into(),
        None => ".".into(),
        Some(1) if root && path.starts_with("//") => "//".into(),
        Some(at) => trimmed.get(..at).unwrap_or_default().into(),
    }
}

/// `path.basename(path, ext)`.
pub fn basename(path: &str, ext: Option<&str>) -> String {
    let trimmed = path.trim_end_matches('/');
    let start = trimmed.rfind('/').map_or(0, |at| at + 1);
    let name = trimmed.get(start..).unwrap_or_default();
    let Some(ext) = ext.filter(|ext| !ext.is_empty() && crate::js::len(ext) <= crate::js::len(path)) else {
        return name.into();
    };
    if ext == path {
        return String::new();
    }
    if ext.len() > name.len() && ext.ends_with(name) {
        // Node's scan runs out of name before it runs out of ext, and then keeps what follows the name too.
        return if name.is_empty() {
            path.into()
        } else {
            path.get(start..).unwrap_or_default().into()
        };
    }
    name.strip_suffix(ext)
        .filter(|rest| !rest.is_empty())
        .unwrap_or(name)
        .into()
}

/// `path.extname(path)`.
pub fn extname(path: &str) -> String {
    let name = basename(path, None);
    match name.rfind('.') {
        Some(at) if at > 0 && name != ".." => name.get(at..).unwrap_or_default().into(),
        _ => String::new(),
    }
}

/// Whether the path starts at the root.
pub fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
}

/// `path.resolve(...parts)` in the folder `cwd`.
pub fn resolve_in(cwd: &str, parts: &[&str]) -> String {
    let mut all = String::new();
    for part in [cwd].iter().chain(parts) {
        if is_absolute(part) {
            all.clear();
        }
        if !part.is_empty() {
            all.push_str(part);
            all.push('/');
        }
    }
    let absolute = is_absolute(&all);
    let out = segments(&all, absolute).join("/");
    match (absolute, out.is_empty()) {
        (true, _) => format!("/{out}"),
        (false, true) => ".".into(),
        (false, false) => out,
    }
}

/// `path.resolve(...parts)`. An error when the parts need the working folder and it is gone.
pub fn resolve(parts: &[&str]) -> io::Result<String> {
    let folder = if parts.iter().any(|part| is_absolute(part)) {
        "/".into()
    } else {
        cwd()?
    };
    Ok(resolve_in(&folder, parts))
}

/// `path.relative(from, to)` in the folder `cwd`.
pub fn relative_in(cwd: &str, from: &str, to: &str) -> String {
    let (from, to) = (resolve_in(cwd, &[from]), resolve_in(cwd, &[to]));
    let names = |path: &str| {
        path.split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let (from, to) = (names(&from), names(&to));
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..", from.len() - shared);
    up.chain(to.iter().skip(shared).map(String::as_str))
        .collect::<Vec<_>>()
        .join("/")
}

/// `path.relative(from, to)`.
pub fn relative(from: &str, to: &str) -> io::Result<String> {
    Ok(relative_in("/", &resolve(&[from])?, &resolve(&[to])?))
}

/// `process.cwd()`.
pub fn cwd() -> io::Result<String> {
    std::env::current_dir().map(|dir| dir.to_string_lossy().into_owned())
}

// The names of a path with `.` and `..` taken out; `..` above the root goes away.
fn segments(path: &str, absolute: bool) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." if out.last().is_some_and(|&last| last != "..") => {
                out.pop();
            }
            ".." if absolute => {}
            _ => out.push(name),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::*;
    use serde_json::Value;

    #[test]
    fn paths_are_those_of_node() {
        let table: Value = serde_json::from_str(include_str!("../../tests/data/js-paths.json")).unwrap();
        for row in table["one"].as_array().unwrap() {
            let row: Vec<String> = row
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().map_or_else(|| v.to_string(), Into::into))
                .collect();
            let path = row[0].as_str();
            let got = [
                normalize(path),
                dirname(path),
                basename(path, None),
                extname(path),
                is_absolute(path).to_string(),
                resolve_in("/w/d", &[path]),
            ];
            assert_eq!(got.to_vec(), row[1..], "{path:?}");
        }
        for row in table["two"].as_array().unwrap() {
            let row: Vec<&str> = row.as_array().unwrap().iter().filter_map(Value::as_str).collect();
            let (a, b) = (row[0], row[1]);
            let got = [
                join(&[a, b]),
                resolve_in("/w/d", &[a, b]),
                relative_in("/w/d", a, b),
                basename(a, Some(b)),
            ];
            assert_eq!(got.to_vec(), row[2..], "{a:?} {b:?}");
        }
    }

    #[test]
    fn a_path_of_the_process_is_under_its_folder() {
        assert_eq!(resolve(&["a"]).unwrap(), join(&[&cwd().unwrap(), "a"]));
        assert_eq!(relative("a", "b").unwrap(), "../b");
    }

    #[test]
    fn basename_counts_units() {
        let table = crate::js::parse(include_str!("../../tests/data/js-basename.json")).unwrap();
        for row in table.as_array().unwrap() {
            let [a, b, want] = [0, 1, 2].map(|i| row[i].as_str().unwrap());
            assert_eq!(basename(a, Some(b)), want, "{a:?} {b:?}");
        }
    }

    /// Run by the test below as a process of its own, whose folder goes away.
    #[test]
    fn helper_without_a_folder() {
        let Ok(dir) = std::env::var("KSP_PATH_HELPER") else {
            return;
        };
        std::env::set_current_dir(&dir).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        assert!(cwd().is_err() && resolve(&["a"]).is_err() && relative("a", "/b").is_err());
        assert_eq!(resolve(&["a", "/b", "c"]).unwrap(), "/b/c");
        assert_eq!(relative("/a", "/b").unwrap(), "../b");
    }

    #[test]
    fn a_working_folder_that_is_gone_is_an_error() {
        let dir = std::env::temp_dir().join(format!("ksp-path-gone-{}", tmp_names::tag()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["js::path::tests::helper_without_a_folder", "--exact"])
            .env("KSP_PATH_HELPER", &dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    }

    #[test]
    fn nothing_resolved_in_no_folder_is_a_dot() {
        assert_eq!(resolve_in("", &[]), ".");
    }
}
