// test/doctor-leftovers.test.js, the parts that call reapDoctorFolders: the runs of doctor and start are of the parts
// commands and start.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use super::*;
use ksp_base::stand_ins::EchoKind;
use ksp_base::traits::{Boxed, Decided, Kind, Names, OpenCtx, OpenFailed, Opened, RecordCtx, Tool, ValidateCtx};
use ksp_base::{Object, checks::Checked, js, paths};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

type Calls = Arc<Mutex<Vec<(&'static str, String, Option<String>)>>>;

// A kind that writes down each clean-up and says one line of it.
struct Reaping(&'static str, Calls);

impl Kind for Reaping {
    fn names(&self) -> &'static Names {
        EchoKind.names()
    }
    fn tool(&self) -> &'static Tool {
        EchoKind.tool()
    }
    fn definition(&self) -> Value {
        EchoKind.definition()
    }
    fn tool_bullet(&self) -> &'static str {
        ""
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        EchoKind.validate(entry, place, ctx)
    }
    fn reap_stale<'a>(&'a self, socket_dir: &'a str, env: &'a Env) -> Boxed<'a, Vec<String>> {
        Box::pin(async move {
            let state = env.state_folder().map(str::to_owned);
            let mut calls = self.1.lock().unwrap_or_else(PoisonError::into_inner);
            calls.push((self.0, socket_dir.to_owned(), state));
            vec![format!(
                "{} {}",
                self.0,
                js::path::basename(&js::path::dirname(socket_dir), None)
            )]
        })
    }
    fn opening_message(&self, _: &Object, _: Option<&str>) -> String {
        String::new()
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        EchoKind.open(target, ctx)
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        EchoKind.record(opened, ctx)
    }
    fn down_message(&self, _: &Object, _: &str, _: &Opened) -> String {
        String::new()
    }
    fn back_message(&self) -> &'static str {
        ""
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        EchoKind.decide(target, input, env)
    }
    fn agent_section(&self, _: &Object) -> String {
        String::new()
    }
}

fn kinds(calls: &Calls) -> Kinds {
    Kinds(vec![
        Arc::new(Reaping("first", calls.clone())),
        Arc::new(Reaping("second", calls.clone())),
    ])
}

struct World {
    base: String,
    root: String,
    env: Env,
}

impl World {
    fn new(name: &str) -> World {
        let dir = std::env::temp_dir().join(format!("ksp-doctor-{}-{name}", tmp_names::tag()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).unwrap();
        let base = fs::canonicalize(&dir).unwrap().to_str().unwrap().to_owned();
        let root = format!("{base}/st");
        let env = [("KSPROXY_STATE_DIR".to_owned(), root.clone())].into_iter().collect();
        World { base, root, env }
    }

    fn folder(&self, name: &str, record: Option<&str>) -> String {
        let folder = format!("{}/{name}", self.root);
        fs::create_dir_all(format!("{folder}/s")).unwrap();
        if let Some(record) = record {
            fs::write(format!("{folder}/owner.json"), record).unwrap();
        }
        folder
    }

    // A folder without an owner record, unchanged for ten minutes.
    fn old(&self, name: &str, entries: &[&str]) -> String {
        let folder = format!("{}/{name}", self.root);
        fs::create_dir_all(&folder).unwrap();
        for entry in entries {
            match entry.strip_suffix('/') {
                Some(inner) => fs::create_dir(format!("{folder}/{inner}")).unwrap(),
                None => fs::write(format!("{folder}/{entry}"), "").unwrap(),
            }
        }
        let then = SystemTime::now() - Duration::from_secs(600);
        fs::File::open(&folder).unwrap().set_modified(then).unwrap();
        folder
    }

    fn folders(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.root).map(|entries| entries.flatten().collect::<Vec<_>>());
        let mut names: Vec<String> = entries
            .unwrap_or_default()
            .iter()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("d-") || name.starts_with("f-"))
            .collect();
        names.sort();
        names
    }
}

impl Drop for World {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.base).ok();
    }
}

fn chmod(path: &str, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn own_pid() -> i32 {
    i32::try_from(std::process::id()).unwrap()
}

// A pid that no process has, as a record of a process that is gone names one.
const DEAD: &str = r#"{"pid":2147483000,"processStartedAt":null}"#;

#[tokio::test]
async fn a_folder_has_six_random_signs_mode_0700_and_the_record_of_its_owner() {
    let world = World::new("make");
    let folder = make_doctor_folder(&world.env, own_pid(), DOCTOR_FOLDER).unwrap();
    let name = js::path::basename(&folder, None);
    let six = name.strip_prefix("d-").unwrap();
    assert!(
        six.len() == 6 && six.bytes().all(|b| b.is_ascii_alphanumeric()),
        "{name}"
    );
    assert_eq!(fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
    let record = fs::read_to_string(format!("{folder}/owner.json")).unwrap();
    let started = ksp_base::session::process_start_time(own_pid()).map_or(Value::Null, Value::from);
    assert_eq!(
        record,
        format!(
            "{}\n",
            js::stringify(&json!({"pid": own_pid(), "processStartedAt": started}))
        )
    );
    let forwards = make_doctor_folder(&world.env, own_pid(), FORWARDS_FOLDER).unwrap();
    assert!(js::path::basename(&forwards, None).starts_with("f-"));
    let failed = make_doctor_folder(&world.env, own_pid(), "none/d-").unwrap_err();
    assert!(failed.starts_with("ENOENT: ") && failed.contains("mkdtemp"), "{failed}");
    // A live owner: nothing is taken.
    let calls = Calls::default();
    assert_eq!(
        reap_doctor_folders(&world.env, own_pid(), &kinds(&calls))
            .await
            .unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(world.folders().len(), 2);
}

#[tokio::test]
async fn a_folder_is_cleaned_only_when_its_owner_is_gone_and_a_folder_that_resists_is_left() {
    let world = World::new("reap");
    let started = ksp_base::session::process_start_time(own_pid()).unwrap();
    let live = format!(r#"{{"pid":{},"processStartedAt":{started}}}"#, own_pid());
    world.folder("d-live01", Some(&live));
    world.folder("d-made01", None);
    world.folder("d-junk01", Some("not json"));
    let gone = world.folder("f-gone01", Some(DEAD));
    fs::write(format!("{gone}/note"), "").unwrap();
    let reused = format!(r#"{{"pid":{},"processStartedAt":1}}"#, own_pid());
    world.folder("d-reuse1", Some(&reused));
    world.folder("keep01", Some(DEAD));
    fs::write(format!("{}/d-file01", world.root), DEAD).unwrap();
    let locked = world.folder("d-lock01", Some(DEAD));
    let stuck = world.folder("d-stuck1", Some(DEAD));
    fs::create_dir(format!("{stuck}/session")).unwrap();
    fs::write(format!("{stuck}/session/kube-lab.log"), "").unwrap();
    world.old("d-old001", &[]);
    world.old("d-oldtmp", &["owner.json.123.0a1b2c.tmp"]);
    world.old("d-oldsrv", &["s/"]);
    world.old("d-oldodd", &["owner.json.x"]);
    let held = world.old("d-oldlck", &["owner.json.9.ab.tmp"]);
    world.old("d-oldrec", &["owner.json/"]);
    // A link with the record of a process that is gone is never followed.
    let elsewhere = format!("{}/elsewhere", world.base);
    fs::create_dir_all(format!("{elsewhere}/s")).unwrap();
    fs::write(format!("{elsewhere}/owner.json"), DEAD).unwrap();
    symlink(&elsewhere, format!("{}/d-link01", world.root)).unwrap();
    // A link inside a folder that is removed is removed, not followed.
    symlink(&elsewhere, format!("{}/f-gone01/s/link", world.root)).unwrap();
    // SAFETY: geteuid takes nothing and cannot fail.
    #[allow(unsafe_code)]
    let root = unsafe { libc::geteuid() } == 0;
    if !root {
        chmod(&locked, 0o500);
        chmod(&held, 0o500);
        chmod(&format!("{stuck}/session"), 0o500);
    }
    let calls = Calls::default();
    let lines = reap_doctor_folders(&world.env, own_pid(), &kinds(&calls))
        .await
        .unwrap();
    // Each folder that was taken over, in the order of their names, the kinds in reverse list order.
    let taken: Vec<&str> = if root {
        vec!["d-junk01", "d-lock01", "d-reuse1", "d-stuck1", "f-gone01"]
    } else {
        vec!["d-junk01", "d-reuse1", "d-stuck1", "f-gone01"]
    };
    let said: Vec<String> = taken
        .iter()
        .flat_map(|name| [format!("second {name}"), format!("first {name}")])
        .collect();
    assert_eq!(lines, said);
    let first = calls.lock().unwrap()[0].clone();
    let folder = format!("{}/d-junk01", world.root);
    assert_eq!(first, ("second", format!("{folder}/s"), Some(folder)));
    let mut left = vec![
        "d-file01", "d-link01", "d-live01", "d-made01", "d-oldodd", "d-oldrec", "d-oldsrv",
    ];
    if !root {
        left.extend(["d-lock01", "d-oldlck", "d-stuck1"]);
    }
    left.sort_unstable();
    assert_eq!(world.folders(), left);
    assert!(fs::metadata(format!("{}/keep01", world.root)).is_ok());
    assert_eq!(fs::read_to_string(format!("{elsewhere}/owner.json")).unwrap(), DEAD);
    assert!(fs::metadata(format!("{elsewhere}/s")).is_ok());
    if !root {
        assert_eq!(fs::read_to_string(format!("{locked}/owner.json")).unwrap(), DEAD);
        let record = fs::read_to_string(format!("{stuck}/owner.json")).unwrap();
        assert!(record.contains(&format!("\"pid\":{}", own_pid())), "{record}");
        for path in [&locked, &held, &format!("{stuck}/session")] {
            chmod(path, 0o700);
        }
    }
}

#[tokio::test]
async fn two_clean_ups_at_once_and_no_root_folder() {
    let world = World::new("two");
    world.folder("d-gone02", Some(DEAD));
    let calls = Calls::default();
    let list = kinds(&calls);
    let (one, two) = tokio::join!(
        reap_doctor_folders(&world.env, own_pid(), &list),
        reap_doctor_folders(&world.env, own_pid(), &list)
    );
    assert_eq!(one.unwrap().len() + two.unwrap().len(), 2);
    assert_eq!(calls.lock().unwrap().len(), 2, "each kind once");
    assert!(world.folders().is_empty());
    let none = format!("{}/none", world.base);
    let env: Env = [("KSPROXY_STATE_DIR".to_owned(), none.clone())].into_iter().collect();
    assert_eq!(
        reap_doctor_folders(&env, own_pid(), &list).await.unwrap(),
        Vec::<String>::new()
    );
    assert!(fs::metadata(none).is_err(), "no folder is made");
}

#[tokio::test]
async fn the_folder_of_the_secret_store_is_left_alone() {
    let world = World::new("vault");
    let vault = format!("{}/vault", world.root);
    paths::ensure_dir(&vault).unwrap();
    fs::write(format!("{vault}/key.json"), r#"{"format":1}"#).unwrap();
    world.folder("d-gone03", Some(DEAD));
    reap_doctor_folders(&world.env, own_pid(), &Kinds(Vec::new()))
        .await
        .unwrap();
    assert!(world.folders().is_empty());
    assert_eq!(
        fs::read_to_string(format!("{vault}/key.json")).unwrap(),
        r#"{"format":1}"#
    );
}

// Two starts in one process (`start --all-projects`): `ps` runs between the read of a record and the new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn clean_ups_on_several_threads_take_each_folder_once() {
    let world = World::new("threads");
    for i in 0..60 {
        world.folder(&format!("d-gone{i:02}"), Some(DEAD));
    }
    let calls = Calls::default();
    let list = Arc::new(Kinds(vec![Arc::new(Reaping("first", calls.clone()))]));
    let runs: Vec<_> = (0..4)
        .map(|_| {
            let (env, list) = (world.env.clone(), list.clone());
            tokio::spawn(async move { reap_doctor_folders(&env, own_pid(), &list).await.unwrap() })
        })
        .collect();
    let mut lines = 0;
    for run in runs {
        lines += run.await.unwrap().len();
    }
    assert_eq!((lines, calls.lock().unwrap().len()), (60, 60));
    assert!(world.folders().is_empty());
}

// A record that Node reads and ksproxy cannot may name a live process: its folder stays. So does a young folder
// without a record, which a doctor may be making.
#[tokio::test]
async fn a_record_that_only_node_can_read_and_a_young_folder_are_left() {
    let world = World::new("unparsed");
    let deep = format!(r#"{{"pid":{},"x":{}{}}}"#, own_pid(), "[".repeat(200), "]".repeat(200));
    let huge = format!(r#"{{"pid":{},"x":1e400}}"#, own_pid());
    world.folder("d-deep01", Some(&deep));
    world.folder("d-huge01", Some(&huge));
    fs::create_dir(format!("{}/d-young1", world.root)).unwrap();
    let calls = Calls::default();
    reap_doctor_folders(&world.env, own_pid(), &kinds(&calls))
        .await
        .unwrap();
    assert_eq!(world.folders(), ["d-deep01", "d-huge01", "d-young1"]);
    assert_eq!(
        fs::read_to_string(format!("{}/d-huge01/owner.json", world.root)).unwrap(),
        huge
    );
}

// What cannot be removed keeps the record, and nothing after it is touched: in the order of the names, the record last.
#[test]
fn a_removal_that_fails_leaves_the_record_and_what_comes_after() {
    // Linux: no one removes a file of /proc.
    #[cfg(target_os = "linux")]
    assert!(remove("/proc/self/status").is_err());
    // SAFETY: geteuid takes nothing and cannot fail.
    #[allow(unsafe_code)]
    let root = unsafe { libc::geteuid() } == 0;
    if root {
        return;
    }
    let world = World::new("order");
    let folder = world.folder("d-order1", Some(DEAD));
    let after: Vec<String> = (0..40).map(|i| format!("z{i:02}")).collect();
    for name in after.iter().map(String::as_str).chain(["a-first"]) {
        fs::write(format!("{folder}/{name}"), "").unwrap();
    }
    fs::create_dir(format!("{folder}/session")).unwrap();
    fs::write(format!("{folder}/session/log"), "").unwrap();
    chmod(&format!("{folder}/session"), 0o500);
    remove_folder(&folder);
    assert!(fs::metadata(format!("{folder}/a-first")).is_err());
    assert_eq!(fs::read_to_string(format!("{folder}/owner.json")).unwrap(), DEAD);
    for name in &after {
        assert!(fs::metadata(format!("{folder}/{name}")).is_ok(), "{name}");
    }
    chmod(&format!("{folder}/session"), 0o700);
}
