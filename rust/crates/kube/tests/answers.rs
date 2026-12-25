//! The recorded answers of the Node version for src/kinds/kubernetes/index.js and cluster.js.

mod tmp_names {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-support/names.rs"));
}

use ksp_base::allowlist;
use ksp_base::answers::{self, Thrown};
use ksp_base::traits::Kind;
use ksp_kube::KubeKind;
use serde_json::Value;

mod common;
use common::{call, node_ran_out_of_time};

#[test]
fn the_gate_and_the_words_of_cluster_js_answer_as_node() {
    for function in [
        "hardRefusal",
        "hardRefusalDetail",
        "rejectPaths",
        "proxyArgs",
        "kubectlArgs",
        "kubeconfigText",
    ] {
        answers::check_in_real_tmp("kinds.kubernetes.cluster", function, |a| {
            call(function, a).map_err(Thrown::from)
        });
    }
}

/// A folder as deep as the one the tests of Node ran in, four folders down on every machine: some words are paths from
/// the folder that kubectl runs in, and `../../../../tmp/…` has to reach /tmp. The calls are replayed with the names as
/// recorded, also where /tmp is a link to /private/tmp: a longer name written in place of it would change where a path
/// with ".." ends.
struct Cwd(std::path::PathBuf);

impl Cwd {
    fn new() -> Cwd {
        let tmp = std::fs::canonicalize("/tmp").expect("/tmp");
        let top = tmp.join(format!("ksp-kube-cwd-{}", tmp_names::tag()));
        let mut folder = top.clone();
        // The names beside the "/" at the front.
        while folder.components().count() < 1 + 4 {
            folder.push("tree");
        }
        std::fs::create_dir_all(&folder).expect("a folder");
        std::env::set_current_dir(&folder).expect("the folder");
        Cwd(top)
    }
}

impl Drop for Cwd {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir("/");
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn decide_answers_as_node() {
    let _cwd = Cwd::new();
    answers::check_marked("kinds.kubernetes.index", "default.decide", |a, marking| {
        let mut run = || call("default.decide", a);
        let got = if marking { allowlist::marked(&mut run) } else { run() };
        got.map(|got| node_ran_out_of_time(&a[0], &a[1], answers::in_node_words(got)))
            .map_err(Thrown::from)
    });
}

#[test]
fn the_other_functions_of_the_kind_answer_as_node() {
    for function in [
        "agentSection",
        "ruleWarnings",
        "command",
        "downMessage",
        "openingMessage",
        "forCheck",
        "freeSample",
        "notForReview",
        "passwordWay",
        "prepare",
        "record",
        "scrubText",
        "secretFiles",
        "secrets",
        "sessionFiles",
        "sshMayAsk",
        "wordPlaces",
    ] {
        let name = format!("default.{function}");
        answers::check_in_real_tmp("kinds.kubernetes.index", &name, |a| {
            call(&name, a).map_err(Thrown::from)
        });
    }
}

/// `validate` adds its ports to the set it gets, which the recorded answers hold.
#[test]
fn validate_answers_as_node() {
    answers::check("kinds.kubernetes.index", "default.validate", |a| {
        call("default.validate", a).map_err(Thrown::from)
    });
}

/// `ports` of Node lists a port that a target does not have as undefined, which nothing reads.
#[test]
fn ports_answer_as_node() {
    answers::check("kinds.kubernetes.index", "default.ports", |a| {
        let entries = common::objects(&a[0]);
        let all: Vec<Value> = entries
            .iter()
            .flat_map(|entry| {
                let tunnel = entry.get("tunnel").and_then(|t| t.get("localPort"));
                [entry.get("proxyPort"), tunnel].map(|p| p.cloned().unwrap_or_else(answers::undefined))
            })
            .collect();
        let ports = KubeKind.ports(&entries).unwrap_or_default();
        let known: Vec<i64> = all.iter().filter_map(Value::as_i64).collect();
        assert_eq!(ports, known);
        Ok(all.into())
    });
}
