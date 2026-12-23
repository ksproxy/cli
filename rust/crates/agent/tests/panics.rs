//! A panic of a kind ends no server: the call is answered and logged, and no text of the panic is written. One test,
//! as the panic hook is that of the process.

use ksp_agent::tools::{BrokerContext, CallContext, OpenState, OpenTarget, Review, answer_call, call_tool};
use ksp_base::Env;
use ksp_base::traits::Opened;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

mod common;
use common::{Learned, Link, World, diff_kinds, refused};

static SHOWN: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[tokio::test(flavor = "multi_thread")]
async fn a_panic_of_a_kind_is_an_internal_error_with_its_line_in_the_log() {
    std::panic::set_hook(Box::new(|info| SHOWN.lock().unwrap().push(info.to_string())));
    let world = World::new("panics");
    let (kinds, link) = (diff_kinds(), Link::default());
    let say = |_: &str| {};
    let ctx = CallContext::new(&kinds, &link, &world.env, &say);
    let fake = |extra: &str| {
        let mut target = json!({"kind": "fake", "name": "one", "description": "", "allow": "any", "state": "up"});
        target[extra] = true.into();
        target
    };
    let args = json!({"target": "one", "command": "ls"});
    let entries = |world: &World| -> Vec<(Value, Value)> {
        let log = world.audit();
        log.iter()
            .map(|e| (e["event"].clone(), e["decision"].clone()))
            .collect()
    };

    // In decide: refused, and in the log.
    world.session(json!([fake("panics_decide")]));
    let got = call_tool("fake_exec", &args, &ctx).await;
    assert_eq!(got.text, "internal error: the call could not be decided");
    assert!(got.is_error);
    assert_eq!(entries(&world), [(json!("call"), json!("refused"))]);
    assert_eq!(
        world.audit()[0]["reason"],
        "internal error: the call could not be decided"
    );

    // In the scrub: the call ran and is logged, and no output is shown.
    world.session(json!([fake("panics_scrub")]));
    world.output("out\n", "");
    let got = call_tool("fake_exec", &args, &ctx).await;
    assert_eq!(got.text, "exit code: 0\nthe output could not be shown");

    // The brokered side: decide, the hidden texts and the scrub.
    let session = json!({"targets": []});
    let review: Box<Review> = Box::new(|_| Box::pin(async { refused("not asked") }));
    let stop = tokio::sync::watch::channel(false).0;
    let ctx = BrokerContext {
        kinds: &kinds,
        session: &session,
        env: &world.env,
        signal: stop.subscribe(),
        review: &*review,
        stderr: &say,
        platform: ksp_base::paths::PLATFORM,
    };
    let request = json!({"kind": "fakeb", "name": "db1", "input": "select", "timeoutSeconds": 1});
    for (target, extras, want) in [
        (
            json!({"panics_decide": true}),
            json!({}),
            "REFUSED (fakeb db1): the call failed inside the session",
        ),
        (
            json!({"allow": "any"}),
            json!({"panics": "hidden"}),
            "REFUSED (fakeb db1): the call failed inside the session",
        ),
    ] {
        let open = Arc::new(OpenTarget {
            target: target.as_object().unwrap().clone(),
            secrets: Env::default(),
            opened: Arc::new(Opened {
                extras: extras.as_object().unwrap().clone(),
                ..Opened::default()
            }),
            running: None,
            cut: None,
        });
        let before = world.audit().len();
        let got = answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx).await;
        assert_eq!(got.text, want);
        assert_eq!(world.audit().len(), before + 1);
    }
    // The hidden texts are read again after the call: it ran and is logged, and no output is shown.
    let extras =
        json!({"panics": "later", "learns": "token", "result": {"exitCode": 0, "stdout": "out", "stderr": ""}});
    let open = Arc::new(OpenTarget {
        target: json!({"allow": "any"}).as_object().unwrap().clone(),
        secrets: Env::default(),
        opened: Arc::new(Opened {
            extras: extras.as_object().unwrap().clone(),
            held: Some(Arc::new(Learned::default())),
            ..Opened::default()
        }),
        running: None,
        cut: None,
    });
    let got = answer_call(&request, |_| Some(OpenState::Open(open.clone())), &ctx).await;
    assert_eq!(got.text, "exit code: 0\nthe output could not be shown");
    let shown = SHOWN.lock().unwrap();
    assert!(shown.iter().all(|line| !line.contains("S3cr3t")), "{shown:?}");
}
