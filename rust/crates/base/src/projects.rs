//! The part of src/projects.js that only reads folders: the names of the projects and the live sessions. The rest, what
//! the other inventory files keep from a command, is the part inventory.

use crate::js::system_error;
use crate::paths::{self, PROJECT_DEFAULT};
use crate::{Env, js, session};
use serde_json::Value;
use std::io::ErrorKind;

// A name that a project may have: `default` means the default inventory and is never one.
fn is_project(name: &str) -> bool {
    paths::is_project_name(name) && name != PROJECT_DEFAULT
}

/// The names of the project files, sorted, and why the folder could not be read.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FileNames {
    pub names: Vec<String>,
    pub problem: Option<String>,
}

/// The names of the files `projects/NAME.json` whose NAME is a project name, but not `default`, which means
/// `inventory.json`.
pub fn project_file_names(env: &Env) -> FileNames {
    let listed = paths::projects_dir(env).and_then(|folder| {
        let failed = |error| system_error(&error, "scandir", &[&folder]);
        match std::fs::read_dir(&folder) {
            Ok(entries) => entries
                .map(|entry| {
                    entry
                        .map(|entry| entry.file_name().to_string_lossy().into_owned())
                        .map_err(failed)
                })
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| format!("cannot read {folder}: {error}")),
            // A folder that is missing, or is a file, holds no project.
            Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(Vec::new()),
            Err(error) => Err(format!("cannot read {folder}: {}", failed(error))),
        }
    });
    match listed {
        Ok(files) => {
            let mut names: Vec<String> = files
                .iter()
                .filter_map(|file| file.strip_suffix(".json"))
                .filter(|name| is_project(name))
                .map(str::to_owned)
                .collect();
            names.sort();
            FileNames { names, problem: None }
        }
        Err(problem) => FileNames {
            names: Vec::new(),
            problem: Some(problem),
        },
    }
}

/// The projects that have an inventory file, None (the default) first when `inventory.json` exists, and why the folder
/// could not be read.
pub fn project_names(env: &Env) -> (Vec<Option<String>>, Option<String>) {
    let FileNames { names, problem } = project_file_names(env);
    let default = paths::inventory_path(&paths::with_project(env, None));
    let first = default
        .is_ok_and(|file| std::path::Path::new(&file).exists())
        .then_some(None);
    (first.into_iter().chain(names.into_iter().map(Some)).collect(), problem)
}

/// Whether a project is the default, None, or has a state folder of its own: a folder itself, never a link.
pub fn is_project_folder(env: &Env, project: Option<&str>) -> bool {
    let Some(project) = project else {
        return true;
    };
    is_project(project)
        && paths::root_state_dir(env).is_ok_and(|root| {
            let folder = js::path::join(&[&root, "p", project]);
            std::fs::symlink_metadata(folder).is_ok_and(|found| found.is_dir())
        })
}

/// The projects that have a state folder, sorted.
pub fn project_folders(env: &Env) -> Vec<String> {
    let Ok(root) = paths::root_state_dir(env) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(js::path::join(&[&root, "p"])) else {
        return Vec::new();
    };
    // A link is never followed: `file_type` says what the entry itself is.
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_project(name))
        .collect();
    names.sort();
    names
}

/// A live session, with the environment of its project.
#[derive(Debug)]
pub struct LiveSession {
    pub project: Option<String>,
    pub session: Value,
    pub env: Env,
}

/// Every live session: the default first, then each project that has a state folder.
pub fn live_sessions(env: &Env) -> Vec<LiveSession> {
    let projects = std::iter::once(None).chain(project_folders(env).into_iter().map(Some));
    let live = |project: Option<String>| {
        let own = paths::with_project(env, project.as_deref());
        let session = session::live_session(&paths::session_dir(&own).ok()?, session::is_live)?;
        session
            .get("targets")
            .is_some_and(Value::is_array)
            .then_some(LiveSession {
                project,
                session,
                env: own,
            })
    };
    projects.filter_map(live).collect()
}

// test/projects.test.js
#[cfg(test)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::*;
    use std::os::unix::fs::symlink;

    fn world(name: &str) -> (String, Env) {
        let dir = std::env::temp_dir().join(format!("ksp-projects-{}-{name}", tmp_names::tag()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let base = std::fs::canonicalize(&dir).unwrap().to_str().unwrap().to_owned();
        let env = [
            ("KSPROXY_STATE_DIR", format!("{base}/st")),
            ("KSPROXY_CONFIG_DIR", format!("{base}/cfg")),
        ];
        (base, env.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    #[test]
    fn the_project_files_are_listed_by_name() {
        let (base, env) = world("files");
        assert_eq!(project_file_names(&env), FileNames::default());
        std::fs::create_dir_all(format!("{base}/cfg/projects")).unwrap();
        for file in [
            "shop.json",
            "ops.json",
            "default.json",
            "Bad Name.json",
            "note.txt",
            ".json",
        ] {
            std::fs::write(format!("{base}/cfg/projects/{file}"), "{}").unwrap();
        }
        assert_eq!(project_file_names(&env).names, ["ops", "shop"]);
        let some = |name: &str| Some(name.to_owned());
        assert_eq!(project_names(&env), (vec![some("ops"), some("shop")], None));
        std::fs::write(format!("{base}/cfg/inventory.json"), "{}").unwrap();
        assert_eq!(project_names(&env).0, [None, some("ops"), some("shop")]);
        // The project of the environment does not matter.
        assert_eq!(project_names(&paths::with_project(&env, Some("shop"))).0.len(), 3);
    }

    #[test]
    fn a_folder_that_cannot_be_read_is_said() {
        let (base, env) = world("unread");
        std::fs::create_dir_all(format!("{base}/cfg")).unwrap();
        symlink(format!("{base}/cfg/projects"), format!("{base}/cfg/projects")).unwrap();
        let got = project_file_names(&env);
        let start = format!("cannot read {base}/cfg/projects: ELOOP: ");
        assert!(
            got.names.is_empty() && got.problem.as_deref().is_some_and(|p| p.starts_with(&start)),
            "{got:?}"
        );
    }

    #[test]
    fn only_a_folder_of_its_own_is_a_project() {
        let (base, env) = world("folders");
        assert!(project_folders(&env).is_empty());
        for dir in ["st/p/shop", "st/p/ops", "st/p/default", "st/p/Bad"] {
            std::fs::create_dir_all(format!("{base}/{dir}")).unwrap();
        }
        std::fs::write(format!("{base}/st/p/file"), "").unwrap();
        symlink(format!("{base}/st/p/shop"), format!("{base}/st/p/link")).unwrap();
        assert_eq!(project_folders(&env), ["ops", "shop"]);
        for (project, expected) in [
            (None, true),
            (Some("shop"), true),
            (Some("link"), false),
            (Some("file"), false),
            (Some("default"), false),
            (Some("Bad"), false),
            (Some("none"), false),
        ] {
            assert_eq!(is_project_folder(&env, project), expected, "{project:?}");
        }
        assert!(live_sessions(&env).is_empty());
    }

    #[test]
    fn the_live_sessions_are_the_default_then_each_project() {
        let (_, env) = world("live");
        for project in [None, Some("shop"), Some("ops")] {
            let own = paths::with_project(&env, project);
            let dir = paths::session_dir(&own).unwrap();
            std::fs::create_dir_all(&dir).unwrap();
            // ops has no list of targets, so it is not one.
            let mut record = serde_json::json!({"pid": std::process::id(), "targets": []});
            if project == Some("ops") {
                record["targets"] = 1.into();
            }
            session::write_session(&dir, &record).unwrap();
        }
        let found: Vec<Option<String>> = live_sessions(&env).into_iter().map(|live| live.project).collect();
        assert_eq!(found, [None, Some("shop".to_owned())]);
    }
}
