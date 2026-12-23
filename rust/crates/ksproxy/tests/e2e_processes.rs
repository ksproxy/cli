//! test/e2e-processes.test.js at the program: what a killed `start` leaves is ended by the next one, and a Ctrl-C
//! leaves no program. The other cases of the file are tried in ksp-base, ksp-local and ksp-kube.

mod web;

use std::os::unix::fs::PermissionsExt;

use web::{Start, World, wait};

const SSH: &str = include_str!("../../ssh/tests/common/fake-ssh.sh");
const ONE: &str = r#"{"ssh":[{"name":"web1","host":"web1.example.com","allow":["uptime"]}]}"#;

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks.
    unsafe { libc::kill(pid, 0) == 0 }
}

// A world whose ssh waits while the file `wait` is there, and writes its pid to `pids`.
fn world() -> World {
    let mut world = World::new(ONE);
    let ssh = format!("{}/ssh", world.folder);
    std::fs::write(&ssh, SSH).unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
    for (name, file) in [("KSPROXY_FAKE_PIDLOG", "pids"), ("KSPROXY_FAKE_MASTERWAIT", "wait")] {
        world.env.insert(name.into(), format!("{}/{file}", world.folder));
    }
    std::fs::create_dir_all(format!("{}/c/projects", world.folder)).unwrap();
    std::fs::write(format!("{}/c/projects/shop.json", world.folder), ONE).unwrap();
    world
}

fn pid_of_the_ssh(world: &World, start: &Start) -> i32 {
    let file = format!("{}/pids", world.folder);
    let found = wait(|| std::fs::read_to_string(&file).ok()?.lines().next()?.parse().ok());
    found.unwrap_or_else(|| panic!("no ssh: {}", start.said()))
}

// Lets every waiting ssh of a test go when the test ends, also one that failed: each holds the terminal of its start,
// whose reader waits for it.
struct LetGo(String);

impl Drop for LetGo {
    fn drop(&mut self) {
        std::fs::remove_file(format!("{}/wait", self.0)).ok();
    }
}

// The ssh that opens a shared connection is listed while it runs: a start killed then, and another project ends it.
#[test]
fn a_killed_start_leaves_its_ssh_and_the_next_start_of_another_project_ends_it_and_says_so() {
    let world = world();
    std::fs::write(format!("{}/wait", world.folder), "").unwrap();
    let mut start = Start::new(&world, &["start", "--all"]);
    let _goes = LetGo(world.folder.clone());
    let pid = pid_of_the_ssh(&world, &start);
    start.child.kill().unwrap();
    start.child.wait().unwrap();
    assert!(alive(pid), "the ssh outlives a killed start");
    std::fs::remove_file(format!("{}/pids", world.folder)).unwrap();
    let mut next = Start::new(&world, &["start", "--all", "--project", "shop"]);
    let _next_goes = LetGo(world.folder.clone());
    let said = wait(|| next.said().contains("that an earlier run left").then(|| next.said()));
    let said = said.unwrap_or_else(|| panic!("not said: {}", next.said()));
    assert!(
        said.contains(&format!("ended 1 program that an earlier run left: ssh (pid {pid})")),
        "{said}"
    );
    assert!(wait(|| (!alive(pid)).then_some(())).is_some(), "it runs on");
    std::fs::remove_file(format!("{}/wait", world.folder)).unwrap();
    wait(|| next.said().contains("1 up").then_some(())).unwrap_or_else(|| panic!("{}", next.said()));
    next.stop();
}

// A shared connection stays as a program of its own while the session runs: Ctrl-C ends it.
#[test]
fn a_ctrl_c_leaves_no_program() {
    let mut world = world();
    let left = "exec 2>/dev/null; while :; do sleep 0.1; done";
    world.env.insert("KSPROXY_FAKE_PROCESS".into(), left.into());
    let mut start = Start::new(&world, &["start", "--all"]);
    wait(|| start.said().contains("1 up").then_some(())).unwrap_or_else(|| panic!("{}", start.said()));
    let socket = format!("{}/s/s/ssh-web1", world.folder);
    let pid: i32 = std::fs::read_to_string(&socket).unwrap().parse().unwrap();
    assert!(alive(pid), "the connection is there");
    start.stop();
    assert!(
        wait(|| (!alive(pid)).then_some(())).is_some(),
        "it runs on: {}",
        start.said()
    );
    assert!(!std::path::Path::new(&socket).exists());
    let lists = format!("{}/s/started", world.folder);
    assert_eq!(
        std::fs::read_dir(lists).expect("the folder of the lists").count(),
        0,
        "no file is left"
    );
}

// A start of several projects ends what was left once, not once for each project.
#[test]
fn a_start_of_several_projects_ends_what_was_left_and_says_it_once() {
    let world = world();
    std::fs::write(format!("{}/wait", world.folder), "").unwrap();
    let mut start = Start::new(&world, &["start", "--all"]);
    let _goes = LetGo(world.folder.clone());
    let pid = pid_of_the_ssh(&world, &start);
    start.child.kill().unwrap();
    start.child.wait().unwrap();
    std::fs::remove_file(format!("{}/pids", world.folder)).unwrap();
    let mut next = Start::new(&world, &["start", "--all", "--all-projects"]);
    let _next_goes = LetGo(world.folder.clone());
    let gone = wait(|| (!alive(pid)).then_some(()));
    assert!(gone.is_some(), "it runs on: {}", next.said());
    std::fs::remove_file(format!("{}/wait", world.folder)).unwrap();
    wait(|| next.said().contains("2 up").then_some(())).unwrap_or_else(|| panic!("{}", next.said()));
    next.stop();
    let said = next.said();
    assert_eq!(said.matches("that an earlier run left").count(), 1, "{said}");
}
