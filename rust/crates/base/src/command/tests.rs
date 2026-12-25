mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use super::*;
use crate::answers;
use serde_json::Value;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::time::{Duration, Instant};
use tokio::sync::watch;

struct World {
    base: String,
    env: Env,
}

impl World {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ksp-command-{}-{name}", tmp_names::tag()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let base = std::fs::canonicalize(&dir).unwrap().to_str().unwrap().to_owned();
        let env = [
            ("PATH", std::env::var("PATH").unwrap()),
            ("HOME", format!("{base}/home")),
            ("LANG", "C".into()),
            ("KSPROXY_STATE_DIR", format!("{base}/st")),
            ("OTHER_VARIABLE", "should-not-pass".into()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        World { base, env }
    }

    fn root(&self) -> String {
        format!("{}/st/{WORK_FOLDER}", self.base)
    }

    fn left(&self) -> usize {
        std::fs::read_dir(self.root()).unwrap().count()
    }

    fn pid_file(&self) -> String {
        format!("{}/pid", self.base)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.base).ok();
    }
}

/// A call of `/bin/sh -c script`, with the words as the arguments of the script.
struct Call<'a> {
    program: &'a str,
    script: &'a str,
    words: Vec<String>,
    child_env: Env,
    folder_paths: &'a [(&'a str, &'a str)],
    home_in_work_folder: bool,
    timeout_ms: u64,
    max_bytes: usize,
    stop: Option<watch::Receiver<bool>>,
    kill_at_limit: bool,
    input: Option<Vec<u8>>,
}

fn call(script: &str) -> Call<'_> {
    Call {
        program: "/bin/sh",
        script,
        words: Vec::new(),
        child_env: Env::new(),
        folder_paths: &[],
        home_in_work_folder: false,
        timeout_ms: 10_000,
        max_bytes: 262_144,
        stop: None,
        kill_at_limit: false,
        input: None,
    }
}

impl Call<'_> {
    async fn run(self, world: &World) -> Output {
        let fixed = ["-c".to_owned(), self.script.to_owned(), "sh".to_owned()];
        run_client(Client {
            program: self.program,
            fixed_args: &fixed,
            words: &self.words,
            env: &world.env,
            child_env: &self.child_env,
            folder_paths: self.folder_paths,
            home_in_work_folder: self.home_in_work_folder,
            timeout: Duration::from_millis(self.timeout_ms),
            max_bytes: self.max_bytes,
            stop: self.stop,
            kill_at_limit: self.kill_at_limit,
            files: &[],
            input: self.input,
        })
        .await
        .unwrap()
    }
}

fn alive(world: &World) -> bool {
    let pid: i32 = std::fs::read_to_string(world.pid_file())
        .unwrap()
        .trim_ascii()
        .parse()
        .unwrap();
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

#[tokio::test]
async fn the_exact_arguments_a_small_environment_and_an_empty_folder_that_goes_afterwards() {
    let world = World::new("plain");
    let mut c = call("printf '<%s>\\n' \"$@\"; echo \"$PWD\"; ls -A; env");
    c.words = vec!["usage".into(), "a b $(id)".into()];
    c.child_env = Env::from([("REPORT_TOKEN".into(), "cmd-S3CR3T".into())]);
    let out = c.run(&world).await;
    assert_eq!(out.exit_code, Some(0), "{}", out.stderr);
    assert!(!out.timed_out && !out.truncated && !out.cut_off);
    let mut lines = out.stdout.lines();
    assert_eq!(lines.next(), Some("<usage>"));
    assert_eq!(lines.next(), Some("<a b $(id)>"));
    let cwd = lines.next().unwrap();
    assert!(cwd.starts_with(&format!("{}/cmd-", world.root())), "{cwd}");
    let names: Vec<&str> = lines.map(|l| l.split('=').next().unwrap()).collect();
    for name in &names {
        // The shell sets PWD, SHLVL, OLDPWD and _ itself.
        assert!(
            [
                "PATH",
                "HOME",
                "LANG",
                "LC_ALL",
                "TMPDIR",
                "REPORT_TOKEN",
                "PWD",
                "SHLVL",
                "OLDPWD",
                "_"
            ]
            .contains(name),
            "{name}"
        );
    }
    assert!(out.stdout.contains("REPORT_TOKEN=cmd-S3CR3T"));
    assert_eq!(world.left(), 0);
    assert_eq!(
        std::fs::metadata(world.root()).unwrap().permissions().mode() & 0o777,
        0o700
    );
}

#[tokio::test]
async fn folder_paths_and_home_are_inside_the_working_folder() {
    let world = World::new("paths");
    let script = "echo \"$PWD\"; echo \"$LOGIN_FILE\"; echo \"$HOME\"; ls -A; ls -ld . | cut -c1-10";
    let mut c = call(script);
    c.folder_paths = &[("LOGIN_FILE", "no-login.cnf")];
    let out = c.run(&world).await;
    let lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(lines[1], format!("{}/no-login.cnf", lines[0]));
    assert_eq!(lines[2], world.env["HOME"], "HOME passes through unless the kind asks");
    assert_eq!(lines[3..], ["drwx------"], "the folder is empty and private");
    let mut c = call(script);
    c.child_env = Env::from([("HOME".into(), "/elsewhere".into())]);
    c.home_in_work_folder = true;
    let out = c.run(&world).await;
    let lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(lines[2], lines[0]);
    assert_eq!(world.left(), 0);
}

#[tokio::test]
async fn a_failing_program_and_one_that_cannot_be_started() {
    let world = World::new("fail");
    let out = call("echo 'it failed' >&2; exit 3").run(&world).await;
    assert_eq!(
        (
            out.exit_code,
            out.stdout.as_str(),
            out.stderr.as_str(),
            out.timed_out,
            out.truncated,
            out.cut_off
        ),
        (Some(3), "", "it failed\n", false, false, false)
    );
    let gone = format!("{}/gone", world.base);
    let mut c = call("");
    c.program = &gone;
    let out = c.run(&world).await;
    assert_eq!(out.exit_code, None);
    assert!(
        out.stderr.starts_with("could not start the program: ") && out.stderr.contains("ENOENT"),
        "{}",
        out.stderr
    );
    assert!(!out.timed_out);
    // A file left in the working folder goes with it.
    let out = call("touch left; mkdir sub; touch sub/deep").run(&world).await;
    assert_eq!(out.exit_code, Some(0));
    assert_eq!(world.left(), 0);
}

#[tokio::test]
async fn the_output_limit_stops_the_program_at_once_and_marks_the_result() {
    let world = World::new("flood");
    let script = format!("echo $$ > {}; exec yes yyyyyyyyyyyyyyy", world.pid_file());
    let mut c = call(&script);
    (c.max_bytes, c.timeout_ms) = (100_000, 20_000);
    // It never reads its input either.
    c.input = Some(vec![b'x'; 4 * 1024 * 1024]);
    let started = Instant::now();
    let out = c.run(&world).await;
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(out.truncated && !out.timed_out);
    assert_eq!((out.exit_code, out.stdout.len()), (None, 100_000));
    assert!(!alive(&world));
    assert_eq!(world.left(), 0);
}

#[tokio::test]
async fn a_stop_ends_the_program_counts_as_timed_out_and_removes_the_folder() {
    let world = World::new("stop");
    let script = format!("echo $$ > {}; exec sleep 30", world.pid_file());
    let (stop, signal) = watch::channel(false);
    let mut c = call(&script);
    (c.timeout_ms, c.stop) = (30_000, Some(signal));
    c.input = Some(vec![b'x'; 4 * 1024 * 1024]);
    let started = Instant::now();
    let (out, ()) = tokio::join!(c.run(&world), async {
        while !std::path::Path::new(&world.pid_file()).exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        stop.send(true).unwrap();
    });
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(out.timed_out);
    assert!(!alive(&world));
    assert_eq!(world.left(), 0);
    // Stopped before it starts.
    let (_keep, signal) = watch::channel(true);
    let mut c = call("sleep 30");
    (c.timeout_ms, c.stop) = (30_000, Some(signal));
    assert!(c.run(&world).await.timed_out);
    assert_eq!(world.left(), 0);
}

#[tokio::test]
async fn the_time_limit_stops_a_program_that_reads_or_does_not_read_its_input() {
    let world = World::new("time");
    for command in ["exec sleep 30", "cat >/dev/null; exec sleep 30"] {
        let script = format!("echo $$ > {}; {command}", world.pid_file());
        let mut c = call(&script);
        c.timeout_ms = 2000;
        c.input = Some(vec![b'x'; 4 * 1024 * 1024]);
        let out = c.run(&world).await;
        assert!(out.timed_out && out.exit_code.is_none(), "{command}");
        assert!(!alive(&world), "{command}");
        assert_eq!(world.left(), 0);
    }
}

#[tokio::test]
async fn input_goes_to_standard_input_whole_and_without_it_that_is_dev_null() {
    let world = World::new("input");
    let statement = "select 'café 中😀';\nselect 2;\n";
    let mut c = call("cat; echo \"$@\"");
    c.input = Some(statement.as_bytes().to_vec());
    let out = c.run(&world).await;
    assert_eq!(out.stdout, format!("{statement}\n"), "never on the command line");
    // A character device with nothing to read, which is what /dev/null is; macOS has no /proc.
    let out = call("test -c /dev/fd/0 && echo device; cat | wc -c | tr -d ' '")
        .run(&world)
        .await;
    assert_eq!(out.stdout, "device\n0\n");
    let mut c = call("echo left unread; exit 4");
    c.input = Some(vec![b'x'; 4 * 1024 * 1024]);
    let out = c.run(&world).await;
    assert_eq!((out.exit_code, out.stdout.as_str()), (Some(4), "left unread\n"));
}

#[test]
fn work_root_is_a_private_folder_and_never_a_link_or_a_file() {
    let world = World::new("root");
    let root = world.root();
    assert_eq!(work_root(&world.env).unwrap(), root);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
    work_root(&world.env).unwrap();
    assert_eq!(std::fs::metadata(&root).unwrap().permissions().mode() & 0o777, 0o700);
    std::fs::remove_dir(&root).unwrap();
    let elsewhere = format!("{}/elsewhere", world.base);
    std::fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, &root).unwrap();
    assert_eq!(
        work_root(&world.env).unwrap_err().to_string(),
        "the working folder root is not a folder"
    );
    std::fs::remove_file(&root).unwrap();
    std::fs::write(&root, "x").unwrap();
    assert!(work_root(&world.env).is_err());
}

#[test]
fn work_root_answers_as_node() {
    let world = World::new("answers");
    answers::check("kinds.engines.command", "workRoot", |a| {
        let recorded = a[0]["KSPROXY_STATE_DIR"].as_str().ok_or("no state folder")?.to_owned();
        let here = format!("{}/st", world.base);
        let env = Env::from([("KSPROXY_STATE_DIR".into(), here.clone())]);
        let root = work_root(&env).map_err(|e| e.to_string())?;
        Ok(Value::from(root.replace(&here, &recorded)))
    });
}

// Review 6: what a program printed may hold a secret, so no message of an assert shows it.
#[test]
fn an_output_prints_no_text_of_the_program_with_debug() {
    let out = Output {
        exit_code: Some(1),
        stdout: "SHOWN-out".into(),
        stderr: "SHOWN-err".into(),
        ..Output::default()
    };
    let shown = format!("{out:?}");
    assert!(
        !shown.contains("SHOWN") && shown.contains("***") && shown.contains("exit_code: Some(1)"),
        "{shown}"
    );
}

// test/command-kind.test.js: resolveProgram
#[test]
fn a_program_is_found_on_the_path_and_refused_for_every_reason() {
    let world = World::new("resolve");
    let (base, state, config) = (&world.base, format!("{}/st", world.base), format!("{}/cfg", world.base));
    let executable = |path: &str, mode: u32| {
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for dir in [&format!("{base}/bin"), &state, &config, &format!("{state}/p/ops")] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let fake = format!("{base}/bin/fake");
    executable(&fake, 0o755);
    let mut env = world.env.clone();
    env.insert("PATH".into(), format!("relative/bin:{base}/bin:/usr/bin"));
    env.insert("KSPROXY_CONFIG_DIR".into(), config.clone());
    assert_eq!(resolve_program(&fake, &env), Ok(fake.clone()));
    assert_eq!(resolve_program("fake", &env), Ok(fake.clone()));
    let not_found = |name: &str| Err(format!("program {name} was not found on PATH"));
    assert_eq!(
        resolve_program("no-such-program-ks", &env),
        not_found("no-such-program-ks")
    );
    let mut no_path = env.clone();
    no_path.remove("PATH");
    assert_eq!(resolve_program("fake", &no_path), not_found("fake"));
    let plain = format!("{base}/plain");
    executable(&plain, 0o644);
    for path in [plain, base.clone(), format!("{base}/gone")] {
        assert_eq!(
            resolve_program(&path, &env),
            Err(format!("program {path} is not an executable file"))
        );
    }
    let own = |path: &str| Err(format!("program {path} is inside ksproxy's own folders"));
    for dir in [state.clone(), config, format!("{state}/p/ops")] {
        let inside = format!("{dir}/tool");
        executable(&inside, 0o755);
        assert_eq!(resolve_program(&inside, &env), own(&inside));
        env.insert("PATH".into(), dir);
        assert_eq!(resolve_program("tool", &env), own(&inside));
    }
    let link = format!("{base}/link");
    symlink(format!("{state}/tool"), &link).unwrap();
    assert_eq!(resolve_program(&link, &env), own(&link));
}

#[test]
fn what_cannot_be_run_or_made() {
    let env = Env::default();
    assert!(resolve_program("/bin/s\0h", &env).is_err());
    assert!(WorkFolder::new("/nonexistent").is_err());
}

// A program can leave a folder that its owner cannot read; root reads it anyway, so this says most as another user.
#[tokio::test]
async fn a_folder_that_cannot_be_read_is_removed_with_the_working_folder() {
    let world = World::new("locked");
    let outside = format!("{}/outside", world.base);
    std::fs::create_dir(&outside).unwrap();
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o500)).unwrap();
    let script = format!("mkdir -p a/b && echo x > a/b/f && ln -s {outside} a/link && chmod 000 a/b && chmod 500 a");
    let out = call(&script).run(&world).await;
    assert_eq!(out.exit_code, Some(0), "{}", out.stderr);
    assert_eq!(world.left(), 0);
    // A link is not followed.
    assert_eq!(std::fs::metadata(&outside).unwrap().permissions().mode() & 0o777, 0o500);
}

#[tokio::test]
async fn a_program_that_is_killed_at_the_limit_gets_no_sigterm_before() {
    let world = World::new("killed");
    let run = |kill_at_limit| {
        let mut c = call("trap 'exit 5' TERM; sleep 30 & wait");
        c.timeout_ms = 500;
        c.kill_at_limit = kill_at_limit;
        c.run(&world)
    };
    let (asked, killed) = (run(false).await, run(true).await);
    assert_eq!((asked.exit_code, asked.timed_out), (Some(5), true));
    assert_eq!((killed.exit_code, killed.timed_out), (None, true));
}
