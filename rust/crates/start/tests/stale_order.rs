//! test/stale-order.test.js: what a killed run left is cleaned in reverse list order of the kinds.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/session.rs"]
mod session;
mod support;

use std::sync::{Arc, Mutex};

use ksp_base::checks::Checked;
use ksp_base::stand_ins::EchoKind;
use ksp_base::traits::{
    Boxed, CheckCtx, Checkup, Decided, Kind, Names, OpenCtx, OpenFailed, Opened, RecordCtx, Tool, ValidateCtx,
};
use ksp_base::{Env, Object};
use ksp_start::start::StartOptions;
use serde_json::{Value, json};
use session::{World, run};

const EA: Names = names("ea", "ea target", "ea target(s)");
const EB: Names = names("eb", "eb target", "eb target(s)");

const fn names(name: &'static str, noun: &'static str, count_noun: &'static str) -> Names {
    Names {
        key: name,
        flag: Some(name),
        label: name,
        word: name,
        noun,
        count_noun,
    }
}

struct Reaper(&'static Names, Arc<Mutex<Vec<&'static str>>>);

impl Kind for Reaper {
    fn names(&self) -> &'static Names {
        self.0
    }
    fn reap_stale<'a>(&'a self, _: &'a str, _: &'a Env) -> Boxed<'a, Vec<String>> {
        let name = self.0.key;
        self.1.lock().expect("a lock").push(name);
        Box::pin(async move { vec![format!("reaped {name}"), format!("reaped {name} again")] })
    }
    fn tool(&self) -> &'static Tool {
        EchoKind.tool()
    }
    fn definition(&self) -> Value {
        EchoKind.definition()
    }
    fn tool_bullet(&self) -> &'static str {
        EchoKind.tool_bullet()
    }
    fn sample(&self) -> Vec<Object> {
        Vec::new()
    }
    fn validate(&self, entry: &Object, place: &str, ctx: &mut ValidateCtx<'_>) -> Checked<Object> {
        EchoKind.validate(entry, place, ctx)
    }
    fn opening_message(&self, target: &Object, ca: Option<&str>) -> String {
        EchoKind.opening_message(target, ca)
    }
    fn open<'a>(&'a self, target: &'a Object, ctx: OpenCtx<'a>) -> Boxed<'a, Result<Opened, OpenFailed>> {
        EchoKind.open(target, ctx)
    }
    fn record(&self, opened: &Opened, ctx: &RecordCtx<'_>) -> Object {
        EchoKind.record(opened, ctx)
    }
    fn down_message(&self, target: &Object, state: &str, opened: &Opened) -> String {
        EchoKind.down_message(target, state, opened)
    }
    fn back_message(&self) -> &'static str {
        EchoKind.back_message()
    }
    fn doctor<'a>(&'a self, ctx: CheckCtx<'a>) -> Boxed<'a, Checkup> {
        EchoKind.doctor(ctx)
    }
    fn decide(&self, target: &Object, input: &Value, env: &Env) -> Decided {
        EchoKind.decide(target, input, env)
    }
    fn agent_section(&self, target: &Object) -> String {
        EchoKind.agent_section(target)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_killed_run_left_is_cleaned_in_reverse_list_order_and_each_kind_prints_in_that_order() {
    let world = World::new(&json!({ "targets": { "ssh": [
        { "name": "web1", "host": "web1.example.com", "allow": ["uptime"] }
    ] } }));
    let asked: Arc<Mutex<Vec<&'static str>>> = Arc::default();
    let mut kinds = ksp_kinds::all();
    kinds.0.push(Arc::new(Reaper(&EA, asked.clone())));
    kinds.0.push(Arc::new(Reaper(&EB, asked.clone())));
    let kinds = Arc::new(kinds);
    let options = StartOptions {
        all: true,
        ..StartOptions::default()
    };
    let running = run(&world.env, options, |host| host.kinds = kinds);
    running.ready().await;
    assert_eq!(*asked.lock().expect("a lock"), ["eb", "ea"]);
    let err = running.err.text();
    let at = ["reaped eb\n", "reaped eb again\n", "reaped ea\n", "reaped ea again\n"].map(|line| err.find(line));
    assert!(at.iter().all(Option::is_some) && at.is_sorted(), "{err}");
    assert_eq!(running.stop().await.0, Ok(0));
}
