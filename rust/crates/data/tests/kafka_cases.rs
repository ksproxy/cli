//! The cases of the JavaScript tests of the kafka kind that the replay does not reach: `perform`, `doctor` and the open
//! of a client file from a source, with stand-in clients, and the contract. CASES.md names them.

use ksp_base::allowlist::Decision;
use ksp_base::traits::{
    Boxed, CallCtx, CheckCtx, Checkup, Decided, Detail, Kind, Names, OpenCtx, OpenFailed, Opened, Performed, PlaceFile,
    SecretFiles, Tool, TunnelWay, ValidateCtx,
};
use ksp_base::{Env, Object, js, stand_ins};
use ksp_data::kafka::KafkaKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

mod common;
use common::{Scratch, object};

/// A stand-in client: its name and arguments, then its environment. With `--list` it gives two topics, or fails.
const CLIENT: &str = "#!/bin/sh\nfor a in \"$@\"; do if [ \"$a\" = --list ]; then case \"$2\" in fail*) echo 'SaslAuthenticationException: Authentication failed pw-1234-secret' >&2; exit 1;; esac; printf 'one\\n\\n two \\n'; exit 0; fi; done\necho \"program ${0##*/}\"\nfor a in \"$@\"; do echo \"arg $a\"; done\n/usr/bin/env\n";

struct World {
    scratch: Scratch,
    env: Env,
    programs: Value,
}

fn world(name: &str) -> World {
    let scratch = Scratch::new(name);
    scratch.dir("bin");
    let client = |program: &str| scratch.file(&format!("bin/{program}"), CLIENT, 0o755);
    let programs = json!({ "topics": client("kafka-topics"), "groups": client("kafka-consumer-groups") });
    client("kafka-console-consumer.sh");
    let env = [
        ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ("KSPROXY_STATE_DIR".to_owned(), scratch.at("st")),
        ("KAFKA_TEST_OTHER".to_owned(), "not-this-one".to_owned()),
    ];
    World {
        env: env.into_iter().collect(),
        programs,
        scratch,
    }
}

fn record(world: &World) -> Object {
    object(&json!({
        "kind": "kafka", "name": "logs", "bootstrap": "a.example.com:9092,b.example.com:9093", "clientConfig": null,
        "binDir": world.scratch.at("bin"), "writes": false, "programs": world.programs,
    }))
}

async fn perform(world: &World, target: &Object, words: &[&str]) -> Result<Performed, String> {
    let mut decided: Decided = Decision::Allowed {
        rule: "r".into(),
        trace: None,
    }
    .into();
    decided.argv = Some(words.iter().map(|w| (*w).to_owned()).collect());
    let secrets = Env::new();
    let opened = Opened::default();
    let input = Value::Null;
    let ctx = CallCtx {
        env: &world.env,
        secrets: &secrets,
        time_limit: Duration::from_secs(10),
        max_bytes: 262_144,
        stop: watch::channel(false).1,
        input: &input,
        opened: &opened,
    };
    KafkaKind::default().perform(target, &decided, ctx).await
}

fn args(performed: &Performed) -> Vec<&str> {
    performed
        .stdout
        .lines()
        .filter_map(|l| l.strip_prefix("arg "))
        .collect()
}

#[tokio::test]
async fn perform_runs_the_client_with_the_server_the_client_configuration_and_the_words() {
    let world = world("kafka-perform");
    let servers = ["--bootstrap-server", "a.example.com:9092,b.example.com:9093"];
    for (word, program) in [("topics", "kafka-topics"), ("groups", "kafka-consumer-groups")] {
        let got = perform(&world, &record(&world), &[word, "--describe", "x"])
            .await
            .unwrap();
        assert!(
            got.stdout.starts_with(&format!("program {program}\n")),
            "{}",
            got.stdout
        );
        assert_eq!(args(&got), [servers[0], servers[1], "--describe", "x"]);
        assert!(!got.stdout.contains("KAFKA_TEST_OTHER=") && !got.stdout.contains("KSPROXY_"));
    }
    let mut with = record(&world);
    with.insert("clientConfig".into(), "/etc/client.properties".into());
    let got = perform(&world, &with, &["topics", "--describe"]).await.unwrap();
    assert_eq!(
        args(&got),
        [
            servers[0],
            servers[1],
            "--command-config",
            "/etc/client.properties",
            "--describe"
        ]
    );
    // A client that the target does not list is looked up again.
    let got = perform(&world, &record(&world), &["console-consumer"]).await.unwrap();
    assert!(
        got.stdout.starts_with("program kafka-console-consumer.sh\n"),
        "{}",
        got.stdout
    );
    let got = perform(&world, &record(&world), &["nothing"]).await.unwrap();
    assert_eq!(got.exit_code, None);
    assert_eq!(
        got.stderr,
        "could not start the program: the client kafka-nothing was not found"
    );
    let left = std::fs::read_dir(world.scratch.at("st/run")).unwrap().count();
    assert_eq!(left, 0, "the folder of each call is removed");
}

#[tokio::test]
async fn a_broken_target_starts_nothing() {
    let world = world("kafka-broken");
    for over in [json!({ "bootstrap": 1 }), json!({ "clientConfig": 1 })] {
        let mut target = record(&world);
        target.extend(object(&over));
        assert!(perform(&world, &target, &["topics"]).await.is_err(), "{over}");
    }
    let mut missing = record(&world);
    missing.shift_remove("clientConfig");
    assert!(perform(&world, &missing, &["topics"]).await.is_err());
    assert!(perform(&world, &record(&world), &[]).await.is_err());
}

/// A client looked up at a call is kept for that target, so that the call that was decided runs it.
#[test]
fn a_client_that_only_a_regex_rule_names_is_looked_up_and_kept() {
    let world = world("kafka-late");
    let mut target = record(&world);
    target.insert("writes".into(), true.into());
    target.insert("allow".into(), json!(["regex(console-consumer)"]));
    let kind = KafkaKind::default();
    assert!(
        kind.decide(&target, &"console-consumer".into(), &world.env)
            .is_allowed()
    );
    std::fs::remove_file(world.scratch.at("bin/kafka-console-consumer.sh")).unwrap();
    assert!(
        kind.decide(&target, &"console-consumer".into(), &world.env)
            .is_allowed()
    );
    assert!(
        !KafkaKind::default()
            .decide(&target, &"console-consumer".into(), &world.env)
            .is_allowed()
    );
}

async fn doctor(world: &World, extras: Value, target: &Object, stopped: bool) -> Checkup {
    let secrets: Env = [("S".to_owned(), "tok-5678-secret".to_owned())].into_iter().collect();
    let opened = Opened {
        target: target.clone(),
        extras: object(&extras),
        ..Opened::default()
    };
    KafkaKind::default()
        .doctor(CheckCtx {
            env: &world.env,
            secrets: &secrets,
            time_limit: Duration::from_secs(10),
            stop: watch::channel(stopped).1,
            opened: &opened,
            extra_ca_bundle: None,
        })
        .await
}

#[tokio::test]
async fn the_doctor_lists_the_topics_and_hides_what_the_client_file_holds() {
    let world = world("kafka-doctor");
    let mut target = record(&world);
    let file = world
        .scratch
        .file("client.properties", "sasl.password=pw-1234-secret\n", 0o600);
    target.insert("clientConfig".into(), file.clone().into());
    let extras = json!({ "programs": world.programs, "privatePaths": [file] });
    let check = doctor(&world, extras.clone(), &target, false).await;
    assert_eq!((check.ok, check.detail.as_str()), (true, "2 topics"));
    target.insert("bootstrap".into(), "fail:1".into());
    let check = doctor(&world, extras.clone(), &target, false).await;
    assert!(
        !check.ok && !check.detail.contains("pw-1234-secret"),
        "{}",
        check.detail
    );
    let check = doctor(&world, extras.clone(), &target, true).await;
    assert!(!check.ok);
    let check = doctor(&world, json!({ "programs": {} }), &target, false).await;
    assert_eq!((check.ok, check.detail.as_str()), (false, "kafka-topics was not found"));
    target.shift_remove("bootstrap");
    assert!(!doctor(&world, extras, &target, false).await.ok);
}

/// Private files that cannot be made.
struct NoFiles;

impl SecretFiles for NoFiles {
    fn place<'a>(&'a self, _: PlaceFile<'a>) -> Boxed<'a, Result<String, String>> {
        Box::pin(async { Err("the secret is not there".to_owned()) })
    }

    fn remove_target(&self, _: &str) -> bool {
        true
    }

    fn hide(&self, text: &str) -> String {
        text.to_owned()
    }

    fn paths(&self) -> Vec<String> {
        Vec::new()
    }
}

async fn open(world: &World, target: &Object, files: Arc<dyn SecretFiles>) -> Result<Opened, OpenFailed> {
    open_with(&KafkaKind::default(), world, target, files).await
}

async fn open_with(
    kind: &KafkaKind,
    world: &World,
    target: &Object,
    files: Arc<dyn SecretFiles>,
) -> Result<Opened, OpenFailed> {
    open_stopped(kind, world, target, files, watch::channel(false).1).await
}

async fn open_stopped(
    kind: &KafkaKind,
    world: &World,
    target: &Object,
    files: Arc<dyn SecretFiles>,
    stop: watch::Receiver<bool>,
) -> Result<Opened, OpenFailed> {
    let secrets = Env::new();
    let ssh = stand_ins::StandInSsh::default();
    let ctx = OpenCtx {
        env: &world.env,
        session_dir: "",
        secret_files: &[],
        secret_files_problem: None,
        prepared: None,
        secrets: &secrets,
        stop,
        say: Arc::new(|_, _| {}),
        ssh: Arc::new(ssh),
        files,
        tunnel: None,
        login: None,
        on_refused: None,
        askpass: None,
        missing_secrets: None,
        reconnect: false,
        extra_ca_bundle: None,
        verbose: false,
        in_screen: false,
        checking: false,
    };
    kind.open(target, ctx).await
}

#[tokio::test]
async fn a_client_file_from_a_source_goes_to_a_private_file() {
    let world = world("kafka-source");
    let mut target = record(&world);
    target.insert("clientConfig".into(), "env CLIENT_FILE".into());
    let files = Arc::new(stand_ins::StandInFiles::default());
    let opened = open(&world, &target, files.clone()).await.unwrap();
    assert_eq!(opened.target["clientConfig"], "/private/logs.clientConfig");
    assert_eq!(opened.extras["privatePaths"], json!(["/private/logs.clientConfig"]));
    assert!(
        KafkaKind::default()
            .hidden_now(&opened)
            .contains(&"/private/logs.clientConfig".to_owned())
    );
    assert_eq!(KafkaKind::default().secrets(&target).env, ["env CLIENT_FILE"]);
    let failed = open(&world, &target, Arc::new(NoFiles)).await.unwrap_err();
    assert_eq!(failed.error, "the secret is not there");
}

// test/kind-contract.js, for the kind kafka.
#[test]
fn the_kind_keeps_the_contract() {
    let kind = KafkaKind::default();
    let Names {
        key,
        flag,
        label,
        word,
        noun,
        count_noun,
    } = *kind.names();
    let others = stand_ins::kinds();
    let listed = others.0.iter().find(|k| k.names().key == key).expect("in the list");
    let names = |k: &dyn Kind| {
        let n = k.names();
        (n.key, n.flag, n.label, n.word, n.noun, n.count_noun, k.tool().name)
    };
    assert_eq!(names(&kind), names(listed.as_ref()));
    assert_eq!((key, flag, label), ("kafka", Some("kafka"), "kfk"));
    assert!([word, noun, count_noun].iter().all(|text| !text.is_empty()));
    let Tool {
        name,
        name_key,
        detail_key,
        ref detail,
    } = *kind.tool();
    assert!(matches!(detail, Detail::Text));
    let definition = kind.definition();
    assert_eq!(definition["name"], name);
    for key in [name_key, detail_key] {
        assert!(definition["inputSchema"]["properties"][key].is_object(), "{key}");
    }
    assert!(kind.listed() && kind.brokered() && !kind.has_word_places());
    assert!(kind.tool_bullet().contains(name));
    assert!(!kind.cut_hint().expect("a hint").contains('\n'));
    assert_eq!(kind.tunnel_way(), TunnelWay::None);
    for entry in kind.sample() {
        let mut seen_ports = BTreeSet::new();
        let mut ctx = ValidateCtx {
            reviewers: &Object::new(),
            seen_ports: &mut seen_ports,
        };
        let target = kind
            .validate(&entry, "kafka \"kafka-prod\"", &mut ctx)
            .expect("the sample");
        assert_eq!(target["kind"], key);
    }
}

// The texts of the kind object that no recorded call gives, as Node holds them (cases/kafka-kind.json).
#[test]
fn the_texts_of_the_kind_are_those_of_node() {
    let node = js::parse(include_str!("cases/kafka-kind.json")).expect("JSON");
    let kind = KafkaKind::default();
    let ours = json!({
        "definition": kind.definition(),
        "toolBullet": kind.tool_bullet(),
        "sample": kind.sample(),
        "backMessage": kind.back_message(),
        "cutHint": kind.cut_hint(),
        "down": kind.down_message(&Object::new(), "", &Opened::default()),
    });
    assert_eq!(js::stringify(&ours), js::stringify(&node));
}

#[tokio::test]
async fn the_doctor_says_why_the_client_cannot_be_run_without_a_state_folder() {
    let mut world = world("kafka-no-state");
    world.env.insert("KSPROXY_PROJECT".into(), "Not A Name".into());
    let extras = json!({ "programs": world.programs });
    let check = doctor(&world, extras, &record(&world), false).await;
    assert!(!check.ok && !check.detail.is_empty(), "{}", check.detail);
}

#[test]
fn every_escape_of_a_client_file_is_read_as_java_reads_it() {
    let got = ksp_data::kafka::properties::property_secrets("password=a\\rb\\fc\\td\\ne\\qf\n");
    assert_eq!(got, ["a\\rb\\fc\\td\\ne\\qf", "a\rb\u{c}c\td\neqf"]);
}

/// Both ways that run a client: a call and the doctor.
#[tokio::test]
async fn a_call_or_doctor_that_is_dropped_half_way_ends_its_client_and_removes_its_folder() {
    let world = world("kafka-dropped");
    let pid_file = world.scratch.at("pid");
    let script = format!("#!/bin/sh\necho $$ > {pid_file}\nexec /bin/sleep 60\n");
    let slow = world.scratch.file("slow", &script, 0o755);
    let mut target = record(&world);
    target.insert("programs".into(), json!({ "topics": slow }));
    let work = world.scratch.at("st/run");
    common::drop_half_way(perform(&world, &target, &["topics"]), &pid_file, &work).await;
    std::fs::remove_file(&pid_file).unwrap();
    let extras = json!({ "programs": { "topics": slow } });
    common::drop_half_way(doctor(&world, extras, &target, false), &pid_file, &work).await;
}

async fn perform_within(
    world: &World,
    target: &Object,
    time_limit: Duration,
    stop: watch::Receiver<bool>,
) -> Performed {
    let mut decided: Decided = Decision::Allowed {
        rule: "r".into(),
        trace: None,
    }
    .into();
    decided.argv = Some(vec!["topics".into(), "--describe".into()]);
    let (secrets, opened, input) = (Env::new(), Opened::default(), Value::Null);
    let ctx = CallCtx {
        env: &world.env,
        secrets: &secrets,
        time_limit,
        max_bytes: 262_144,
        stop,
        input: &input,
        opened: &opened,
    };
    KafkaKind::default().perform(target, &decided, ctx).await.unwrap()
}

/// A target whose `topics` client is the script.
fn with_client(world: &World, script: &str) -> Object {
    let client = world.scratch.file("client", script, 0o755);
    let mut target = record(world);
    target.insert("programs".into(), json!({ "topics": client }));
    target
}

/// The time limit of the call and a stop that comes while the client runs both end it, and soon.
#[tokio::test]
async fn the_limit_of_the_call_and_a_later_stop_end_the_client_at_once() {
    let world = world("kafka-times");
    let target = with_client(&world, "#!/bin/sh\nexec /bin/sleep 60\n");
    let started = std::time::Instant::now();
    let (_send, stop) = watch::channel(false);
    assert!(
        perform_within(&world, &target, Duration::from_millis(300), stop)
            .await
            .timed_out
    );
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    let (send, stop) = watch::channel(false);
    let started = std::time::Instant::now();
    let later = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        send.send(true).unwrap();
    };
    let (got, ()) = tokio::join!(perform_within(&world, &target, Duration::from_secs(60), stop), later);
    assert!(got.timed_out);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

/// The helper of `common::holding_the_output`; in a normal run it does nothing.
#[test]
fn hold_the_output() {
    common::hold_if_asked();
}

#[tokio::test]
async fn an_answer_that_ends_before_the_output_does_is_cut_off_and_home_is_that_of_ksproxy() {
    let mut world = world("kafka-cut");
    world.env.insert("HOME".into(), "/home-of-ksproxy".into());
    let held = common::holding_the_output(&world.scratch.at("held"));
    let target = with_client(&world, &format!("#!/bin/sh\necho \"$HOME\"\n{held}"));
    let (_send, stop) = watch::channel(false);
    let got = perform_within(&world, &target, Duration::from_secs(10), stop).await;
    assert_eq!(
        (got.exit_code, got.stdout.as_str(), got.cut_off),
        (Some(0), "/home-of-ksproxy\n", true)
    );
}

/// Node keeps a client that a call looked up with the opened target, so an open of the same content looks again.
#[tokio::test]
async fn a_client_kept_for_a_call_is_dropped_when_its_target_opens_again() {
    let world = world("kafka-reopen");
    let mut target = record(&world);
    target.insert("writes".into(), true.into());
    target.insert("allow".into(), json!(["regex(console-consumer)"]));
    target.insert("programs".into(), Value::Null);
    let kind = KafkaKind::default();
    let files = Arc::new(stand_ins::StandInFiles::default());
    let opened = open_with(&kind, &world, &target, files.clone()).await.unwrap();
    target.insert("programs".into(), opened.extras["programs"].clone());
    let call = Value::from("console-consumer");
    assert!(kind.decide(&target, &call, &world.env).is_allowed());
    std::fs::remove_file(world.scratch.at("bin/kafka-console-consumer.sh")).unwrap();
    assert!(kind.decide(&target, &call, &world.env).is_allowed());
    open_with(&kind, &world, &target, files.clone()).await.unwrap();
    assert!(!kind.decide(&target, &call, &world.env).is_allowed());
}

/// The folder of the clients is part of what a kept client belongs to.
#[test]
fn a_client_kept_for_one_folder_is_none_for_another() {
    let world = world("kafka-folders");
    let mut target = record(&world);
    target.insert("writes".into(), true.into());
    target.insert("allow".into(), json!(["regex(console-consumer)"]));
    let kind = KafkaKind::default();
    assert!(
        kind.decide(&target, &"console-consumer".into(), &world.env)
            .is_allowed()
    );
    target.insert("binDir".into(), world.scratch.dir("empty").into());
    assert!(
        !kind
            .decide(&target, &"console-consumer".into(), &world.env)
            .is_allowed()
    );
}

#[tokio::test]
async fn output_over_the_limit_is_cut_and_said_to_be() {
    let world = world("kafka-limit");
    let target = with_client(&world, "#!/bin/sh\nwhile :; do echo yyyyyyyy; done\n");
    let (secrets, opened, input) = (Env::new(), Opened::default(), Value::Null);
    let mut decided: Decided = Decision::Allowed {
        rule: "r".into(),
        trace: None,
    }
    .into();
    decided.argv = Some(vec!["topics".into()]);
    let ctx = CallCtx {
        env: &world.env,
        secrets: &secrets,
        time_limit: Duration::from_secs(20),
        max_bytes: 100,
        stop: watch::channel(false).1,
        input: &input,
        opened: &opened,
    };
    let got = KafkaKind::default().perform(&target, &decided, ctx).await.unwrap();
    assert!(got.truncated && got.stdout.len() <= 100, "{}", got.stdout.len());
}

#[tokio::test]
async fn a_stop_that_comes_while_the_doctor_waits_ends_it() {
    let world = world("kafka-doctor-stop");
    let target = with_client(&world, "#!/bin/sh\nexec /bin/sleep 60\n");
    let (send, stop) = watch::channel(false);
    let secrets = Env::new();
    let opened = Opened {
        target: target.clone(),
        extras: object(&json!({ "programs": target["programs"] })),
        ..Opened::default()
    };
    let started = std::time::Instant::now();
    let kind = KafkaKind::default();
    let check = kind.doctor(CheckCtx {
        env: &world.env,
        secrets: &secrets,
        time_limit: Duration::from_secs(60),
        stop,
        opened: &opened,
        extra_ca_bundle: None,
    });
    let later = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        send.send(true).unwrap();
    };
    let (check, ()) = tokio::join!(check, later);
    assert!(!check.ok);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

/// Private files of another target stand beside the own one; `place` is stopped by the stop of the open.
struct OtherFiles {
    stops: std::sync::Mutex<Vec<bool>>,
}

impl SecretFiles for OtherFiles {
    fn place<'a>(&'a self, file: PlaceFile<'a>) -> Boxed<'a, Result<String, String>> {
        self.stops
            .lock()
            .unwrap()
            .push(file.stop.as_ref().is_some_and(|stop| *stop.borrow()));
        let made = format!("/private/{}.{}", file.target, file.key);
        Box::pin(async { Ok(made) })
    }

    fn remove_target(&self, _: &str) -> bool {
        true
    }

    fn hide(&self, text: &str) -> String {
        text.to_owned()
    }

    fn paths(&self) -> Vec<String> {
        vec![
            "/private/other.clientConfig".into(),
            "/private/logs.clientConfig".into(),
        ]
    }
}

#[tokio::test]
async fn open_takes_its_own_private_path_and_gives_the_stop_to_place() {
    let world = world("kafka-private");
    let mut target = record(&world);
    target.insert("clientConfig".into(), "env CLIENT_FILE".into());
    let files = Arc::new(OtherFiles {
        stops: std::sync::Mutex::default(),
    });
    let (send, stop) = watch::channel(false);
    send.send(true).unwrap();
    let opened = open_stopped(&KafkaKind::default(), &world, &target, files.clone(), stop)
        .await
        .unwrap();
    assert_eq!(opened.extras["privatePaths"], json!(["/private/logs.clientConfig"]));
    assert_eq!(*files.stops.lock().unwrap(), [true]);
}

// Node kills the client of a call and of the doctor check at the limit.
#[tokio::test]
async fn the_client_of_a_call_and_of_the_check_is_killed_at_the_limit() {
    let world = world("kafka-signals");
    let record = record(&world);
    let topics = world.programs["topics"].as_str().unwrap().to_owned();
    std::fs::write(&topics, common::ENDLESS).unwrap();
    let limit = Duration::from_secs(2);

    let mut decided: Decided = Decision::Allowed {
        rule: "r".into(),
        trace: None,
    }
    .into();
    decided.argv = Some(vec!["topics".to_owned(), "--list".to_owned()]);
    let secrets = Env::new();
    let opened = Opened {
        target: record.clone(),
        extras: object(&json!({ "programs": world.programs })),
        ..Opened::default()
    };
    let input = Value::Null;
    let ctx = CallCtx {
        env: &world.env,
        secrets: &secrets,
        time_limit: limit,
        max_bytes: 262_144,
        stop: watch::channel(false).1,
        input: &input,
        opened: &opened,
    };
    let got = KafkaKind::default().perform(&record, &decided, ctx).await.unwrap();
    assert!(got.timed_out, "{}", got.stderr);
    assert_eq!(common::signals_of(&topics), "start\n", "a call");

    let ctx = CheckCtx {
        env: &world.env,
        secrets: &secrets,
        time_limit: limit,
        stop: watch::channel(false).1,
        opened: &opened,
        extra_ca_bundle: None,
    };
    assert!(!KafkaKind::default().doctor(ctx).await.ok);
    assert_eq!(common::signals_of(&topics), "start\n", "the check");
}

// The values that answers hide of a client file of this text, given as a path.
fn hidden_of(name: &str, text: Option<&str>) -> Vec<String> {
    let scratch = Scratch::new(name);
    let file = match text {
        Some(text) => scratch.file("client.properties", text, 0o600),
        None => scratch.at("not-there"),
    };
    let target = object(&json!({ "clientConfig": file }));
    KafkaKind::default().hidden_now(&Opened {
        target,
        ..Opened::default()
    })
}

// test/private-files-errors.test.js, "the password values of a kafka client file are hidden whatever its source".
#[test]
fn the_passwords_of_a_client_file_are_hidden_and_no_other_value() {
    let jaas = r#"sasl.jaas.config=org.example.Login required username="report" password="made-up-pw-1";"#;
    let text = format!("security.protocol=SASL_SSL\n{jaas}\nssl.key.password: made-up-pw-2\n");
    let hidden = hidden_of("kafka-jaas", Some(&text));
    for value in ["made-up-pw-1", "made-up-pw-2"] {
        assert!(hidden.iter().any(|one| one == value), "{value}: {hidden:?}");
    }
    assert!(!hidden.iter().any(|one| one == "SASL_SSL"), "{hidden:?}");
    assert!(hidden_of("kafka-none", None).is_empty());
    let null = object(&json!({ "clientConfig": null }));
    let opened = Opened {
        target: null,
        ..Opened::default()
    };
    assert!(KafkaKind::default().hidden_now(&opened).is_empty());
    assert!(KafkaKind::default().hidden_now(&Opened::default()).is_empty());
}

// test/private-files-errors.test.js, "the password values of a .properties file are read as Java reads them", and the
// file that ends in a continued line.
#[test]
fn the_passwords_of_a_properties_file_are_read_as_java_reads_them() {
    let text = [
        "# sasl.password=made-up-comment",
        "! ssl.key.password=made-up-comment-2",
        "sasl.password made-up-space",
        "\tssl.key.password\t=\tmade\\:up-escape",
        "ssl.keystore.password:made-\\",
        "    up-continued",
        "oauth.client.secret = made\\u002dup-unicode",
        "oauth\\ token=made\\tup-tab",
        "ssl.truststore.password=made-up-slash\\\\",
        "sasl.jaas.config=org.example.Login required username=\"report\" \\",
        "  password=\"made\\\\\"up-jaas\";",
        "proxy.password",
        "client.id=not-a-password",
    ]
    .join("\r\n");
    let hidden = hidden_of("kafka-java", Some(&text));
    for value in [
        "made-up-space",
        "made:up-escape",
        "made\\:up-escape",
        "made-up-continued",
        "made-up-unicode",
        "made\tup-tab",
        "made-up-slash\\",
        "made\"up-jaas",
    ] {
        assert!(hidden.iter().any(|one| one == value), "{value:?}: {hidden:?}");
    }
    assert!(
        !hidden
            .iter()
            .any(|one| one.is_empty() || one.contains("comment") || one.contains("not-a-password")),
        "{hidden:?}"
    );
    assert_eq!(
        hidden_of("kafka-last", Some("sasl.password=made-up-last\\")),
        ["made-up-last"]
    );
}
