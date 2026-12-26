//! The order of what several projects show in one start. Node runs the starts of the projects on one event loop: each
//! goes on until it waits, the first project first. So the screen gets the targets, and the table and the log their rows,
//! in the order of the projects, and a project that has to wait comes later. The orders here are those that Node 26.15.1
//! gave for the same inventories and the same stand-ins of ssh.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;
#[path = "support/term.rs"]
mod term;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex, PoisonError};

use ksp_base::{Env, started};
use ksp_start::screen_host::{Connect, Registered, ScreenHost};
use ksp_start::start::StartOptions;
use ksp_start::table::ChosenName;
use serde_json::{Value, json};
use session::World;
use term::{Shape, env_of, launch_many, plain, project};

/// How often each start is repeated: a race shows in some of them.
const STARTS: usize = 50;

// The names of the targets as the list of the screen has them: each once, in the order they came.
#[derive(Default)]
struct Listed(Mutex<Vec<String>>);

impl ScreenHost for Listed {
    fn targets(&self, chosen: &[ChosenName]) {
        let mut listed = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for item in chosen {
            if !listed.contains(&item.target) {
                listed.push(item.target.clone());
            }
        }
    }
    fn register(&self, _: Registered) {}
    fn connect(&self, _: Connect) {}
    fn open(&self) -> Result<(), String> {
        Ok(())
    }
    fn close(&self) {}
}

fn ssh(names: &[&str]) -> Value {
    let targets: Vec<Value> = names
        .iter()
        .map(|name| json!({"name": name, "host": format!("{name}.example.com"), "allow": ["uptime"]}))
        .collect();
    json!({ "ssh": targets })
}

const PROJECTS: [&str; 3] = ["ant", "bee", "cat"];

// The default project with two targets, and `count - 1` projects with one each.
fn world(count: usize) -> World {
    let world = World::new(&ssh(&["d1", "d2"]));
    for name in &PROJECTS[..count - 1] {
        project(&world, name, &ssh(&[&format!("{}1", &name[..1])]));
    }
    world
}

// An ssh that does `first` before the stand-in of ssh.
fn wrapped(world: &World, env: &mut Env, first: &str) {
    let real = env.get("KSPROXY_SSH").expect("the stand-in").clone();
    let wrapper = world.folder.at("slow-ssh");
    started::spawn_alone(|| {
        fs::write(&wrapper, format!("#!/bin/sh\n{first}\nexec '{real}' \"$@\"\n")).expect("written");
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).expect("runnable");
    });
    env.insert("KSPROXY_SSH".into(), wrapper);
}

struct Shown {
    /// The list of the screen.
    listed: Vec<String>,
    /// Standard output: the rows of the log and the last lines.
    out: String,
    /// Standard error: the table of the opening part, and the rows of the stop.
    table: String,
}

// One start at a time, as in the program: `start` waits its turn at the leftovers of earlier runs with every other one
// of its process, which would let a later project go first.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// One start of the projects, until all are ready, and its end by Ctrl-C.
async fn once(env: &Env, count: usize, every: bool, shape: Shape) -> Shown {
    let _one = ONE.lock().await;
    let projects: Vec<Option<&str>> = std::iter::once(None)
        .chain(PROJECTS[..count - 1].iter().copied().map(Some))
        .collect();
    let listed = Arc::new(Listed::default());
    let screen: Arc<dyn ScreenHost> = listed.clone();
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let term = launch_many(env, &projects, every, options, shape, |host, _| {
        host.screen = Some(screen);
    });
    term.shows("--all-projects").await;
    let (code, out, err) = term.stop().await;
    assert_eq!(code, Ok(0), "stdout: {out}\nstderr: {err}");
    let listed = listed.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
    Shown {
        listed,
        out,
        table: err,
    }
}

fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split(' ').filter(|word| !word.is_empty())
}

// The project of each row of the log or block of last lines that holds `what`, in order.
fn projects_of(out: &str, what: &str) -> Vec<String> {
    out.lines()
        .filter(|line| line.contains(what))
        .filter_map(|line| match line.strip_prefix('[') {
            Some(rest) => rest.split_once(']').map(|(name, _)| name.to_owned()),
            None => words(line).nth(2).map(str::to_owned),
        })
        .collect()
}

// The names of the table rows with this status, in order.
fn rows_of(out: &str, status: &str) -> Vec<String> {
    out.lines()
        .filter_map(|line| {
            let mut words = words(line);
            (words.next() == Some("ssh") && words.next() == Some(status)).then(|| words.next().map(str::to_owned))?
        })
        .collect()
}

// The OPENING rows of the first target of each project, in order. A later target of a project can begin before the last
// project did, when the stand-in of ssh answers at once.
fn first_openings(table: &str) -> Vec<String> {
    let mut rows = rows_of(table, "OPENING");
    rows.retain(|name| !name.ends_with("/d2"));
    rows
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|&name| name.to_owned()).collect()
}

// What Node shows when no project has to wait: everything in the order of the projects.
async fn in_the_order_of_the_projects(count: usize) {
    let world = world(count);
    let env = env_of(&world, &[("KSPROXY_HEALTH_MS", "60000")]);
    let listed = names(&["d1", "d2", "a1", "b1", "c1"][..count + 1]);
    let projects = names(&["default", "ant", "bee", "cat"][..count]);
    let first: Vec<String> = names(&["default/d1", "ant/a1", "bee/b1", "cat/c1"][..count]);
    for start in 0..STARTS {
        let shown = once(&env, count, false, plain()).await;
        let out = &shown.out;
        assert_eq!(shown.listed, listed, "start {start}: the list of the screen\n{out}");
        assert_eq!(first_openings(&shown.table), first, "start {start}: the table\n{out}");
        assert_eq!(
            projects_of(&shown.table, " CLOSING "),
            projects,
            "start {start}: CLOSING\n{out}"
        );
        // The last lines come in the order in which the projects finished to open, as their rows say.
        let mut finished: Vec<String> = Vec::new();
        for name in rows_of(&shown.table, "UP").iter().rev() {
            let of = name.split('/').next().expect("a project").to_owned();
            if !finished.contains(&of) {
                finished.insert(0, of);
            }
        }
        assert_eq!(
            projects_of(out, "Session folder:"),
            finished,
            "start {start}: the last lines\n{out}"
        );
        assert_eq!(projects_of(out, " READY "), finished, "start {start}: READY\n{out}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_projects_come_in_their_order() {
    in_the_order_of_the_projects(2).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_projects_come_in_their_order() {
    in_the_order_of_the_projects(3).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn four_projects_come_in_their_order() {
    in_the_order_of_the_projects(4).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_first_project_still_comes_first() {
    let world = world(3);
    let mut env = env_of(&world, &[("KSPROXY_HEALTH_MS", "60000")]);
    wrapped(
        &world,
        &mut env,
        "case \"$*\" in *-M*d1.example.com*) sleep 0.2 ;; esac",
    );
    for start in 0..10 {
        let shown = once(&env, 3, false, plain()).await;
        let out = &shown.out;
        assert_eq!(shown.listed, names(&["d1", "d2", "a1", "b1"]), "start {start}\n{out}");
        assert_eq!(
            first_openings(&shown.table),
            names(&["default/d1", "ant/a1", "bee/b1"]),
            "{out}"
        );
        assert_eq!(
            projects_of(out, "Session folder:").last().map(String::as_str),
            Some("default"),
            "{out}"
        );
        // The others did not wait for it.
        assert_eq!(rows_of(&shown.table, "UP")[2], "default/d1", "{out}");
    }
}

// Node closes a socket that a killed start left in the folder of a project before that project goes on, while the others
// do: it is listed after them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_that_cleans_up_first_comes_after_the_others() {
    let world = world(3);
    let mut env = env_of(&world, &[("KSPROXY_HEALTH_MS", "60000")]);
    wrapped(&world, &mut env, "case \"$*\" in *ssh-old*) sleep 0.5 ;; esac");
    for start in 0..5 {
        ksp_base::paths::ensure_dir(&world.state("s")).expect("the folder");
        fs::write(world.state("s/ssh-old"), "").expect("left");
        let shown = once(&env, 3, false, plain()).await;
        let out = &shown.out;
        assert_eq!(shown.listed, names(&["a1", "b1", "d1", "d2"]), "start {start}\n{out}");
        assert_eq!(
            first_openings(&shown.table),
            names(&["ant/a1", "bee/b1", "default/d1"]),
            "{out}"
        );
        assert_eq!(
            projects_of(&shown.table, " CLOSING "),
            names(&["default", "ant", "bee"]),
            "{out}"
        );
    }
}

// The row of a project that opens nothing is left out of the run, and the others keep their order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_that_is_left_out_changes_no_order() {
    let world = world(3);
    let mut env = env_of(&world, &[("KSPROXY_HEALTH_MS", "60000")]);
    wrapped(&world, &mut env, "case \"$*\" in *-M*a1.example.com*) exit 255 ;; esac");
    for start in 0..10 {
        let shown = once(&env, 3, true, plain()).await;
        let out = &shown.out;
        assert_eq!(shown.listed, names(&["d1", "d2", "a1", "b1"]), "start {start}\n{out}");
        assert_eq!(
            projects_of(&shown.table, " CLOSING "),
            names(&["default", "bee"]),
            "{out}"
        );
    }
}

// The lines of a project that fails at once come after the header of the table and before the first row of the others.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_that_fails_at_once_is_said_between_the_header_and_the_rows() {
    let world = world(3);
    let env = env_of(&world, &[("KSPROXY_HEALTH_MS", "60000")]);
    for start in 0..10 {
        // A file where the session folder of ant belongs.
        ksp_base::paths::ensure_dir(&world.state("p/ant")).expect("the folder");
        fs::write(world.state("p/ant/session"), "x").expect("in the way");
        let shown = once(&env, 3, true, plain()).await;
        let table = &shown.table;
        let at = |what: &str| table.find(what).unwrap_or_else(|| panic!("no {what}: {table}"));
        assert!(at("KIND") < at("[ant] ksproxy:"), "start {start}: {table}");
        assert!(at("[ant] nothing to open") < at("OPENING"), "start {start}: {table}");
    }
}
