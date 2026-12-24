//! Every moment at which `start` can ask has someone who hears SIGTERM and SIGHUP: the question of its terminal does not
//! hear them itself. Each case runs in a process of its own, as a signal is for the whole process, with the console of
//! `start` on a real terminal.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::io::Write;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::Typed;
use ksp_base::{Env, paths};
use ksp_secrets::vault_access::{Numbers, Settings, VaultAccess};
use ksp_start::input::Input;
use ksp_start::many::{Plan, start_many};
use ksp_start::signals::ProcessSignals;
use ksp_start::start::{Host, StartOptions, start};
use ksp_wire::control::{Asked, ask_control};
use serde_json::{Value, json};
use session::World;
use support::{Kept, kept, terminal};

const ASKED: &str = "passphrase of the ksproxy store (hidden): ";
const PASSPHRASE: &str = "made-up-passphrase";

// Runs this test again in a process of its own, once for each signal. True in that process.
fn in_a_process(name: &str) -> Option<i32> {
    if let Ok(signal) = std::env::var("KSP_TEST_SIGNAL") {
        return Some(signal.parse().expect("a number"));
    }
    for signal in [libc::SIGTERM, libc::SIGHUP] {
        let mut env: Env = std::env::vars().collect();
        env.insert("KSP_TEST_SIGNAL".into(), signal.to_string());
        let exe = std::env::current_exe().expect("this program");
        let ran = ksp_base::exec::command(exe.to_str().expect("UTF-8"), &env)
            .args(["--exact", name, "--nocapture"])
            .output()
            .expect("it runs");
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(
            ran.status.success() && said.contains("1 passed"),
            "signal {signal}: {:?}\n{said}\n{}",
            ran.status,
            String::from_utf8_lossy(&ran.stderr)
        );
    }
    None
}

// A redis whose password is in a passphrase store, which is locked: its open asks for the passphrase. The folder beside
// it opens, so that a start stays when the redis does not.
fn inventory(folder: &str) -> Value {
    json!({
        "local": [{"name": "infra", "cwd": folder, "description": "a folder", "allow": ["ls"]}],
        "redis": [{"name": "cache", "host": "db1.example.com", "passwordEnv": "CACHE_PW", "allow": ["GET *"]}],
    })
}

async fn world(projects: &[Option<&str>]) -> World {
    let mut world = World::new(&json!({}));
    let cwd = world.folder.at("work");
    std::fs::create_dir(&cwd).expect("a folder");
    for project in projects {
        match project {
            Some(name) => term::project(&world, name, &inventory(&cwd)),
            None => std::fs::write(
                world.folder.at("c/inventory.json"),
                ksp_base::js::stringify(&inventory(&cwd)),
            )
            .expect("written"),
        }
    }
    world.env.remove("DBUS_SESSION_BUS_ADDRESS");
    world.env.insert("NO_COLOR".into(), "1".into());
    let answers = [(); 2].map(|()| Typed::Text(PASSPHRASE.into()));
    let settings = Settings {
        platform: "linux",
        scrypt: Numbers { n: 1024, r: 8, p: 1 },
        ..Settings::default()
    };
    let store =
        VaultAccess::with(world.env.clone(), Arc::new(StandInTerminal::new(answers)), settings).expect("a store");
    store
        .write("secret", "CACHE_PW", &json!("made-up"))
        .await
        .expect("kept");
    world
}

struct Run {
    err: Arc<Kept>,
    done: tokio::task::JoinHandle<Result<i32, String>>,
    typed: std::fs::File,
    side: OwnedFd,
    _quiet: support::Quiet,
}

// Whether the terminal echoes and reads whole lines, as it did before.
fn modes(side: &OwnedFd) -> libc::tcflag_t {
    // SAFETY: tcgetattr writes the whole struct.
    let mut now: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: the descriptor is open.
    assert_eq!(unsafe { libc::tcgetattr(side.as_raw_fd(), &raw mut now) }, 0);
    now.c_lflag & (libc::ECHO | libc::ICANON)
}

// `ksproxy start`, of several projects when there are any, on a terminal of its own.
fn launch(world: &World, projects: &[Option<&str>], all: bool) -> Run {
    let (mut screen, side, quiet) = terminal();
    let mut echoed = screen.try_clone().expect("the terminal");
    std::thread::spawn(move || while matches!(std::io::Read::read(&mut echoed, &mut [0; 256]), Ok(1..)) {});
    let (io, _out, err) = kept();
    let input = Input::from_fd(side.as_raw_fd());
    let signals = ProcessSignals::listen().expect("listen");
    let host = Host::new(Arc::new(ksp_kinds::all()), io, input, signals);
    let options = StartOptions {
        all,
        ..StartOptions::default()
    };
    let env = world.env.clone();
    let done = if projects == [None] {
        tokio::spawn(start(options, env, host))
    } else {
        let plan = Plan {
            projects: projects.iter().map(|p| p.map(str::to_owned)).collect(),
            every_project: false,
            options,
        };
        tokio::spawn(start_many(plan, env, host))
    };
    screen.flush().expect("flushed");
    Run {
        err,
        done,
        typed: screen,
        side,
        _quiet: quiet,
    }
}

impl Run {
    async fn until(&self, what: &str, check: impl Fn(&Run) -> bool) {
        let started = Instant::now();
        while !check(self) {
            assert!(
                !self.done.is_finished() && started.elapsed() < Duration::from_secs(60),
                "waited for {what}: {}",
                self.err.text()
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    // The question, or the picker, holds the terminal in raw mode.
    async fn asks(&self, what: &str, times: usize) {
        self.until(what, |run| {
            run.err.text().matches(what).count() >= times && modes(&run.side) == 0
        })
        .await;
    }

    // The signal ends the start soon, and the terminal is as it was.
    async fn signalled(self, signal: i32, code: i32) -> String {
        let from = Instant::now();
        // SAFETY: the signal is to this process, which listens for it.
        unsafe { libc::raise(signal) };
        let ended = tokio::time::timeout(Duration::from_secs(60), self.done)
            .await
            .unwrap_or_else(|_| panic!("start goes on: {}", self.err.text()))
            .expect("no panic");
        assert!(from.elapsed() < Duration::from_secs(10), "{:?}", from.elapsed());
        assert_eq!(ended, Ok(code), "{}", self.err.text());
        assert_eq!(modes(&self.side), libc::ECHO | libc::ICANON, "the terminal comes back");
        self.err.text()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_at_the_passphrase_of_the_first_open_stops_start() {
    let Some(signal) = in_a_process("a_signal_at_the_passphrase_of_the_first_open_stops_start") else {
        return;
    };
    let world = world(&[None]).await;
    let run = launch(&world, &[None], true);
    run.asks(ASKED, 1).await;
    run.signalled(signal, 0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_at_the_passphrase_of_the_first_open_of_several_projects_stops_them() {
    let name = "a_signal_at_the_passphrase_of_the_first_open_of_several_projects_stops_them";
    let Some(signal) = in_a_process(name) else {
        return;
    };
    let projects = [Some("shop"), Some("ops")];
    let world = world(&projects).await;
    let run = launch(&world, &projects, true);
    run.asks(ASKED, 1).await;
    run.signalled(signal, 0).await;
}

// As Node: a picker that a signal cancels stops nothing else, and the start refuses.
#[tokio::test(flavor = "multi_thread")]
async fn a_signal_at_the_picker_of_start_cancels_it() {
    let Some(signal) = in_a_process("a_signal_at_the_picker_of_start_cancels_it") else {
        return;
    };
    let world = world(&[None]).await;
    let run = launch(&world, &[None], false);
    run.asks("Which", 1).await;
    let err = run.signalled(signal, 1).await;
    assert!(!err.contains(ASKED), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_at_the_question_of_a_reconnect_of_several_projects_stops_them() {
    let name = "a_signal_at_the_question_of_a_reconnect_of_several_projects_stops_them";
    let Some(signal) = in_a_process(name) else {
        return;
    };
    let projects = [Some("shop"), Some("ops")];
    let world = world(&projects).await;
    let mut run = launch(&world, &projects, true);
    // Three wrong ones leave the store locked: each redis is skipped, and each folder is open.
    for tried in 1..=3 {
        run.asks(ASKED, tried).await;
        run.typed.write_all(b"wrong\r").expect("typed");
    }
    run.until("ready", |run| {
        run.err.text().contains("2 targets: 2 up") || run.err.text().contains("2 up, 2 skipped")
    })
    .await;
    let socket = paths::control_socket_path(&paths::with_project(&world.env, Some("shop"))).expect("the socket");
    run.until("the control socket", |_| {
        std::os::unix::net::UnixStream::connect(&socket).is_ok()
    })
    .await;
    let before = run.err.text().matches(ASKED).count();
    let asking = tokio::spawn(async move { ask_control(&socket, "cache", |_| true).await });
    run.asks(ASKED, before + 1).await;
    run.signalled(signal, 0).await;
    assert_eq!(asking.await.expect("asked"), Asked::Closed);
}
