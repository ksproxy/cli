//! The cases of the JavaScript tests of the command kind that the replay does not reach: `perform` with a stand-in
//! program, the clean-up, and the contract. CASES.md names them.

use ksp_base::allowlist::Decision;
use ksp_base::command::resolve_program;
use ksp_base::traits::{CallCtx, Decided, Detail, Kind, Names, Opened, Performed, Tool, TunnelWay, ValidateCtx};
use ksp_base::{Env, Object, js, stand_ins};
use ksp_data::command::CommandKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Duration;
use tokio::sync::watch;

mod common;
use common::{Scratch, now, object};

const SECRET: &str = "rp-S3cret-value-unmistakable";
const SECRET_VAR: &str = "CMD_TEST_REPORT_SECRET";

/// A stand-in program: its arguments, then its environment, then its folder; `sleep` and `flood` never end.
const PROGRAM: &str = "#!/bin/sh\nfor a in \"$@\"; do case \"$a\" in sleep) exec /bin/sleep 60;; flood) while :; do echo yyyyyyyy; done;; fail) echo 'it failed' >&2; exit 3;; esac; done\nfor a in \"$@\"; do echo \"arg $a\"; done\n/usr/bin/env\necho \"cwd $(pwd)\"\n";

struct World {
    scratch: Scratch,
    program: String,
    env: Env,
}

fn world(name: &str) -> World {
    let scratch = Scratch::new(name);
    let program = scratch.file("report", PROGRAM, 0o755);
    let env = [
        ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ("KSPROXY_STATE_DIR".to_owned(), scratch.at("st")),
        (SECRET_VAR.to_owned(), "not-this-one".to_owned()),
    ];
    World {
        env: env.into_iter().collect(),
        program,
        scratch,
    }
}

fn record(world: &World) -> Object {
    object(&json!({
        "program": world.program, "args": ["--format", "text"],
        "env": { "REPORT_TOKEN": SECRET_VAR, "MISSING": "NOT_THERE" }, "plainEnv": ["MODE", "MISSING"],
    }))
}

struct How {
    time_limit: Duration,
    max_bytes: usize,
    stop: watch::Receiver<bool>,
}

fn how() -> How {
    How {
        time_limit: Duration::from_secs(10),
        max_bytes: 262_144,
        stop: watch::channel(false).1,
    }
}

async fn perform(world: &World, target: &Object, words: &[&str], how: How) -> Result<Performed, String> {
    perform_with(world, target, words, how, SECRET).await
}

async fn perform_with(
    world: &World,
    target: &Object,
    words: &[&str],
    how: How,
    secret: &str,
) -> Result<Performed, String> {
    let secrets: Env = [(SECRET_VAR.to_owned(), secret.to_owned())].into_iter().collect();
    let opened = Opened {
        target: object(&json!({ "plainEnv": { "MODE": "plain", "MISSING": "stale" } })),
        ..Opened::default()
    };
    let mut decided: Decided = Decision::Allowed {
        rule: "usage *".into(),
        trace: None,
    }
    .into();
    decided.argv = Some(words.iter().map(|w| (*w).to_owned()).collect());
    let input = Value::Null;
    let ctx = CallCtx {
        env: &world.env,
        secrets: &secrets,
        time_limit: how.time_limit,
        max_bytes: how.max_bytes,
        stop: how.stop,
        input: &input,
        opened: &opened,
    };
    CommandKind.perform(target, &decided, ctx).await
}

#[tokio::test]
async fn perform_runs_the_program_with_the_fixed_arguments_the_words_and_the_secret() {
    let world = world("command-perform");
    let got = perform(&world, &record(&world), &["usage", "disk"], how())
        .await
        .unwrap();
    assert_eq!((got.exit_code, got.stderr.as_str()), (Some(0), ""));
    let lines: Vec<&str> = got.stdout.lines().collect();
    let args: Vec<&str> = lines.iter().filter_map(|l| l.strip_prefix("arg ")).collect();
    assert_eq!(args, ["--format", "text", "usage", "disk"]);
    assert!(lines.contains(&format!("REPORT_TOKEN={SECRET}").as_str()));
    assert!(lines.contains(&"MODE=plain"));
    // A secret that is not there leaves its variable out, and the variables of ksproxy start do not reach the child.
    assert!(
        !lines
            .iter()
            .any(|l| l.starts_with("MISSING=") || l.starts_with(SECRET_VAR) || l.starts_with("KSPROXY_"))
    );
    let cwd = lines.iter().find_map(|l| l.strip_prefix("cwd ")).unwrap();
    assert!(cwd.starts_with(&world.scratch.at("st/run/cmd-")), "{cwd}");
    assert!(!std::path::Path::new(cwd).exists(), "the folder of the call is removed");
}

#[tokio::test]
async fn a_failure_the_time_limit_the_stop_and_the_output_limit_reach_the_answer() {
    let world = world("command-ends");
    let target = record(&world);
    let got = perform(&world, &target, &["fail"], how()).await.unwrap();
    assert_eq!((got.exit_code, got.stderr.as_str()), (Some(3), "it failed\n"));
    let short = How {
        time_limit: Duration::from_millis(300),
        ..how()
    };
    assert!(perform(&world, &target, &["sleep"], short).await.unwrap().timed_out);
    let (_send, stop) = watch::channel(true);
    assert!(
        perform(&world, &target, &["sleep"], How { stop, ..how() })
            .await
            .unwrap()
            .timed_out
    );
    let small = How {
        max_bytes: 100,
        ..how()
    };
    let got = perform(&world, &target, &["flood"], small).await.unwrap();
    assert!(got.truncated && got.stdout.len() <= 100, "{}", got.stdout.len());
}

#[tokio::test]
async fn a_target_that_names_no_program_starts_nothing() {
    let world = world("command-broken");
    for over in [json!({ "program": null }), json!({ "args": "x" })] {
        let mut target = record(&world);
        target.extend(object(&over));
        assert!(perform(&world, &target, &["usage"], how()).await.is_err(), "{over}");
    }
    let mut gone = record(&world);
    gone.insert("program".into(), world.scratch.at("nope").into());
    let got = perform(&world, &gone, &["usage"], how()).await.unwrap();
    assert!(
        got.stderr.starts_with("could not start the program: "),
        "{}",
        got.stderr
    );
}

#[test]
fn a_program_is_found_on_the_path_and_never_inside_ksproxys_own_folders() {
    let world = world("command-resolve");
    let root = world.scratch.path.clone();
    let env: Env = [
        ("PATH".to_owned(), format!("relative:{root}")),
        ("KSPROXY_STATE_DIR".to_owned(), world.scratch.at("st")),
    ]
    .into_iter()
    .collect();
    assert_eq!(resolve_program("report", &env), Ok(world.program.clone()));
    assert_eq!(resolve_program(&world.program, &env), Ok(world.program.clone()));
    assert_eq!(
        resolve_program("nope-ks", &env),
        Err("program nope-ks was not found on PATH".into())
    );
    let folder = resolve_program(&root, &env).unwrap_err();
    assert_eq!(folder, format!("program {root} is not an executable file"));
    world.scratch.dir("st/shop");
    let inside = world.scratch.file("st/shop/report", PROGRAM, 0o755);
    let refused = resolve_program(&inside, &env).unwrap_err();
    assert_eq!(refused, format!("program {inside} is inside ksproxy's own folders"));
}

#[test]
fn a_working_folder_left_by_a_killed_run_is_removed() {
    let world = world("command-reap");
    world.scratch.dir("st/run/cmd-abc");
    world.scratch.file("st/run/cmd-abc/f", "x", 0o644);
    assert!(now(CommandKind.reap_stale("", &world.env)).is_empty());
    assert!(!std::path::Path::new(&world.scratch.at("st/run")).exists());
    assert!(now(CommandKind.reap_stale("", &world.env)).is_empty());
    // A link in its place is removed, never what it leads to.
    world.scratch.dir("kept/inside");
    world.scratch.link(&world.scratch.at("kept"), "st/run");
    now(CommandKind.reap_stale("", &world.env));
    assert!(std::path::Path::new(&world.scratch.at("kept/inside")).exists());
    assert!(std::fs::symlink_metadata(world.scratch.at("st/run")).is_err());
}

#[test]
fn a_broken_target_is_refused_and_listed_without_a_crash() {
    let env = Env::new();
    for over in [
        json!({ "args": null }),
        json!({ "args": 1 }),
        json!({ "allow": 1 }),
        json!({ "block": [1] }),
    ] {
        let mut target = object(&json!({ "args": [], "allow": ["x -r", "..."], "block": [] }));
        target.extend(object(&over));
        let decided = CommandKind.decide(&target, &"x -q".into(), &env);
        assert!(!decided.is_allowed(), "{over}");
    }
    let target = object(&json!({ "args": "-q -r", "allow": ["..."] }));
    let decided = CommandKind.decide(&target, &"x".into(), &env);
    assert!(decided.is_allowed());
}

// test/kind-contract.js, for the kind command.
#[test]
fn the_kind_keeps_the_contract() {
    let Names {
        key,
        flag,
        label,
        word,
        noun,
        count_noun,
    } = *CommandKind.names();
    let others = stand_ins::kinds();
    let listed = others.0.iter().find(|k| k.names().key == key).expect("in the list");
    let names = |k: &dyn Kind| {
        let n = k.names();
        (n.key, n.flag, n.label, n.word, n.noun, n.count_noun, k.tool().name)
    };
    assert_eq!(names(&CommandKind), names(listed.as_ref()));
    assert_eq!((key, flag, label), ("command", Some("command"), "cmd"));
    assert!([word, noun, count_noun].iter().all(|text| !text.is_empty()));
    let Tool {
        name,
        name_key,
        detail_key,
        ref detail,
    } = *CommandKind.tool();
    assert!(matches!(detail, Detail::Text));
    let definition = CommandKind.definition();
    assert_eq!(definition["name"], name);
    for key in [name_key, detail_key] {
        assert!(definition["inputSchema"]["properties"][key].is_object(), "{key}");
    }
    assert!(CommandKind.listed() && CommandKind.brokered() && CommandKind.has_word_places());
    assert!(CommandKind.tool_bullet().contains(name));
    assert!(!CommandKind.cut_hint().expect("a hint").contains('\n'));
    assert!(CommandKind.close_limit().is_none());
    assert_eq!(CommandKind.tunnel_way(), TunnelWay::None);
    for entry in CommandKind.sample() {
        let mut seen_ports = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &Object::new(),
            seen_ports: &mut seen_ports,
        };
        let target = CommandKind
            .validate(&entry, "command \"disk-report\"", &mut ctx)
            .expect("the sample");
        assert_eq!(target["kind"], key);
    }
}

// The texts of the kind object that no recorded call gives, as Node holds them (cases/command-kind.json).
#[test]
fn the_texts_of_the_kind_are_those_of_node() {
    let node = js::parse(include_str!("cases/command-kind.json")).expect("JSON");
    let ours = json!({
        "definition": CommandKind.definition(),
        "toolBullet": CommandKind.tool_bullet(),
        "sample": CommandKind.sample(),
        "backMessage": CommandKind.back_message(),
        "cutHint": CommandKind.cut_hint(),
        "down": CommandKind.down_message(&Object::new(), "", &Opened::default()),
    });
    assert_eq!(js::stringify(&ours), js::stringify(&node));
}

/// The project of the environment says where the state folder is: a name that is none stops the decision.
#[test]
fn without_a_state_folder_nothing_is_decided_or_removed() {
    let env: Env = [("KSPROXY_PROJECT".to_owned(), "Not A Name".to_owned())]
        .into_iter()
        .collect();
    let target = object(&json!({ "args": [], "allow": ["..."], "block": [] }));
    assert!(!CommandKind.decide(&target, &"x".into(), &env).is_allowed());
    assert!(now(CommandKind.reap_stale("", &env)).is_empty());
}

#[test]
fn the_doctor_detail_holds_no_control_character() {
    let env: Env = [("PATH".to_owned(), "/usr/bin".to_owned())].into_iter().collect();
    let opened = Opened {
        target: object(&json!({ "program": "no\u{1}\u{2}pe\n" })),
        ..Opened::default()
    };
    let (_send, stop) = watch::channel(false);
    let checkup = now(CommandKind.doctor(ksp_base::traits::CheckCtx {
        env: &env,
        secrets: &Env::new(),
        time_limit: Duration::from_secs(1),
        stop,
        opened: &opened,
        extra_ca_bundle: None,
    }));
    assert_eq!(
        (checkup.ok, checkup.detail.as_str()),
        (false, "program no pe  was not found on PATH")
    );
}

// test/doctor-hooks-core.test.js: command doctor: the program is found by name on the PATH, or by path; nothing runs
#[test]
fn the_doctor_finds_a_program_by_name_and_by_path() {
    let world = world("command-found");
    let env: Env = [
        ("PATH".to_owned(), world.scratch.path.clone()),
        ("KSPROXY_STATE_DIR".to_owned(), world.scratch.at("st")),
    ]
    .into_iter()
    .collect();
    for program in ["report", world.program.as_str()] {
        let opened = Opened {
            target: object(&json!({ "program": program })),
            ..Opened::default()
        };
        let (_send, stop) = watch::channel(false);
        let checkup = now(CommandKind.doctor(ksp_base::traits::CheckCtx {
            env: &env,
            secrets: &Env::new(),
            time_limit: Duration::from_secs(1),
            stop,
            opened: &opened,
            extra_ca_bundle: None,
        }));
        assert_eq!(
            (checkup.ok, checkup.detail.as_str()),
            (true, "program found"),
            "{program}"
        );
    }
}

#[tokio::test]
async fn a_call_that_is_dropped_half_way_ends_its_program_and_removes_its_folder() {
    let world = world("command-dropped");
    let pid_file = world.scratch.at("pid");
    let slow = world.scratch.file(
        "slow",
        &format!("#!/bin/sh\necho $$ > {pid_file}\nexec /bin/sleep 60\n"),
        0o755,
    );
    let mut target = record(&world);
    target.insert("program".into(), slow.into());
    let call = perform(&world, &target, &["usage"], how());
    common::drop_half_way(call, &pid_file, &world.scratch.at("st/run")).await;
}

/// Node starts nothing with such a value; the value is never shown.
#[tokio::test]
async fn a_secret_with_a_byte_0_starts_nothing_and_is_not_shown() {
    let world = world("command-nul");
    let marker = world.scratch.at("ran");
    let program = world
        .scratch
        .file("mark", &format!("#!/bin/sh\necho x > {marker}\n"), 0o755);
    let mut target = record(&world);
    target.insert("program".into(), program.into());
    let got = perform_with(&world, &target, &["usage"], how(), "tok\u{0}en-unmistakable")
        .await
        .unwrap();
    assert_eq!((got.exit_code, got.stdout.as_str()), (None, ""));
    assert_eq!(
        got.stderr,
        "could not start the program: a variable of the program holds a byte 0"
    );
    assert!(!std::path::Path::new(&marker).exists(), "nothing ran");
}

/// The time limit of the call and a stop that comes while the program runs both end it, and soon.
#[tokio::test]
async fn the_limit_of_the_call_and_a_later_stop_end_the_program_at_once() {
    let world = world("command-times");
    let target = record(&world);
    let started = std::time::Instant::now();
    let short = How {
        time_limit: Duration::from_millis(300),
        ..how()
    };
    assert!(perform(&world, &target, &["sleep"], short).await.unwrap().timed_out);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    let (send, stop) = watch::channel(false);
    let started = std::time::Instant::now();
    let long = How {
        time_limit: Duration::from_secs(60),
        stop,
        ..how()
    };
    let later = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        send.send(true).unwrap();
    };
    let (got, ()) = tokio::join!(perform(&world, &target, &["sleep"], long), later);
    assert!(got.unwrap().timed_out);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

/// Output that is still open when the program has ended is said to be cut off.
/// The helper of `common::holding_the_output`; in a normal run it does nothing.
#[test]
fn hold_the_output() {
    common::hold_if_asked();
}

#[tokio::test]
async fn an_answer_that_ends_before_the_output_does_is_cut_off() {
    let world = world("command-cut");
    let script = format!(
        "#!/bin/sh\necho out\n{}",
        common::holding_the_output(&world.scratch.at("held"))
    );
    let program = world.scratch.file("leave", &script, 0o755);
    let mut target = record(&world);
    target.insert("program".into(), program.into());
    let got = perform(&world, &target, &["usage"], how()).await.unwrap();
    assert_eq!(
        (got.exit_code, got.stdout.as_str(), got.cut_off),
        (Some(0), "out\n", true)
    );
}

#[tokio::test]
async fn home_is_that_of_ksproxy_and_a_secret_wins_over_a_plain_value_of_its_name() {
    let mut world = world("command-home");
    world.env.insert("HOME".into(), "/home-of-ksproxy".into());
    let mut target = record(&world);
    target.insert("env".into(), json!({ "MODE": SECRET_VAR }));
    let got = perform(&world, &target, &["usage"], how()).await.unwrap();
    let lines: Vec<&str> = got.stdout.lines().collect();
    assert!(lines.contains(&"HOME=/home-of-ksproxy"), "{}", got.stdout);
    assert!(lines.contains(&format!("MODE={SECRET}").as_str()) && !lines.contains(&"MODE=plain"));
}

#[test]
fn a_lookaround_inside_a_class_is_none() {
    let entry = |rule: &str| {
        let mut seen_ports = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &Object::new(),
            seen_ports: &mut seen_ports,
        };
        let entry = object(&json!({ "name": "c", "program": "cat", "allow": [rule] }));
        CommandKind.validate(&entry, "command \"c\"", &mut ctx).map_err(|e| e.0)
    };
    assert!(entry("regex([x(?=a)])").is_ok() && entry(r"regex(x\(?=a)").is_ok());
    assert!(entry("regex([a]x(?=a))").unwrap_err().contains("lookaround"));
}

// Node kills the program of a call at the limit.
#[tokio::test]
async fn the_program_of_a_call_is_killed_at_the_limit() {
    let world = world("command-signals");
    let program = world.scratch.file("endless", common::ENDLESS, 0o755);
    let mut target = record(&world);
    target.insert("program".into(), program.clone().into());
    target.insert("args".into(), json!([]));
    let how = How {
        time_limit: Duration::from_secs(2),
        ..how()
    };
    let got = perform(&world, &target, &["x"], how).await.unwrap();
    assert!(got.timed_out, "{}", got.stderr);
    assert_eq!(common::signals_of(&program), "start\n");
}
