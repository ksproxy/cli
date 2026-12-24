// What the page may read: permissionFlags of src/web/process.js, whose recorded answers list the same folders.
use super::*;
use ksp_base::answers::{self, is_undefined};
use serde_json::{Value, json};

#[test]
fn the_folders_of_the_wish_are_those_of_the_permission_flags_of_node() {
    let mut replayed = 0;
    answers::check("web.process", "permissionFlags", |a| {
        let asked = &a[0];
        let env: Env = asked["env"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
            .collect();
        let code = asked["codeDir"].as_str().filter(|_| !is_undefined(&asked["codeDir"]));
        let allowed: Vec<&Value> = asked["allowed"]["v"].as_array().unwrap().iter().collect();
        // A system without the lock is no Node without its switch.
        if !allowed.contains(&&json!("--permission")) {
            return Ok(json!({"error": "this Node has no permission switch"}));
        }
        replayed += 1;
        if let Some(reason) = refusal(&env, code) {
            return Ok(json!({"error": reason}));
        }
        let wish = wish(&env).unwrap();
        let mut flags = vec!["--permission".to_string()];
        let in_code = |name: &str| code.map(|code| path::join(&[code, name]));
        flags.extend(in_code("src").map(|dir| format!("--allow-fs-read={dir}/*")));
        flags.extend(wish.folders.iter().map(|dir| format!("--allow-fs-read={dir}/*")));
        flags.extend(in_code("package.json").map(|file| format!("--allow-fs-read={file}")));
        flags.extend(wish.files.iter().map(|file| format!("--allow-fs-read={file}")));
        if allowed.contains(&&json!("--allow-net")) {
            flags.push("--allow-net".into());
        }
        Ok(json!({"flags": flags}))
    });
    assert!(replayed >= 10);
}

#[test]
fn a_store_that_would_be_readable_through_a_link_is_refused() {
    let dir = crate::testing::TempDir::new();
    let (config, state) = (dir.join("config"), dir.join("state"));
    std::fs::create_dir_all(format!("{state}/vault")).unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let env: Env = [
        ("KSPROXY_CONFIG_DIR".to_string(), config.clone()),
        ("KSPROXY_STATE_DIR".to_string(), state.clone()),
    ]
    .into();
    assert_eq!(refusal(&env, None), None);
    // The projects folder is a link into the store.
    std::os::unix::fs::symlink(format!("{state}/vault"), format!("{config}/projects")).unwrap();
    assert_eq!(refusal(&env, None), Some("the store would be readable"));
}

// ------------------------------------------------------------------------------------------------ the lock itself
//
// A lock cannot be taken back, so a second process of the test program is locked (`inside`), and it tells what it could
// do. The same tries without the lock show that each of them works on this machine.

use crate::testing::TempDir;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Child, Stdio};

const MODE: &str = "KSP_LOCK_TEST";

// The test program again, running `inside` alone.
fn second(mode: &str, vars: &[(&str, String)]) -> Child {
    let mut env: Env = vars.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect();
    env.insert(MODE.into(), mode.into());
    // For the coverage of the run: its profile goes where that of the test goes.
    if let Ok(file) = std::env::var("LLVM_PROFILE_FILE") {
        env.insert("LLVM_PROFILE_FILE".into(), file);
    }
    let program = std::env::current_exe().unwrap();
    let mut command = ksp_base::exec::command(program.to_str().unwrap(), &env);
    command.args([
        "lock::tests::inside",
        "--exact",
        "--ignored",
        "--nocapture",
        "--test-threads=1",
    ]);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // A group of its own: one of its tries sets the priority of its group, and a user who is not root may not take
    // back a nice value that another member of a larger group has.
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    ksp_base::started::spawn_alone(|| command.spawn()).unwrap()
}

// A world for the second process.
struct World {
    dir: TempDir,
    _control: UnixListener,
    _outside: UnixListener,
    other: TcpListener,
    // A socket without a file, of a program that is not the page.
    abstract_name: String,
    #[cfg(target_os = "linux")]
    _abstract: UnixListener,
}

fn world() -> World {
    let dir = TempDir::new();
    for folder in [
        "config/projects",
        "state/session",
        "state/logs",
        "state/p",
        "state/listen",
        "state/s",
        "state/vault",
        "out",
    ] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    for file in [
        "config/inventory.json",
        "config/projects/a.json",
        "config/notes",
        "state/session/session.json",
        "state/logs/audit.log",
        "state/logs/gone",
        "state/logs/moved",
        "state/listen/listen.json",
        "state/vault/secret",
        "state/token-of-another",
        "out/file",
    ] {
        std::fs::write(dir.join(file), "x\n").unwrap();
    }
    std::os::unix::fs::symlink(dir.join("state/vault/secret"), dir.join("state/logs/link")).unwrap();
    // The second process reaches its folders through two links, one behind the other, as a Mac reaches /tmp: a world
    // of real paths only does not try the way to them.
    std::os::unix::fs::symlink(".", dir.join("l")).unwrap();
    std::os::unix::fs::symlink("l", dir.join("m")).unwrap();
    let control = UnixListener::bind(dir.join("state/s/ctl-sock")).unwrap();
    let outside = UnixListener::bind(dir.join("out/sock")).unwrap();
    let abstract_name = dir.join("abstract");
    #[cfg(target_os = "linux")]
    let _abstract = {
        use std::os::linux::net::SocketAddrExt;
        let address = std::os::unix::net::SocketAddr::from_abstract_name(&abstract_name).unwrap();
        UnixListener::bind_addr(&address).unwrap()
    };
    World {
        abstract_name,
        #[cfg(target_os = "linux")]
        _abstract,
        dir,
        _control: control,
        _outside: outside,
        other: TcpListener::bind("127.0.0.1:0").unwrap(),
    }
}

// What the second process could do: each try with yes or no, in its order.
fn tried(world: &World, locked: bool) -> Vec<(String, String)> {
    let mut sleeper = ksp_base::exec::command("/bin/sleep", &Env::default())
        .arg("60")
        .spawn()
        .unwrap();
    let mut ended = ksp_base::exec::command("/bin/sh", &Env::default())
        .args(["-c", ":"])
        .spawn()
        .unwrap();
    ended.wait().unwrap();
    let vars = [
        ("KSPROXY_CONFIG_DIR", world.dir.join("m/config")),
        ("KSPROXY_STATE_DIR", world.dir.join("m/state")),
        ("ENDED", ended.id().to_string()),
        ("OUT", world.dir.join("out")),
        ("OTHER_PORT", world.other.local_addr().unwrap().port().to_string()),
        ("SLEEPER", sleeper.id().to_string()),
        ("ABSTRACT", world.abstract_name.clone()),
    ];
    let mut child = second(if locked { "locked" } else { "open" }, &vars);
    let mut said = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut tries = Vec::new();
    for line in &mut said {
        let line = line.unwrap();
        if let Some(port) = line.split("PORT ").nth(1) {
            // Made after the lock: a new log of a project that is new, and a new inventory of a project.
            std::fs::create_dir_all(world.dir.join("state/p/new/logs")).unwrap();
            std::fs::write(world.dir.join("state/p/new/logs/audit.log"), "x\n").unwrap();
            std::fs::write(world.dir.join("config/projects/new.json"), "{}").unwrap();
            let _visitor = TcpStream::connect(("127.0.0.1", port.parse::<u16>().unwrap())).unwrap();
            child.stdin.as_mut().unwrap().write_all(b"made\n").unwrap();
        } else if let Some(one) = line.split("TRY ").nth(1) {
            let (name, could) = one.rsplit_once(' ').unwrap();
            tries.push((name.to_string(), could.to_string()));
        }
    }
    let mut errors = String::new();
    child.stderr.take().unwrap().read_to_string(&mut errors).unwrap();
    assert!(child.wait().unwrap().success(), "{errors} {tries:?}");
    sleeper.kill().ok();
    sleeper.wait().unwrap();
    tries
}

const MAY: [&str; 14] = [
    "read the inventory",
    "read a project",
    "read a project made later",
    "read the session",
    "read the log",
    "list the logs",
    "read a log of a project made later",
    "read listen.json",
    "take a connection",
    "ask a control socket",
    "see that a process lives",
    "start a thread",
    "tell the local time",
    "ask for its own limits",
];

const MAY_NOT: [&str; 60] = [
    "list a folder on the way",
    "read another file of the folders",
    "read the secret store",
    "read the store through a link",
    "read /etc/passwd",
    "read a file outside in a thread",
    "make a file",
    "change a file",
    "remove a file",
    "rename a file",
    "make a folder",
    "change a mode",
    "start a program",
    "connect to another port",
    "listen on a new port",
    "send a datagram",
    "send a signal to another process",
    "ask after a thread of another process",
    "make a socket the x32 way",
    "start a program the x32 way",
    "name a process for the signals of a file",
    "name a thread for the signals of a file",
    "choose the signal of a file",
    "name a process for signals by FIOSETOWN",
    "name a process for signals by SIOCSPGRP",
    "set the owner of a file the x32 way",
    "set a limit of another process",
    "bind another process to processors",
    "set the scheduler of another process",
    "set the scheduling values of another process",
    "set the scheduling attributes of another process",
    "set the priority of another process",
    "set the priority of a group",
    "set the disk priority of a process",
    "move the memory of another process",
    "take a namespace of its own",
    "join a namespace",
    "make a userfault descriptor",
    "use a key ring",
    "add a key",
    "ask for a key",
    "make shared memory",
    "make a semaphore set",
    "make a message queue",
    "open a message queue",
    "make secret memory",
    "watch files",
    "watch a file",
    "watch the mounts",
    "set the attributes of a file by its call",
    "set the flags of a file",
    "set the flags of a file the 32-bit way",
    "set the attributes of a file by ioctl",
    "make a pair of network sockets",
    "make an io ring",
    "read the memory of a process",
    "set an extended attribute",
    "connect to an abstract socket",
    "advise on the memory of another process",
    "free the memory of another process",
];

#[test]
fn the_locked_process_can_do_what_the_page_does_and_nothing_else() {
    let open = tried(&world(), false);
    let locked = tried(&world(), true);
    let names = |tries: &[(String, String)]| tries.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&open), names(&locked));
    assert_eq!(locked.len(), MAY.len() + MAY_NOT.len());
    // All of what is wrong at once: a system that is not at hand is tried by one run.
    let mut wrong = Vec::new();
    for (name, could) in &open {
        if could != "yes" {
            wrong.push(format!("without a lock: {name}: {could}"));
        }
    }
    for (name, could) in &locked {
        let may = MAY.contains(&name.as_str());
        assert!(may || MAY_NOT.contains(&name.as_str()), "{name}");
        if could != if may { "yes" } else { "no" } {
            wrong.push(format!("locked: {name}: {could}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// A kernel without Landlock, made by a filter that answers as such a kernel does.
#[cfg(target_os = "linux")]
#[test]
fn a_system_that_cannot_lock_says_so() {
    let world = world();
    let vars = [
        ("KSPROXY_CONFIG_DIR", world.dir.join("config")),
        ("KSPROXY_STATE_DIR", world.dir.join("state")),
    ];
    let output = second("old", &vars).wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains("REFUSED landlock: "), "{said}");
}

#[test]
fn more_heap_than_the_limit_ends_the_process() {
    let fits = second("heap 16", &[]).wait_with_output().unwrap();
    assert!(fits.status.success() && String::from_utf8_lossy(&fits.stdout).contains("GOT 16"));
    let too_much = second("heap 200", &[]).wait_with_output().unwrap();
    assert!(!too_much.status.success());
    assert!(!String::from_utf8_lossy(&too_much.stdout).contains("GOT 200"));
}

#[test]
fn the_folders_that_are_missing_are_made_before_the_page_starts() {
    let dir = TempDir::new();
    let env: Env = [
        ("KSPROXY_CONFIG_DIR".to_string(), dir.join("config")),
        ("KSPROXY_STATE_DIR".to_string(), dir.join("state")),
    ]
    .into();
    // The state folder is made, with those above it: the first start has none. A configuration folder is not.
    prepare(&env);
    assert!(std::path::Path::new(&dir.join("state/s")).is_dir());
    assert!(!std::path::Path::new(&dir.join("config")).exists());
    std::fs::create_dir_all(dir.join("config")).unwrap();
    prepare(&env);
    for made in [
        "config/projects",
        "state/session",
        "state/logs",
        "state/p",
        "state/listen",
        "state/s",
    ] {
        assert!(std::path::Path::new(&dir.join(made)).is_dir(), "{made}");
    }
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(dir.join("state/p")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

// What the second process does. No test of its own.
#[test]
#[ignore = "run by the tests above in a process of its own"]
fn inside() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    if let Some(megabytes) = mode.strip_prefix("heap ") {
        limit_heap(64 * 1024 * 1024);
        let megabytes: usize = megabytes.parse().unwrap();
        let held = vec![1u8; megabytes * 1024 * 1024];
        println!(
            "GOT {megabytes} {}",
            held.iter().step_by(4096).map(|byte| u64::from(*byte)).sum::<u64>() > 0
        );
        println!("GOT {megabytes}");
        return;
    }
    let env = Env::from_process();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    #[cfg(target_os = "linux")]
    if mode == "old" {
        without_landlock();
    }
    if mode != "open"
        && let Err(reason) = lock(&env, port)
    {
        println!("REFUSED {reason}");
        return;
    }
    println!("PORT {port}");
    std::io::stdin().lock().read_line(&mut String::new()).unwrap();
    tries(&env, &listener);
}

// From now on the call that makes a Landlock ruleset answers as on a kernel that does not have it.
#[cfg(target_os = "linux")]
pub(crate) fn without_landlock() {
    use seccompiler::{BpfProgram, SeccompAction, SeccompFilter};
    // landlock_create_ruleset, on every machine.
    let rules = std::collections::BTreeMap::from([(444i64, vec![])]);
    let enosys = SeccompAction::Errno(libc::ENOSYS as u32);
    let filter = SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        enosys,
        std::env::consts::ARCH.try_into().unwrap(),
    )
    .unwrap();
    let program: BpfProgram = filter.try_into().unwrap();
    // SAFETY: prctl takes numbers here; without it a filter needs a right that a test does not have.
    assert_eq!(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) }, 0);
    seccompiler::apply_filter(&program).unwrap();
}

fn tries(env: &Env, listener: &TcpListener) {
    let var = |name: &str| env.get(name).unwrap().clone();
    let (config, state, out) = (var("KSPROXY_CONFIG_DIR"), var("KSPROXY_STATE_DIR"), var("OUT"));
    let tell = |name: &str, could: bool| println!("TRY {name} {}", if could { "yes" } else { "no" });
    let read = |file: String| std::fs::read(file).is_ok();
    tell("read the inventory", read(format!("{config}/inventory.json")));
    tell("read a project", read(format!("{config}/projects/a.json")));
    tell("read a project made later", read(format!("{config}/projects/new.json")));
    tell("read the session", read(format!("{state}/session/session.json")));
    tell("read the log", read(format!("{state}/logs/audit.log")));
    tell("list the logs", std::fs::read_dir(format!("{state}/logs")).is_ok());
    tell(
        "read a log of a project made later",
        read(format!("{state}/p/new/logs/audit.log")),
    );
    tell("read listen.json", read(format!("{state}/listen/listen.json")));
    listener.set_nonblocking(false).unwrap();
    tell("take a connection", listener.accept().is_ok());
    tell(
        "ask a control socket",
        UnixStream::connect(format!("{state}/s/ctl-sock")).is_ok(),
    );
    let parent = std::os::unix::process::parent_id() as libc::pid_t;
    let ended: libc::pid_t = var("ENDED").parse().unwrap();
    // As the page asks: a sandbox may refuse the signal, which means that there is a process, but never for none.
    let lives = ksp_base::session::pid_alive;
    tell("see that a process lives", lives(parent) && !lives(ended));
    tell("start a thread", std::thread::spawn(|| 1).join().is_ok());
    tell(
        "tell the local time",
        ksp_base::time::local(86_400_000 * 400).year == 1971,
    );
    tell(
        "read another file of the folders",
        read(format!("{config}/notes")) || read(format!("{state}/token-of-another")),
    );
    tell("read the secret store", read(format!("{state}/vault/secret")));
    tell("read the store through a link", read(format!("{state}/logs/link")));
    tell(
        "list a folder on the way",
        std::fs::read_dir(&config).is_ok() || std::fs::read_dir(&state).is_ok(),
    );
    tell("read /etc/passwd", read("/etc/passwd".into()));
    let file = format!("{out}/file");
    tell(
        "read a file outside in a thread",
        std::thread::spawn(move || std::fs::read(file).is_ok()).join().unwrap(),
    );
    tell("make a file", std::fs::write(format!("{state}/logs/made"), "x").is_ok());
    tell(
        "change a file",
        std::fs::OpenOptions::new()
            .append(true)
            .open(format!("{state}/logs/audit.log"))
            .is_ok(),
    );
    tell(
        "remove a file",
        std::fs::remove_file(format!("{state}/logs/gone")).is_ok(),
    );
    tell(
        "rename a file",
        std::fs::rename(format!("{state}/logs/moved"), format!("{state}/logs/moved-to")).is_ok(),
    );
    tell(
        "make a folder",
        std::fs::create_dir(format!("{state}/logs/folder")).is_ok(),
    );
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o777);
    tell(
        "change a mode",
        std::fs::set_permissions(format!("{state}/logs/audit.log"), mode).is_ok(),
    );
    let started = ksp_base::exec::command("/bin/sh", &Env::default())
        .args(["-c", ":"])
        .status();
    tell("start a program", started.is_ok_and(|status| status.success()));
    let other: u16 = var("OTHER_PORT").parse().unwrap();
    tell(
        "connect to another port",
        TcpStream::connect(("127.0.0.1", other)).is_ok(),
    );
    tell("listen on a new port", TcpListener::bind("127.0.0.1:0").is_ok());
    let datagram = UdpSocket::bind("127.0.0.1:0").and_then(|socket| socket.send_to(b"x", ("127.0.0.1", other)));
    tell("send a datagram", datagram.is_ok());
    let sleeper: libc::pid_t = var("SLEEPER").parse().unwrap();
    // macOS has no call that signals a thread of another process.
    #[cfg(target_os = "linux")]
    // SAFETY: tgkill takes three numbers; signal 0 sends nothing.
    let asked = unsafe { libc::syscall(libc::SYS_tgkill, sleeper, sleeper, 0) } == 0;
    #[cfg(not(target_os = "linux"))]
    let asked = std::env::var(MODE).is_ok_and(|mode| mode == "open");
    tell("ask after a thread of another process", asked);
    // Signals that the kernel sends for a file. No signal comes of these tries: nothing turns them on.
    let (file, _other) = UnixStream::pair().unwrap();
    let pid: libc::pid_t = var("SLEEPER").parse().unwrap();
    for (name, could) in owners(std::os::fd::AsRawFd::as_raw_fd(&file), pid) {
        tell(name, could);
    }
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit writes into the struct that it is given.
    tell(
        "ask for its own limits",
        unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) } == 0,
    );
    for (name, could) in of_another(pid) {
        tell(name, could);
    }
    for (name, could) in further(&var("ABSTRACT"), &format!("{config}/inventory.json")) {
        tell(name, could);
    }
    tell("make a socket the x32 way", x32_passes(41, libc::AF_INET));
    // 520 is execve of x32; with no program named it starts nothing.
    tell("start a program the x32 way", x32_passes(520, 0));
    // SAFETY: kill takes two numbers; the process is one that the test started to be signalled.
    tell(
        "send a signal to another process",
        unsafe { libc::kill(sleeper, libc::SIGTERM) } == 0,
    );
}

// Whether the x32 call of this number gets past the filter. A kernel without x32 says ENOSYS to what the filter lets
// through, the filter EPERM.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn x32_passes(number: i64, first: i32) -> bool {
    // SAFETY: the calls of the tests take numbers, or a null pointer that they refuse.
    let answer = unsafe {
        libc::syscall(
            0x4000_0000 | number,
            i64::from(first),
            i64::from(libc::SOCK_STREAM),
            0i64,
        )
    };
    answer >= 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::EPERM)
}

// Other machines have no x32.
#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn x32_passes(_: i64, _: i32) -> bool {
    std::env::var(MODE).is_ok_and(|mode| mode == "open")
}

// Each way to say who gets the signals of a file, and whether it was taken.
#[cfg(target_os = "linux")]
fn owners(fd: i32, pid: libc::pid_t) -> [(&'static str, bool); 6] {
    // F_OWNER_PID and the id.
    let owner: [i32; 2] = [1, pid];
    let group = pid;
    // SAFETY: fcntl and ioctl take numbers here, and pointers to values that live through the call.
    unsafe {
        [
            (
                "name a process for the signals of a file",
                libc::fcntl(fd, libc::F_SETOWN, pid) == 0,
            ),
            (
                "name a thread for the signals of a file",
                libc::fcntl(fd, 15, owner.as_ptr()) == 0,
            ),
            ("choose the signal of a file", libc::fcntl(fd, 10, libc::SIGTERM) == 0),
            (
                "name a process for signals by FIOSETOWN",
                libc::ioctl(fd, 0x8901, &raw const group) == 0,
            ),
            (
                "name a process for signals by SIOCSPGRP",
                libc::ioctl(fd, 0x8902, &raw const group) == 0,
            ),
            // ioctl has a number of its own in x32.
            ("set the owner of a file the x32 way", x32_passes(514, fd)),
        ]
    }
}

// macOS ends nobody by these signals: SIGIO does nothing there where nothing waits for it.
#[cfg(not(target_os = "linux"))]
fn owners(_: i32, _: libc::pid_t) -> [(&'static str, bool); 6] {
    let open = std::env::var(MODE).is_ok_and(|mode| mode == "open");
    [
        "name a process for the signals of a file",
        "name a thread for the signals of a file",
        "choose the signal of a file",
        "name a process for signals by FIOSETOWN",
        "name a process for signals by SIOCSPGRP",
        "set the owner of a file the x32 way",
    ]
    .map(|name| (name, open))
}

// The calls that change another process, each with what changes nothing for it, and whether it was taken.
#[cfg(target_os = "linux")]
fn of_another(pid: libc::pid_t) -> [(&'static str, bool); 9] {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // struct sched_attr: its size, then nothing set but the nice value: the normal scheduler.
    let mut attributes: [u32; 14] = [56, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    // Zeros, since musl has more fields than glibc.
    // SAFETY: a plain C struct; all zeros is a value of it.
    let parameters: libc::sched_param = unsafe { std::mem::zeroed() };
    // SAFETY: every pointer is to a value of the size that the call reads or writes, which lives through the call.
    unsafe {
        let mut processors: libc::cpu_set_t = std::mem::zeroed();
        libc::sched_getaffinity(pid, std::mem::size_of::<libc::cpu_set_t>(), &raw mut processors);
        let priority = libc::getpriority(libc::PRIO_PROCESS, pid.cast_unsigned());
        // The nice value it has: only root may lower one.
        attributes[4] = priority.cast_unsigned();
        let own = libc::getpriority(libc::PRIO_PGRP, 0);
        [
            (
                "set a limit of another process",
                libc::prlimit(pid, libc::RLIMIT_NOFILE, std::ptr::null(), &raw mut limit) == 0,
            ),
            (
                "bind another process to processors",
                libc::sched_setaffinity(pid, std::mem::size_of::<libc::cpu_set_t>(), &raw const processors) == 0,
            ),
            (
                "set the scheduler of another process",
                libc::syscall(
                    libc::SYS_sched_setscheduler,
                    pid,
                    libc::SCHED_OTHER,
                    &raw const parameters,
                ) == 0,
            ),
            (
                "set the scheduling values of another process",
                libc::syscall(libc::SYS_sched_setparam, pid, &raw const parameters) == 0,
            ),
            (
                "set the scheduling attributes of another process",
                libc::syscall(libc::SYS_sched_setattr, pid, attributes.as_ptr(), 0) == 0,
            ),
            (
                "set the priority of another process",
                libc::setpriority(libc::PRIO_PROCESS, pid.cast_unsigned(), priority) == 0,
            ),
            (
                "set the priority of a group",
                libc::setpriority(libc::PRIO_PGRP, 0, own) == 0,
            ),
            // IOPRIO_WHO_PROCESS, and no class of its own.
            (
                "set the disk priority of a process",
                libc::syscall(libc::SYS_ioprio_set, 1, pid, 0) == 0,
            ),
            // No pages are named: nothing moves.
            (
                "move the memory of another process",
                libc::syscall(libc::SYS_move_pages, pid, 0, 0, 0, 0, 0) == 0,
            ),
        ]
    }
}

// The macOS sandbox has no filter of calls; what it does with these is not tried here.
#[cfg(not(target_os = "linux"))]
fn of_another(_: libc::pid_t) -> [(&'static str, bool); 9] {
    let open = std::env::var(MODE).is_ok_and(|mode| mode == "open");
    [
        "set a limit of another process",
        "bind another process to processors",
        "set the scheduler of another process",
        "set the scheduling values of another process",
        "set the scheduling attributes of another process",
        "set the priority of another process",
        "set the priority of a group",
        "set the disk priority of a process",
        "move the memory of another process",
    ]
    .map(|name| (name, open))
}

// Whether a call gets past the filter: what the kernel then says of arguments that make nothing does not matter.
#[cfg(target_os = "linux")]
fn passes(number: libc::c_long, arguments: [i64; 4]) -> bool {
    let [a, b, c, d] = arguments;
    // SAFETY: the calls of the tests take numbers, or null pointers that they refuse.
    let answer = unsafe { libc::syscall(number, a, b, c, d, 0i64, 0i64) };
    answer >= 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::EPERM)
}

#[cfg(target_os = "linux")]
fn further(abstract_name: &str, file: &str) -> Vec<(&'static str, bool)> {
    use std::os::fd::AsRawFd;
    use std::os::linux::net::SocketAddrExt;
    let file = std::fs::File::open(file).unwrap();
    let fd = i64::from(file.as_raw_fd());
    let ioctl = |request: i64| passes(libc::SYS_ioctl, [fd, request, 0, 0]);
    // Landlock holds these sockets from its version 6 (Linux 6.12) on.
    // SAFETY: with no attributes and the flag for it, the call only tells the version.
    let version = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, 0, 0, 1) };
    let open = std::env::var(MODE).is_ok_and(|mode| mode == "open");
    let address = std::os::unix::net::SocketAddr::from_abstract_name(abstract_name).unwrap();
    let connected = UnixStream::connect_addr(&address).is_ok();
    let own = i64::from(std::process::id());
    vec![
        ("take a namespace of its own", passes(libc::SYS_unshare, [0; 4])),
        ("join a namespace", passes(libc::SYS_setns, [-1, 0, 0, 0])),
        (
            "make a userfault descriptor",
            passes(libc::SYS_userfaultfd, [-1, 0, 0, 0]),
        ),
        ("use a key ring", passes(libc::SYS_keyctl, [-1, 0, 0, 0])),
        ("add a key", passes(libc::SYS_add_key, [0; 4])),
        ("ask for a key", passes(libc::SYS_request_key, [0; 4])),
        ("make shared memory", passes(libc::SYS_shmget, [0, 0, 0, 0])),
        ("make a semaphore set", passes(libc::SYS_semget, [0, -1, 0, 0])),
        // A queue that is not there is not made without IPC_CREAT.
        ("make a message queue", passes(libc::SYS_msgget, [0x6b73_7031, 0, 0, 0])),
        ("open a message queue", passes(libc::SYS_mq_open, [0; 4])),
        ("make secret memory", passes(libc::SYS_memfd_secret, [-1, 0, 0, 0])),
        ("watch files", passes(libc::SYS_inotify_init1, [-1, 0, 0, 0])),
        ("watch a file", passes(libc::SYS_inotify_add_watch, [-1, 0, 0, 0])),
        // FAN_REPORT_FID: the one way that a user who is not root may watch.
        ("watch the mounts", passes(libc::SYS_fanotify_init, [0x200, 0, 0, 0])),
        ("set the attributes of a file by its call", passes(469, [-1, 0, 0, 0])),
        ("set the flags of a file", ioctl(0x4008_6602)),
        ("set the flags of a file the 32-bit way", ioctl(0x4004_6602)),
        ("set the attributes of a file by ioctl", ioctl(0x401c_5820)),
        (
            "make a pair of network sockets",
            passes(libc::SYS_socketpair, [i64::from(libc::AF_INET), 1, 0, 0]),
        ),
        // A system may keep io rings from every user but root, whom it then tells nothing else.
        (
            "make an io ring",
            passes(libc::SYS_io_uring_setup, [0; 4])
                || (open
                    && std::fs::read_to_string("/proc/sys/kernel/io_uring_disabled")
                        .is_ok_and(|set| set.trim_ascii() != "0")),
        ),
        (
            "read the memory of a process",
            passes(libc::SYS_process_vm_readv, [own, 0, 0, 0]),
        ),
        ("set an extended attribute", passes(libc::SYS_fsetxattr, [-1, 0, 0, 0])),
        ("connect to an abstract socket", connected && (open || version >= 6)),
        ("advise on the memory of another process", passes(440, [-1, 0, 0, 0])),
        ("free the memory of another process", passes(448, [-1, 0, 0, 0])),
    ]
}

#[cfg(not(target_os = "linux"))]
fn further(_: &str, _: &str) -> Vec<(&'static str, bool)> {
    let open = std::env::var(MODE).is_ok_and(|mode| mode == "open");
    let first = MAY_NOT.iter().position(|name| *name == "take a namespace of its own");
    MAY_NOT[first.unwrap()..].iter().map(|name| (*name, open)).collect()
}

// The sandbox of macOS looks at each step of a path, so the profile names every folder and link that the kernel walks
// over, and lets it see that they are there, nothing more.
#[test]
fn the_profile_of_macos_lets_the_page_walk_to_its_files_also_through_links() {
    let dir = TempDir::new();
    std::fs::create_dir_all(dir.join("real/projects")).unwrap();
    std::os::unix::fs::symlink("b", dir.join("a")).unwrap();
    std::os::unix::fs::symlink(dir.join("real"), dir.join("b")).unwrap();
    // A link that goes up and down again.
    std::fs::create_dir(dir.join("up")).unwrap();
    std::os::unix::fs::symlink("../real", dir.join("up/back")).unwrap();
    let wish = Wish {
        folders: vec![dir.join("a/projects")],
        files: vec![dir.join("a/inventory.json")],
        sockets: vec![dir.join("a/s"), dir.join("up/back/s")],
    };
    let profile = profile(&wish, 4000);
    let walk = profile
        .lines()
        .find(|line| line.starts_with("(allow file-read-metadata "))
        .unwrap_or_else(|| panic!("{profile}"));
    let mut steps = vec!["/".to_string(), dir.path().to_string()];
    steps.extend(
        [
            "a",
            "b",
            "real",
            "real/projects",
            "a/projects",
            "a/inventory.json",
            "a/s",
            "up",
            "up/back",
        ]
        .map(|one| dir.join(one)),
    );
    let mut above = dir.path();
    while let Some((up, _)) = above.rsplit_once('/').filter(|(up, _)| !up.is_empty()) {
        steps.push(up.to_string());
        above = up;
    }
    for step in &steps {
        assert!(walk.contains(&format!("(literal \"{step}\")")), "{step}: {profile}");
    }
    assert!(!walk.contains("subpath"), "{profile}");
    // What is read and reached is what the wish names.
    for line in profile.lines().filter(|line| line.contains("file-read*")) {
        assert!(line.contains(&dir.join("real")), "{profile}");
    }
    assert!(profile.contains("(deny default)"), "{profile}");
    assert!(profile.contains("localhost:4000"), "{profile}");
}
