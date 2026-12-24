//! The case of test/kube-from-file.test.js that runs `start`: `--from-file` in a whole session.
//!
//! Not here: the cases of the rules, of the inventory, of the section of AGENT.md and of `check`, which are of other
//! parts.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/kubectl_rows.rs"]
mod kubectl;
#[path = "said_support/mod.rs"]
mod said_support;
#[path = "support/session.rs"]
mod session;
mod support;

use ksp_base::js;
use ksp_start::start::StartOptions;
use serde_json::json;

use said_support::*;

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    listener.local_addr().expect("a port").port()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_runs_create_configmap_with_a_file_and_a_folder_inside_file_roots_and_refuses_one_outside() {
    let mut world = world(json!({}));
    let base = std::fs::canonicalize(world.folder.at("")).expect("the folder");
    let base = base.to_str().expect("UTF-8");
    let base = base.trim_end_matches('/');
    let root = format!("{base}/root");
    let file = format!("{root}/app.conf");
    let folder = format!("{root}/web");
    let outside = format!("{base}/outside.txt");
    std::fs::create_dir_all(&folder).expect("the folder");
    for path in [&file, &outside, &format!("{folder}/a.txt")] {
        std::fs::write(path, "a=1\n").expect("a file");
    }
    let kubeconfig = format!("{base}/kube.yaml");
    std::fs::write(&kubeconfig, "apiVersion: v1\n").expect("a kubeconfig");
    let cluster = |name: &str| {
        json!({"name": name, "kubeconfig": kubeconfig, "proxyPort": free_port(), "description": "lab cluster",
            "allow": ["get ...", "create configmap ..."]})
    };
    let mut lab = cluster("lab");
    lab["fileRoots"] = json!([root]);
    let inventory = json!({"ssh": [], "kubernetes": [lab, cluster("lab2")]});
    std::fs::write(world.folder.at("c/inventory.json"), js::stringify(&inventory)).expect("written");

    // Each run of kubectl that is no proxy leaves a line.
    let mut env = world.env.clone();
    kubectl::with_kubectl(&world.folder, &mut env);
    let inner = env["KSPROXY_KUBECTL"].clone();
    let runs = world.folder.at("runs");
    let script = format!(
        "#!/bin/sh\ncase \" $* \" in *\" proxy \"*) ;; *) echo run >> '{runs}';; esac\nexec '{inner}' \"$@\"\n"
    );
    env.insert("KSPROXY_KUBECTL".into(), world.folder.script("kubectl-logged", &script));
    world.env = env;

    let kinds = kinds_with(Vec::new());
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let started = session::run(&world.env, options, |_| {});
    started.ready().await;

    let session = world.session().expect("the session");
    let lab = &session["targets"][0];
    assert_eq!(lab["fileRoots"], json!([root]));
    let protected = lab["protected"].as_array().expect("protected");
    assert!(protected.contains(&json!(kubeconfig)), "{protected:?}");
    assert!(lab.get("protectedProblem").is_none(), "{lab}");
    let keys: Vec<&String> = session["targets"][1].as_object().expect("lab2").keys().collect();
    assert_eq!(
        keys,
        [
            "kind",
            "name",
            "description",
            "allow",
            "proxyPort",
            "manifestRoots",
            "tunnel",
            "state"
        ]
    );

    let run = |cluster: &'static str, args: Vec<String>| {
        let (env, kinds) = (world.env.clone(), kinds.clone());
        async move { call(&env, &kinds, "kubectl", json!({"cluster": cluster, "args": args})).await }
    };
    let words = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect::<Vec<_>>();
    let of_file = format!("--from-file={file}");
    for args in [
        words(&["create", "configmap", "web-config", "-n", "shop", &of_file]),
        words(&["create", "configmap", "web-files", "-n", "shop", "--from-file", &folder]),
    ] {
        let (failed, text) = run("lab", args.clone()).await;
        assert!(!failed, "{text}");
        // The words that the program got, after those that name the cluster: unchanged.
        let got = format!("{:?}", [words(&["--context", "lab"]), args].concat());
        assert!(text.contains(got.trim_start_matches('[')), "{text}");
    }
    let count = || world.folder.read("runs").lines().count();
    assert_eq!(count(), 2);
    let (failed, text) = run(
        "lab",
        words(&["create", "configmap", "x", &format!("--from-file={outside}")]),
    )
    .await;
    assert!(
        failed && text.contains("--from-file path is outside the configured fileRoots"),
        "{text}"
    );
    let (failed, text) = run("lab2", words(&["create", "configmap", "x", &of_file])).await;
    let want = "--from-file is refused because this target has no fileRoots configured";
    assert!(failed && text.contains(want), "{text}");
    assert_eq!(count(), 2, "the refused calls started nothing");
    let refused: Vec<String> = entries(&world.env, "call")
        .iter()
        .filter(|entry| entry["decision"] == "refused")
        .map(|entry| js::to_text(&entry["short"]))
        .collect();
    assert_eq!(refused, ["--from-file: outside fileRoots", "no fileRoots"]);
    let (code, _, err) = started.stop().await;
    assert_eq!(code, Ok(0), "{err}");
}
