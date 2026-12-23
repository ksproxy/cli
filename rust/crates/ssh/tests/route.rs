//! `route_master_stderr`: the cases of test/ssh-master-route.test.js and of the readers in ssh-master-timing.test.js.
//! The function is one for the process, so the tests of this file take turns.

use ksp_base::traits::MasterOpen;
use ksp_ssh::master::{CloseTimes, Masters, close_master};
use ksp_ssh::route_master_stderr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::MutexGuard;
use tokio::time::sleep;

#[path = "common/world.rs"]
mod world;
use ksp_base::traits::SshConnections;
use world::{Fake, Soon, mode, until};

static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The lines that came, while this test has its turn.
struct Lines {
    said: Arc<Mutex<Vec<String>>>,
    _turn: MutexGuard<'static, ()>,
}

impl Lines {
    async fn new() -> Self {
        let turn = TURN.lock().soon().await;
        let said: Arc<Mutex<Vec<String>>> = Arc::default();
        let kept = said.clone();
        route_master_stderr(Some(Arc::new(move |line| {
            kept.lock().expect("the lines").push(line.to_owned());
        })));
        Lines { said, _turn: turn }
    }

    fn all(&self) -> Vec<String> {
        self.said.lock().expect("the lines").clone()
    }

    fn count(&self, line: &str) -> usize {
        self.all().iter().filter(|one| *one == line).count()
    }
}

impl Drop for Lines {
    fn drop(&mut self) {
        route_master_stderr(None);
    }
}

fn plain(socket: &str) -> MasterOpen<'_> {
    MasterOpen {
        socket,
        host: "web1",
        extra: &[],
        identity_file: None,
        options: &[],
        stop: None,
        batch: false,
        login: None,
        hide: Arc::new(str::to_owned),
    }
}

async fn open(fake: &Fake) -> Result<(), String> {
    let opened = Masters.open_master(plain(&fake.socket), &fake.env).soon().await;
    opened.map(|_| ()).map_err(|failed| failed.error)
}

async fn close(fake: &Fake) {
    close_master(&fake.socket, "web1", None, &fake.env, CloseTimes::default())
        .soon()
        .await;
}

/// Longer than one round of a reader.
async fn round() {
    sleep(Duration::from_millis(800)).await;
}

const LATE: &str = "Timeout, server not responding";

#[tokio::test]
async fn each_line_is_given_once_and_the_late_ones_too() {
    let lines = Lines::new().soon().await;
    let fake = Fake::new(&[
        ("SAY", "Warning: Permanently added a host\\n\\n\\033[2Jtwo\\n"),
        ("LATE", "Timeout, server not responding\\r\\n"),
    ]);
    let first = ["Warning: Permanently added a host", "\u{1b}[2Jtwo"];
    assert_eq!(open(&fake).soon().await, Ok(()));
    assert_eq!(lines.all(), first);
    assert_eq!(mode(&format!("{}.err", fake.socket)), 0o600);
    until("the late line", || lines.count(LATE) == 1).await;
    close(&fake).soon().await;
    // The reader ends with its socket; an open again says only what is new.
    sleep(Duration::from_millis(1200)).await;
    assert_eq!(open(&fake).soon().await, Ok(()));
    until("the second late line", || lines.count(LATE) == 2).await;
    let whole = [first[0], first[1], LATE];
    assert_eq!(lines.all(), [whole, whole].concat());
    close(&fake).soon().await;
}

#[tokio::test]
async fn an_open_again_at_once_ends_the_reader_before_it() {
    let lines = Lines::new().soon().await;
    let fake = Fake::new(&[("SAY", "said\\n")]);
    assert_eq!((open(&fake).soon().await, open(&fake).soon().await), (Ok(()), Ok(())));
    close(&fake).soon().await;
    round().soon().await;
    assert_eq!(lines.all(), ["said", "said"]);
}

#[tokio::test]
async fn at_most_50_lines_are_given_and_then_one_that_says_so() {
    let lines = Lines::new().soon().await;
    let flood = format!("{}{}\\n", "banner line\\n".repeat(80), "x".repeat(70_000));
    let fake = Fake::new(&[("SAY", &flood)]);
    assert_eq!(open(&fake).soon().await, Ok(()));
    close(&fake).soon().await;
    let more = "more lines of the ssh were not shown";
    until("the end of the reader", || lines.count(more) == 1).await;
    round().soon().await;
    assert_eq!((lines.all().len(), lines.count("banner line")), (51, 50));
    assert_eq!(lines.all().last().map(String::as_str), Some(more));
}

#[tokio::test]
async fn bytes_over_the_limit_that_come_later_are_said_too() {
    let lines = Lines::new().soon().await;
    let fake = Fake::new(&[("SAY", &format!("{}\\n", "x".repeat(70_000)))]);
    assert_eq!(open(&fake).soon().await, Ok(()));
    round().soon().await;
    close(&fake).soon().await;
    round().soon().await;
    assert_eq!(lines.all(), ["more lines of the ssh were not shown"]);
}

#[tokio::test]
async fn a_failed_open_loses_no_line() {
    let lines = Lines::new().soon().await;
    let fake = Fake::new(&[("SAY", "Permission denied (publickey)\\n"), ("FAIL", "web1")]);
    assert_eq!(open(&fake).soon().await, Err("ssh exited with code 255".into()));
    assert_eq!(lines.all(), ["Permission denied (publickey)"]);
    // One whose socket came and went.
    let fake = Fake::new(&[("SAY", "said\\n"), ("DROP", "1")]);
    assert_eq!(open(&fake).soon().await, Err("ssh exited with code 255".into()));
    round().soon().await;
    assert_eq!(lines.all(), ["Permission denied (publickey)", "said"]);
}

#[tokio::test]
async fn a_reader_waits_for_its_socket_and_ends_with_its_file() {
    let lines = Lines::new().soon().await;
    let fake = Fake::new(&[("SAY", "first\\n"), ("BEFORE", "0.9")]);
    assert_eq!(open(&fake).soon().await, Ok(()));
    assert_eq!(lines.all(), ["first"]);
    let file = format!("{}.err", fake.socket);
    fs::remove_file(&file).expect("the file");
    round().soon().await;
    fs::write(&file, "after\n").expect("a file");
    round().soon().await;
    assert_eq!(lines.all(), ["first"]);
    close(&fake).soon().await;
}

#[tokio::test]
async fn without_a_function_nothing_is_collected() {
    let _turn = TURN.lock().soon().await;
    let fake = Fake::new(&[]);
    assert_eq!(open(&fake).soon().await, Ok(()));
    assert!(fs::metadata(format!("{}.err", fake.socket)).is_err());
    close(&fake).soon().await;
}

#[tokio::test]
async fn a_line_comes_without_the_key_and_without_the_connection() {
    let lines = Lines::new().soon().await;
    let mut fake = Fake::new(&[]);
    // The path of the key holds the name of the host: it is hidden first.
    let key = fake.dir.at("tunnel_web1_0a1b2c3d.tunnel.identityFile");
    fs::write(&key, "made-up\n").expect("a key");
    let said = "added 'web1.example.com' (192.0.2.5) as deploy on port 2222 via bastion1.example.com";
    fake.set(
        "SAY",
        &format!("Load key \"{key}\": error for web1.example.com\\n{said}\\n"),
    );
    // A line can hold a private path of another target too, and one that is made after the open.
    let (own, other) = (key.clone(), fake.dir.at("made-later"));
    let later = Arc::new(AtomicBool::new(false));
    let made = later.clone();
    let hide = move |text: &str| {
        let text = text.replace(&own, "[secret KEY]");
        if made.load(Ordering::SeqCst) {
            text.replace(&other, "[secret OTHER]")
        } else {
            text
        }
    };
    let options = ["ProxyJump=bastion1.example.com".to_owned()];
    let extra = ["-p".to_owned(), "2222".to_owned()];
    let words = MasterOpen {
        host: "deploy@web1.example.com",
        extra: &extra,
        identity_file: Some(&key),
        options: &options,
        hide: Arc::new(hide),
        ..plain(&fake.socket)
    };
    assert!(Masters.open_master(words, &fake.env).soon().await.is_ok());
    assert_eq!(
        lines.all(),
        [
            "Load key \"[secret KEY]\": error for [host]",
            "added '[host]' ([address]) as [user] on port [port] via [host]"
        ]
    );
    later.store(true, Ordering::SeqCst);
    let mut file = OpenOptions::new()
        .append(true)
        .open(format!("{}.err", fake.socket))
        .expect("the file of the lines");
    writeln!(file, "Load key {}", fake.dir.at("made-later")).expect("a line");
    until("the line", || lines.all().len() == 3).await;
    assert_eq!(lines.all()[2], "Load key [secret OTHER]");
    close(&fake).soon().await;
}

#[tokio::test]
async fn an_open_that_is_dropped_ends_its_reader() {
    let lines = Lines::new().soon().await;
    let fake = Fake::new(&[("ASK", "hang"), ("SAY", "first\\n")]);
    let file = format!("{}.err", fake.socket);
    {
        let mut opening = std::pin::pin!(open(&fake));
        let said = until("the first line", || lines.all() == ["first"]);
        tokio::select! {
            _ = &mut opening => panic!("it ended"),
            () = said => {}
        }
    }
    until("the clean-up", || {
        fake.steps().last().is_some_and(|step| step == "exit")
    })
    .await;
    let mut more = OpenOptions::new().append(true).open(&file).expect("the file");
    writeln!(more, "second").expect("a line");
    // More than the time between two reads.
    sleep(Duration::from_millis(900)).await;
    assert_eq!(lines.all(), ["first"]);
}

// A fault in the code that hides or shows a line costs that line, not the open and not the lines after it.
#[tokio::test]
async fn a_panic_at_one_line_loses_that_line_only() {
    let lines = Lines::new().soon().await;
    let fake = Fake::new(&[
        ("SAY", "one\\nbad\\ntwo\\n"),
        ("LATE", "bad\\nTimeout, server not responding\\n"),
    ]);
    let faulty = MasterOpen {
        hide: Arc::new(|text: &str| {
            assert!(!text.contains("bad"), "a planted fault at a line");
            text.to_owned()
        }),
        ..plain(&fake.socket)
    };
    assert!(Masters.open_master(faulty, &fake.env).soon().await.is_ok());
    until("the late line", || lines.count(LATE) == 1).await;
    assert_eq!(lines.all(), ["one", "two", LATE]);
    close(&fake).soon().await;
}
