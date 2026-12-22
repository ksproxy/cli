//! src/kinds/engines/file-roots.js: why a file may not be read through the file roots of a target.

use crate::Env;
use crate::js::path;
use crate::local_folder::{Problem, local_folder_problem, looks_secret};
use std::fs;

const PSEUDO_ROOTS: [&str; 3] = ["/proc", "/dev", "/sys"];

/// The most links the kernel follows while it resolves one path.
const MAX_HOPS: u32 = 40;

/// The most lstat calls of one walk. Each one makes the kernel walk the whole path so far, so links that send the walk
/// over long stretches again would otherwise cost the square of the length of the path.
const MAX_STEPS: u32 = 4096;

/// The real path of `p` as the kernel sees it, or `None` when it cannot be found. `p` is used as it is: no ".." is
/// folded before a link is followed.
fn real_or_none(p: &str) -> Option<String> {
    fs::canonicalize(p).ok().map(|r| r.to_string_lossy().into_owned())
}

/// True when the real path `real` is the real folder `root` or lies under it.
fn holds(root: &str, real: &str) -> bool {
    real == root
        || real
            .strip_prefix(root)
            .is_some_and(|rest| root.ends_with('/') || rest.starts_with('/'))
}

fn in_pseudo_fs(p: &str) -> bool {
    PSEUDO_ROOTS.iter().any(|root| holds(root, p))
}

/// A part of the path as written, and the real place the walk stands in after it.
struct Place {
    part: String,
    place: String,
}

enum Walk {
    /// The walk stands in or steps to /proc, /dev or /sys, or meets a link whose text lies under one of them: there one
    /// path can mean one file to ksproxy and another to the program that opens it, such as /proc/self/fd/N.
    Pseudo,
    /// A part that does not exist, a name under a file, a link loop, more than 40 links, more than 4,096 lstat calls:
    /// the path is not found.
    NotFound,
    Found(Vec<Place>),
}

/// Walks `given` part by part, following each link one hop at a time as the kernel does.
fn walk_path(given: &str) -> Walk {
    let mut places = Vec::new();
    let mut current = "/".to_owned();
    let (mut folder, mut hops, mut steps) = (true, 0, 0);
    for written in given.split('/') {
        let mut pending = vec![written.to_owned()];
        while let Some(part) = pending.pop() {
            if !folder {
                return Walk::NotFound;
            }
            if part.is_empty() || part == "." {
                continue;
            }
            let next = if part == ".." {
                path::dirname(&current)
            } else {
                path::join(&[&current, &part])
            };
            if in_pseudo_fs(&next) {
                return Walk::Pseudo;
            }
            steps += 1;
            if steps > MAX_STEPS {
                return Walk::NotFound;
            }
            let Ok(stat) = fs::symlink_metadata(&next) else {
                return Walk::NotFound;
            };
            if !stat.file_type().is_symlink() {
                folder = stat.is_dir();
                current = next;
                continue;
            }
            let Ok(link) = fs::read_link(&next) else {
                return Walk::NotFound;
            };
            let link = link.to_string_lossy();
            hops += 1;
            if hops > MAX_HOPS {
                return Walk::NotFound;
            }
            if in_pseudo_fs(&path::resolve_in("/", &[&current, &link])) {
                return Walk::Pseudo;
            }
            if path::is_absolute(&link) {
                current = "/".to_owned();
            }
            pending.extend(link.split('/').rev().map(str::to_owned));
        }
        places.push(Place {
            part: written.to_owned(),
            place: current.clone(),
        });
    }
    Walk::Found(places)
}

/// The first name that looks secret, of the parts of the real path below the root, then of the parts of the path as
/// given below the root: a part of those counts when the real place after it lies strictly below the real root.
fn secret_part(real: &str, root: &str, places: &[Place]) -> Option<String> {
    let below = path::relative_in("/", root, real);
    let given = places
        .iter()
        .filter(|p| !p.part.is_empty() && p.part != "." && p.place != root && holds(root, &p.place))
        .map(|p| p.part.as_str());
    below
        .split('/')
        .filter(|part| !part.is_empty())
        .chain(given)
        .find(|name| looks_secret(name))
        .map(str::to_owned)
}

/// Why `given` may not be read through the file roots of a target, or `None` when it may. `label` is the flag as the
/// user wrote its name. `protected` is `None` when the files that ksproxy protects could not be worked out. `given` must
/// be absolute, without a ".." part, may not pass through /proc, /dev or /sys, and is resolved as the kernel resolves
/// it. A root holds what its real path holds, and it may be used only when the folder rule of a local target finds
/// nothing wrong with it; a root that cannot be resolved holds nothing. Below the deepest usable root that holds the
/// path, no part of the real path or of the path as given, and no regular file directly in a folder that is named, may
/// look like a file that holds secrets. Nothing of a file's content is read here.
pub fn file_roots_refusal(
    label: &str,
    given: &str,
    roots: &[String],
    protected: Option<&[String]>,
    env: &Env,
    platform: &str,
) -> Option<Problem> {
    let refused = |reason: String, short: String| Some(Problem { reason, short });
    if roots.is_empty() {
        return refused(
            format!("{label} is refused because this target has no fileRoots configured"),
            "no fileRoots".into(),
        );
    }
    let Some(protected) = protected else {
        return refused(
            format!("{label} is refused: the files that ksproxy protects could not be worked out"),
            format!("{label}: protection unknown"),
        );
    };
    if !path::is_absolute(given) || given.split('/').any(|part| part == "..") {
        return refused(
            format!("{label} needs an absolute path without a \"..\" part"),
            format!("{label}: not an absolute path"),
        );
    }
    let walked = walk_path(given);
    if matches!(walked, Walk::Pseudo) {
        return refused(
            format!("{label} path may not pass through /proc, /dev or /sys"),
            format!("{label}: /proc, /dev or /sys"),
        );
    }
    // The walk and the kernel agree on what exists; should they not (a change in between), the path is not found.
    let found = match walked {
        Walk::Found(places) => real_or_none(given).map(|real| (places, real)),
        _ => None,
    };
    let Some((places, real)) = found else {
        return refused(
            format!("{label} path does not exist: {given}"),
            format!("{label}: not found"),
        );
    };
    let holding: Vec<(&String, String)> = roots
        .iter()
        .filter_map(|root| Some((root, real_or_none(root)?)))
        .filter(|(_, real_root)| holds(real_root, &real))
        .collect();
    if holding.is_empty() {
        return refused(
            format!("{label} path is outside the configured fileRoots"),
            format!("{label}: outside fileRoots"),
        );
    }
    let problems: Vec<Option<String>> = holding
        .iter()
        .map(|(root, _)| local_folder_problem(root, env, protected, platform))
        .collect();
    // Of the usable roots that hold the path, the deepest counts, so that the order of the roots changes nothing.
    let usable = holding
        .iter()
        .zip(&problems)
        .filter(|(_, problem)| problem.is_none())
        .map(|((_, real_root), _)| real_root)
        .reduce(|deepest, root| if root.len() > deepest.len() { root } else { deepest });
    let Some(usable) = usable else {
        let first = problems.first().and_then(Option::as_deref).unwrap_or_default();
        return refused(
            format!("{label} is refused: the fileRoots folder that holds this path cannot be used: {first}"),
            format!("{label}: unusable fileRoots"),
        );
    };
    let secret = |name: &str| {
        refused(
            format!("{label} is refused: {name} looks like a file that holds secrets"),
            format!("{label}: secret-looking name"),
        )
    };
    if let Some(name) = secret_part(&real, usable, &places) {
        return secret(&name);
    }
    let neither = || {
        refused(
            format!("{label} must name a file or a folder inside the configured fileRoots"),
            format!("{label}: not a file or folder"),
        )
    };
    match fs::metadata(&real) {
        Ok(stat) if stat.is_file() => return None,
        Ok(stat) if stat.is_dir() => {}
        _ => return neither(),
    }
    let Ok(entries) = fs::read_dir(&real).and_then(Iterator::collect::<Result<Vec<_>, _>>) else {
        return neither();
    };
    let mut files = Vec::new();
    for entry in entries {
        let Ok(kind) = entry.file_type() else {
            return neither();
        };
        if kind.is_symlink() {
            return refused(
                format!("{label} is refused: the folder has a symbolic link directly in it"),
                format!("{label}: link in folder"),
            );
        }
        if kind.is_file() {
            files.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    // The order of `sort()` of JavaScript, so that the same name is given.
    files.sort_by_cached_key(|name| name.encode_utf16().collect::<Vec<_>>());
    files
        .iter()
        .find(|name| looks_secret(name))
        .and_then(|name| secret(name))
}

#[cfg(test)]
mod tests;
