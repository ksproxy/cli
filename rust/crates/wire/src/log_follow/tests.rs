use super::*;
use crate::testing::{Dir, names_in, wait_for};
use ksp_base::answers;
use serde_json::json;
use std::io::Write;

const TICK: Duration = Duration::from_millis(20);

fn line(n: u64, pad: usize) -> String {
    format!("{{\"n\":{n},\"pad\":\"{}\"}}\n", "x".repeat(pad))
}

fn append(file: &str, text: &str) {
    let mut out = fs::OpenOptions::new().append(true).create(true).open(file).unwrap();
    out.write_all(text.as_bytes()).unwrap();
}

fn place_of(file: &str) -> Place {
    let found = fs::metadata(file).unwrap();
    Place {
        dev: found.dev(),
        ino: found.ino(),
        offset: found.len(),
    }
}

type Got = Arc<Mutex<Vec<(u64, Place)>>>;

fn keep(got: &Got) -> impl FnMut(Value, Place) + Send + 'static {
    let got = got.clone();
    move |entry, place| {
        let n = entry["n"].as_u64().unwrap();
        got.lock().unwrap().push((n, place));
    }
}

fn follow(file: &str, from: From, interval: Duration, max_bytes: Option<u64>) -> (Got, Follower) {
    let got = Got::default();
    let follower = start_follower(file, keep(&got), from, interval, max_bytes).unwrap();
    (got, follower)
}

fn numbers(got: &Got) -> Vec<u64> {
    got.lock().unwrap().iter().map(|(n, _)| *n).collect()
}

#[test]
fn the_recorded_answers() {
    answers::check("log-follow", "renamedFile", |a| {
        let number = |i: usize| a[i].as_u64().ok_or("no number");
        let dir = a[0].as_str().ok_or("no folder")?;
        Ok(renamed_file(dir, number(1)?, number(2)?).map_or(Value::Null, Into::into))
    });
}

#[test]
fn each_entry_comes_with_its_place() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, &line(0, 0));
    let start = place_of(&file);
    let (got, follower) = follow(&file, From::Place(start), TICK, None);
    append(&file, &(line(1, 0) + &line(2, READ_BYTES)));
    wait_for("the entries", || got.lock().unwrap().len() == 2);
    let second = Place {
        offset: start.offset + line(1, 0).len() as u64,
        ..start
    };
    assert_eq!(*got.lock().unwrap(), [(1, start), (2, second)]);
    follower.stop(true);
}

#[test]
fn the_rest_of_a_renamed_file_is_read_before_the_new_one() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, &line(0, 0));
    let start = place_of(&file);
    let got = Got::default();
    let mut follow = Follow::new(&file, Box::new(keep(&got)), From::Place(start), Arc::default());
    append(&file, &line(1, 0));
    fs::rename(&file, dir.path("audit-20261216-000000.log")).unwrap();
    append(&file, &line(2, 0));
    follow.poll(None, Instant::now()).unwrap();
    let new = Place {
        offset: 0,
        ..place_of(&file)
    };
    assert_ne!(new.ino, start.ino);
    assert_eq!(*got.lock().unwrap(), [(1, start), (2, new)]);
}

// A folder in the place of the renamed file cannot be read by any user, root neither.
#[test]
fn a_renamed_file_that_cannot_be_read_is_left() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, &line(0, 0));
    let got = Got::default();
    let from = From::Offset(fs::metadata(&file).unwrap().len());
    let mut follow = Follow::new(&file, Box::new(keep(&got)), from, Arc::default());
    append(&file, &line(1, 0));
    let rotated = dir.path("audit-20261216-000000.log");
    fs::rename(&file, &rotated).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&rotated, fs::Permissions::from_mode(0o000)).unwrap();
    append(&file, &line(2, 0));
    follow.poll(None, Instant::now()).unwrap();
    // SAFETY: it only asks for the user.
    let root = unsafe { libc::geteuid() } == 0;
    assert_eq!(numbers(&got), if root { vec![1, 2] } else { vec![2] });

    // Gone: the new file is read all the same.
    fs::rename(&file, dir.path("elsewhere")).unwrap();
    append(&file, &line(3, 0));
    follow.poll(None, Instant::now()).unwrap();
    assert_eq!(numbers(&got).last(), Some(&3));
}

// As in Node, a read that fails is tried again at the next look: its place is not lost.
#[test]
fn a_renamed_file_whose_read_fails_keeps_its_place() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, &line(1, 0));
    // A folder opens, and every read of it fails, for root too.
    let folder = dir.path("audit-20261216-000000.log");
    fs::create_dir(&folder).unwrap();
    let place = Place {
        offset: 0,
        ..place_of(&folder)
    };
    let got = Got::default();
    let mut follow = Follow::new(&file, Box::new(keep(&got)), From::Place(place), Arc::default());
    for _ in 0..2 {
        follow.poll(None, Instant::now()).unwrap_err();
        assert_eq!(
            (follow.current.id, follow.current.offset),
            (Some((place.dev, place.ino)), 0)
        );
    }
    assert!(numbers(&got).is_empty());
    fs::remove_dir(&folder).unwrap();
    follow.poll(None, Instant::now()).unwrap();
    assert_eq!(numbers(&got), [1]);
}

#[test]
fn a_link_that_leads_nowhere_is_passed_over() {
    let dir = Dir::new("follow");
    std::os::unix::fs::symlink(dir.path("nothing"), dir.path("audit-20261216-000000.log")).unwrap();
    let file = dir.path("audit-20261215-000000.log");
    append(&file, "");
    let at = place_of(&file);
    assert_eq!(renamed_file(&dir.0, at.dev, at.ino), Some(file));
    assert_eq!(renamed_file(&dir.0, at.dev, at.ino + 1), None);
    assert_eq!(renamed_file(&dir.0, at.dev + 1, at.ino), None);
}

#[test]
fn a_line_that_is_too_long_is_dropped_whole() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    let long = |sign: &str, more: usize| sign.repeat(MAX_LINE_BYTES + more) + "\n";
    let text = [
        line(1, 0),
        long("y", 10),
        long("z", MAX_LINE_BYTES),
        line(2, 0),
        long("w", 0),
        "{\"n\":3".into(),
    ]
    .concat();
    append(&file, &text);
    let opened = File::open(&file).unwrap();
    let mut lines = Vec::new();
    let end = each_line(&opened, 0, text.len() as u64, |one, at| lines.push((one.len(), at))).unwrap();
    // One of exactly the limit is no longer than it.
    let second = text.find("{\"n\":2").unwrap();
    let expected = [
        (line(1, 0).len() - 1, 0),
        (line(2, 0).len() - 1, second as u64),
        (MAX_LINE_BYTES, (second + line(2, 0).len()) as u64),
    ];
    assert_eq!(lines, expected);
    assert_eq!(end, text.len() as u64 - 6);
    // A size past the end of the file, as when it was cut meanwhile: the read ends there.
    assert_eq!(each_line(&opened, 0, text.len() as u64 + 100, |_, _| {}).unwrap(), end);
    // From a byte on, and up to one.
    let (from, to) = (second as u64, (second + line(2, 0).len() + 5) as u64);
    let mut seen = Vec::new();
    assert_eq!(
        each_line(&opened, from, to, |one, at| seen.push((one.to_owned(), at))).unwrap(),
        to - 5
    );
    assert_eq!(seen, [(line(2, 0).trim_end_matches('\n').to_owned(), from)]);
    assert!(each_line(&File::open(&dir.0).unwrap(), 0, 10, |_, _| {}).is_err());
}

#[test]
fn a_renamed_file_without_a_new_one_is_read_to_its_end() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, &line(0, 0));
    let (got, follower) = follow(&file, From::Offset(0), TICK, None);
    wait_for("the first", || numbers(&got) == [0]);
    append(&file, &(line(1, 0) + &line(2, 0)));
    rotate_audit(&file, 1, time::now_ms(), |_| {}).unwrap();
    wait_for("the rest", || numbers(&got) == [0, 1, 2]);
    append(&file, &line(3, 0));
    wait_for("the new file", || numbers(&got) == [0, 1, 2, 3]);
    follower.stop(true);
}

#[test]
fn a_log_over_the_limit_is_renamed_after_it_was_read() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, &line(1, 400));
    let got = Got::default();
    let mut follow = Follow::new(&file, Box::new(keep(&got)), From::Offset(0), Arc::default());
    let start = Instant::now();
    follow.poll(Some(300), start).unwrap();
    let names = names_in(&dir.0);
    assert!(names.len() == 1 && names[0] != "audit.log", "{names:?}");
    // A writer that had it open before still writes into it: it is read for two more seconds.
    let rotated = dir.path(&names[0]);
    append(&rotated, &line(2, 0));
    append(&file, &line(3, 0));
    follow
        .poll(Some(300), start + RETIRE - Duration::from_millis(1))
        .unwrap();
    append(&rotated, &line(4, 0));
    follow.poll(Some(300), start + RETIRE).unwrap();
    append(&rotated, &line(5, 0));
    follow.poll(Some(300), start + RETIRE).unwrap();
    follow.drain_retired(true, start + RETIRE);
    assert_eq!(numbers(&got), [1, 2, 3, 4]);
    // At the limit it stays.
    let size = fs::metadata(&file).unwrap().len();
    follow.poll(Some(size), start).unwrap();
    assert!(fs::exists(&file).unwrap());
}

#[test]
fn a_stop_without_a_read_reads_nothing_more() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, "");
    let (got, follower) = follow(&file, From::Offset(0), TICK, Some(300));
    append(&file, &line(1, 400));
    wait_for("the rotation", || numbers(&got) == [1] && !fs::exists(&file).unwrap());
    append(&dir.path(&names_in(&dir.0)[0]), &line(2, 0));
    // What the tick between may have read is no matter: from the stop on there is nothing.
    follower.stop(false);
    let before = numbers(&got);
    append(&file, &line(3, 0));
    std::thread::sleep(TICK * 4);
    assert_eq!(numbers(&got), before);
}

#[test]
fn a_stop_reads_a_last_time_and_renames_nothing() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, "");
    let (got, follower) = follow(&file, From::Offset(0), Duration::from_secs(3600), Some(10));
    append(&file, &(line(1, 0) + "{\"n\":2"));
    follower.stop(true);
    assert_eq!(numbers(&got), [1]);
    assert_eq!(names_in(&dir.0), ["audit.log"]);
}

#[test]
fn a_follower_that_is_dropped_ends() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, "");
    let (got, follower) = follow(&file, From::Offset(0), TICK, Some(300));
    append(&file, &line(1, 400));
    wait_for("the entry", || numbers(&got) == [1]);
    drop(follower);
    // The thread is gone, and with it what it held.
    wait_for("the end of the thread", || Arc::strong_count(&got) == 1);
    append(&file, &line(2, 0));
    assert_eq!(numbers(&got), [1]);
}

#[test]
fn an_entry_that_fails_does_not_stop_the_others() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, &(line(1, 0) + "7\nnull\nnot json\n \n" + &line(2, 0)));
    let got = Got::default();
    // `keep` panics for an entry without n.
    let mut follow = Follow::new(&file, Box::new(keep(&got)), From::Offset(0), Arc::default());
    follow.poll(None, Instant::now()).unwrap();
    append(&file, &line(3, 0));
    follow.poll(None, Instant::now()).unwrap();
    assert_eq!(numbers(&got), [1, 2, 3]);
}

#[test]
fn a_stop_while_the_entries_come_cuts_them() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, &(line(1, 0) + &line(2, 0)));
    let (cut, got) = (Arc::new(AtomicBool::new(false)), Got::default());
    let (flag, mut kept) = (cut.clone(), keep(&got));
    let entry = move |entry: Value, place: Place| {
        kept(entry, place);
        flag.store(true, Ordering::Relaxed);
    };
    Follow::new(&file, Box::new(entry), From::Offset(0), cut)
        .poll(None, Instant::now())
        .unwrap();
    assert_eq!(numbers(&got), [1]);
}

#[test]
fn a_drop_while_the_entries_come_cuts_them() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, &(line(1, 0) + &line(2, 0)));
    let (began, first) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let got = Got::default();
    let mut kept = keep(&got);
    let entry = move |entry: Value, place: Place| {
        kept(entry, place);
        began.send(()).ok();
        wait.recv().ok();
    };
    let follower = start_follower(&file, entry, From::Offset(0), TICK, None).unwrap();
    first.recv().unwrap();
    // It does not wait for the entry that is under way.
    drop(follower);
    drop(go);
    wait_for("the end of the thread", || Arc::strong_count(&got) == 1);
    assert_eq!(numbers(&got), [1]);
}

// The timer may wait for the lock when a stop comes: it does not look at the log, or rename it, after the stop.
#[test]
fn a_look_that_waited_through_a_stop_is_not_made() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    append(&file, "");
    let (got, follower) = follow(&file, From::Offset(0), TICK, Some(10));
    let held = locked(&follower.follow);
    std::thread::sleep(TICK * 10);
    append(&file, &line(1, 0));
    locked(&follower.timer).take();
    drop(held);
    wait_for("the end of the thread", || Arc::strong_count(&follower.follow) == 1);
    assert!(numbers(&got).is_empty());
    assert_eq!(names_in(&dir.0), ["audit.log"]);
}

#[test]
fn a_stop_closes_the_renamed_files() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    for read in [true, false] {
        append(&file, &line(1, 400));
        let (got, follower) = follow(&file, From::Offset(0), TICK, Some(300));
        wait_for("the rotation", || {
            numbers(&got) == [1] && !locked(&follower.follow).retired.is_empty()
        });
        follower.stop(read);
        assert!(locked(&follower.follow).retired.is_empty());
    }
}

// An open of a pipe would wait for a writer for ever.
#[test]
fn a_pipe_in_the_place_of_the_log_is_not_opened() {
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    let path = std::ffi::CString::new(file.clone()).unwrap();
    // SAFETY: the path is a C string that lives until the call returns.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    let got = Got::default();
    let (send, ended) = mpsc::channel();
    let (path, entry) = (file.clone(), keep(&got));
    std::thread::spawn(move || {
        let mut follow = Follow::new(&path, Box::new(entry), From::Offset(0), Arc::default());
        follow.poll(Some(0), Instant::now()).unwrap();
        fs::remove_file(&path).unwrap();
        append(&path, &line(1, 0));
        follow.poll(None, Instant::now()).unwrap();
        send.send(()).unwrap();
    });
    ended
        .recv_timeout(Duration::from_secs(30))
        .expect("the follower waits at the pipe");
    assert_eq!(numbers(&got), [1]);
}

// What another process does to a log between two looks, as `tests/random/log-follow.mjs` writes it down.
#[test]
fn random_logs_are_followed_as_node_follows_them() {
    let cases = crate::common::random_lines("log-follow");
    let entries: usize = std::thread::scope(|scope| {
        let parts = cases.chunks(cases.len().div_ceil(4));
        let runs: Vec<_> = parts
            .map(|part| scope.spawn(|| part.iter().map(play).sum::<usize>()))
            .collect();
        runs.into_iter().map(|run| run.join().unwrap()).sum()
    });
    assert!(entries > 4000, "{entries}");
}

// Plays one case; gives the number of its entries.
fn play(case: &Value) -> usize {
    let mut entries = 0;
    let dir = Dir::new("follow");
    let file = dir.path("audit.log");
    fs::create_dir(dir.path("kept")).unwrap();
    let mut files: Vec<(u64, u64)> = Vec::new();
    let got: Arc<Mutex<Vec<(Value, Place)>>> = Arc::default();
    let mut follow: Option<Follow> = None;
    let start = Instant::now();
    let mut now = start;
    let mut kept = 0;
    let mut seen = 0;
    for (i, step) in case["steps"].as_array().unwrap().iter().enumerate() {
        let word = |at: usize| step[at].as_str().unwrap();
        let inside = |at: usize| dir.path(word(at));
        let limit = step.get(1).and_then(Value::as_u64);
        // An inode is used again once its file is gone: every file keeps a link, so that none is.
        let mut aside = |path: &str| {
            kept += 1;
            fs::hard_link(path, dir.path(&format!("kept/{kept}"))).ok();
        };
        match word(0) {
            "append" => {
                let bytes: Vec<u8> = step[2]
                    .as_array()
                    .unwrap()
                    .iter()
                    .flat_map(|piece| {
                        js::base64_decode(piece[0].as_str().unwrap()).repeat(piece[1].as_u64().unwrap() as usize)
                    })
                    .collect();
                let new = !fs::exists(inside(1)).unwrap();
                let mut out = fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(inside(1))
                    .unwrap();
                out.write_all(&bytes).unwrap();
                if new {
                    aside(&inside(1));
                }
            }
            "rename" => fs::rename(inside(1), inside(2)).unwrap(),
            "remove" => fs::remove_file(inside(1)).unwrap(),
            "truncate" => {
                let size = step[2].as_u64().unwrap();
                fs::OpenOptions::new()
                    .write(true)
                    .open(inside(1))
                    .unwrap()
                    .set_len(size)
                    .unwrap();
            }
            "folder" => fs::create_dir(inside(1)).unwrap(),
            "nofolder" => fs::remove_dir(inside(1)).unwrap(),
            "wait" => now += Duration::from_millis(step[1].as_u64().unwrap()),
            "late" => {
                // The file that the follower renamed: its name holds the time of the run.
                let known = ["audit-20261201-000000.log", "audit-20261202-000000.log"];
                let own = rotated_logs(&dir.0)
                    .into_iter()
                    .find(|name| !known.contains(&name.as_str()));
                append(&dir.path(&own.unwrap()), word(1));
            }
            "start" => {
                let from = match step[1].as_u64() {
                    Some(offset) => From::Offset(offset),
                    None => From::Place(place_of(&inside(2))),
                };
                let got = got.clone();
                let entry = move |entry, place| got.lock().unwrap().push((entry, place));
                follow = Some(Follow::new(&file, Box::new(entry), from, Arc::default()));
            }
            "tick" => {
                follow.as_mut().unwrap().poll(limit, now).ok();
            }
            _ => {
                let follow = follow.as_mut().unwrap();
                follow.poll(None, now).ok();
                follow.drain_retired(true, now);
            }
        }
        let all = got.lock().unwrap();
        let new: Vec<Value> = all[seen..]
            .iter()
            .map(|(entry, place)| {
                let id = (place.dev, place.ino);
                let at = files.iter().position(|known| *known == id).unwrap_or_else(|| {
                    files.push(id);
                    files.len() - 1
                });
                json!([entry, at, place.offset])
            })
            .collect();
        seen = all.len();
        entries += new.len();
        let there = fs::exists(&file).unwrap();
        let answer = json!([new, there, rotated_logs(&dir.0).len()]);
        assert_eq!(
            js::stringify(&answer),
            js::stringify(&case["got"][i]),
            "step {i} of {}",
            js::stringify(case)
        );
    }
    entries
}
