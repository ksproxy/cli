// What test/web-state-parts.test.js, test/warn-message.test.js and the recorded answers hold src/web/read.js to, and the
// reads that test/web-state.test.js reaches through the state.
use super::*;
use crate::testing::TempDir;
use ksp_base::answers;
use ksp_base::audit::{append_audit, clip_entry};
use ksp_wire::token::new_token;
use serde_json::json;

fn line(value: Value) -> String {
    format!("{}\n", js::stringify(&value))
}

// A folder of logs: audit.log, and rotated files of the times given.
struct Logs(TempDir);

impl Logs {
    fn new() -> Logs {
        Logs(TempDir::new())
    }

    fn file(&self) -> String {
        self.0.join("audit.log")
    }

    fn write(&self, name: &str, text: &str) -> String {
        let file = self.0.join(name);
        std::fs::write(&file, text).unwrap();
        file
    }
}

fn call(n: u32) -> String {
    line(json!({"n": n, "ts": "2026-12-17T10:00:00.000Z"}))
}

fn read_all(file: &str, since: f64) -> (Vec<Value>, Vec<Place>, From) {
    let mut entries = Vec::new();
    let mut places = Vec::new();
    let from = first_read(file, since, |entry, place| {
        entries.push(entry.get("n").cloned().unwrap_or_else(|| entry["event"].clone()));
        places.push(place);
    })
    .unwrap();
    (entries, places, from)
}

// An item for each entry that has "n"; a call_start is one with "start".
fn item(entry: &Object, _: Place) -> Option<LineItem<u64>> {
    Some(LineItem {
        line: entry.get("n")?.as_u64()?,
        call_id: entry.get("callId").and_then(Value::as_str).map(str::to_owned),
        start: entry.get("start").is_some(),
    })
}

#[test]
fn answers_as_node() {
    answers::check("web.read", "placeText", |a| {
        let of = |key: &str| a[0][key].as_u64().ok_or("no number");
        let place = Place {
            dev: of("dev")?,
            ino: of("ino")?,
            offset: of("offset")?,
        };
        Ok(place_text(place).into())
    });
    answers::check("web.read", "sessionForwards", |a| {
        let file = a[0].as_str().ok_or("not text")?;
        Ok(session_forwards(file, None).map_or(Value::Null, |_| json!("there")))
    });
}

#[test]
fn the_first_read_takes_the_files_back_to_a_session_start_and_the_newer_ones() {
    let logs = Logs::new();
    assert_eq!(read_all(&logs.file(), 0.0).2, From::Offset(0));
    logs.write("audit-20261201-100000.log", &call(1));
    logs.write(
        "audit-20261202-100000.log",
        &(line(json!({"event": "session_start"})) + &call(2)),
    );
    logs.write("audit-20261203-100000.log", &call(3));
    let current = logs.write("audit.log", &(call(4) + "not json\n[1]\n\n" + &call(5) + "{\"n\":6"));
    // Older files are read while none is older than `since`, and until a session_start was found.
    let (entries, places, from) = read_all(&logs.file(), 0.0);
    assert_eq!(
        entries,
        [json!(1), json!("session_start"), json!(2), json!(3), json!(4), json!(5)]
    );
    let found = std::fs::metadata(&current).unwrap();
    let end = call(4).len() as u64 + "not json\n[1]\n\n".len() as u64 + call(5).len() as u64;
    assert_eq!(
        from,
        From::Place(Place {
            dev: found.dev(),
            ino: found.ino(),
            offset: end
        })
    );
    assert_eq!(
        places[4],
        Place {
            dev: found.dev(),
            ino: found.ino(),
            offset: 0
        }
    );
    let later = mtime_ms(&found) + 3_600_000.0;
    assert_eq!(
        read_all(&logs.file(), later).0,
        [json!("session_start"), json!(2), json!(3), json!(4), json!(5)]
    );
    // A file that is no regular file is not read, and never waited on.
    std::fs::remove_file(&current).unwrap();
    fifo(&current);
    let (entries, _, from) = read_all(&logs.file(), later);
    assert_eq!(entries, [json!("session_start"), json!(2), json!(3)]);
    assert_eq!(from, From::Offset(0));
    assert_eq!(log_files(&logs.file()).len(), 4);
}

fn fifo(file: &str) {
    let name = std::ffi::CString::new(file).unwrap();
    // SAFETY: the pointer is a C string that lives until the call returns.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
}

#[test]
fn a_session_start_that_stands_across_two_pieces_is_found() {
    let logs = Logs::new();
    let filler = "x".repeat(READ_BYTES - 20);
    logs.write("audit-20261201-100000.log", &call(1));
    logs.write(
        "audit-20261202-100000.log",
        &format!("{filler}\n{}", line(json!({"event": "session_start"}))),
    );
    logs.write("audit.log", &call(2));
    let later = 4_000_000_000_000.0;
    assert_eq!(read_all(&logs.file(), later).0, [json!("session_start"), json!(2)]);
}

#[test]
fn the_lines_before_a_place_those_of_its_file_and_then_older_ones() {
    let logs = Logs::new();
    logs.write("audit-20261201-100000.log", &(call(1) + &call(2)));
    std::fs::create_dir(logs.0.join("audit-20261202-100000.log")).unwrap();
    let start = line(json!({"n": 3, "callId": "c1", "start": true}));
    let other = line(json!({"n": 4, "callId": "c2", "start": true}));
    let end = line(json!({"n": 5, "callId": "c2"}));
    let later = line(json!({"tool": "x", "callId": "c1", "n": 7}));
    let text = start.clone() + &other + &end + &call(6) + &later;
    let current = logs.write("audit.log", &text);
    let found = std::fs::metadata(&current).unwrap();
    let at = |offset: usize| {
        place_text(Place {
            dev: found.dev(),
            ino: found.ino(),
            offset: offset as u64,
        })
    };
    let before_later = text.len() - later.len();
    let older = |at: &str, count: usize| older_lines(&logs.file(), at, count, item).unwrap();
    // The call_start of c1 ends after the place: its line is left out. That of c2 ended before it.
    assert_eq!(older(&at(before_later), 10), Some(vec![1, 2, 5, 6]));
    assert_eq!(older(&at(before_later), 3), Some(vec![2, 5, 6]));
    assert_eq!(older(&at(before_later), 2), Some(vec![5, 6]));
    assert_eq!(older(&at(0), 10), Some(vec![1, 2]));
    assert_eq!(older(&at(0), 0), Some(vec![]));
    // No place: not the form, no such file, an offset past the end or not at the start of a line.
    for none in [
        "",
        "1:2",
        "1:2:3:4",
        "a:b:c",
        &at(text.len() + 1),
        &at(3),
        "1:1:0",
        &format!("{}:{}:{}", found.dev(), found.ino(), "9".repeat(30)),
    ] {
        assert_eq!(older(none, 10), None, "{none}");
    }
    // The file is renamed: its place still names it.
    std::fs::rename(&current, logs.0.join("audit-20261203-100000.log")).unwrap();
    assert_eq!(older(&at(before_later), 2), Some(vec![5, 6]));
}

#[test]
fn the_entry_of_the_line_at_a_place() {
    let logs = Logs::new();
    let long = line(json!({"n": "y".repeat(MAX_RECORD_BYTES as usize)}));
    let parts = [call(1), "[1]\n".into(), "not json\n".into(), long, "{\"n\":9}".into()];
    let current = logs.write("audit.log", &parts.concat());
    let found = std::fs::metadata(&current).unwrap();
    let mut offset = 0;
    let mut got = Vec::new();
    for part in &parts {
        let at = place_text(Place {
            dev: found.dev(),
            ino: found.ino(),
            offset,
        });
        got.push(entry_at(&logs.file(), &at).unwrap().map(|entry| entry["n"].clone()));
        offset += part.len() as u64;
    }
    assert_eq!(got, [Some(json!(1)), None, None, None, None]);
    assert!(entry_at(&logs.file(), "1:1:0").unwrap().is_none());
}

// test/warn-message.test.js: what the page reads of a long WARN. That start writes it is "Root".
#[test]
fn a_long_warn_is_kept_whole_in_the_log_and_in_the_record_that_the_page_opens() {
    let logs = Logs::new();
    let message = format!(
        "allow[0]: this rule never allows anything{}because each server on the way would read it",
        " x".repeat(200)
    );
    let entry = clip_entry(json!({"event": "target_warn", "message": message}).as_object().unwrap());
    append_audit(&logs.file(), &entry).unwrap();
    let mut found = Vec::new();
    first_read(&logs.file(), 0.0, |entry, place| found.push((entry, place))).unwrap();
    assert_eq!(found[0].0["message"], json!(message));
    let opened = entry_at(&logs.file(), &place_text(found[0].1)).unwrap().unwrap();
    assert_eq!(opened["message"], json!(message));
    let long = json!({"message": "m".repeat(5000), "short": "s".repeat(500)});
    let clipped = clip_entry(long.as_object().unwrap());
    assert_eq!(js::len(clipped["message"].as_str().unwrap()), 2000);
    assert_eq!(js::len(clipped["short"].as_str().unwrap()), 120);
}

#[test]
fn session_forwards_none_no_file_the_same_stamp_a_broken_file_and_a_list() {
    let dir = TempDir::new();
    let file = dir.join("session.json");
    assert!(session_forwards(&file, None).is_none());
    std::fs::create_dir(&file).unwrap();
    assert!(session_forwards(&file, None).is_none());
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, "{ broken").unwrap();
    let broken = session_forwards(&file, None).unwrap();
    assert!(broken.states.is_empty());
    assert!(Arc::ptr_eq(&broken, &session_forwards(&file, Some(&broken)).unwrap()));
    let list = json!({"forwards": [{"name": "a", "state": "up"}, {"name": "b"}, "c", {"name": "d", "state": "<b>x"},
                                    {"name": "e", "state": "connecting"}, {"name": "a", "state": "skipped"}, {"name": 5}]});
    std::fs::write(&file, js::stringify(&list)).unwrap();
    let states = session_forwards(&file, Some(&broken)).unwrap().states.clone();
    let want = [("a", "skipped"), ("b", "down"), ("d", "down"), ("e", "connecting")];
    assert_eq!(states, want.map(|(name, state)| (name.to_string(), state)));
    std::fs::write(&file, "[]").unwrap();
    assert!(session_forwards(&file, None).unwrap().states.is_empty());
}

#[test]
fn token_dates_none_a_token_and_a_pipe_or_a_large_file_in_its_place() {
    let root = TempDir::new();
    let env: Env = [("KSPROXY_STATE_DIR".to_string(), root.path().to_string())].into();
    let now = ksp_base::time::now_ms();
    let dates = |state| TokenDates {
        state,
        created: None,
        expires: None,
    };
    assert_eq!(token_dates(&env, now), dates("none"));
    new_token(&env, now).unwrap();
    let record = js::parse(&std::fs::read_to_string(token_path(&env).unwrap()).unwrap()).unwrap();
    let text = |key: &str| record[key].as_str().map(str::to_owned);
    assert_eq!(
        token_dates(&env, now),
        TokenDates {
            state: "ok",
            created: text("created"),
            expires: text("expires")
        }
    );
    let file = token_path(&env).unwrap();
    std::fs::write(&file, "x".repeat(100_000)).unwrap();
    assert_eq!(token_dates(&env, now), dates("unreadable"));
    std::fs::remove_file(&file).unwrap();
    fifo(&file);
    assert_eq!(token_dates(&env, now), dates("unreadable"));
}

#[test]
fn which_call_start_a_call_takes_away() {
    let logs = Logs::new();
    let start = |n: u64, id: &str| line(json!({"n": n, "callId": id, "start": true}));
    let bare_start = line(json!({"n": 4, "start": true}));
    let text = start(1, "a")
        + &start(2, "b")
        + &start(3, "c")
        + &bare_start
        + &line(json!({"n": 5, "callId": "b"}))
        + &line(json!({"n": 6}))
        + &start(7, "d")
        + &start(8, "d");
    let before = text.len();
    // After the place: a call_start again is no end of a call, a call is.
    let after = line(json!({"n": 9, "callId": "a", "event": "call_start"}))
        + &line(json!({"tool": "x", "callId": "c", "n": 10}));
    let current = logs.write("audit.log", &(text + &after));
    let found = std::fs::metadata(&current).unwrap();
    let at = place_text(Place {
        dev: found.dev(),
        ino: found.ino(),
        offset: before as u64,
    });
    let lines = older_lines(&logs.file(), &at, 10, item).unwrap().unwrap();
    assert_eq!(lines, [1, 4, 5, 6, 7, 8]);
}

#[test]
fn a_place_at_the_end_of_a_file_is_one_and_digits_with_a_sign_are_none() {
    let logs = Logs::new();
    let text = call(1);
    let current = logs.write("audit.log", &text);
    let found = std::fs::metadata(&current).unwrap();
    let (dev, ino, end) = (found.dev(), found.ino(), text.len());
    let older = |at: String| older_lines(&logs.file(), &at, 10, item).unwrap();
    assert_eq!(older(format!("{dev}:{ino}:{end}")), Some(vec![1]));
    for none in [
        format!("{dev}:{ino}:+0"),
        // Another device has files of the same numbers.
        format!("{}:{ino}:{end}", dev + 1),
        format!("+{dev}:{ino}:0"),
        format!("{dev}:{ino}:"),
    ] {
        assert_eq!(older(none.clone()), None, "{none}");
    }
}

#[test]
fn a_file_changed_at_the_very_time_is_not_older_than_it() {
    let logs = Logs::new();
    let rotated = logs.write("audit-20261201-100000.log", &call(1));
    let newer = logs.write("audit-20261202-100000.log", &(line(json!({"event": "session_start"}))));
    logs.write("audit.log", &call(2));
    // The newer file holds no session_start that counts for the older one once it is read: take it away.
    std::fs::write(&newer, call(3)).unwrap();
    let marker = line(json!({"event": "session_start"}));
    std::fs::write(logs.file(), marker + &call(2)).unwrap();
    let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(2_000_000_000);
    for file in [&rotated, &newer] {
        std::fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }
    let at = 2_000_000_000_000.0;
    assert_eq!(
        read_all(&logs.file(), at).0,
        [json!(1), json!(3), json!("session_start"), json!(2)]
    );
    assert_eq!(read_all(&logs.file(), at + 1.0).0, [json!("session_start"), json!(2)]);
}
