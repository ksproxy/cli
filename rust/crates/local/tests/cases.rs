//! The cases of the JavaScript tests of the kind local, one test or more for each; CASES.md says which covers which.

use ksp_base::Env;
use serde_json::{Value, json};

mod common;
use common::{Scratch, call, data_volume_misses_tmp, decide, decide_on};

fn state_env(scratch: &Scratch) -> Env {
    let mut env = Env::new();
    env.insert("KSPROXY_STATE_DIR".into(), scratch.at("st"));
    env.insert("KSPROXY_CONFIG_DIR".into(), scratch.at("cfg"));
    env
}

// Found by the random calls: an edited session.
#[test]
fn a_target_without_a_folder_allows_nothing() {
    let scratch = Scratch::new("no-folder");
    let env = state_env(&scratch);
    for cwd in [json!(null), json!(""), json!(5), json!(["/srv"]), json!({"a": 1})] {
        let target = json!({"name": "infra", "cwd": cwd, "allow": ["uptime"], "protected": []});
        let got = decide(&target, &"uptime".into(), &env);
        assert_eq!(got["allowed"], false, "{cwd}");
        assert_eq!(got["short"], "folder not allowed", "{cwd}");
    }
    let got = decide(&json!({"name": "infra", "allow": ["uptime"]}), &"uptime".into(), &env);
    assert_eq!(got["short"], "folder not allowed");
}

/// The folder and target of test/review-local.test.js.
fn reviewed(name: &str) -> (Scratch, Value, Env) {
    let scratch = Scratch::new(name);
    let work = scratch.dir("work");
    scratch.dir("work/sub");
    scratch.file("work/a.txt", "a\n");
    scratch.dir("st/session");
    scratch.link("/etc", "work/out");
    scratch.link(&scratch.at("st"), "work/stlink");
    let target = json!({
        "kind": "local", "name": "repo", "cwd": work, "allow": ["pwd"], "protected": [], "review": true,
        "programs": ["ls", "git"],
    });
    let env = state_env(&scratch);
    (scratch, target, env)
}

/// Why the words of a command that no rule allows are not sent to the reviewer; None when they are.
fn not_reviewed(target: &Value, command: &str, env: &Env) -> Option<String> {
    let got = decide(target, &command.into(), env);
    assert_eq!(got["allowed"], false, "{command}");
    let why = got.get("notReviewed").and_then(Value::as_str).map(str::to_owned);
    assert_eq!(why.is_none(), got.get("argv").is_some(), "{command}: {got}");
    why
}

// review-local: a listed program with simple flags and paths inside the folder may go to the reviewer
#[test]
fn simple_flags_and_paths_inside_go_to_the_reviewer() {
    let (_scratch, target, env) = reviewed("review-simple");
    for command in ["ls", "ls -la sub a.txt", "git log --oneline -n 20"] {
        assert_eq!(not_reviewed(&target, command, &env), None, "{command}");
    }
}

// review-local: a program the user did not list is never reviewed
#[test]
fn a_program_that_is_not_listed_is_never_reviewed() {
    let (_scratch, mut target, env) = reviewed("review-program");
    let why = |program: &str| format!("the program {program} is not one the reviewer may approve for this target");
    for program in ["sh", "./ls", "/bin/ls"] {
        assert_eq!(
            not_reviewed(&target, &format!("{program} a.txt"), &env),
            Some(why(program))
        );
    }
    target.as_object_mut().expect("an object").shift_remove("programs");
    assert_eq!(not_reviewed(&target, "ls", &env), Some(why("ls")));
}

// review-local: a flag that carries a value, and anything that is neither a flag nor a plain value, is refused
#[test]
fn a_flag_with_a_value_is_not_reviewed() {
    let (_scratch, target, env) = reviewed("review-flags");
    for arg in [
        "--file=a.txt",
        "-C/etc",
        "--x.y",
        "-d@a.txt",
        "--",
        "-",
        "/etc/hosts",
        "a@b",
        "a:b",
        "---x",
        "-_x",
        "a=b",
        "a%b",
        "a+b",
        "a,b",
    ] {
        let why = format!("the argument {arg} is neither a simple flag nor a plain name or path");
        assert_eq!(not_reviewed(&target, &format!("ls {arg}"), &env), Some(why), "{arg}");
    }
}

// review-local: a value glued to a flag with letters only looks like a flag and is left to the model
// review-local: a value glued to a flag must stay in the folder when it names an entry there
#[test]
fn a_value_glued_to_a_flag_stays_in_the_folder() {
    let (_scratch, target, env) = reviewed("review-glued");
    for command in ["ls -Csub", "ls -la", "ls -la -Csub -n -outx"] {
        assert_eq!(not_reviewed(&target, command, &env), None, "{command}");
    }
    let outside = "the argument out points outside this target's folder";
    for arg in ["-oout", "-Cout", "-about", "--oout"] {
        assert_eq!(
            not_reviewed(&target, &format!("ls {arg}"), &env).as_deref(),
            Some(outside),
            "{arg}"
        );
    }
    let own = "ksproxy's own files are off limits";
    assert_eq!(not_reviewed(&target, "ls -Cstlink", &env).as_deref(), Some(own));
}

// review-local: a plain argument must stay in the folder
#[test]
fn a_reviewed_argument_stays_in_the_folder() {
    let (_scratch, target, env) = reviewed("review-plain");
    let outside = |arg: &str| format!("the argument {arg} points outside this target's folder");
    let cases = [
        ("ls ../x", "the argument ../x contains \"..\"".to_owned()),
        ("ls out/hosts", outside("out/hosts")),
        ("ls out", outside("out")),
        ("ls sub out/hosts", outside("out/hosts")),
        ("ls stlink", "ksproxy's own files are off limits".to_owned()),
    ];
    for (command, why) in cases {
        assert_eq!(not_reviewed(&target, command, &env), Some(why), "{command}");
    }
}

fn open(target: &Value, env: &Env, problem: Option<&str>) -> Value {
    let env: serde_json::Map<String, Value> = env.iter().map(|(k, v)| (k.clone(), v.clone().into())).collect();
    let ctx = json!({ "env": env, "secretFiles": [], "secretFilesProblem": problem });
    call("open", &[target.clone(), ctx]).expect("open")
}

// src/kinds/local/index.js, open: what stops a folder
#[test]
fn open_fails_for_another_inventory_that_cannot_be_read_and_for_a_folder_that_will_not_do() {
    let scratch = Scratch::new("open-fails");
    let env = state_env(&scratch);
    let work = scratch.dir("work");
    let got = open(&json!({"cwd": work}), &env, Some("cannot read x.json"));
    assert_eq!(got, json!({"ok": false, "error": "cannot read x.json"}));
    let gone = scratch.at("gone");
    let got = open(&json!({"cwd": gone}), &env, Some(""));
    assert_eq!(got, json!({"ok": false, "error": format!("folder not found: {gone}")}));
}

// src/kinds/local/index.js, named: at most three names, then "and N more"
#[test]
fn the_note_about_secret_files_names_three_of_them() {
    let scratch = Scratch::new("open-loose");
    let env = state_env(&scratch);
    let work = scratch.dir("work");
    for name in ["id_rsa", "b.pem", "a.key", ".env"] {
        scratch.file(&format!("work/{name}"), "x\n");
    }
    let got = open(&json!({"cwd": work}), &env, None);
    let note =
        "holds .env, a.key, b.pem and 1 more: list them in \"protect\" to also refuse commands given the whole folder";
    assert_eq!(got["notes"], json!([note]));
}

// Texts for an edited session, as Node writes them.
#[test]
fn an_edited_session_gives_the_texts_of_node() {
    assert_eq!(
        call("count", &[json!({"allow": "any"})]),
        Ok(json!("everything allowed"))
    );
    let target = json!({"name": "a", "allow": [], "state": "up", "review": true, "programs": ["ls", null, 5]});
    let section = call("agentSection", &[target]).expect("a text");
    assert!(
        section.as_str().expect("a text").contains("can be reviewed: ls, , 5. "),
        "{section}"
    );
}

#[test]
fn a_decision_without_words_starts_nothing() {
    let ctx = json!({"dir": "/s", "env": {}, "session": {"targets": []}});
    let got = call("command", &[json!({"cwd": "/srv"}), json!({"argv": []}), ctx]);
    assert_eq!(got, Err("no command to run".to_owned()));
}

// Review of 1def952: the notes of an edited session, as Node writes them.
#[test]
fn the_notes_list_the_rules_of_an_edited_session_as_node_does() {
    let notes = |target: Value| {
        let section = call("agentSection", std::slice::from_ref(&target)).expect("a text");
        let count = call("count", &[target]).expect("a text");
        (section.as_str().expect("a text").to_owned(), count)
    };
    let (section, count) = notes(json!({
        "name": "a", "allow": ["ls", 5, null, {"a": 1}], "block": ["rm", 7, null], "state": "up",
    }));
    assert!(
        section.contains("\n- Allowed commands: ls; 5; ; [object Object]\n"),
        "{section}"
    );
    assert!(
        section.contains("\n- Blocked commands: rm; 7;  (refused whatever"),
        "{section}"
    );
    assert_eq!(count, "4 rules");

    let (section, _) = notes(json!({"name": 5, "description": 7, "allow": [], "state": "up"}));
    assert!(
        section.starts_with("### Local folder `5` - 7\n\n- Tool: `local_exec` with `target: \"5\"`\n"),
        "{section}"
    );
    let (section, _) = notes(json!({"name": null, "description": 0, "allow": [], "state": "up"}));
    assert!(section.starts_with("### Local folder `null`\n"), "{section}");
    let (section, _) = notes(json!({"allow": "any", "state": "up"}));
    assert!(section.starts_with("### Local folder `undefined`\n"), "{section}");
    assert!(section.contains("\n- Allowed commands: any command\n"), "{section}");
}

// Review of 1def952: without a folder the program would run where ksproxy runs.
#[test]
fn a_call_without_a_folder_starts_nothing() {
    let ctx = json!({"env": {}, "session": {"targets": []}});
    for target in [json!({}), json!({"cwd": ""}), json!({"cwd": 5})] {
        let got = call("command", &[target.clone(), json!({"argv": ["ls"]}), ctx.clone()]);
        assert_eq!(got, Err("no folder to run in".to_owned()), "{target}");
    }
}

// Review by faults put into the crate: of two refusals for a command that is not plain, the one that says more.
#[test]
fn a_command_that_is_not_plain_shows_the_refusal_that_says_more() {
    let scratch = Scratch::new("preferred");
    let work = scratch.dir("work");
    scratch.file("outside.txt", "x\n");
    scratch.link(&scratch.at("outside.txt"), "work/lo");
    let target = json!({"name": "a", "cwd": work, "allow": ["cat * lo $(id)", "cat a=b * $(id)"]});
    let got = decide(&target, &"cat a=b lo $(id)".into(), &state_env(&scratch));
    assert_eq!(got["allowed"], false);
    assert_eq!(got["short"], "outside the folder", "{got}");
}

// local-paths B1: the other spelling of a path on a Mac's data volume. cases/data-volume.mjs prints the same table
// for Node.
#[test]
fn the_data_spelling_of_a_folder_answers_as_the_machine_does() {
    let scratch = Scratch::new("data-volume");
    scratch.dir("work");
    scratch.file("work/a.txt", "a\n");
    let env = state_env(&scratch);
    // The scratch folder is under the real /tmp; this is the same folder by the name /tmp.
    let name = scratch.path.rsplit('/').next().expect("a name");
    let data = "/System/Volumes/Data";
    let real = format!("{}/work", scratch.path);
    let by_tmp = format!("/tmp/{name}/work");
    let not_there = format!("{data}/tmp/ksp-data-not-there/work");
    let folders = [
        (by_tmp.clone(), false),
        (real.clone(), false),
        (format!("{data}{real}"), false),
        (format!("{data}{by_tmp}"), data_volume_misses_tmp()),
        (not_there, data_volume_misses_tmp()),
    ];
    for (cwd, outside) in folders {
        for command in ["cat a.txt", "cat ./missing.txt"] {
            let target = json!({"name": "a", "cwd": cwd, "allow": ["cat *"]});
            let got = decide_on(&target, &command.into(), &env, &"darwin".into());
            let answer = if got["allowed"] == true {
                "allowed"
            } else {
                got["short"].as_str().expect("why")
            };
            assert_eq!(
                answer,
                if outside { "outside the folder" } else { "allowed" },
                "{cwd}: {command}"
            );
        }
    }
}
