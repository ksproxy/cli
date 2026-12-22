//! The recorded answers of the Node version for the kind (src/kinds/ssh/index.js) and for the words of init.js,
//! master.js and tunnel.js.

use ksp_base::answers::{self, Thrown};
use ksp_base::{Env, allowlist, checks, jumps};
use ksp_ssh::{init, master, tunnel};
use serde_json::{Value, json};

mod common;
use common::{call, env, node_ran_out_of_time, run_words, stream_words, text, texts};

#[test]
fn decide_answers_as_node() {
    let count = answers::check_marked("kinds.ssh.index", "default.decide", |a, marking| {
        // A target that is no object cannot reach `decide`: its type rules it out.
        if a[0].is_null() {
            return Err("Cannot read properties of null (reading 'jumps')".into());
        }
        let run = || call("decide", a);
        let got = if marking { allowlist::marked(run) } else { run() };
        Ok(node_ran_out_of_time(&a[0], &a[1], answers::in_node_words(got?)))
    });
    assert!(count > 10_000, "{count}");
}

/// One test for each function of the kind, so that they run at the same time.
macro_rules! functions {
    ($($name:ident $function:literal),* $(,)?) => {
        $(#[test]
        fn $name() {
            let port = |a: &mut [Value]| call($function, a).map_err(Thrown::from);
            answers::check("kinds.ssh.index", concat!("default.", $function), port);
        })*
    };
}

functions!(
    agent_section_answers_as_node "agentSection",
    check_extra_answers_as_node "checkExtra",
    command_answers_as_node "command",
    down_message_answers_as_node "downMessage",
    opening_message_answers_as_node "openingMessage",
    password_way_answers_as_node "passwordWay",
    prepare_answers_as_node "prepare",
    record_answers_as_node "record",
    rule_warnings_answers_as_node "ruleWarnings",
    secret_files_answers_as_node "secretFiles",
    secrets_answers_as_node "secrets",
    session_files_answers_as_node "sessionFiles",
    ssh_may_ask_answers_as_node "sshMayAsk",
    validate_answers_as_node "validate",
    word_places_answers_as_node "wordPlaces",
    words_not_for_review_answers_as_node "wordsNotForReview",
);

#[test]
fn init_answers_as_node() {
    answers::check("kinds.ssh.init", "parseInit", |a| Ok(json!(init::parse_init(&a[0])?)));
    answers::check("kinds.ssh.init", "usableInit", |a| {
        let given = Some(&a[0]).filter(|v| !answers::is_undefined(v));
        Ok(init::usable_init(given)?.map_or_else(answers::undefined, |list| json!(list)))
    });
    answers::check("kinds.ssh.init", "initInput", |a| {
        Ok(init::init_input(&texts(&a[0]), text(&a[1])).into())
    });
    answers::check("kinds.ssh.init", "initCheckArgs", |a| {
        let prefix = master::jump_prefix(a[0].get("jumps")).ok_or("no prefix")?;
        let (socket, host) = (text(&a[0]["socket"]), text(&a[0]["host"]));
        Ok(json!(init::init_check_args(
            socket,
            host,
            &prefix,
            text(&a[0]["init"][0])
        )))
    });
}

#[test]
fn the_words_of_master_answer_as_node() {
    answers::check("kinds.ssh.master", "jumpWords", |a| {
        // The short text of a reader is dropped here, as no caller shows it.
        let short = allowlist::tokenize_ssh_command(text(&a[0])).err().map(|e| e.short);
        let thrown = |message| Thrown { message, short };
        let (words, server) = master::jump_words(text(&a[0])).map_err(thrown)?;
        Ok(json!({ "words": words, "server": server }))
    });
    answers::check("kinds.ssh.master", "jumpPrefix", |a| {
        let given = a.first().filter(|v| !answers::is_undefined(v));
        Ok(json!(master::jump_prefix(given)))
    });
    answers::check("kinds.ssh.master", "masterArgs", |a| {
        let none = json!({});
        let how = a.get(3).unwrap_or(&none);
        let extra = a.get(2).map(texts).unwrap_or_default();
        let options = texts(&how["options"]);
        let login = master::Login {
            identity_file: how["identityFile"].as_str(),
            options: &options,
            batch: how["batch"] == true,
            password: how["password"] == true,
        };
        Ok(json!(master::master_args(text(&a[0]), text(&a[1]), &extra, login)))
    });
    answers::check("kinds.ssh.master", "controlArgs", |a| {
        Ok(json!(master::control_args(text(&a[0]), text(&a[1]), text(&a[2]))))
    });
    answers::check("kinds.ssh.master", "sshConfigText", |a| {
        let list = a[0].as_array().ok_or("no list")?;
        Ok(master::ssh_config_text(list.iter().map(|t| (text(&t["name"]), text(&t["socket"])))).into())
    });
    answers::check("kinds.ssh.master", "execArgs", |a| {
        Ok(json!(master::exec_args(text(&a[0]), text(&a[1]), text(&a[2]))))
    });
    answers::check("kinds.ssh.master", "masterPid", |a| {
        Ok(json!(master::master_pid(text(&a[0]))))
    });
    answers::check("kinds.ssh.master", "noQuestionEnv", |a| {
        let got = master::no_question_env(&env(&a[0]));
        // A map of variables has no order: it is compared as a map, and Node's order is given back.
        let want: Env = env(&a[0])
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .chain([
                ("SSH_ASKPASS".into(), "/usr/bin/false".into()),
                ("SSH_ASKPASS_REQUIRE".into(), "force".into()),
            ])
            .collect();
        assert!(got == want);
        let mut out = a[0].clone();
        for name in ["SSH_ASKPASS", "SSH_ASKPASS_REQUIRE"] {
            out[name] = got[name].clone().into();
        }
        Ok(out)
    });
}

#[test]
fn the_words_of_tunnel_answer_as_node() {
    answers::check("kinds.engines.tunnel", "isolationArgs", |a| {
        Ok(json!(tunnel::isolation_args(text(&a[0]))))
    });
    // The short text of a reader is dropped here, as no caller shows it.
    let thrown = |a: &Value, message: String| {
        let jumps = texts(&a["jumps"]);
        let mut errors = jumps
            .iter()
            .filter_map(|jump| allowlist::tokenize_ssh_command(jump).err());
        let short = errors.find(|error| error.message == message).map(|error| error.short);
        Thrown { message, short }
    };
    answers::check("kinds.engines.tunnel", "streamArgs", |a| {
        stream_words(&a[0]).map_err(|message| thrown(&a[0], message))
    });
    answers::check("kinds.engines.tunnel", "runArgs", |a| {
        run_words(&a[0]).map_err(|message| thrown(&a[0], message))
    });
    answers::check("kinds.engines.tunnel", "quieted", |a| {
        Ok(json!(tunnel::quieted(texts(&a[0]))?))
    });
    answers::check("kinds.engines.tunnel", "notLookedUp", |a| {
        Ok(tunnel::not_looked_up(text(&a[0])).into())
    });
}

/// The checks of the owner's words, which `ksp_base` has: the kind and the tunnels stand on them.
#[test]
fn the_checks_of_a_connection_answer_as_node() {
    answers::check("kinds.ssh.master", "parseJump", |a| {
        let jump = jumps::parse_jump(&texts(&a[0]))?;
        Ok(json!({ "options": jump.options, "server": jump.server }))
    });
    answers::check("kinds.ssh.master", "zshEqualsWord", |a| {
        Ok(jumps::zsh_equals_word(text(&a[0])).into())
    });
    answers::check("kinds.ssh.master", "checkSshOptions", |a| {
        let given = Some(&a[0]).filter(|v| !answers::is_undefined(v));
        Ok(json!(checks::check_ssh_options(given, text(&a[1])).map_err(|e| e.0)?))
    });
    answers::check("kinds.ssh.master", "knownHostsFiles", |a| {
        Ok(json!(checks::known_hosts_files(&a[0])))
    });
    answers::check("kinds.engines.tunnel", "checkTunnel", |a| {
        // Without the field the kinds do not ask; undefined is no object, as null is none.
        let given = if answers::is_undefined(&a[0]) {
            &Value::Null
        } else {
            &a[0]
        };
        Ok(checks::check_tunnel(given, text(&a[1])).map_err(|e| e.0)?.into())
    });
}
