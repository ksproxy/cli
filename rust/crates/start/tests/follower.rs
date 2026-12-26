//! The cases of test/start-units.test.js on the follower of the audit log that the tests of ksp-wire do not have: the
//! follower that `start` shows the calls of a session with.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ksp_wire::log_follow::{From, start_follower};

type Got = Arc<Mutex<Vec<u64>>>;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let folder = PathBuf::from(format!("/tmp/ksl-{}-follow-{name}", tmp_names::tag()));
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).expect("made");
        Folder(folder)
    }

    fn log(&self) -> String {
        self.0.join("audit.log").to_str().expect("UTF-8").to_owned()
    }

    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).expect("the folder");
        let mut names: Vec<String> = entries
            .map(|entry| entry.expect("an entry").file_name().into_string().expect("UTF-8"))
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn line(n: u64, pad: usize) -> String {
    format!("{{\"n\":{n},\"pad\":\"{}\"}}\n", "x".repeat(pad))
}

// One write for each entry, the file opened and closed each time, as the program writes its log.
fn append(file: &str, text: &str) {
    let mut open = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(file)
        .expect("opened");
    open.write_all(text.as_bytes()).expect("written");
}

fn wait_for(what: &str, holds: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(60);
    while !holds() {
        assert!(Instant::now() < until, "waited for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn number(entry: &serde_json::Value) -> u64 {
    entry["n"].as_u64().expect("a number")
}

#[test]
fn a_log_that_is_not_there_yet_is_read_from_its_start() {
    let folder = Folder::new("missing");
    let file = folder.log();
    let got = Got::default();
    let said = got.clone();
    let on = move |entry: serde_json::Value, _| said.lock().unwrap().push(number(&entry));
    let follower = start_follower(&file, on, From::Offset(999), Duration::from_millis(5), None).expect("a follower");
    std::thread::sleep(Duration::from_millis(50));
    assert!(got.lock().unwrap().is_empty());
    append(&file, &line(1, 0));
    wait_for("the entry", || *got.lock().unwrap() == [1]);
    follower.stop(true);
}

// The renamed file is the oldest of the kept ones by its name, so it goes at once: what was written to it between the
// read and the rename is still delivered, from the file that the follower holds open.
#[test]
fn the_tail_of_a_renamed_file_that_is_removed_at_once_is_delivered() {
    let folder = Folder::new("pruned");
    let file = folder.log();
    for day in 10..15 {
        fs::write(folder.0.join(format!("audit-209901{day}-000000.log")), "future").expect("written");
    }
    let got = Got::default();
    let (said, late) = (got.clone(), file.clone());
    let on = move |entry: serde_json::Value, _| {
        let n = number(&entry);
        said.lock().unwrap().push(n);
        if n == 1 {
            append(&late, &line(2, 0));
        }
    };
    append(&file, "");
    let follower = start_follower(&file, on, From::Offset(0), Duration::from_millis(5), Some(300)).expect("a follower");
    append(&file, &line(1, 400));
    wait_for("the tail", || got.lock().unwrap().len() == 2);
    wait_for("the rotation", || !fs::exists(&file).expect("asked"));
    append(&file, &line(3, 0));
    wait_for("the new file", || *got.lock().unwrap() == [1, 2, 3]);
    // Only now: the follower removes the old files after the rename, on its own thread. A later look alone reads the
    // new file, and none starts before the one that rotated has ended.
    let mut names = folder.names();
    names.retain(|name| name != "audit.log");
    assert_eq!(names.len(), 5, "{names:?}");
    assert!(names.iter().all(|name| name.starts_with("audit-2099")), "{names:?}");
    follower.stop(true);
}

#[test]
fn a_writer_that_appends_as_fast_as_it_can_loses_and_repeats_nothing_across_rotations() {
    const TOTAL: u64 = 3000;
    let folder = Folder::new("fast");
    let file = folder.log();
    append(&file, "");
    let got = Got::default();
    let said = got.clone();
    let on = move |entry: serde_json::Value, _| said.lock().unwrap().push(number(&entry));
    let follower =
        start_follower(&file, on, From::Offset(0), Duration::from_millis(2), Some(4000)).expect("a follower");
    for n in 1..=TOTAL {
        append(&file, &line(n, 60));
    }
    wait_for("every entry", || got.lock().unwrap().len() as u64 >= TOTAL);
    std::thread::sleep(Duration::from_millis(50));
    follower.stop(true);
    assert_eq!(*got.lock().unwrap(), (1..=TOTAL).collect::<Vec<u64>>());
    let rotated = folder.names().iter().filter(|name| *name != "audit.log").count();
    assert!((1..=5).contains(&rotated), "{rotated}");
}

// As the case of Node, not for root, which may open every file.
#[test]
fn a_log_that_cannot_be_opened_is_read_once_it_can() {
    // SAFETY: it only gives a number.
    if unsafe { libc::getuid() } == 0 {
        return;
    }
    let folder = Folder::new("closed");
    let file = folder.log();
    append(&file, &line(7, 0));
    let mode = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).expect("set");
    mode(0o000);
    let got = Got::default();
    let said = got.clone();
    let on = move |entry: serde_json::Value, _| said.lock().unwrap().push(number(&entry));
    let follower = start_follower(&file, on, From::Offset(0), Duration::from_millis(5), None).expect("a follower");
    std::thread::sleep(Duration::from_millis(100));
    assert!(got.lock().unwrap().is_empty());
    mode(0o600);
    wait_for("the entry", || *got.lock().unwrap() == [7]);
    follower.stop(true);
}
