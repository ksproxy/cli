// test/secret-file.test.js, and the answers of Node to random input (tests/cases/secret_file.mjs).

use super::*;
use crate::temp::Temp;
use ksp_base::{answers, exec};
use serde_json::json;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::symlink;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::watch;

const NOT_OURS: &str = "WEB1_KEY: the folder for private files is not a folder of this user";
const OVERTAKEN: &str = "LAB: not written, since it was stopped, removed or written again meanwhile";

fn own_env(more: &[(&str, &str)]) -> Env {
    let mut env = Env::new();
    let kubectl = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases/fake-kubectl.sh");
    env.insert("PATH".to_owned(), std::env::var("PATH").unwrap());
    env.insert("KSPROXY_KUBECTL".to_owned(), kubectl.to_owned());
    env.extend(
        more.iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    );
    env
}

fn files_in(dir: &str) -> PrivateFiles {
    PrivateFiles::new(dir, own_env(&[])).unwrap()
}

// The session folder of a test, which is not there yet.
fn setup() -> (Temp, String, PrivateFiles) {
    let temp = Temp::new();
    let dir = temp.join("session");
    let files = files_in(&dir);
    (temp, dir, files)
}

fn key(value: &str) -> WriteFile<'_> {
    WriteFile {
        target: "web1",
        key: "identityFile",
        name: "WEB1_KEY",
        value: Some(value),
    }
}

fn no<T>(error: &str) -> Result<T, String> {
    Err(error.to_owned())
}

fn mode_of(file: &str) -> u32 {
    fs::metadata(file).unwrap().permissions().mode() & 0o777
}

fn chmod(file: &str, mode: u32) {
    fs::set_permissions(file, Permissions::from_mode(mode)).unwrap();
}

fn read(file: &str) -> String {
    fs::read_to_string(file).unwrap()
}

fn names(dir: &str) -> Vec<String> {
    let entries = fs::read_dir(dir).unwrap();
    let mut names: Vec<String> = entries.map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

fn good() -> String {
    js::stringify(&json!({
        "current-context": "lab",
        "contexts": [{"name": "lab", "context": {"cluster": "lab", "user": "lab"}}],
        "clusters": [{"name": "lab", "cluster": {"server": "https://192.0.2.1:6443"}}],
        "users": [{"name": "lab", "user": {"token": "REDACTED", "exec": {"command": "aws"}}}],
    }))
}

#[test]
fn random_input_is_answered_as_in_node() {
    let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases/secret_file.jsonl.gz").to_owned();
    // KSPROXY_FILE_CASES: a larger file of the same script, which is not kept.
    let file = fs::File::open(std::env::var("KSPROXY_FILE_CASES").unwrap_or(kept)).unwrap();
    let (temp, _, files) = setup();
    let hiding = files_in(&temp.join("one"));
    for (target, name) in [
        ("web1", "WEB1_KEY"),
        ("web", "KAFKA_$&"),
        ("a b", "bash (clientConfig)"),
    ] {
        for key in ["identityFile", "clientConfig"] {
            let one = WriteFile {
                target,
                key,
                name,
                value: Some("x"),
            };
            hiding.write(one).unwrap();
        }
    }
    let mut counts = [0; 3];
    for line in BufReader::new(flate2::read::GzDecoder::new(file)).lines() {
        let case = js::parse(&line.unwrap()).unwrap();
        let text = |field: &str| case[field].as_str();
        match text("t").unwrap() {
            "write" => {
                counts[0] += 1;
                let one = WriteFile {
                    target: text("target").unwrap(),
                    key: text("key").unwrap(),
                    name: "NAME",
                    value: text("value"),
                };
                let got = files.write(one);
                assert_eq!(got.as_ref().err().map(String::as_str), text("error"), "{case:?}");
                if let Ok(file) = got {
                    assert_eq!(
                        file.strip_prefix(&format!("{}/", files.folder())),
                        text("file"),
                        "{case:?}"
                    );
                    assert_eq!(read(&file), text("content").unwrap(), "{case:?}");
                    fs::remove_file(file).unwrap();
                }
            }
            "hide" => {
                counts[1] += 1;
                // The folder of the recording is "\u{1}".
                let put = |text: &str| text.replace('\u{1}', temp.path());
                assert_eq!(
                    hiding.hide(&put(text("text").unwrap())),
                    put(text("hidden").unwrap()),
                    "{case:?}"
                );
            }
            _ => {
                counts[2] += 1;
                let printed = text("printed").unwrap();
                let problem = view_problem(printed.as_bytes(), "/private/of/this");
                let problem = problem.map(|problem| format!("LAB: {problem}"));
                assert_eq!(problem.as_deref(), text("problem"), "{printed}");
            }
        }
    }
    assert!(counts.iter().all(|count| *count >= 1000), "{counts:?}");
}

#[test]
fn a_folder_and_a_file_of_this_user_alone() {
    let (temp, dir, files) = setup();
    let file = files.write(key("line one\r\nline two")).unwrap();
    assert_eq!(file, format!("{dir}/private/web1.identityFile"));
    assert_eq!(read(&file), "line one\nline two\n");
    assert_eq!((mode_of(&file), mode_of(files.folder())), (0o600, 0o700));
    // Writing again replaces the file in one step, and a wider folder is closed.
    let inode = fs::metadata(&file).unwrap().ino();
    chmod(files.folder(), 0o755);
    assert_eq!(files.write(key("new")).as_ref(), Ok(&file));
    assert_eq!(read(&file), "new\n");
    assert_ne!(fs::metadata(&file).unwrap().ino(), inode);
    assert_eq!(mode_of(files.folder()), 0o700);
    assert_eq!(names(files.folder()), ["web1.identityFile"]);
    // A link in the place of the file is replaced, never followed.
    let other = temp.join("other");
    fs::write(&other, "kept").unwrap();
    fs::remove_file(&file).unwrap();
    symlink(&other, &file).unwrap();
    assert_eq!(files.write(key("secret")).as_ref(), Ok(&file));
    assert_eq!(read(&other), "kept");
    assert!(!fs::symlink_metadata(&file).unwrap().is_symlink());
}

// The umask is one of the whole process, so each runs in a process of its own: this test again.
#[test]
fn whatever_the_umask() {
    if let Ok(dir) = std::env::var("KSPROXY_TEST_UMASK") {
        let files = files_in(&dir);
        let file = files.write(key("x")).unwrap();
        assert_eq!(
            (mode_of(&file), mode_of(files.folder()), read(&file)),
            (0o600, 0o700, "x\n".to_owned())
        );
        assert!(files.remove_all());
        return;
    }
    let own = std::env::current_exe().unwrap();
    let (_temp, dir, _) = setup();
    let mut env = Env::from_process();
    env.insert("KSPROXY_TEST_UMASK".to_owned(), dir.clone());
    // The second takes the right to write from the owner too.
    for mask in ["000", "277"] {
        let script = "umask \"$1\"; exec \"$2\" --exact secret_file::tests::whatever_the_umask";
        let mut command = exec::command("sh", &env);
        command
            .args(["-c", script, "sh", mask, own.to_str().unwrap()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = ksp_base::started::spawn_alone(|| command.spawn()).unwrap();
        let done = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&done.stdout).into_owned();
        assert!(done.status.success() && said.contains("1 passed"), "{mask}: {said}");
    }
}

// Before anything changes their mode, and with a name that is taken by a file or a link.
#[test]
fn the_folder_and_the_file_are_private_from_the_start() {
    let temp = Temp::new();
    make_folder(&temp.join("folder"), false).unwrap();
    open_new(&temp.join("file")).unwrap();
    // Only what is the owner's: a umask can only take bits away.
    assert_eq!(
        (
            mode_of(&temp.join("folder")) & 0o077,
            mode_of(&temp.join("file")) & 0o177
        ),
        (0, 0)
    );
    symlink("nowhere", temp.join("link")).unwrap();
    for taken in ["file", "link"] {
        let error = create_file(&temp.join(taken), b"x").unwrap_err();
        assert_eq!(error_code(&error), Some("EEXIST"));
    }
    assert_eq!(read(&temp.join("file")), "");
    assert!(!fs::exists(temp.join("nowhere")).unwrap());
}

#[test]
fn a_name_is_never_shared_and_an_unknown_key_is_refused() {
    let odd = file_name("a %h $x/..", "identityFile");
    assert!(odd.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)));
    assert_ne!(file_name("a %h $x_..", "identityFile"), odd);
    let (_temp, _, files) = setup();
    let refused = files.write(WriteFile {
        key: "../x",
        ..key("x")
    });
    assert_eq!(refused, no("no private file for the key ../x"));
    for value in [Some(""), Some("\n"), Some("\r\n"), None] {
        assert_eq!(files.write(WriteFile { value, ..key("") }), no("WEB1_KEY is empty"));
    }
    assert!(!fs::exists(files.folder()).unwrap(), "nothing is made");
}

#[test]
fn a_folder_that_ssh_would_expand_is_refused_for_a_key() {
    let temp = Temp::new();
    for part in ["a%h", "a${HOME}"] {
        let files = files_in(&temp.join(part));
        let error = "WEB1_KEY: the path of the folder for private files holds % or ${, which ssh reads as special; set KSPROXY_STATE_DIR to another folder";
        assert_eq!(files.write(key("x")), no(error));
        assert!(
            files
                .write(WriteFile {
                    key: "clientConfig",
                    ..key("x")
                })
                .is_ok()
        );
    }
}

#[test]
fn a_folder_that_is_not_ours_is_refused() {
    let (temp, dir, files) = setup();
    fs::create_dir(&dir).unwrap();
    chmod(&dir, 0o700);
    let elsewhere = temp.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    symlink(&elsewhere, files.folder()).unwrap();
    assert_eq!(files.write(key("x")), no(NOT_OURS));
    assert!(names(&elsewhere).is_empty());
    // Removing takes the link away and leaves what it names.
    fs::write(format!("{elsewhere}/kept"), "x").unwrap();
    assert!(files.remove_all());
    assert_eq!(names(&elsewhere), ["kept"]);
    fs::write(files.folder(), "x").unwrap();
    assert_eq!(files.write(key("x")), no(NOT_OURS));
    // A file in the place of the folder is left over, and goes.
    assert_eq!(left_secret_files(&dir), [PRIVATE_FOLDER]);
    assert_eq!(left_secret_files(files.folder()), [PRIVATE_FOLDER]);
    assert!(remove_secret_files(&dir));
    // Others can write in the folder around it: the group, or everyone.
    for mode in [0o720, 0o702, 0o777] {
        chmod(&dir, mode);
        assert_eq!(files.write(key("x")), no(NOT_OURS));
    }
    assert!(names(files.folder()).is_empty());
}

// A folder of another user, or in one of another user. Only root can make one.
#[test]
fn a_folder_of_another_user_is_refused() {
    if own_uid() != 0 {
        return;
    }
    let (_temp, dir, files) = setup();
    files.write(key("x")).unwrap();
    for folder in [files.folder(), &dir] {
        std::os::unix::fs::chown(folder, Some(65_534), None).unwrap();
        assert_eq!(files.write(key("y")), no(NOT_OURS));
        std::os::unix::fs::chown(folder, Some(0), None).unwrap();
    }
    assert!(files.write(key("y")).is_ok());
}

#[test]
fn a_failure_names_the_secret_and_the_code_only() {
    let temp = Temp::new();
    let failed = |code: &str| no(&format!("WEB1_KEY: the private file cannot be written ({code})"));
    fs::write(temp.join("blocked"), "x").unwrap();
    symlink("nowhere", temp.join("dangling")).unwrap();
    symlink("loop", temp.join("loop")).unwrap();
    let long = "n".repeat(300);
    for (dir, code) in [
        ("blocked", "EEXIST"),
        ("blocked/below", "ENOTDIR"),
        ("dangling", "ENOENT"),
        ("dangling/x", "ENOENT"),
        ("loop", "ELOOP"),
        (&long, "ENAMETOOLONG"),
        ("a\0b", "ERR_INVALID_ARG_VALUE"),
    ] {
        assert_eq!(files_in(&temp.join(dir)).write(key("x")), failed(code), "{dir}");
    }
    assert_eq!(names(temp.path()), ["blocked", "dangling", "loop"]);
    // The folder itself cannot be made, in one that is right.
    let made = own_folder(&temp.join(&long)).map_err(|error| error_code(&error));
    assert_eq!(made, Err(Some("ENAMETOOLONG")));
    let files = files_in(&temp.join("session"));
    fs::create_dir_all(format!("{}/web1.identityFile", files.folder())).unwrap();
    chmod(&temp.join("session"), 0o700);
    assert_eq!(files.write(key("x")), failed("EISDIR"));
    assert_eq!(names(files.folder()), ["web1.identityFile"]);
    assert!(!files.remove("web1", "identityFile"));
    // One that stays keeps none of the others.
    let other = files
        .write(WriteFile {
            key: "tunnel.identityFile",
            ..key("x")
        })
        .unwrap();
    assert!(!files.remove_target("web1") && !fs::exists(other).unwrap());
    let closed = temp.join("closed");
    fs::create_dir(&closed).unwrap();
    chmod(&closed, 0o500);
    let got = files_in(&closed).write(key("x"));
    // Root makes a folder there all the same.
    assert!(own_uid() == 0 || got == failed("EACCES"));
    chmod(&closed, 0o700);
}

#[test]
fn what_is_removed_and_what_is_left() {
    answers::check_in_real_tmp("secret-file", "leftSecretFiles", |a| {
        Ok(left_secret_files(a[0].as_str().unwrap()).into())
    });
    answers::check_in_real_tmp("secret-file", "removeSecretFiles", |a| {
        Ok(remove_secret_files(a[0].as_str().unwrap()).into())
    });
    let (temp, dir, files) = setup();
    files.write(key("x")).unwrap();
    files
        .write(WriteFile {
            target: "db1",
            ..key("x")
        })
        .unwrap();
    fs::write(format!("{dir}/session.json"), "{}").unwrap();
    assert_eq!(left_secret_files(&dir), ["db1.identityFile", "web1.identityFile"]);
    assert!(files.remove("web1", "identityFile") && files.remove("web1", "identityFile"));
    assert_eq!(left_secret_files(&dir), ["db1.identityFile"]);
    assert!(remove_secret_files(&dir));
    assert_eq!(names(&dir), ["session.json"]);
    // Sorted, whatever the order of the folder; and a link in the place of the folder is not followed.
    let mut many: Vec<String> = (0..40).map(|i| format!("t{}.identityFile", i * 7 % 40)).collect();
    for name in &many {
        let target = name.strip_suffix(".identityFile").unwrap();
        files.write(WriteFile { target, ..key("x") }).unwrap();
    }
    many.sort();
    assert_eq!(left_secret_files(&dir), many);
    let linked = temp.join("linked");
    fs::create_dir(&linked).unwrap();
    symlink(files.folder(), format!("{linked}/private")).unwrap();
    assert_eq!(left_secret_files(&linked), [PRIVATE_FOLDER]);
    assert!(remove_secret_files(&dir));
    // As Node: under a file there is nothing to remove, and a loop of links stays.
    symlink("loop", temp.join("loop")).unwrap();
    let under_file = format!("{dir}/session.json");
    assert!(remove_secret_files(&under_file) && !files_in(&under_file).remove("web1", "identityFile"));
    assert!(!remove_secret_files(&temp.join("loop")));
}

#[test]
fn the_files_of_a_target_and_the_end_of_the_run() {
    let (_temp, dir, files) = setup();
    let one = files.write(key("one")).unwrap();
    let two = files
        .write(WriteFile {
            key: "tunnel.identityFile",
            ..key("two")
        })
        .unwrap();
    let three = files
        .write(WriteFile {
            target: "web2",
            ..key("three")
        })
        .unwrap();
    assert!(files.remove_target("web1"));
    assert_eq!(
        [&one, &two, &three].map(|file| fs::exists(file).unwrap()),
        [false, false, true]
    );
    assert!(files.close());
    assert!(left_secret_files(&dir).is_empty());
    assert_eq!(
        files.write(key("four")),
        no("WEB1_KEY: not written, since the run is ending")
    );
    // The paths stay hidden, also of files that are gone.
    assert_eq!(files.paths(), [one.clone(), two, three]);
    assert_eq!(
        files.hide(&format!("Load key \"{one}\": error")),
        "Load key \"[secret WEB1_KEY]\": error"
    );
}

// Dropped without `close`, it removes its files; after `close` it leaves what the next run wrote in the same folder,
// and one that wrote nothing touches nothing.
#[test]
fn a_drop_removes_the_files() {
    let (_temp, dir, files) = setup();
    let file = files.write(key("x")).unwrap();
    drop(files_in(&dir));
    assert!(fs::exists(&file).unwrap());
    drop(files);
    assert!(names(&dir).is_empty());
    let (old, new) = (files_in(&dir), files_in(&dir));
    old.write(key("x")).unwrap();
    assert!(old.close());
    let file = new.write(key("y")).unwrap();
    drop(old);
    assert_eq!(read(&file), "y\n");
}

#[test]
fn a_folder_reached_through_a_link_is_hidden_in_both_spellings() {
    let temp = Temp::new();
    let real = temp.join("a-longer-real-name");
    fs::create_dir(&real).unwrap();
    chmod(&real, 0o700);
    symlink(&real, temp.join("ln")).unwrap();
    let files = files_in(&temp.join("ln"));
    let file = files.write(key("x")).unwrap();
    let other = format!("{real}/private/web1.identityFile");
    assert_eq!(files.paths(), [file.clone(), other.clone()]);
    assert_eq!(
        files.hide(&format!("{file} {other}")),
        "[secret WEB1_KEY] [secret WEB1_KEY]"
    );
}

// One spelling of the folder stands at the end of the other, as /var and /private/var on macOS: the longest goes first.
#[test]
fn a_path_that_ends_another_one_is_hidden_whole() {
    let temp = Temp::new();
    let short = temp.join("ln");
    let long = format!("{}{short}", temp.join("real"));
    fs::create_dir_all(&long).unwrap();
    chmod(&long, 0o700);
    symlink(&long, &short).unwrap();
    let files = files_in(&short);
    let file = files.write(key("x")).unwrap();
    let hidden = files.hide(&format!("{long}/private/web1.identityFile {file}"));
    assert_eq!(hidden, "[secret WEB1_KEY] [secret WEB1_KEY]");
}

#[test]
fn many_line_ends_take_no_long_time() {
    let started = Instant::now();
    let value = format!("{}x\r\n\n", "\n".repeat(65_000));
    let content = content_of("clientConfig", &value);
    assert_eq!(content.text(), format!("{}x\n", "\n".repeat(65_000)));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn a_kubeconfig_is_checked_first() {
    let (temp, dir, _) = setup();
    let log = temp.join("log");
    let files = PrivateFiles::new(&dir, own_env(&[("FAKE_VIEW_LOG", &log)])).unwrap();
    let write = |value: Option<&'static str>| files.write_kubeconfig("lab", "LAB_KUBECONFIG", value, None);
    let text: &'static str = good().leak();
    let file = write(Some(text)).await.unwrap();
    assert_eq!(file, format!("{dir}/private/lab.kubeconfig"));
    let seen = read(&log);
    let seen: Vec<&str> = seen.lines().collect();
    let words = "config view -o json --raw=false --minify=false --flatten=false --kubeconfig ";
    let draft = seen[0].strip_prefix(words).unwrap();
    assert!(draft.starts_with(&format!("{file}.")));
    assert_eq!(seen[1..], ["off false", "-rw-------", "drwx------"]);
    assert_eq!(read(&file), format!("{text}\n"));
    let hidden = files.hide(&format!("{draft}: {file}"));
    assert_eq!(hidden, "[secret LAB_KUBECONFIG]: [secret LAB_KUBECONFIG]");
    // A new value that fails leaves the file of before, and no copy.
    assert_eq!(write(Some("{}")).await, no("LAB_KUBECONFIG: it has no current-context"));
    assert_eq!(write(None).await, no("LAB_KUBECONFIG is empty"));
    assert_eq!(read(&file), format!("{text}\n"));
    assert_eq!(names(files.folder()), ["lab.kubeconfig"]);
}

#[tokio::test]
async fn what_kubectl_printed_is_never_passed_on() {
    let (_temp, dir, _) = setup();
    let unreadable = "LAB: kubectl cannot read it as a kubeconfig";
    let not_started = "LAB: kubectl could not start, so the kubeconfig was not checked";
    for (more, error) in [
        (("FAKE_VIEW", "fail"), unreadable),
        (("FAKE_VIEW", ""), unreadable),
        (("FAKE_VIEW", "list"), unreadable),
        (("FAKE_VIEW", "big"), unreadable),
        (("KSPROXY_KUBECTL", "/nonexistent/kubectl"), not_started),
    ] {
        let files = PrivateFiles::new(&dir, own_env(&[more])).unwrap();
        let got = files
            .write_kubeconfig("lab", "LAB", Some("token-value-of-the-test"), None)
            .await;
        assert_eq!(got, no(error));
        assert!(names(files.folder()).is_empty());
    }
    // A good text whose end was cut off.
    let files = PrivateFiles::new(&dir, own_env(&[("FAKE_VIEW", "long")])).unwrap();
    assert_eq!(
        files.write_kubeconfig("lab", "LAB", Some(&good()), None).await,
        no(unreadable)
    );
    assert_eq!(KUBECTL_VIEW_LIMIT.as_millis(), 30_000);
    let env = own_env(&[("FAKE_VIEW", "sleep")]);
    // A stop ends kubectl, which would sleep past every limit.
    let (send, stop) = watch::channel(false);
    let started = Instant::now();
    let stops = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        send.send_replace(true);
    };
    let (got, ()) = tokio::join!(check_kubeconfig("/x", "LAB", &env, Some(stop)), stops);
    assert_eq!(got.as_deref(), Some("LAB: stopped before the kubeconfig was checked"));
    assert!(started.elapsed() < Duration::from_secs(20));
    let started = Instant::now();
    let slow = check_within("/x", "LAB", &env, None, Duration::from_millis(200)).await;
    let error = "LAB: kubectl took too long, so the kubeconfig was not checked";
    assert_eq!(slow.as_deref(), Some(error));
    assert!(started.elapsed() < Duration::from_secs(20));
}

// What happens while kubectl reads the copy: a removal, a newer write, a stop, and a caller that is dropped.
#[tokio::test]
async fn a_check_that_was_overtaken_writes_nothing() {
    for meanwhile in ["remove", "remove all", "newer", "stop", "drop"] {
        let (temp, dir, _) = setup();
        let go = temp.join("go");
        let files = PrivateFiles::new(&dir, own_env(&[("FAKE_VIEW_GO", &go)])).unwrap();
        let (send, stop) = watch::channel(false);
        let value = good();
        let mut write = Box::pin(files.write_kubeconfig("lab", "LAB", Some(&value), Some(stop)));
        let asked = format!("{go}.asked");
        let wait = async {
            let started = Instant::now();
            while !fs::exists(&asked).unwrap() {
                assert!(started.elapsed() < Duration::from_secs(60), "kubectl was not asked");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::select! {
            got = &mut write => panic!("it ended: {got:?}"),
            () = wait => {}
        }
        assert_eq!(names(files.folder()).len(), 1, "the copy");
        let mut left: &[&str] = &[];
        let mut error = OVERTAKEN;
        match meanwhile {
            "remove" => assert!(files.remove("lab", "kubeconfig")),
            "remove all" => assert!(files.remove_all()),
            "newer" => {
                let newer = WriteFile {
                    target: "lab",
                    key: "kubeconfig",
                    name: "LAB",
                    value: Some("newer"),
                };
                files.write(newer).unwrap();
                left = &["lab.kubeconfig"];
            }
            "stop" => {
                send.send(true).unwrap();
                error = "LAB: stopped before the kubeconfig was checked";
            }
            _ => {
                drop(write);
                assert!(names(files.folder()).is_empty(), "no copy after a drop");
                continue;
            }
        }
        fs::write(&go, "").unwrap();
        assert_eq!(write.await, no(error), "{meanwhile}");
        let there = fs::exists(files.folder()).unwrap();
        let now = if there { names(files.folder()) } else { Vec::new() };
        assert_eq!(now, left, "{meanwhile}");
    }
}

// A stop that comes after kubectl was looked at.
#[test]
fn a_stop_before_the_file_is_kept() {
    let (_temp, _, files) = setup();
    let (_send, stop) = watch::channel(true);
    let state = &mut *files.state();
    let one = WriteFile {
        name: "LAB",
        ..key("x")
    };
    let draft = files.write_draft(state, one).unwrap();
    assert_eq!(keep(state, &draft, "LAB", Some(&stop)), no(OVERTAKEN));
    drop(draft);
    assert!(names(files.folder()).is_empty());
}

#[tokio::test]
async fn place_gives_a_path_or_writes_the_value() {
    let (_temp, _, files) = setup();
    let files: Arc<dyn SecretFiles> = Arc::new(files);
    let (text, mut secrets) = (good(), Env::new());
    for (reference, value) in [
        ("env WEB1_KEY", "made-up key"),
        ("secret LAB", &text),
        ("secret BAD", "not json"),
    ] {
        secrets.insert(reference.to_owned(), value.to_owned());
    }
    let place = |target, key, value| {
        let secrets = &secrets;
        files.place(PlaceFile {
            target,
            key,
            value,
            secrets,
            stop: None,
        })
    };
    assert_eq!(
        place("web1", "identityFile", "/home/u/key").await,
        Ok("/home/u/key".to_owned())
    );
    let file = place("web1", "identityFile", "env WEB1_KEY").await.unwrap();
    assert_eq!(read(&file), "made-up key\n");
    assert_eq!(files.hide(&file), "[secret WEB1_KEY]");
    assert_eq!(files.paths(), [file]);
    let empty = place("web1", "clientConfig", "bash (clientConfig)").await;
    assert_eq!(empty, no("bash (clientConfig) is empty"));
    let file = place("lab", "kubeconfig", "secret LAB").await.unwrap();
    assert_eq!(read(&file), format!("{text}\n"));
    let bad = place("lab2", "kubeconfig", "secret BAD").await;
    assert_eq!(bad, no("BAD: kubectl cannot read it as a kubeconfig"));
}
