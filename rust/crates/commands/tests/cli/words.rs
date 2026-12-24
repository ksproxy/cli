//! The words of the command line: help, version, takeProject and the usage errors. From test/cli, cli-inproc and
//! projects-cli, and the recorded answers of takeProject.

use crate::common::{Ran, World, run};
use ksp_base::Env;
use ksp_base::answers::{self, Thrown};
use ksp_base::paths::PROJECT_RULE;
use ksp_commands::cli::args::{Take, Taken, take_project};
use serde_json::{Value, json};

fn usage_error(ran: &Ran, message: &str) {
    assert_eq!(ran.code, 2, "{ran:?}");
    assert_eq!(ran.out, "");
    assert!(
        ran.err.starts_with(&format!("{message}\nUsage: ksproxy <command>\n")),
        "{message}: {}",
        ran.err
    );
}

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|word| (*word).to_owned()).collect()
}

// The object that takeProject gives.
fn object(taken: Result<Taken, String>, options: &Value) -> Value {
    let taken = match taken {
        Ok(taken) => taken,
        Err(error) => return json!({"error": error}),
    };
    let project = |name: &Option<String>| name.clone().map_or(Value::Null, Value::from);
    let projects: Vec<Value> = taken.projects.iter().map(project).collect();
    let mut out = if taken.all_projects {
        json!({"allProjects": true, "project": null, "projects": [], "rest": taken.rest})
    } else if options["list"] == true {
        json!({"project": project(taken.projects.first().unwrap()), "projects": projects, "rest": taken.rest})
    } else {
        json!({"project": project(taken.projects.first().unwrap()), "rest": taken.rest})
    };
    if options["named"] == true && !taken.all_projects {
        out["named"] = taken.named.into();
    }
    out
}

#[test]
fn the_recorded_answers_of_take_project() {
    let count = answers::check("cli", "takeProject", |a| {
        let args: Vec<String> = a[0]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w.as_str().unwrap().to_owned())
            .collect();
        let options = a.get(1).cloned().unwrap_or_else(|| json!({}));
        let env: Option<Env> = options.get("env").and_then(Value::as_object).map(|env| {
            env.iter()
                .map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned()))
                .collect()
        });
        let flag = |name: &str| options[name] == true;
        let take = Take {
            before_kind: flag("beforeKind"),
            list: flag("list"),
            env: env.as_ref(),
            named: flag("named"),
            all_projects: flag("allProjects"),
        };
        Ok::<_, Thrown>(object(take_project(&args, take), &options))
    });
    assert!(count > 80, "{count}");
}

#[tokio::test(flavor = "multi_thread")]
async fn help_no_arguments_and_the_version_print_to_stdout() {
    for args in [&[][..], &["--help"], &["-h"]] {
        let ran = run(args, &Env::new()).await;
        assert_eq!((ran.code, ran.err.as_str()), (0, ""));
        assert!(ran.out.starts_with("Usage: ksproxy <command>\n"));
        for word in ["start", "status", "check", "init", "mcp"] {
            assert!(ran.out.contains(word), "{word}");
        }
    }
    let version = run(&["--version"], &Env::new()).await;
    assert_eq!(
        version,
        Ran {
            code: 0,
            out: format!("{}\n", env!("CARGO_PKG_VERSION")),
            err: String::new()
        }
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_command_and_an_unknown_start_flag_are_usage_errors() {
    let env = Env::new();
    usage_error(&run(&["frobnicate"], &env).await, "unknown command: frobnicate");
    usage_error(&run(&["--interactive"], &env).await, "unknown command: --interactive");
    usage_error(&run(&["nope"], &env).await, "unknown command: nope");
    for (args, message) in [
        (&["start", "--bogus"][..], "unknown option for start: --bogus"),
        (&["start", "--ssh"], "--ssh needs a comma-separated list of names"),
        (&["start", "--kube"], "--kube needs a comma-separated list of names"),
        (&["start", "--local"], "--local needs a comma-separated list of names"),
        (&["start", "--web"], "unknown option for start: --web"),
    ] {
        usage_error(&run(args, &env).await, message);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn log_arguments_are_validated() {
    let world = World::new();
    world.log("st/logs/audit.log", &[json!({"event": "list"})]);
    let number = "-n needs a number from 1 to 5000";
    for (args, message) in [
        (&["-n"][..], number),
        (&["-n", "abc"], number),
        (&["-n", "0"], number),
        (&["-n", "5001"], number),
        (&["-n", "-3"], number),
        (&["-n", "1.5"], number),
        (&["-n", "99999999999999999999999999"], number),
        (&["--bogus"], "unknown option for log: --bogus"),
        (&["extra"], "unknown option for log: extra"),
        (&["--from"], "--from needs an address"),
    ] {
        let line: Vec<&str> = std::iter::once("log").chain(args.iter().copied()).collect();
        usage_error(&world.run(&line).await, message);
    }
    assert_eq!(world.run(&["log", "-n", "5000"]).await.code, 0);
    assert_eq!(world.run(&["log", "-n", "0005"]).await.code, 0);
}

#[test]
fn take_project_takes_the_flag_in_both_spellings_and_leaves_the_other_words() {
    let take = |args: &[&str]| take_project(&words(args), Take::default()).unwrap();
    let got = take(&["--all", "--project", "shop", "-v"]);
    assert_eq!((got.project(), &got.rest), (Some("shop"), &words(&["--all", "-v"])));
    assert_eq!(take(&["--project=shop"]).project(), Some("shop"));
    assert_eq!(take(&["--project", "default"]).project(), None);
    assert_eq!(take(&["x"]).project(), None);
}

#[test]
fn take_project_refuses_a_flag_twice_without_a_value_or_with_a_bad_name() {
    let refused = |args: &[&str], list: bool| {
        take_project(
            &words(args),
            Take {
                list,
                ..Take::default()
            },
        )
        .unwrap_err()
    };
    assert_eq!(
        refused(&["--project", "a", "--project", "b"], false),
        "--project given twice"
    );
    assert_eq!(refused(&["--project"], false), "--project needs a project name");
    assert_eq!(refused(&["--project="], false), "--project needs a project name");
    assert_eq!(refused(&["--project", "Bad"], false), PROJECT_RULE);
    assert_eq!(
        refused(&["--project", "a,b"], false),
        "a list of projects works only with start"
    );
    assert_eq!(refused(&["--project", "a,b,a"], true), "--project names a twice");
    assert_eq!(refused(&["--project", "a,"], true), PROJECT_RULE);
}

#[test]
fn take_project_for_check_only_looks_before_the_kind() {
    let take = |args: &[&str]| {
        take_project(
            &words(args),
            Take {
                before_kind: true,
                ..Take::default()
            },
        )
    };
    let got = take(&["--project", "shop", "ssh", "web1", "--project", "x"]).unwrap();
    assert_eq!(
        (got.project(), &got.rest),
        (Some("shop"), &words(&["ssh", "web1", "--project", "x"]))
    );
}

#[test]
fn take_project_with_all_projects() {
    let take = |args: &[&str], before_kind: bool, all_projects: bool| {
        take_project(
            &words(args),
            Take {
                before_kind,
                all_projects,
                list: true,
                ..Take::default()
            },
        )
    };
    let got = take(&["--all", "--all-projects", "-v"], false, true).unwrap();
    assert!(got.all_projects && got.projects.is_empty());
    assert_eq!(got.rest, words(&["--all", "-v"]));
    assert!(!take(&["-v"], false, true).unwrap().all_projects);
    let both = "--all-projects and --project cannot be given together";
    for args in [
        &["--all-projects", "--project", "a"][..],
        &["--project=a", "--all-projects"],
    ] {
        assert_eq!(take(args, false, true).unwrap_err(), both);
    }
    assert_eq!(
        take(&["--all-projects", "--all-projects"], false, true).unwrap_err(),
        "--all-projects given twice"
    );
    let only = "--all-projects works only with start, doctor, validate, portforward, expose, mcp and mcp-template";
    for args in [
        &["--all-projects"][..],
        &["--project", "a", "--all-projects"],
        &["--all-projects", "--all-projects"],
    ] {
        assert_eq!(take(args, false, false).unwrap_err(), only);
    }
    assert_eq!(take(&["--all-projects", "ssh"], true, false).unwrap_err(), only);
    let after = take(&["ssh", "web1", "--all-projects"], true, false).unwrap();
    assert_eq!(after.rest, words(&["ssh", "web1", "--all-projects"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn all_projects_is_a_usage_error_for_every_command_that_does_not_take_it() {
    let world = World::new();
    world.put("cfg/inventory.json", "not json");
    let only = "--all-projects works only with start, doctor, validate, portforward, expose, mcp and mcp-template";
    for command in ["init", "status", "list", "reconnect", "log", "check", "frobnicate"] {
        usage_error(&world.run(&[command, "--all-projects"]).await, only);
    }
    assert!(!world.exists("st"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_line_of_start_and_doctor_with_all_projects_is_a_usage_error_before_anything_is_read() {
    let world = World::new();
    world.put("cfg/inventory.json", "not json");
    let one = |flag: &str| format!("{flag} names targets of one project; use it with a single --project");
    for command in ["start", "doctor"] {
        usage_error(
            &world.run(&[command, "--all-projects", "--ssh", "web1"]).await,
            &one("--ssh"),
        );
        usage_error(
            &world
                .run(&[command, "--project", "a,b", "--kube", "x", "--ssh", "y"])
                .await,
            &one("--ssh"),
        );
        usage_error(
            &world.run(&[command, "--all-projects", "--bogus"]).await,
            &format!("unknown option for {command}: --bogus"),
        );
    }
    usage_error(
        &world.run(&["start", "--all-projects", "--portforward", "x"]).await,
        &one("--portforward"),
    );
    let names = "target names belong to one project; use them with a single --project";
    usage_error(&world.run(&["doctor", "--all-projects", "web1"]).await, names);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_project_flag_is_a_usage_error_with_the_rule_before_anything_is_read() {
    let world = World::new();
    for command in [
        "init",
        "start",
        "doctor",
        "validate",
        "portforward",
        "status",
        "list",
        "reconnect",
        "log",
        "check",
        "mcp",
        "mcp-template",
        "expose",
    ] {
        usage_error(&world.run(&[command, "--project", "Bad"]).await, PROJECT_RULE);
    }
    assert!(!world.exists("cfg") && !world.exists("st"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_project_named_default_makes_the_flag_a_usage_error() {
    for (old, folder) in [("cfg/projects/default.json", false), ("st/p/default", true)] {
        let world = World::new();
        if folder {
            world.dir(old)
        } else {
            world.put(old, "{}")
        }
        let message = format!(
            "--project default now means inventory.json, but an old project named default is still here ({}); rename it, for example to default-old, and update its agent configs",
            world.at(old)
        );
        for command in ["init", "status", "log", "list", "check", "mcp", "expose"] {
            usage_error(&world.run(&[command, "--project", "default"]).await, &message);
        }
        assert_eq!(world.run(&["list"]).await.code, 1, "no flag, no refusal");
    }
    // The file is named first.
    let world = World::new();
    world.put("cfg/projects/default.json", "{}");
    world.dir("st/p/default");
    let ran = world.run(&["init", "--project=default"]).await;
    assert!(
        ran.err
            .contains(&format!("still here ({})", world.at("cfg/projects/default.json"))),
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn project_default_works_without_an_old_project_of_that_name() {
    let world = World::new();
    let ran = world.run(&["init", "--project", "default"]).await;
    assert_eq!(ran.code, 0, "{ran:?}");
    assert!(world.exists("cfg/inventory.json") && !world.exists("cfg/projects/default.json"));
    assert_eq!(
        world.run(&["init", "--project=default"]).await.out,
        format!("already exists: {}\n", world.at("cfg/inventory.json"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_value_with_the_end_of_a_line_after_the_equals_sign_is_no_value_of_a_flag() {
    // `.` of a JavaScript pattern takes no end of a line, so such a word is an unknown option.
    for word in ["--log-format={time}\nx", "--ssh=a\nb", "--extra-ca-file=/a\u{2028}"] {
        usage_error(
            &run(&["start", word], &Env::new()).await,
            &format!("unknown option for start: {word}"),
        );
    }
}
