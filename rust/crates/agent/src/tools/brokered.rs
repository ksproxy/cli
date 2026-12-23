//! `answerCall` of src/tools.js: one brokered call inside `ksproxy start`, and the state of the tunnel of a target.

use super::call::{
    CallEntry, STOPPED_DURING, allowed_fields, audited_detail, decide_marked, detail_problem, origin_fields,
    output_failed, review_step, stop_of, with_listener_key,
};
use super::contain::{contain, contain_future};
use super::output::{self, Ended, Fit, Given};
use super::{CONNECTING_WHY, KeyFile, Stderr, js_string, scrub};
use ksp_base::broker::{Answer, answer_bytes, call_failed, call_refusal};
use ksp_base::traits::{Boxed, CallCtx, Decided, Kind, Kinds, Opened, Performed, Reviewed, Stop, Tunnel};
use ksp_base::{Env, Object, mcp_names, paths, refs, rules_id, shared};
use serde_json::{Value, json};
use std::any::Any;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};
use tokio::sync::watch;

// How long past its time limit a perform is waited for.
const GRACE: Duration = Duration::from_millis(1000);
// The refusal of a call on a target while the check of its shared connection fails.
const TUNNEL_DOWN: &str = "the connection to this target is down";
const RECONNECTED: &str = "the target was connected again during the call";

/// The core's own state of the tunnel of an opened target, kept beside the tunnel and never on the target, so that no
/// kind, no record and no file can reach it.
pub trait TunnelControl: Send + Sync {
    /// The check of the shared connection fails, or the tunnel is closed.
    fn down(&self) -> bool;
    /// Holds the gate of the listener while a call, a probe or a doctor check runs; None where there is nothing to
    /// hold.
    fn hold(&self) -> Option<Box<dyn Any + Send>>;
}

type Controls = Vec<(Weak<dyn Tunnel>, Arc<dyn TunnelControl>)>;

static TUNNELS: Mutex<Controls> = Mutex::new(Vec::new());

/// start and doctor keep the state here when a tunnel opens.
pub fn keep_tunnel(tunnel: &Arc<dyn Tunnel>, control: Arc<dyn TunnelControl>) {
    let mut tunnels = TUNNELS.lock().unwrap_or_else(PoisonError::into_inner);
    tunnels.retain(|(kept, _)| kept.upgrade().is_some_and(|kept| !Arc::ptr_eq(&kept, tunnel)));
    tunnels.push((Arc::downgrade(tunnel), control));
}

/// The state of the tunnel of an opened target, or None when it has none.
pub fn tunnel_control(opened: Option<&Opened>) -> Option<Arc<dyn TunnelControl>> {
    let tunnel = opened?.tunnel.as_ref()?;
    let tunnels = TUNNELS.lock().unwrap_or_else(PoisonError::into_inner);
    let found = tunnels
        .iter()
        .find(|(kept, _)| kept.upgrade().is_some_and(|kept| Arc::ptr_eq(&kept, tunnel)));
    found.map(|(_, control)| control.clone())
}

/// The guard of the listener of an opened target while something runs on it.
pub fn hold_tunnel(opened: Option<&Opened>) -> Option<Box<dyn Any + Send>> {
    tunnel_control(opened)?.hold()
}

/// The calls of a target that are in flight, so that a reconnect can wait for them.
#[derive(Clone, Default)]
pub struct Running(Arc<watch::Sender<usize>>);

impl Running {
    fn enter(&self) -> Guard {
        self.0.send_modify(|n| *n += 1);
        Guard(self.0.clone())
    }

    /// How many are in flight.
    pub fn count(&self) -> usize {
        *self.0.borrow()
    }

    /// Ends when no call is in flight.
    pub async fn idle(&self) {
        let mut seen = self.0.subscribe();
        // The sender lives in `self`, so the wait cannot fail.
        seen.wait_for(|n| *n == 0).await.ok();
    }
}

struct Guard(Arc<watch::Sender<usize>>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n = n.saturating_sub(1));
    }
}

/// An open target, as a call needs it. `secrets` holds credentials, so it has no `Debug`.
pub struct OpenTarget {
    /// The record of the target, as `session.json` has it: it is decided on and given to `perform`. The inventory
    /// target is in `opened`.
    pub target: Object,
    pub secrets: Env,
    pub opened: Arc<Opened>,
    pub running: Option<Running>,
    /// A reconnect of the target turns it true: a call that runs then ends.
    pub cut: Option<Stop>,
}

/// What `start` has for a target name.
#[derive(Clone)]
pub enum OpenState {
    /// A reconnect is connecting it again.
    Connecting,
    Open(Arc<OpenTarget>),
}

/// Asks the reviewer about `{ kind, name, argv }` inside `ksproxy start`.
pub type Review = dyn Fn(Value) -> Boxed<'static, Reviewed> + Send + Sync;

/// What a brokered call is answered with.
pub struct BrokerContext<'a> {
    pub kinds: &'a Kinds,
    /// The session of this start.
    pub session: &'a Value,
    pub env: &'a Env,
    /// Turns true when the session stops.
    pub signal: Stop,
    /// Asks the reviewer about a subject.
    pub review: &'a Review,
    pub stderr: &'a Stderr<'a>,
    /// As `CallContext::platform`; `paths::PLATFORM` in the program.
    pub platform: &'a str,
    /// The key file of a listener that runs, which no target may reach.
    pub key_file: &'a KeyFile,
}

// The origin that a call socket request carried: from and client when each is 1 to 64 printable ASCII characters.
fn checked_origin(origin: Option<&Value>) -> Object {
    let fine = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .is_some_and(|t| (1..=64).contains(&t.len()) && t.bytes().all(|b| (0x20..=0x7e).contains(&b)))
    };
    match origin.and_then(Value::as_object) {
        Some(origin) if fine(origin.get("from")) && fine(origin.get("client")) => origin_fields(Some(origin)),
        _ => Object::new(),
    }
}

// Every text to hide in the output: each secret value of the target but a user name, then each form that the kind
// gives, then what it holds now.
fn hidden_texts(kind: &dyn Kind, open: &OpenTarget) -> Vec<String> {
    let shown = kind.shown_secrets(&open.target);
    let values = open
        .secrets
        .iter()
        .filter(|(name, _)| !shown.contains(name) && !refs::is_plain_user(name))
        .map(|(_, value)| value.clone());
    values
        .chain(kind.hidden_forms(&open.target, &open.secrets))
        .chain(kind.hidden_now(&open.opened))
        .collect()
}

// A call that was run, or ended before its perform came back.
enum Outcome {
    Done(Performed),
    Failed,
    Late,
    Stopped,
}

// What `perform` runs with; the task of a perform that runs on after its limit owns all of it.
struct Run {
    kind: Arc<dyn Kind>,
    open: Arc<OpenTarget>,
    // The record, with the key file of a listener among its protected files.
    target: Object,
    decided: Decided,
    env: Env,
    time_limit: Duration,
    max_bytes: usize,
    input: Value,
    counted: Option<Guard>,
}

// `perform` of the kind with the time limit and a signal that turns at the limit, when the session stops or when a
// reconnect cuts the call. A perform that is still busy GRACE after the limit counts as timed out, and runs on.
// The call stays counted until its end is taken here: a reconnect cuts once none is counted, and a count that the work
// gave up by itself would let it cut a call that had ended. Where the work is left behind, it keeps the count.
async fn perform_within(run: Run, signal: Stop) -> (Outcome, Option<Guard>) {
    let Run {
        kind,
        open,
        target,
        decided,
        env,
        time_limit,
        max_bytes,
        input,
        counted,
    } = run;
    let (abort, stop) = watch::channel(false);
    let cut = open.cut.clone();
    let mut work = tokio::spawn(async move {
        let ctx = CallCtx {
            env: &env,
            secrets: &open.secrets,
            time_limit,
            max_bytes,
            stop,
            input: &input,
            opened: &open.opened,
        };
        // The record, not the inventory target, which is only in `opened`.
        let done = contain_future(async { kind.perform(&target, &decided, ctx).await }).await;
        (done, counted)
    });
    let limit = async {
        tokio::time::sleep(time_limit).await;
        abort.send_replace(true);
        tokio::time::sleep(GRACE).await;
    };
    let outcome = tokio::select! {
        biased;
        () = stop_of(Some(signal)) => { abort.send_replace(true); Outcome::Stopped }
        () = stop_of(cut) => { abort.send_replace(true); Outcome::Stopped }
        done = &mut work => return match done {
            Ok((Some(Ok(performed)), counted)) => (Outcome::Done(performed), counted),
            // The error of a kind is never shown, and a panic is one.
            _ => (Outcome::Failed, None),
        },
        () = limit => Outcome::Late,
    };
    (outcome, None)
}

async fn brokered_call(
    request: &Value,
    open: impl FnOnce(&str) -> Option<OpenState>,
    ctx: &BrokerContext<'_>,
) -> Answer {
    let kind = request
        .get("kind")
        .and_then(Value::as_str)
        .and_then(|key| ctx.kinds.by_key(key).filter(|k| k.brokered()).map(|k| (key, k)));
    let Some((key, kind)) = kind else {
        return call_refusal(call_failed::NOT_OPEN, None);
    };
    let names = kind.names();
    let tool = kind.tool();
    let input = request.get("input");
    let name = request.get("name").and_then(js_string);
    let name = name.as_deref().unwrap_or("undefined");
    let mut entry = Object::new();
    entry.insert("event".into(), "call".into());
    entry.insert("tool".into(), tool.name.into());
    entry.insert("kind".into(), names.label.into());
    entry.insert("target".into(), ksp_base::text::clip(name, 64).into());
    let recorded = contain(|| audited_detail(kind, input));
    let unwritten = recorded.is_none();
    entry.insert(tool.detail_key.into(), recorded.unwrap_or_default());
    entry.extend(checked_origin(request.get("origin")));
    let mut call = CallEntry {
        entry,
        env: ctx.env,
        stderr: ctx.stderr,
        ended: false,
    };
    let whose = Some((names.word, name));
    let refuse =
        |call: &mut CallEntry<'_>, why: &str, short: &str| call.refuse(call_refusal(why, whose).text, short, Some(why));
    let failed = |call: &mut CallEntry<'_>| refuse(call, call_failed::FAILED, "call failed");

    if unwritten {
        return failed(&mut call);
    }
    let open = match open(&format!("{key}:{name}")) {
        None => return refuse(&mut call, call_failed::NOT_OPEN, "target not open"),
        Some(OpenState::Connecting) => return refuse(&mut call, CONNECTING_WHY, "target reconnecting"),
        Some(OpenState::Open(open)) => open,
    };
    if let Some(problem) = detail_problem(kind, input) {
        return call.refuse(problem, "invalid arguments", None);
    }
    let input = input.cloned().unwrap_or_default();
    // A value that is built here could not be read back; the call server reads it from a line, so this never happens.
    if shared::too_deep(&input, 128) {
        return failed(&mut call);
    }

    // A target with a file on this machine keeps the key file of a listener that runs, here as in `callTool`.
    let guarded = with_listener_key(&open.target, ctx.env, ctx.key_file);
    let Some((first, fields)) = decide_marked(kind, &guarded, &input, ctx.env) else {
        return failed(&mut call);
    };
    let review_on = open.target.get("review") == Some(&Value::Bool(true));
    let step = review_step(kind, name, first, review_on, |subject| (ctx.review)(subject)).await;
    call.entry.extend(fields);
    let (decided, reviewed) = match step {
        Ok(step) => step,
        Err(no) => return call.refuse(no.text, &no.short, Some(&no.reason)),
    };
    if reviewed.is_some() {
        call.set("ruleAt", rules_id::REVIEW_AT);
    }
    // The session can stop while the reviewer thinks: an approval that comes after the stop does not run the call.
    if *ctx.signal.borrow() {
        let text = call_refusal(call_failed::NO_ANSWER, whose).text;
        return call.refuse(text, "session stopped", Some("the session stopped before the call ran"));
    }
    // Counted from here, before the cut is looked at: a reconnect that cuts waits for this call, or the call sees the
    // cut. Else it could start on a target that was closed in between.
    let counted = open.running.as_ref().map(Running::enter);
    // A reconnect cut the target while the reviewer was asked: it is being closed, and the call does not run on it.
    if open.cut.as_ref().is_some_and(|cut| *cut.borrow()) {
        return refuse(&mut call, CONNECTING_WHY, "target reconnecting");
    }
    if tunnel_control(Some(&open.opened)).is_some_and(|tunnel| tunnel.down()) {
        return refuse(&mut call, TUNNEL_DOWN, "target down");
    }
    // The server refused the credential of the target: nothing is sent.
    if let Some(reason) = kind.refused_reason(&open.opened) {
        let text = call_refusal(&mcp_names::refused_text(name), whose).text;
        return call.refuse(text, "target down", Some(reason));
    }

    // Every secret value of the target, and every form of one that the kind gives, is hidden before the cut. The read
    // limit comes from the target as this start opened it, never from session.json.
    let visible = output::visible_limit(&Value::Object(open.target.clone()));
    let seconds = request.get("timeoutSeconds").and_then(Value::as_u64).unwrap_or(0);
    let Some(values) = contain(|| hidden_texts(kind, &open)) else {
        return failed(&mut call);
    };
    let max_bytes = output::read_limit(visible, &values);
    let release = hold_tunnel(Some(&open.opened));
    let Some(shared_kind) = ctx.kinds.shared(key) else {
        return failed(&mut call);
    };
    let started = Instant::now();
    call.start(reviewed.as_ref());
    let run = Run {
        kind: shared_kind,
        open: open.clone(),
        target: guarded.into_owned(),
        decided,
        env: ctx.env.clone(),
        time_limit: Duration::from_secs(seconds),
        max_bytes,
        input,
        counted,
    };
    let (outcome, _counted) = perform_within(run, ctx.signal.clone()).await;
    drop(release);
    let result = match outcome {
        Outcome::Done(performed) => performed,
        Outcome::Late => Performed {
            timed_out: true,
            ..Performed::default()
        },
        Outcome::Failed => return failed(&mut call),
        Outcome::Stopped if *ctx.signal.borrow() => {
            let text = call_refusal(call_failed::NO_ANSWER, whose).text;
            return call.refuse(text, "session stopped", Some(STOPPED_DURING));
        }
        // Not the stop of the session: the cut of a reconnect.
        Outcome::Stopped => {
            let text = call_refusal(call_failed::FAILED, whose).text;
            return call.refuse(text, "target reconnected", Some(RECONNECTED));
        }
    };

    let timed_out = result.timed_out;
    let mut fields = allowed_fields(reviewed.as_ref());
    fields.insert("exitCode".into(), json!(result.exit_code));
    // Only a whole number from 100 to 599, from an engine that speaks HTTP.
    if let Some(status) = result.http_status.filter(|s| (100..=599).contains(s)) {
        fields.insert("httpStatus".into(), status.into());
    }
    fields.insert("timedOut".into(), timed_out.into());
    fields.insert("spawnError".into(), Value::Null);
    let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    fields.insert("durationMs".into(), elapsed.into());
    fields.insert("stdoutBytes".into(), result.stdout.len().into());
    fields.insert("stderrBytes".into(), result.stderr.len().into());
    call.write("call", fields);

    // The hidden texts are read again now that perform came back: a kind may have got one during the call. The read
    // limit stays the one the call was given.
    let ran = Ended {
        spawn_error: None,
        timed_out,
        exit_code: result.exit_code,
    };
    let Some(later) = contain(|| hidden_texts(kind, &open)) else {
        return output_failed(&ran, seconds);
    };
    let mut seen = BTreeSet::new();
    let now: Vec<String> = values
        .iter()
        .cloned()
        .chain(later)
        .filter(|v| seen.insert(v.clone()))
        .collect();
    let insensitive = paths::is_case_insensitive(ctx.platform);
    let scrub = |text: &str| scrub::scrub_output(ctx.kinds, text, ctx.session, ctx.env, insensitive, ctx.platform);
    let ended = !timed_out && !result.cut_off && !result.truncated;
    let fit = Fit {
        values: &now,
        limit: max_bytes,
        scrub: &scrub,
        // Only a counted stream drops a cut folder; a brokered one is cut by its length.
        cut_folder: &scrub,
        visible,
        ended,
    };
    let reached = |text: &str| text.len() >= max_bytes;
    let stopped_short = result.truncated && !reached(&result.stdout) && !reached(&result.stderr);
    let answered = || {
        let out = output::fit_stream(&Given::Brokered(&result.stdout), &fit, stopped_short)?;
        let own = Fit {
            ended: ended || result.own_stderr,
            ..fit
        };
        let err = output::fit_stream(&Given::Brokered(&result.stderr), &own, false)?;
        let streams = [out, err];
        // An answer whose line would be too long keeps less of each stream, half as much each time.
        let most = output::answer_limit(visible);
        let mut limit = visible;
        loop {
            let text = output::streams_text(&ran, &streams, limit, kind.cut_hint(), seconds, &fit)?;
            let answer = Answer {
                text,
                is_error: timed_out || result.exit_code != Some(0),
            };
            if answer_bytes(&answer) <= most || limit == 0 {
                break Some(answer);
            }
            limit /= 2;
        }
    };
    contain(answered)
        .flatten()
        .unwrap_or_else(|| output_failed(&ran, seconds))
}
/// One brokered call, as the call server hands it over: `{ kind, name, input, timeoutSeconds, origin? }`. The target
/// comes from start's own list (`open`, of the key `kind:name`), never from `session.json`. Every refusal is audited
/// here; an error is a refusal with a fixed text.
pub async fn answer_call(
    request: &Value,
    open: impl FnOnce(&str) -> Option<OpenState>,
    ctx: &BrokerContext<'_>,
) -> Answer {
    // A panic that nothing else caught: the entry of the call has written its end by now.
    let done = contain_future(brokered_call(request, open, ctx)).await;
    done.unwrap_or_else(|| call_refusal(call_failed::FAILED, None))
}
