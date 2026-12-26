//! src/session.js: the session of a running ksproxy, and what tells whether a process is still the one it was.

use crate::Env;
use crate::exec;
use crate::js::{self, path};
use crate::paths::{self, ensure_dir, write_file_atomic};
use crate::time::days_since_1970;
use serde_json::Value;
use std::io;
use std::time::{Duration, Instant};

/// The file of the session.
pub const SESSION_FILE: &str = "session.json";

const PS_LIMIT: Duration = Duration::from_secs(2);
// Two start times of one process differ by less than this.
const START_MS: f64 = 5000.0;

/// Writes the session file, mode 0600.
pub fn write_session(dir: &str, session: &Value) -> Result<(), String> {
    ensure_dir(dir)?;
    let text = format!("{}\n", js::stringify_pretty(session));
    write_file_atomic(&path::join(&[dir, SESSION_FILE]), text.as_bytes(), || true)?;
    Ok(())
}

/// The session of the file, or None when there is none that can be read.
pub fn read_session(dir: &str) -> Option<Value> {
    let text = std::fs::read(path::join(&[dir, SESSION_FILE])).ok()?;
    let parsed: Value = js::parse_lossy(&String::from_utf8_lossy(&text)).ok()?;
    (parsed.is_object() || parsed.is_array()).then_some(parsed)
}

/// The environment of a `ps`. TZ: the reader of the times takes them as UTC.
pub fn ps_env(env: &Env) -> Env {
    let path = env.get("PATH").map_or("/bin:/usr/bin", String::as_str);
    [("PATH", path), ("LC_ALL", "C"), ("TZ", "UTC0")]
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect()
}

/// The `lstart` of a `ps` run with `ps_env`, in milliseconds since 1970.
pub fn parse_lstart(text: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    // "Fri Nov 20 10:15:30 2026"
    let words: Vec<&str> = text.split_ascii_whitespace().collect();
    let &[_, month, day, time, year] = words.as_slice() else {
        return None;
    };
    let month = i64::try_from(MONTHS.iter().position(|&m| m == month)?).ok()? + 1;
    let number = |text: &str, most: i64| text.parse::<i64>().ok().filter(|n| (0..=most).contains(n));
    let (day, year) = (number(day, 31)?, number(year, 9999)?);
    let mut clock = time.split(':');
    let (hour, minute, second) = (
        number(clock.next()?, 24)?,
        number(clock.next()?, 59)?,
        number(clock.next()?, 59)?,
    );
    Some(((days_since_1970(year, month, day) * 24 + hour) * 60 + minute) * 60_000 + second * 1000)
}

/// The start time of a process in milliseconds, or None when it cannot be found.
pub fn process_start_time(pid: i32) -> Option<i64> {
    let (code, out) = ps(&["-o", "lstart=", "-p", &pid.to_string()])?;
    (code == Some(0)).then(|| parse_lstart(&String::from_utf8_lossy(&out)))?
}

/// The command line of a process as `ps` shows it, whole and trimmed.
pub fn command_line(pid: i32) -> Option<String> {
    // -ww: BSD ps on macOS else cuts each line at about 79 columns.
    let (code, out) = ps(&["-ww", "-o", "command=", "-p", &pid.to_string()])?;
    (code == Some(0)).then(|| js::trim(&String::from_utf8_lossy(&out)).to_owned())
}

/// Whether a command line holds the socket path whole: after the start of the line, white space or "=", and before the
/// end of the line or white space.
pub fn holds_socket(command: Option<&str>, socket: &str) -> bool {
    let Some(command) = command else {
        return false;
    };
    let edge = |c: Option<char>, also: char| c.is_none_or(|c| js::is_space(c) || c == also);
    // Every place, also one that overlaps the place before.
    command.char_indices().map(|(at, _)| at).any(|at| {
        let (before, rest) = command.split_at(at);
        rest.strip_prefix(socket)
            .is_some_and(|after| edge(before.chars().next_back(), '=') && edge(after.chars().next(), ' '))
    })
}

/// Whether a command line is the proxy a record names: it holds " proxy ", or it is only the recorded program name.
pub fn is_proxy_command(command: &str, program: Option<&str>) -> bool {
    command.contains(" proxy ") || program.is_some_and(|program| !program.is_empty() && command == program)
}

/// The fork time of a process in ticks since the boot (field 22 of /proc/PID/stat), from the text of that file.
pub fn born_of_stat(stat: &[u8]) -> Option<String> {
    // Linux cuts the name of a program at a number of bytes, inside a letter too.
    let stat = String::from_utf8_lossy(stat);
    let (_, after) = stat.rsplit_once(')')?;
    js::trim(after).split(' ').nth(19).map(Into::into)
}

/// `born_of_stat` of the process; None on other systems than Linux and when it cannot be read.
pub fn born_of(pid: i32) -> Option<String> {
    if paths::PLATFORM != "linux" {
        return None;
    }
    born_of_stat(&std::fs::read(format!("/proc/{pid}/stat")).ok()?)
}

/// Where the pid of a process means something: on Linux the id of this boot and the pid namespace; the platform when
/// either cannot be read, and on other systems.
pub fn machine_mark() -> String {
    let boot_id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id");
    let namespace = std::fs::read_link("/proc/self/ns/pid").map(|link| link.to_string_lossy().into_owned());
    mark_of(paths::PLATFORM, boot_id, namespace)
}

fn mark_of(platform: &str, boot_id: io::Result<String>, namespace: io::Result<String>) -> String {
    match (boot_id, namespace) {
        (Ok(boot_id), Ok(namespace)) if platform == "linux" => format!("{} {namespace}", js::trim(&boot_id)),
        _ => platform.into(),
    }
}

// `kill` of the system, where 0 and a negative number mean groups.
fn kill(pid: i32, signal: i32) -> io::Result<()> {
    // SAFETY: kill reads no memory of this process; a pid or signal that is none gives an error.
    match unsafe { libc::kill(pid, signal) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// `process.kill(pid, signal)` for one process; the number 0 only asks. A pid below 1 is refused.
pub fn signal(pid: i32, signal: i32) -> io::Result<()> {
    if pid < 1 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    kill(pid, signal)
}

/// The signal to every process of the group that `leader` leads. A number below 2 is refused.
pub fn signal_group(leader: i32, signal: i32) -> io::Result<()> {
    if leader < 2 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    kill(-leader, signal)
}

/// SIGKILL to the group that `leader` leads, for good; gives what the first one answered. On macOS a child that is
/// being forked while the signal goes through the group is missed, so the signal is sent until nothing of the group
/// lives, at most 100 ms. It blocks for that time, on macOS some 10 ms as a rule and none for a group that is gone, and needs no
/// runtime. Hold no lock while it waits.
pub fn end_group(leader: i32) -> io::Result<()> {
    let first = signal_group(leader, libc::SIGKILL);
    if first.is_ok() {
        kill_again(&[leader]);
    }
    first
}

/// The repeats of `end_group`, for a caller that sends the first SIGKILL itself, as under a lock of its own: give it the
/// leaders whose first `signal_group` succeeded, after the lock is let go. Many groups that end together take one call,
/// and wait once.
// macOS answers 0 while anything of a group lives, EPERM when only a dead leader is left and ESRCH when it is empty; the
// number of a group is given to no other program while it has a member. Linux misses none, and answers 0 for a dead
// leader: nothing to repeat there.
pub fn kill_again(leaders: &[i32]) {
    if !cfg!(target_os = "macos") {
        return;
    }
    repeat_kill(leaders, |leader| signal_group(leader, libc::SIGKILL));
}

// How long EPERM is asked again. A program that is being forked at that moment may not be counted to its group yet, so
// "only a dead leader is left" can be said a moment too early.
const ONLY_DEAD: Duration = Duration::from_millis(10);

fn repeat_kill(leaders: &[i32], mut kill_group: impl FnMut(i32) -> io::Result<()>) {
    // Each with the time of its first EPERM since the last signal that was taken.
    let mut left: Vec<(i32, Option<Instant>)> = leaders.iter().map(|&leader| (leader, None)).collect();
    let until = Instant::now() + Duration::from_millis(100);
    while !left.is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(1));
        left.retain_mut(|(leader, dead_since)| match kill_group(*leader) {
            Ok(()) => {
                *dead_since = None;
                true
            }
            Err(error) => {
                error.raw_os_error() == Some(libc::EPERM)
                    && dead_since.get_or_insert_with(Instant::now).elapsed() < ONLY_DEAD
            }
        });
    }
}

/// Whether the process is gone: signal 0 fails with ESRCH.
pub fn pid_gone(pid: i32) -> bool {
    kill(pid, 0).is_err_and(|err| err.raw_os_error() == Some(libc::ESRCH))
}

/// The pid of a value of a record: a positive whole number.
pub fn pid_of(value: &Value) -> Option<i32> {
    let number = value.as_f64()?;
    (number.fract() == 0.0 && number >= 1.0 && number <= f64::from(i32::MAX)).then_some(number as i32)
}

/// Whether a process has this pid, also one of another user. It does not tell a reused pid; `is_live` does.
pub fn pid_alive(pid: i32) -> bool {
    pid > 0 && kill(pid, 0).map_or_else(|err| err.raw_os_error() == Some(libc::EPERM), |()| true)
}

/// Whether the process of a session or record runs: its `pid`, and when it has `processStartedAt`, that start time.
pub fn is_live(session: &Value) -> bool {
    let Some(pid) = session.get("pid").and_then(pid_of).filter(|&pid| pid_alive(pid)) else {
        return false;
    };
    let Some(at) = session.get("processStartedAt").and_then(Value::as_f64) else {
        return true;
    };
    process_start_time(pid).is_none_or(|started| (started as f64 - at).abs() <= START_MS)
}

/// The session of the folder when `live` says it runs: `is_live`, or a check of signal 0 alone, which runs no `ps`.
pub fn live_session(dir: &str, live: impl Fn(&Value) -> bool) -> Option<Value> {
    read_session(dir).filter(|session| live(session))
}

/// Removes the session file.
pub fn clear_session(dir: &str) -> io::Result<()> {
    match std::fs::remove_file(path::join(&[dir, SESSION_FILE])) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

// A `ps` with the PATH of this process.
pub(crate) fn ps(args: &[&str]) -> Option<(Option<i32>, Vec<u8>)> {
    let path = std::env::var("PATH").ok();
    let env: Env = path.into_iter().map(|path| ("PATH".into(), path)).collect();
    exec::run_sync("ps", args, &ps_env(&env), PS_LIMIT)
}

// The tests start their own helper programs, with the environment that they need.
#[cfg(test)]
#[allow(clippy::disallowed_methods)]
mod tests {
    mod tmp_names {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
    }

    use super::*;
    use crate::answers;
    use serde_json::json;
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    #[test]
    fn helper_reads_a_start_time() {
        let Ok(pid) = std::env::var("KSP_TZ_PID") else {
            return;
        };
        println!("started {:?}", process_start_time(pid.parse().unwrap()));
    }

    // test/session-extra.test.js: the start time of a process does not turn with the time zone of who asks.
    #[test]
    #[allow(clippy::disallowed_methods)]
    fn a_start_time_is_the_same_whatever_the_time_zone_is() {
        let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap();
        let own = process_start_time(std::process::id().cast_signed()).expect("a start time");
        // This test binary started not long before the test.
        assert!((now - 600_000..=now + 5000).contains(&own), "{own} at {now}");
        for zone in ["UTC0", "Etc/GMT-14", "America/New_York"] {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["session::tests::helper_reads_a_start_time", "--exact", "--nocapture"])
                .env("KSP_TZ_PID", std::process::id().to_string())
                .env("TZ", zone)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(text.contains(&format!("started Some({own})")), "{zone}: {text}");
        }
    }

    // The answers were recorded with the pid of a process that had ended. This one is above every limit of Linux.
    const DEAD: i32 = 4_248_625;

    fn dead(value: &Value) -> Value {
        let mut value = value.clone();
        if value.get("pid") == Some(&json!(10001)) {
            value["pid"] = json!(DEAD);
        }
        value
    }

    #[test]
    fn answers_as_node() {
        // The recorded folder is gone, as it was at the replay.
        answers::check("session", "liveSession", |a| {
            Ok(live_session(a[0].as_str().ok_or("no folder")?, is_live).unwrap_or(Value::Null))
        });
        answers::check("session", "isLive", |a| Ok(is_live(&dead(&a[0])).into()));
        // Both recorded pids are above every limit of Linux.
        answers::check("session", "bornOf", |a| {
            let pid = a[0].as_i64().and_then(|pid| i32::try_from(pid).ok()).ok_or("no pid")?;
            Ok(born_of(pid).map_or(Value::Null, Into::into))
        });
        answers::check("session", "pidAlive", |_| Ok(pid_alive(DEAD).into()));
        answers::check("session", "processStartTime", |_| {
            Ok(process_start_time(DEAD).map_or(Value::Null, Into::into))
        });
        answers::check("session", "commandLine", |_| {
            Ok(command_line(DEAD).map_or(Value::Null, Into::into))
        });
        answers::check("session", "parseLstart", |a| {
            Ok(parse_lstart(a[0].as_str().ok_or("no text")?).map_or(Value::Null, Into::into))
        });
        answers::check("session", "psEnv", |a| {
            let given: Env = a[0]
                .as_object()
                .ok_or("no env")?
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect();
            let env = ps_env(&given);
            assert_eq!(env.len(), 3);
            Ok(json!({"PATH": env["PATH"], "LC_ALL": env["LC_ALL"], "TZ": env["TZ"]}))
        });
    }

    fn folder(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("ksp-session-{}-{name}", tmp_names::tag()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir.to_str().unwrap().to_owned()
    }

    fn me() -> i32 {
        std::process::id() as i32
    }

    // test/session.test.js and test/session-extra.test.js: the file
    #[test]
    fn a_session_is_written_and_read() {
        let dir = folder("file") + "/session";
        assert_eq!(read_session(&dir), None);
        let session = json!({"version": 1, "pid": me(), "startedAt": "x", "targets": [{"kind": "ssh", "name": "a"}]});
        write_session(&dir, &session).unwrap();
        assert_eq!(read_session(&dir).unwrap(), session);
        let file = format!("{dir}/session.json");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .starts_with("{\n  \"version\": 1,\n  \"pid\": ")
        );
        for text in ["{not json", "5", "null", "\"text\"", "true"] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(read_session(&dir), None, "{text}");
        }
        std::fs::write(&file, "{\"pid\": 7}").unwrap();
        assert_eq!(read_session(&dir).unwrap(), json!({"pid": 7}));
        write_session(&dir, &json!({"pid": me()})).unwrap();
        assert_eq!(live_session(&dir, is_live).unwrap()["pid"], me());
        write_session(&dir, &json!({"pid": DEAD})).unwrap();
        assert_eq!(live_session(&dir, is_live), None);
        clear_session(&dir).unwrap();
        assert!(!std::path::Path::new(&file).exists());
        clear_session(&dir).unwrap();
    }

    // test/session.test.js: isLive
    #[test]
    fn a_session_lives_while_its_process_is_the_same() {
        assert!(is_live(&json!({"pid": me()})));
        assert!(is_live(&json!({"pid": 1})), "a process of another user");
        for none in [
            json!(null),
            json!({}),
            json!({"pid": -1}),
            json!({"pid": 1.5}),
            json!({"pid": DEAD}),
            json!({"pid": 1e40}),
        ] {
            assert!(!is_live(&none), "{none}");
        }
        let started = process_start_time(me()).unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
        assert!((now - started).abs() < 600_000, "{started} against {now}");
        for (shift, live) in [(0, true), (4000, true), (-4000, true), (6000, false), (-6000, false)] {
            assert_eq!(
                is_live(&json!({"pid": me(), "processStartedAt": started + shift})),
                live,
                "{shift}"
            );
        }
        assert!(!is_live(&json!({"pid": me(), "processStartedAt": 0})));
        assert!(
            is_live(&json!({"pid": me(), "processStartedAt": "0"})),
            "no number is no start time"
        );
        assert!(process_start_time(1).is_some());
        assert_eq!(process_start_time(DEAD), None);
    }

    // test/session-extra.test.js: commandLine
    #[test]
    fn a_command_line_is_given_whole() {
        let word = format!("ControlPath=/tmp/{}/ssh-web1", "x".repeat(300));
        // The shell waits for a line that never comes, so it has no child that could stay behind.
        let mut shell = std::process::Command::new("/bin/sh");
        let mut child = shell
            .args(["-c", "read line", &word])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        let mut command = String::new();
        for _ in 0..1000 {
            command = command_line(pid).unwrap_or_default();
            if command.ends_with(&word) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(command.ends_with(&format!(" {word}")), "{command}");
        assert_eq!(command_line(DEAD), None);
    }

    #[test]
    fn a_socket_path_counts_only_whole() {
        let socket = "/s/ssh-web1";
        for (command, holds) in [
            ("ssh -S /s/ssh-web1 host", true),
            ("ssh -oControlPath=/s/ssh-web1", true),
            ("/s/ssh-web1", true),
            ("ssh /s/ssh-web10 host", false),
            ("ssh /x/s/ssh-web1", false),
            ("ssh /s/ssh-web1.tmp /s/ssh-web1", true),
            ("", false),
        ] {
            assert_eq!(holds_socket(Some(command), socket), holds, "{command}");
        }
        assert!(!holds_socket(None, socket));
        assert!(is_proxy_command("kubectl proxy --port=0", None));
        assert!(is_proxy_command("my-kubectl", Some("my-kubectl")));
        assert!(!is_proxy_command("my-kubectl get", Some("my-kubectl")));
        assert!(!is_proxy_command("", Some("")));
    }

    #[test]
    fn born_and_the_mark_of_the_machine() {
        let stat = "12 (a ) b) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 4242 20\n";
        assert_eq!(born_of_stat(stat.as_bytes()).as_deref(), Some("4242"));
        assert_eq!(born_of_stat(b"12 (a) S"), None);
        if cfg!(target_os = "linux") {
            assert!(born_of(me()).is_some_and(|born| born.parse::<u64>().is_ok()));
            assert!(machine_mark().contains(" pid:["));
        }
        assert_eq!(born_of(DEAD), None);
        let failed = || Err(io::Error::other("no"));
        assert_eq!(mark_of("linux", Ok("id\n".into()), Ok("pid:[1]".into())), "id pid:[1]");
        assert_eq!(mark_of("linux", failed(), Ok("pid:[1]".into())), "linux");
        assert_eq!(mark_of("darwin", Ok("id".into()), Ok("pid:[1]".into())), "darwin");
    }

    // test/session-extra.test.js: pidGone
    #[test]
    fn a_pid_is_gone_only_when_no_process_has_it() {
        assert!(!pid_gone(me()));
        assert!(!pid_gone(1));
        assert!(pid_gone(DEAD));
        assert!(!pid_alive(0));
        assert!(!pid_alive(-1));
        assert!(pid_alive(1));
    }

    #[test]
    fn a_session_with_half_a_pair_is_still_a_session() {
        let dir = folder("half");
        std::fs::write(format!("{dir}/session.json"), r#"{"pid":7,"name":"a\ud800"}"#).unwrap();
        assert_eq!(read_session(&dir).unwrap()["name"], "a\u{fffd}");
    }

    // Linux cuts the name of a program inside a letter.
    #[test]
    fn born_is_read_from_bytes_that_are_no_utf8() {
        let mut stat = b"12 (caf\xc3) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 4242 20\n".to_vec();
        assert_eq!(born_of_stat(&stat).as_deref(), Some("4242"));
        stat.truncate(12);
        assert_eq!(born_of_stat(&stat), None);
    }

    #[test]
    fn a_signal_goes_to_one_program_or_to_one_group_and_never_by_a_number_that_means_more() {
        assert!(signal(me(), 0).is_ok());
        for pid in [0, -1, -me()] {
            assert_eq!(signal(pid, 0).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{pid}");
        }
        for pid in [1, 0, -5] {
            assert_eq!(
                signal_group(pid, 0).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{pid}"
            );
        }
        assert!(signal_group(DEAD, 0).is_err());
    }
    // What a Mac answers, played here: EPERM, then a program of the group after all, then ESRCH for the empty group.
    #[test]
    fn a_group_that_says_only_a_dead_leader_is_left_is_asked_again() {
        let mut answers = vec![libc::ESRCH, 0, libc::EPERM].into_iter();
        let mut asked = Vec::new();
        repeat_kill(&[77], |leader| {
            asked.push(leader);
            match answers.next_back() {
                Some(0) => Ok(()),
                Some(code) => Err(io::Error::from_raw_os_error(code)),
                None => panic!("asked after ESRCH"),
            }
        });
        assert_eq!(asked, [77; 3]);
    }

    // The 10 ms count from the first EPERM, also when the group said long before that something of it lives.
    #[test]
    fn eperm_is_asked_again_also_late_in_the_repeats() {
        let mut asked = 0;
        repeat_kill(&[77], |_| {
            asked += 1;
            match asked {
                1 => {
                    std::thread::sleep(ONLY_DEAD + Duration::from_millis(5));
                    Ok(())
                }
                2 => Err(io::Error::from_raw_os_error(libc::EPERM)),
                _ => Err(io::Error::from_raw_os_error(libc::ESRCH)),
            }
        });
        assert_eq!(asked, 3);
    }

    // A group that only ever holds its dead leader is let go after a short time.
    #[test]
    fn a_dead_leader_alone_is_not_asked_for_long() {
        let began = Instant::now();
        repeat_kill(&[77], |_| Err(io::Error::from_raw_os_error(libc::EPERM)));
        assert!(began.elapsed() < Duration::from_millis(90));
    }

    // A signal that is taken again says that something lives: the 10 ms count anew from a later EPERM.
    #[test]
    fn eperm_after_a_signal_that_was_taken_is_asked_again() {
        let mut asked = 0;
        repeat_kill(&[77], |_| {
            asked += 1;
            match asked {
                1 => Err(io::Error::from_raw_os_error(libc::EPERM)),
                2 => {
                    std::thread::sleep(ONLY_DEAD + Duration::from_millis(5));
                    Ok(())
                }
                3 => Err(io::Error::from_raw_os_error(libc::EPERM)),
                _ => Err(io::Error::from_raw_os_error(libc::ESRCH)),
            }
        });
        assert_eq!(asked, 4);
    }

    // A shell that forks a chain of shells, ended at a moment of its forking: nothing of it may hold the pipe.
    #[test]
    fn an_ended_group_leaves_no_program_that_was_being_forked() {
        const CHAIN: &str = "echo; f() { ( if [ $1 -gt 0 ]; then f $(($1-1)); else cat; fi; : ); }; f 6; :";
        let env = crate::Env::new();
        let mut left = Vec::new();
        for n in 0..200u64 {
            let mut shell = crate::exec::command("/bin/sh", &env);
            shell.args(["-c", CHAIN]).process_group(0);
            shell.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
            let mut child = shell.spawn().unwrap();
            let group = i32::try_from(child.id()).unwrap();
            // The shell of a Mac takes 9 to 25 ms before it forks at all: the moment is taken from its first line on.
            let mut first = [0; 1];
            child.stdout.as_mut().unwrap().read_exact(&mut first).unwrap();
            let until = Instant::now() + Duration::from_micros((n * 7919) % 3000);
            while Instant::now() < until {
                std::hint::spin_loop();
            }
            end_group(group).unwrap();
            // Held open while the output is looked at, else `cat` ends by itself.
            let input = child.stdin.take();
            let output = child.stdout.take().unwrap();
            child.wait().unwrap();
            let mut poll = libc::pollfd {
                fd: output.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: poll reads and writes the one struct that it is given.
            if unsafe { libc::poll(&raw mut poll, 1, 200) } != 1 {
                left.push(n);
                signal_group(group, libc::SIGKILL).ok();
            }
            drop(input);
        }
        assert!(left.is_empty(), "a program was left of the groups {left:?}");
    }
}
