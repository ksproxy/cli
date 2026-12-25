//! What `open_target` must check before a target opens, what it hands to the kind, and what it takes away again.

#[path = "support/fake.rs"]
mod fake;
#[path = "support/tunnelled.rs"]
mod tunnelled;

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fake::Folder;
use ksp_base::opening_line::Opening;
use ksp_base::password_login::{Found, NotFound};
use ksp_base::traits::{AskLogin, Askpass, Boxed, Kinds, LoginCtx, SecretFiles, Store, StoreRead, TunnelWay};
use ksp_base::{Env, Object, traits::Kind};
use ksp_inventory::projects::UsedPorts;
use ksp_secrets::secret_file::PrivateFiles;
use ksp_start::open::{Lookup, OpenRequest, OpenResult, TargetContext, open_target, prepare_targets};
use ksp_start::targets::Selection;
use serde_json::{Value, json};
use tokio::sync::watch;
use tunnelled::{Steer, Tunnelled, lock};

fn object(value: Value) -> Object {
    value.as_object().cloned().unwrap_or_default()
}

fn target() -> Object {
    object(json!({ "name": "db1", "kind": "echo", "allow": ["say *"], "passwordEnv": "DB_PASSWORD" }))
}

fn found(unasked: bool) -> Lookup {
    Arc::new(move |name: &str| {
        let got = if name == "TOKEN" {
            Ok(Found {
                value: "made-up-value".to_owned(),
                from: "env".to_owned(),
            })
        } else {
            Err(NotFound {
                error: format!("{name} is not set"),
                unasked,
            })
        };
        Box::pin(async move { got }) as Boxed<'static, _>
    })
}

struct Refuses(Option<String>);

impl Askpass for Refuses {
    fn login(&self, _: &str, _: &str, _: &str, _: bool) -> Result<Box<dyn AskLogin>, String> {
        Err("none".to_owned())
    }
    fn problem(&self, _: &Object, _: bool) -> Option<String> {
        self.0.clone()
    }
    fn worked(&self, _: &Object) {}
    fn failed(&self, _: &Object) {}
}

struct NoStore;

impl Store for NoStore {
    fn read<'a>(&'a self, _: &'a str, _: &'a str) -> Boxed<'a, StoreRead> {
        Box::pin(async { StoreRead::Missing })
    }
    fn write<'a>(&'a self, _: &'a str, _: &'a str, _: &'a Value) -> Boxed<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn item_path<'a>(&'a self, _: &'a str, _: &'a str) -> Boxed<'a, Result<String, String>> {
        Box::pin(async { Err("none".to_owned()) })
    }
}

/// One open without a tunnel, with what a test puts into its context.
struct One {
    /// A stop was asked before the open.
    stopping: bool,
    folder: Folder,
    kind: Arc<dyn Kind>,
    steer: Arc<Steer>,
    files: Arc<PrivateFiles>,
    lines: Mutex<Vec<String>>,
    stop: watch::Sender<bool>,
    ports: Vec<(i64, String)>,
    lookup: Lookup,
    opening: Option<Opening>,
    secrets_seen: Mutex<Vec<Env>>,
}

impl One {
    fn new() -> One {
        let folder = Folder::new();
        let (kind, steer) = Tunnelled::of(TunnelWay::None);
        let dir = folder.at("session");
        std::fs::create_dir_all(&dir).expect("the session folder");
        // As the one that start makes: under a umask of 0002 it could be written by the group, and no private file
        // is written into such a folder.
        std::fs::set_permissions(&dir, Permissions::from_mode(0o700)).expect("closed to others");
        let files = Arc::new(PrivateFiles::new(&dir, folder.env()).expect("private files"));
        One {
            stopping: false,
            folder,
            kind,
            steer,
            files,
            lines: Mutex::default(),
            stop: watch::Sender::new(false),
            ports: Vec::new(),
            lookup: found(false),
            opening: None,
            secrets_seen: Mutex::default(),
        }
    }

    fn context(&self, adjust: impl FnOnce(&mut TargetContext)) -> TargetContext {
        let say = Arc::new(|_: &str, _: bool| {});
        let mut context = TargetContext::new(self.folder.env(), self.folder.at("session"), self.stop.subscribe(), say);
        context.private_files = Some(self.files.clone());
        adjust(&mut context);
        context
    }

    async fn open_with(&self, target: &Object, adjust: impl FnOnce(&mut TargetContext)) -> OpenResult {
        let ports = UsedPorts {
            used: self.ports.clone(),
            unreadable: None,
            reason: None,
        };
        let lines = |entry: Object| {
            let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
            lock(&self.lines).push(format!("{} {}", text("event"), text("message")));
        };
        let on_secrets = |secrets: &Env| lock(&self.secrets_seen).push(secrets.clone());
        let stopping = watch::Sender::new(self.stopping);
        let mut request = OpenRequest::new(
            self.kind.clone(),
            target,
            self.context(adjust),
            self.lookup.clone(),
            &ports,
            &lines,
            stopping.subscribe(),
        );
        request.opening = self.opening.as_ref();
        request.on_secrets = Some(&on_secrets);
        open_target(request).await
    }

    async fn open(&self) -> OpenResult {
        self.open_with(&target(), |_| {}).await
    }

    /// The private files that are there now.
    fn private(&self) -> usize {
        self.files
            .paths()
            .iter()
            .filter(|path| std::path::Path::new(path).exists())
            .count()
    }

    fn lines(&self) -> Vec<String> {
        lock(&self.lines).clone()
    }
}

fn message(result: OpenResult) -> String {
    match result {
        OpenResult::Skipped { message, .. } => message,
        OpenResult::Open(_) => panic!("it opened"),
        OpenResult::Late => panic!("late"),
    }
}

fn opened(result: OpenResult) -> Box<ksp_start::open::OpenedTarget> {
    match result {
        OpenResult::Open(open) => open,
        OpenResult::Skipped { message, .. } => panic!("skipped: {message}"),
        OpenResult::Late => panic!("late"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_port_of_another_project_and_a_login_that_cannot_be_tried_skip_before_any_lookup() {
    let mut one = One::new();
    lock(&one.steer.secrets).env = vec!["TOKEN".to_owned()];
    *lock(&one.steer.ports) = Some(vec![18001]);
    one.ports = vec![(18001, "project shop".to_owned())];
    let text = message(one.open().await);
    assert!(text.contains("18001"), "{text}");
    assert!(lock(&one.secrets_seen).is_empty() && one.steer.said().is_empty());

    one.ports = Vec::new();
    let refused = Arc::new(Refuses(Some("not tried: an earlier login of web1 failed".to_owned())));
    let text = message(
        one.open_with(&target(), |context| context.askpass = Some(refused))
            .await,
    );
    assert_eq!(text, "not tried: an earlier login of web1 failed");
    assert!(lock(&one.secrets_seen).is_empty() && one.steer.said().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_kind_gets_what_the_context_has_and_on_secrets_the_secrets() {
    let one = One::new();
    lock(&one.steer.secrets).env = vec!["TOKEN".to_owned()];
    let login = LoginCtx {
        label: None,
        project: None,
        browser: true,
        terminal: Arc::new(ksp_base::stand_ins::StandInTerminal::new(Vec::new())),
        open_browser: None,
        show_address: None,
        store: Arc::new(NoStore),
    };
    let open = opened(
        one.open_with(&target(), |context| {
            context.login = Some(login);
            context.askpass = Some(Arc::new(Refuses(None)));
            context.on_refused = Some(Arc::new(|_: &str| {}));
            context.reconnect = true;
            context.prepared = Some(Value::from("prepared db1"));
            context.secret_files = vec!["/made/up/key".to_owned()];
            context.secret_files_problem = Some("a file cannot be read".to_owned());
            context.extra_ca_bundle = Some("/made/up/bundle".to_owned());
        })
        .await,
    );
    assert_eq!(
        lock(&one.steer.context).as_slice(),
        [
            "login",
            "askpass",
            "on_refused",
            "reconnect",
            "prepared db1",
            "/made/up/key",
            "a file cannot be read",
            "/made/up/bundle"
        ]
    );
    assert_eq!(
        lock(&one.secrets_seen)[0].get("TOKEN").map(String::as_str),
        Some("made-up-value")
    );
    open.close(&one.folder.env()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_could_not_be_asked_may_be_missing_at_a_start_too() {
    let mut one = One::new();
    {
        let mut wanted = lock(&one.steer.secrets);
        wanted.env = vec!["OPTIONAL".to_owned()];
        wanted.optional_at_reconnect = vec!["OPTIONAL".to_owned()];
    }
    assert_eq!(message(one.open().await), "OPTIONAL is not set");
    one.lookup = found(true);
    let open = opened(one.open().await);
    let (_, missing) = lock(&one.steer.got).pop().expect("open ran");
    assert_eq!(missing, [("OPTIONAL".to_owned(), "OPTIONAL is not set".to_owned())]);
    open.close(&one.folder.env()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_path_is_in_no_line_and_its_file_goes_with_a_target_that_is_not_open() {
    let mut one = One::new();
    *lock(&one.steer.places) = Some("secret KEY".to_owned());
    *lock(&one.steer.warn) = Some("careful".to_owned());
    *lock(&one.steer.notes) = vec!["a note".to_owned()];
    let open = opened(one.open().await);
    assert_eq!(one.private(), 1, "it is there while the target is open");
    let shown = one.lines().join("\n");
    assert!(
        shown.contains("careful [secret KEY]") && shown.contains("a note [secret KEY]"),
        "{shown}"
    );
    assert!(!shown.contains(one.folder.path()), "{shown}");
    open.close(&one.folder.env()).await;
    assert_eq!(one.private(), 0, "after a close");

    drop(opened(one.open().await));
    assert_eq!(one.private(), 0, "after a drop");

    *lock(&one.steer.open_fails) = Some(("no such key".to_owned(), None));
    assert!(message(one.open().await).starts_with("no such key "));
    let shown = one.lines().join("\n");
    assert!(shown.contains("target_skipped no such key [secret KEY]"), "{shown}");
    assert_eq!(one.private(), 0, "after a failed open");
    *lock(&one.steer.open_fails) = None;

    // A stop asked while the kind opened: what it opened is closed again.
    one.stopping = true;
    assert!(matches!(one.open().await, OpenResult::Late));
    assert_eq!(one.private(), 0, "after a late open");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_open_and_a_dropped_close_leave_no_private_file() {
    let one = One::new();
    *lock(&one.steer.places) = Some("secret KEY".to_owned());
    *lock(&one.steer.open_waits) = Duration::from_secs(600);
    {
        let target = target();
        let open = one.open_with(&target, |_| {});
        let began = async {
            while one.private() == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            _ = open => panic!("it waits"),
            () = began => {}
        }
    }
    assert_eq!(one.private(), 0, "after a dropped open");

    *lock(&one.steer.open_waits) = Duration::ZERO;
    *lock(&one.steer.closes_after) = Duration::from_secs(600);
    let open = opened(one.open().await);
    {
        let env = one.folder.env();
        let close = open.close(&env);
        tokio::select! {
            biased;
            () = close => panic!("it waits"),
            () = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
    }
    assert_eq!(one.private(), 0, "after a dropped close");
    assert_eq!(one.steer.said().last().map(String::as_str), Some("close timeout"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_open_after_the_stop_of_a_reconnect_is_late() {
    let one = One::new();
    *lock(&one.steer.open_fails) = Some(("interrupted".to_owned(), None));
    let stop = one.stop.clone();
    *lock(&one.steer.in_open) = Some(Arc::new(move || {
        stop.send_replace(true);
    }));
    let result = one.open_with(&target(), |context| context.reconnect = true).await;
    assert!(matches!(result, OpenResult::Late));
    one.stop.send_replace(false);
    assert_eq!(
        message(one.open().await),
        "interrupted",
        "at the begin it keeps its line"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_that_takes_long_or_may_ask_shows_its_opening_line() {
    let shown: Arc<Mutex<Vec<Value>>> = Arc::default();
    let into = shown.clone();
    let mut one = One::new();
    one.opening = Some(Opening {
        show: Arc::new(move |entry: Value| lock(&into).push(entry)),
        ms: Some(5),
        exclusive: None,
    });
    *lock(&one.steer.open_waits) = Duration::from_millis(500);
    opened(one.open().await).close(&one.folder.env()).await;
    assert_eq!(lock(&shown).len(), 1, "shown once the open took long");
    assert_eq!(lock(&shown)[0]["event"], "target_opening");

    lock(&shown).clear();
    *lock(&one.steer.open_waits) = Duration::ZERO;
    *lock(&one.steer.ssh_may_ask) = true;
    one.opening.as_mut().expect("set").ms = Some(600_000);
    opened(one.open().await).close(&one.folder.env()).await;
    assert_eq!(lock(&shown).len(), 1, "at once, before an ssh that may ask");
}

#[test]
fn the_review_and_the_call_socket_are_checked_before_anything_opens() {
    let kinds: Kinds = ksp_kinds::all();
    let folder = Folder::new();
    let mut env = folder.env();
    env.insert("KSPROXY_STATE_DIR".into(), folder.at(&"x".repeat(120)));
    // A kind that has no socket of its own and carries out no call: only the review asks for one.
    let (plain, _) = Tunnelled::of(TunnelWay::None);
    let mine = Kinds(vec![plain.clone()]);
    let mut selection = Selection::default();
    selection
        .targets
        .push((plain, object(json!({ "name": "db1", "review": { "reviewer": "r" } }))));
    let error = prepare_targets(&mine, &selection, &env).expect_err("the review socket");
    assert!(error.contains("socket path"), "{error}");
    let mut selection = Selection::default();
    selection.targets.push((
        kinds.shared("command").expect("a kind"),
        object(json!({ "name": "report", "program": "/usr/bin/true", "allow": [] })),
    ));
    let error = prepare_targets(&kinds, &selection, &env).expect_err("the call socket");
    assert!(error.contains("socket path"), "{error}");
}

// `{ target, ...extras }` of the JavaScript: the target that a kind has filled counts, else that of the inventory.
#[tokio::test(flavor = "multi_thread")]
async fn the_target_that_a_kind_filled_is_the_one_of_the_opened_entry() {
    let one = One::new();
    let open = opened(one.open().await);
    assert_eq!(
        open.opened().target,
        target(),
        "a kind that gives none has that of the inventory"
    );
    open.close(&one.folder.env()).await;

    *lock(&one.steer.fills) = Some("a private file".to_owned());
    let open = opened(one.open().await);
    assert_eq!(open.opened().target["filled"], "a private file");
    assert_eq!(open.target(), &target(), "the inventory target stays as it is");
    open.close(&one.folder.env()).await;
    assert!(one.steer.said().contains(&"close got a private file".to_owned()));
}
