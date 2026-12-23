//! `ksproxy secrets`: test/secrets-cli and test/secrets-from-file, and the recorded answers of hintOf and sizeOf.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::common::{Keep, Ran, World, host, no_terminal};
use ksp_base::answers::{self, Thrown};
use ksp_base::http::{Chunks, Fetch, FetchError, FetchRequest, Reply};
use ksp_base::stand_ins::StandInTerminal;
use ksp_base::traits::{Boxed, OwnerTerminal, StoreRead, Typed};
use ksp_base::{Env, time};
use ksp_commands::run_with;
use ksp_commands::secrets_cli::{SecretStore, hint_of, size_of};
use ksp_secrets::secret_sources::{SecretSources, Sources};
use ksp_secrets::vault::{Item, Listed};
use ksp_secrets::vault_access::{Numbers, Settings, VaultAccess};
use serde_json::{Value, json};

const CF: &str = "CLOUDFLARE_API_TOKEN";
const JIRA: &str = "JIRA_TOKEN";
const NAME: &str = "shop/cloudflare";
const MCP_URL: &str = "https://mcp.example.com/mcp";
const KEEP: &str = "the server was not told that the login is over";
const WRITTEN: &str = "2026-12-04T10:00:00.000Z";

const USAGE: &str = "usage: ksproxy secrets [set NAME [VALUE | --from-file PATH] | forget NAME]; the store serves every project, so it takes no --project\nUsage: ksproxy <command>\n";

fn now() -> i64 {
    time::date_ms(&WRITTEN.into()).unwrap()
}

// The day of the time written, in the local time of this machine.
fn day() -> String {
    let at = time::local(now());
    format!("{}-{:02}-{:02}", at.year, at.month, at.day)
}

fn prompt(name: &str) -> String {
    format!("{name} (hidden, Enter to skip): ")
}

pub(crate) fn world() -> World {
    let mut world = World::new();
    world.dir("kc");
    let script = |name: &str| format!("{}/tests/cli/{name}", env!("CARGO_MANIFEST_DIR"));
    world.env.insert("KSPROXY_SECURITY".into(), script("env-security.sh"));
    world
        .env
        .insert("KSPROXY_SECRET_TOOL".into(), script("env-secret-tool.sh"));
    let folder = world.at("kc");
    world.env.insert("FAKE_KEYCHAIN".into(), folder);
    world
}

// The stores of the tests are made with a passphrase, also where this machine has a keychain.
fn settings() -> Settings {
    Settings {
        platform: "linux",
        now,
        scrypt: Numbers { n: 1024, r: 8, p: 1 },
    }
}

pub(crate) fn terminal(answers: &[&str]) -> Arc<StandInTerminal> {
    Arc::new(StandInTerminal::new(
        answers.iter().map(|answer| Typed::Text((*answer).to_owned())),
    ))
}

fn vault(env: &Env, answers: &[&str]) -> Arc<VaultAccess> {
    Arc::new(VaultAccess::with(env.clone(), terminal(answers), settings()).unwrap())
}

// A store that notes what it was asked, and answers what the test gave it.
#[derive(Default)]
pub(crate) struct Fake {
    calls: Mutex<Vec<&'static str>>,
    exists: bool,
    items: Vec<(&'static str, &'static str, Value)>,
    reads: Mutex<VecDeque<StoreRead>>,
    write: Option<&'static str>,
    remove: Option<Result<bool, &'static str>>,
    path: Option<String>,
}

impl Fake {
    fn said(&self, call: &'static str) {
        self.calls.lock().unwrap().push(call);
    }
}

impl SecretStore for Fake {
    fn exists(&self) -> bool {
        self.said("exists");
        self.exists
    }
    fn list(&self) -> Boxed<'_, Result<Listed, String>> {
        self.said("list");
        let items = self.items.iter().map(|(kind, name, value)| Item {
            kind: (*kind).to_owned(),
            name: (*name).to_owned(),
            value: value.clone(),
            written: WRITTEN.to_owned(),
        });
        let listed = Listed {
            items: items.collect(),
            damaged: Vec::new(),
        };
        Box::pin(async { Ok(listed) })
    }
    fn read<'a>(&'a self, _: &'a str, _: &'a str) -> Boxed<'a, StoreRead> {
        self.said("read");
        let got = self.reads.lock().unwrap().pop_front().unwrap_or(StoreRead::Missing);
        Box::pin(async { got })
    }
    fn write<'a>(&'a self, _: &'a str, _: &'a str, _: &'a Value) -> Boxed<'a, Result<(), String>> {
        self.said("write");
        let got = self.write.map_or(Ok(()), |error| Err(error.to_owned()));
        Box::pin(async { got })
    }
    fn remove<'a>(&'a self, _: &'a str, _: &'a str) -> Boxed<'a, Result<bool, String>> {
        self.said("remove");
        let got = self.remove.unwrap_or(Ok(false)).map_err(str::to_owned);
        Box::pin(async { got })
    }
    fn item_path<'a>(&'a self, _: &'a str, _: &'a str) -> Boxed<'a, Result<String, String>> {
        self.said("item_path");
        let got = self.path.clone().ok_or_else(|| "no path".to_owned());
        Box::pin(async { got })
    }
}

#[derive(Default)]
pub(crate) struct With {
    pub(crate) terminal: Option<Arc<dyn OwnerTerminal>>,
    pub(crate) vault: Option<Arc<dyn SecretStore>>,
    pub(crate) fetch: Option<Arc<dyn Fetch>>,
    pub(crate) pipe: bool,
    pub(crate) lock_wait: Option<Duration>,
}

pub(crate) fn with(terminal: Arc<dyn OwnerTerminal>, vault: Arc<dyn SecretStore>) -> With {
    With {
        terminal: Some(terminal),
        vault: Some(vault),
        ..With::default()
    }
}

pub(crate) fn only(vault: Arc<dyn SecretStore>) -> With {
    With {
        vault: Some(vault),
        ..With::default()
    }
}

pub(crate) async fn cli(args: &[&str], env: &Env, with: With) -> Ran {
    let out = Arc::new(Keep {
        tty: !with.pipe,
        ..Keep::default()
    });
    let err = Arc::new(Keep::default());
    let mut host = host(out.clone(), err.clone());
    host.terminal = Some(with.terminal.unwrap_or_else(|| terminal(&[])));
    host.vault = with.vault;
    if let Some(fetch) = with.fetch {
        host.fetch = fetch;
    }
    if let Some(wait) = with.lock_wait {
        host.lock_limits.lock_wait = wait;
    }
    let words = std::iter::once("secrets")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect();
    let code = run_with(words, env.clone(), host).await;
    let out = out.text.lock().unwrap().clone();
    let err = err.text.lock().unwrap().clone();
    Ran { code, out, err }
}

#[track_caller]
fn said(ran: &Ran, code: i32, out: &str, err: &str) {
    assert_eq!((ran.code, ran.out.as_str(), ran.err.as_str()), (code, out, err));
}

// A store holding the given secrets, made with the passphrase pw.
async fn store_with(names: &[&str]) -> World {
    let world = world();
    let vault = vault(&world.env, &["pw", "pw"]);
    for name in names {
        vault
            .write("secret", name, &format!("value-of-{name}").into())
            .await
            .unwrap();
    }
    world
}

async fn value_of(env: &Env, kind: &str, name: &str) -> Value {
    match vault(env, &["pw"]).read(kind, name).await {
        StoreRead::Value { value, .. } => value,
        StoreRead::Missing => Value::Null,
        StoreRead::Failed { error, .. } => panic!("{error}"),
    }
}

fn files(world: &World) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(world.at("st/vault"))
        .map(|list| {
            list.map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn state_text(world: &World) -> String {
    files(world)
        .iter()
        .map(|name| {
            String::from_utf8_lossy(&std::fs::read(world.at(&format!("st/vault/{name}"))).unwrap()).into_owned()
        })
        .collect()
}

fn keychain_log(world: &World) -> String {
    std::fs::read_to_string(world.at("kc/log")).unwrap_or_default()
}

#[test]
fn the_recorded_answers_of_hint_and_size() {
    let count = answers::check("secrets-cli", "hintOf", |a| Ok::<_, Thrown>(hint_of(&a[0]).into()));
    assert!(count >= 20, "{count}");
    let count = answers::check("secrets-cli", "sizeOf", |a| {
        Ok::<_, Thrown>(size_of(a[0].as_str().unwrap()).into())
    });
    assert!(count >= 5, "{count}");
}

#[test]
fn a_hint_shows_two_characters_and_the_last_one_from_twelve_on() {
    let hint = |text: &str| hint_of(&text.into());
    assert_eq!(hint("abcdefghijkl"), "ab***l");
    assert_eq!(hint("abcdefghijk"), "***");
    assert_eq!(hint(""), "***");
    assert_eq!(hint("sk-live-0123456789abcdefghijklmnopqrstuvwxyz"), "sk***z");
    assert_eq!(hint("abXXXXXXXXXXz"), "ab***z");
    assert_eq!(hint("abXXXXXXXXXXz"), hint(&format!("ab{}z", "Y".repeat(48))));
    assert_eq!(hint_of(&json!({"not": "a text"})), "***");
    for (value, want) in [
        ("abcdefghijk\n", "ab***?"),
        ("a bcdefghijkl", "a?***l"),
        ("\u{1b}bcdefghijkl", "?b***l"),
        ("\u{202e}bcdefghijkl", "?b***l"),
        ("a\u{301}cdefghijkl", "a?***l"),
        ("abcdefghijk\u{a0}", "ab***?"),
    ] {
        assert_eq!(hint(value), want, "{value:?}");
    }
    for sign in [
        '\u{115f}',
        '\u{1160}',
        '\u{3164}',
        '\u{ffa0}',
        '\u{2800}',
        '\u{fe0f}',
        '\u{200d}',
        '\u{fffd}',
        '\u{e0041}',
    ] {
        let got = hint(&format!("{sign}bcdefghijkl"));
        // U+FFFD stands for half of a surrogate pair here, and it is a sign that is shown.
        assert_eq!(
            got,
            if sign == '\u{fffd}' { "\u{fffd}b***l" } else { "?b***l" },
            "{:x}",
            u32::from(sign)
        );
    }
    assert_eq!(
        hint("\u{1f600}\u{1f601}cdefghijkl\u{1f602}"),
        "\u{1f600}\u{1f601}***\u{1f602}"
    );
    assert_eq!(hint(&"\u{1f600}".repeat(11)), "***");
    assert_eq!(hint(&"\u{1f600}".repeat(12)), "\u{1f600}\u{1f600}***\u{1f600}");
    assert_eq!(hint("\u{1f600}bcdefghijkl"), "\u{1f600}b***l");
}

#[test]
fn a_size_is_in_bytes_below_a_kib_and_else_in_kib_with_one_decimal() {
    assert_eq!(size_of("a"), "1 B");
    assert_eq!(size_of(&"a".repeat(1023)), "1023 B");
    assert_eq!(size_of(&"a".repeat(1024)), "1.0 KiB");
    assert_eq!(size_of(&"a".repeat(2150)), "2.1 KiB");
    assert_eq!(size_of("é"), "2 B");
}

#[tokio::test(flavor = "multi_thread")]
async fn with_no_store_it_says_so_and_calls_no_keychain() {
    let mut world = world();
    world
        .env
        .insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/nowhere/bus".into());
    said(
        &cli(&[], &world.env, With::default()).await,
        0,
        "nothing is remembered\n",
        "",
    );
    assert_eq!(keychain_log(&world), "");
    assert!(files(&world).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_is_sorted_with_a_hint_and_the_date_and_no_whole_value() {
    let world = store_with(&[JIRA, CF]).await;
    let ran = cli(&[], &world.env, only(vault(&world.env, &["pw"]))).await;
    said(
        &ran,
        0,
        &format!(
            "secret {CF}, va***N, remembered {day}\nsecret {JIRA}, va***N, remembered {day}\n",
            day = day()
        ),
        "",
    );
    assert!(!ran.out.contains("value-of"));
    let plain = cli(
        &[],
        &world.env,
        With {
            pipe: true,
            ..only(vault(&world.env, &["pw"]))
        },
    )
    .await;
    said(
        &plain,
        0,
        &format!(
            "secret {CF}, remembered {day}\nsecret {JIRA}, remembered {day}\n",
            day = day()
        ),
        "",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_entry_is_told_after_the_list_and_ends_with_1() {
    let world = store_with(&[CF]).await;
    world.put(&format!("st/vault/{}.json", "a".repeat(64)), "not a sealed file");
    let ran = cli(&[], &world.env, only(vault(&world.env, &["pw"]))).await;
    said(
        &ran,
        1,
        &format!("secret {CF}, va***N, remembered {}\n", day()),
        &format!("a damaged entry: vault/{}.json\n", "a".repeat(64)),
    );
    std::fs::remove_file(world.at(&format!("st/vault/{}.json", "a".repeat(64)))).unwrap();
    vault(&world.env, &["pw"]).remove("secret", CF).await.unwrap();
    world.put(&format!("st/vault/{}.json", "b".repeat(64)), "x");
    let ran = cli(&[], &world.env, only(vault(&world.env, &["pw"]))).await;
    said(
        &ran,
        1,
        "nothing is remembered\n",
        &format!("a damaged entry: vault/{}.json\n", "b".repeat(64)),
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn set_remembers_a_typed_value_and_makes_the_store() {
    let world = world();
    let typed = terminal(&["new-value"]);
    let ran = cli(
        &["set", CF],
        &world.env,
        with(typed.clone(), vault(&world.env, &["pw", "pw"])),
    )
    .await;
    said(&ran, 0, "", &format!("remembered {CF}, ***\n"));
    assert_eq!(typed.said(), [prompt(CF)]);
    assert_eq!(value_of(&world.env, "secret", CF).await, "new-value");
    assert!(!state_text(&world).contains("new-value"));
    let ran = cli(
        &["set", CF],
        &world.env,
        with(terminal(&["newer"]), vault(&world.env, &["pw"])),
    )
    .await;
    assert_eq!(ran.code, 0, "{ran:?}");
    assert_eq!(value_of(&world.env, "secret", CF).await, "newer");
    let ran = cli(
        &["set", "SHOP_API_KEY"],
        &world.env,
        with(terminal(&["k"]), vault(&world.env, &["pw"])),
    )
    .await;
    said(&ran, 0, "", "remembered SHOP_API_KEY, ***\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn set_with_an_empty_answer_or_ctrl_c_changes_nothing() {
    let world = world();
    let ran = cli(&["set", CF], &world.env, with(terminal(&[""]), vault(&world.env, &[]))).await;
    said(&ran, 0, "", "nothing changed\n");
    assert!(files(&world).is_empty());
    let world = store_with(&[CF]).await;
    let cancelled = Arc::new(StandInTerminal::new([Typed::Cancelled]));
    said(
        &cli(&["set", CF], &world.env, with(cancelled, vault(&world.env, &["pw"]))).await,
        1,
        "",
        "",
    );
    assert_eq!(value_of(&world.env, "secret", CF).await, format!("value-of-{CF}"));
}

#[tokio::test(flavor = "multi_thread")]
async fn set_without_a_terminal_touches_nothing() {
    let world = store_with(&[CF]).await;
    let fake = Arc::new(Fake::default());
    for args in [
        &["set", CF][..],
        &["set", CF, "v-secret"],
        &["set", CF, ""],
        &["set", CF, "--from-file", "/nowhere"],
    ] {
        let ran = cli(args, &world.env, with(no_terminal(), fake.clone())).await;
        said(&ran, 1, "", "ksproxy secrets set needs a terminal\n");
    }
    assert!(fake.calls.lock().unwrap().is_empty());
}

// The terminal of the process, which is no terminal here unless the tests run in one.
#[tokio::test(flavor = "multi_thread")]
async fn set_takes_its_terminal_from_the_process() {
    // SAFETY: isatty only looks at the descriptor.
    #[allow(unsafe_code)]
    if unsafe { libc::isatty(0) } == 1 {
        return;
    }
    let world = world();
    let (out, err) = (Arc::new(Keep::default()), Arc::new(Keep::default()));
    let mut host = host(out, err.clone());
    host.terminal = None;
    let code = run_with(
        ["secrets", "set", CF].map(str::to_owned).into(),
        world.env.clone(),
        host,
    )
    .await;
    assert_eq!(code, 1);
    assert_eq!(*err.text.lock().unwrap(), "ksproxy secrets set needs a terminal\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn set_refuses_a_malformed_name_with_the_rule_and_the_usage() {
    let world = world();
    for bad in ["lower", "KSPROXY_X", "PATH"] {
        let typed = terminal(&[]);
        let ran = cli(
            &["set", bad],
            &world.env,
            With {
                terminal: Some(typed.clone()),
                ..With::default()
            },
        )
        .await;
        assert!(
            ran.code == 2 && ran.err.starts_with("NAME: ") && ran.err.contains("\nUsage: ksproxy <command>\n"),
            "{ran:?}"
        );
        assert!(bad == "PATH" || !ran.err.lines().next().unwrap().contains(bad));
        assert!(typed.said().is_empty());
    }
    let ran = cli(&["set", "lower"], &world.env, With::default()).await;
    assert!(
        ran.err.starts_with("NAME: must be the name of an environment variable"),
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn set_shows_the_error_of_a_store_that_cannot_take_the_value() {
    let world = world();
    world.put("in", "v");
    let broken = || {
        Arc::new(Fake {
            write: Some("the file is not a regular file"),
            ..Fake::default()
        })
    };
    for args in [
        &["set", CF][..],
        &["set", CF, "v-secret"],
        &["set", CF, "--from-file", &world.at("in")],
    ] {
        let ran = cli(args, &world.env, with(terminal(&["v"]), broken())).await;
        said(&ran, 1, "", "the file is not a regular file\n");
    }
    let listed = Arc::new(Fake {
        exists: true,
        ..Fake::default()
    });
    said(
        &cli(&["set", CF], &world.env, with(terminal(&["v"]), listed.clone())).await,
        0,
        "",
        &format!("remembered {CF}, ***\n"),
    );
    assert_eq!(*listed.calls.lock().unwrap(), ["exists", "list", "write"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_removes_the_value_and_says_so_when_it_is_not_there() {
    let world = store_with(&[CF, JIRA]).await;
    let before = files(&world).len();
    said(
        &cli(&["forget", CF], &world.env, only(vault(&world.env, &["pw"]))).await,
        0,
        &format!("forgot {CF}\n"),
        "",
    );
    assert_eq!(files(&world).len(), before - 1);
    said(
        &cli(&["forget", CF], &world.env, only(vault(&world.env, &["pw"]))).await,
        1,
        "",
        &format!("{CF} is not remembered\n"),
    );
    let world = self::world();
    said(
        &cli(&["forget", CF], &world.env, With::default()).await,
        1,
        "",
        &format!("{CF} is not remembered\n"),
    );
    assert!(files(&world).is_empty());
    let locked = Arc::new(Fake {
        remove: Some(Err("the store is locked")),
        ..Fake::default()
    });
    said(
        &cli(&["forget", CF], &world.env, only(locked)).await,
        1,
        "",
        "the store is locked\n",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_store_that_cannot_be_opened_ends_every_form_with_its_text() {
    let world = store_with(&[CF]).await;
    for args in [&[][..], &["set", CF], &["forget", CF]] {
        let ran = cli(
            args,
            &world.env,
            with(terminal(&["v"]), vault(&world.env, &["x", "y", "z"])),
        )
        .await;
        assert!(
            ran.code == 1 && ran.out.is_empty() && ran.err.ends_with("the store is locked\n"),
            "{args:?}: {ran:?}"
        );
    }
    let no = Arc::new(VaultAccess::with(world.env.clone(), no_terminal(), settings()).unwrap());
    said(
        &cli(&[], &world.env, only(no)).await,
        1,
        "",
        "the store is locked: no terminal to ask for the passphrase\n",
    );
    // A keychain store whose keychain cannot be reached.
    let mut keychain = self::world();
    keychain
        .env
        .insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/nowhere/bus".into());
    vault(&keychain.env, &[])
        .write("secret", CF, &"v".into())
        .await
        .unwrap();
    let mut lost = keychain.env.clone();
    lost.insert("DBUS_SESSION_BUS_ADDRESS".into(), String::new());
    said(
        &cli(&[], &keychain.env, only(vault(&lost, &[]))).await,
        1,
        "",
        "the store is locked: the keychain cannot be reached here\n",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn every_other_form_is_a_usage_error() {
    let world = world();
    for args in [
        &["--project", "shop"][..],
        &["set"],
        &["set", "A", "B", "C"],
        &["forget"],
        &["other"],
        &["forget", "A", "B"],
        &["--project", "shop", "set", CF],
    ] {
        let ran = cli(args, &world.env, With::default()).await;
        assert!(
            ran.code == 2 && ran.out.is_empty() && ran.err.starts_with(USAGE),
            "{args:?}: {ran:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_refuses_a_word_that_is_no_variable_name_and_opens_no_store() {
    for with_store in [false, true] {
        for word in ["\u{1b}[2J", "sk-live-abc123", "--project", "", "PATH", "KSPROXY_X"] {
            let world = if with_store { store_with(&[CF]).await } else { world() };
            let fake = Arc::new(Fake::default());
            let typed = terminal(&[]);
            let ran = cli(&["forget", word], &world.env, with(typed.clone(), fake.clone())).await;
            assert_eq!((ran.code, ran.out.as_str()), (2, ""), "{word:?}");
            let start = if word == "PATH" {
                "NAME: PATH is a variable the session needs"
            } else {
                "NAME: must be the name of an environment variable"
            };
            assert!(
                ran.err.starts_with(start)
                    && ran.err.contains("\nUsage: ksproxy <command>\n")
                    && !ran.err.contains('\u{1b}'),
                "{ran:?}"
            );
            assert!(word.is_empty() || word == "PATH" || !ran.err.lines().next().unwrap().contains(word));
            assert!(fake.calls.lock().unwrap().is_empty() && typed.said().is_empty());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn set_opens_an_existing_store_before_it_asks_for_the_value() {
    let world = store_with(&[CF]).await;
    let locked = terminal(&["x", "y", "z"]);
    let store = Arc::new(VaultAccess::with(world.env.clone(), locked.clone(), settings()).unwrap());
    said(
        &cli(&["set", JIRA], &world.env, with(locked.clone(), store)).await,
        1,
        "",
        "the store is locked\n",
    );
    assert!(!locked.said().contains(&prompt(JIRA)));
    let one = terminal(&["pw", "typed"]);
    let store = Arc::new(VaultAccess::with(world.env.clone(), one.clone(), settings()).unwrap());
    assert_eq!(cli(&["set", JIRA], &world.env, with(one.clone(), store)).await.code, 0);
    let asked: Vec<String> = one.said();
    assert_eq!(asked.len(), 2);
    assert!(
        asked[0].contains("passphrase of the ksproxy store") && asked[1] == prompt(JIRA),
        "{asked:?}"
    );
    // With no store: the value first, then the new passphrase twice.
    let world = self::world();
    let one = terminal(&["typed", "pw", "pw"]);
    let store = Arc::new(VaultAccess::with(world.env.clone(), one.clone(), settings()).unwrap());
    assert_eq!(cli(&["set", CF], &world.env, with(one.clone(), store)).await.code, 0);
    let asked = one.said();
    assert!(
        asked[0] == prompt(CF) && asked[1].contains("new passphrase") && asked[2].contains("again"),
        "{asked:?}"
    );
}

// The names of the environment of each call of the keychain program.
pub(crate) fn keychain_names(world: &World) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(world.at("kc/env")).unwrap_or_default();
    let calls = text.split("--\n").skip(1);
    calls.map(|call| call.lines().map(str::to_owned).collect()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_keychain_program_gets_no_credential_variable_of_any_inventory_file() {
    let mut world = world();
    for (name, value) in [
        ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere/bus"),
        (CF, "exported-cf"),
        (JIRA, "exported-jira"),
        ("OPS_TOKEN", "exported-ops"),
    ] {
        world.env.insert(name.into(), value.into());
    }
    let http = |name: &str, variable: &str| json!({"name": name, "baseUrl": "https://api.example.com/", "auth": {"bearerEnv": variable}, "allow": ["GET /status"]});
    world.inventory(json!({"http": [http("edge", CF)]}));
    world.project("jira", json!({"http": [http("jira", JIRA)]}));
    // A file that is no valid inventory names no variable.
    world.project("ops", json!({"http": [{"name": "ops", "auth": "OPS_TOKEN"}]}));
    assert_eq!(
        cli(
            &["set", "SHOP_API_KEY"],
            &world.env,
            With {
                terminal: Some(terminal(&["typed"])),
                ..With::default()
            }
        )
        .await
        .code,
        0
    );
    let listed = cli(&[], &world.env, With::default()).await;
    assert!(
        listed.out.starts_with("secret SHOP_API_KEY, ***, remembered "),
        "{listed:?}"
    );
    assert_eq!(
        cli(&["forget", "SHOP_API_KEY"], &world.env, With::default()).await.code,
        0
    );
    let calls = keychain_names(&world);
    assert!(calls.len() >= 4, "{}", calls.len());
    for call in calls {
        assert!(
            call.iter().any(|n| n == "FAKE_KEYCHAIN") && call.iter().any(|n| n == "OPS_TOKEN"),
            "{call:?}"
        );
        assert!(!call.iter().any(|n| n == CF || n == JIRA), "{call:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn set_gives_the_keychain_program_no_variable_of_the_name_it_sets() {
    let mut world = world();
    world
        .env
        .insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/nowhere/bus".into());
    for (name, args, answers) in [
        ("SHOP_API_KEY", &["set", "SHOP_API_KEY", "given"][..], &[][..]),
        ("SHOP_API_KEY", &["set", "SHOP_API_KEY"], &["typed"]),
        ("OTHER_KEY", &["set", "OTHER_KEY", "given"], &[]),
    ] {
        let seen = keychain_names(&world).len();
        let mut env = world.env.clone();
        env.insert(name.into(), "exported-value".into());
        assert_eq!(
            cli(
                args,
                &env,
                With {
                    terminal: Some(terminal(answers)),
                    ..With::default()
                }
            )
            .await
            .code,
            0
        );
        let calls = keychain_names(&world).split_off(seen);
        assert!(!calls.is_empty(), "{args:?}");
        for call in calls {
            assert!(!call.iter().any(|n| n == name), "{args:?}");
            assert!(call.iter().any(|n| n == "FAKE_KEYCHAIN"));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_is_no_secret_name_makes_nothing() {
    let mut world = world();
    world
        .env
        .insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/nowhere/bus".into());
    for word in ["HOME", "PATH", "lower", "KSPROXY_X", "KSPROXY_STATE_DIR"] {
        for args in [&["set", word, "x"][..], &["set", word]] {
            let ran = cli(
                args,
                &world.env,
                With {
                    terminal: Some(terminal(&["typed"])),
                    ..With::default()
                },
            )
            .await;
            assert_eq!(ran.code, 2, "{word}");
            assert!(
                ran.err.starts_with("NAME: must be the name of an environment variable")
                    || ran
                        .err
                        .starts_with(&format!("NAME: {word} is a variable the session needs")),
                "{ran:?}"
            );
            assert!(ran.err.contains("Usage: ksproxy <command>"));
            assert!(!world.exists("st") && keychain_log(&world).is_empty());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_typed_value_over_64_kib_is_refused_and_makes_no_store() {
    let world = world();
    let long = Arc::new(StandInTerminal::new([Typed::TooLong]));
    said(
        &cli(&["set", CF], &world.env, with(long, vault(&world.env, &[]))).await,
        1,
        "",
        "the value is longer than 64 KiB; nothing changed\n",
    );
    assert!(files(&world).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn set_with_a_value_remembers_it_without_asking() {
    let world = world();
    let typed = terminal(&[]);
    let ran = cli(
        &["set", CF, "given-value-1"],
        &world.env,
        with(typed.clone(), vault(&world.env, &["pw", "pw"])),
    )
    .await;
    said(&ran, 0, "", &format!("remembered {CF}, gi***1\n"));
    assert!(typed.said().is_empty());
    assert_eq!(value_of(&world.env, "secret", CF).await, "given-value-1");
    assert!(!state_text(&world).contains("given-value-1"));
    let ran = cli(
        &["set", CF, "newer-value"],
        &world.env,
        only(vault(&world.env, &["pw"])),
    )
    .await;
    said(&ran, 0, "", &format!("remembered {CF}, ***\n"));
    assert_eq!(value_of(&world.env, "secret", CF).await, "newer-value");
    assert_eq!(
        cli(&["set", JIRA, "v-secret"], &world.env, only(vault(&world.env, &["pw"])))
            .await
            .code,
        0
    );
    assert_eq!(files(&world).len(), 3);
    assert_eq!(value_of(&world.env, "secret", JIRA).await, "v-secret");
}

#[tokio::test(flavor = "multi_thread")]
async fn set_keeps_a_given_value_exactly() {
    let world = world();
    let store = vault(&world.env, &["pw", "pw"]);
    for value in [
        "-x",
        "-x9",
        "--project",
        "-",
        "--helper",
        "-hx",
        " a  b\nc\t ",
        "with $HOME and \"quotes\"",
    ] {
        let ran = cli(&["set", CF, value], &world.env, only(store.clone())).await;
        let hint = if value.len() < 12 { "***" } else { "wi***\"" };
        said(&ran, 0, "", &format!("remembered {CF}, {hint}\n"));
        assert_eq!(value_of(&world.env, "secret", CF).await, value);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn set_with_an_empty_or_too_long_value_does_not_touch_the_store() {
    let world = world();
    let fake = Arc::new(Fake::default());
    said(
        &cli(&["set", CF, ""], &world.env, only(fake.clone())).await,
        1,
        "",
        "the value is empty; nothing changed\n",
    );
    for value in ["a".repeat(65537), "é".repeat(32769)] {
        said(
            &cli(&["set", CF, &value], &world.env, only(fake.clone())).await,
            1,
            "",
            "the value is longer than 64 KiB; nothing changed\n",
        );
    }
    assert!(fake.calls.lock().unwrap().is_empty());
    let ran = cli(
        &["set", CF, &"a".repeat(65536)],
        &world.env,
        only(vault(&world.env, &["pw", "pw"])),
    )
    .await;
    said(&ran, 0, "", &format!("remembered {CF}, aa***a\n"));
    assert_eq!(value_of(&world.env, "secret", CF).await.as_str().unwrap().len(), 65536);
}

#[tokio::test(flavor = "multi_thread")]
async fn set_with_a_word_more_is_the_usage_error_and_shows_no_word() {
    let world = world();
    for args in [
        &["set", CF, "two-part", "tail-part"][..],
        &["forget", CF, "secret-value"],
    ] {
        let ran = cli(args, &world.env, With::default()).await;
        assert!(ran.code == 2 && ran.err.starts_with(USAGE), "{ran:?}");
        assert!(!ran.err.contains("two-part") && !ran.err.contains("tail-part") && !ran.err.contains("secret-value"));
    }
    assert!(files(&world).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn set_help_is_the_usage_error_and_opens_nothing() {
    let mut world = store_with(&[CF]).await;
    world
        .env
        .insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/nowhere/bus".into());
    for word in ["--help", "-h"] {
        let fake = Arc::new(Fake::default());
        let typed = terminal(&[]);
        let ran = cli(&["set", CF, word], &world.env, with(typed.clone(), fake.clone())).await;
        assert!(
            ran.code == 2 && ran.out.is_empty() && ran.err.starts_with(USAGE),
            "{ran:?}"
        );
        assert!(fake.calls.lock().unwrap().is_empty() && typed.said().is_empty());
        assert_eq!(cli(&["set", CF, word], &world.env, With::default()).await.code, 2);
        assert!(
            cli(&["forget", CF, word], &world.env, With::default())
                .await
                .err
                .starts_with(USAGE)
        );
        assert_eq!(keychain_log(&world), "");
    }
    assert_eq!(value_of(&world.env, "secret", CF).await, format!("value-of-{CF}"));
    // A value that really is --help is typed at the question.
    let world = self::world();
    let ran = cli(
        &["set", CF],
        &world.env,
        with(terminal(&["--help"]), vault(&world.env, &["pw", "pw"])),
    )
    .await;
    assert_eq!(ran.code, 0, "{ran:?}");
    assert_eq!(value_of(&world.env, "secret", CF).await, "--help");
}

#[tokio::test(flavor = "multi_thread")]
async fn set_into_a_locked_store_stores_nothing() {
    let world = store_with(&[CF]).await;
    let before = files(&world);
    let ran = cli(
        &["set", JIRA, "v-secret"],
        &world.env,
        only(vault(&world.env, &["x", "y", "z"])),
    )
    .await;
    said(&ran, 1, "", "the store is locked\n");
    assert_eq!(files(&world), before);
    assert!(!state_text(&world).contains("v-secret"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_given_value_goes_to_no_keychain_program() {
    let mut world = world();
    world
        .env
        .insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/nowhere/bus".into());
    let value = "sk-live-never-given";
    let ran = cli(&["set", CF, value], &world.env, With::default()).await;
    said(&ran, 0, "", &format!("remembered {CF}, sk***n\n"));
    let log = keychain_log(&world);
    assert!(log.lines().count() >= 2 && !log.contains(value), "{log}");
    assert!(!state_text(&world).contains(value));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_value_is_never_shown_for_a_bad_name() {
    let value = "sk-live-never-shown";
    for args in [
        &["set", "lower", value][..],
        &["set", "KSPROXY_X", value],
        &["set", "PATH", value],
        &["set", value, CF],
        &["set", value, "lower"],
        &["set", "lower", value, "more"],
        &["set", CF, value, value],
    ] {
        let world = world();
        let typed = terminal(&[]);
        let ran = cli(
            args,
            &world.env,
            With {
                terminal: Some(typed.clone()),
                ..With::default()
            },
        )
        .await;
        assert_eq!(ran.code, 2, "{args:?}");
        assert!(!format!("{}{}", ran.out, ran.err).contains(value), "{ran:?}");
        assert!(typed.said().is_empty() && files(&world).is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_shows_every_secret_with_its_hint_and_set_tells_it() {
    let world = world();
    let store = vault(&world.env, &["pw", "pw"]);
    for (name, value) in [
        ("AAA_LONG", "sk-live-MIDDLEPART-xyz"),
        ("BBB_SHORT", "tiny"),
        ("CCC_START", "tok-0000-MIDDLEPART-9"),
    ] {
        store.write("secret", name, &value.into()).await.unwrap();
    }
    let day = day();
    let ran = cli(&[], &world.env, only(vault(&world.env, &["pw"]))).await;
    said(
        &ran,
        0,
        &format!(
            "secret AAA_LONG, sk***z, remembered {day}\nsecret BBB_SHORT, ***, remembered {day}\nsecret CCC_START, to***9, remembered {day}\n"
        ),
        "",
    );
    let typed = cli(
        &["set", CF],
        &world.env,
        with(terminal(&["ty-HIDDENMIDDLE-end"]), store.clone()),
    )
    .await;
    said(&typed, 0, "", &format!("remembered {CF}, ty***d\n"));
    let given = cli(&["set", JIRA, "gv-HIDDENMIDDLE-end"], &world.env, only(store.clone())).await;
    said(&given, 0, "", &format!("remembered {JIRA}, gv***d\n"));
    let short = cli(&["set", "SHOP_API_KEY", "short-one"], &world.env, only(store.clone())).await;
    said(&short, 0, "", "remembered SHOP_API_KEY, ***\n");
    let listed = cli(&[], &world.env, only(store)).await;
    let all = format!(
        "{typed:?}{given:?}{short:?}{listed:?}{}{}",
        state_text(&world),
        keychain_log(&world)
    );
    assert!(!all.contains("HIDDENMIDDLE") && !all.contains("short-one"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_shows_a_value_with_a_line_break_by_its_size() {
    let long = format!("made-up-content-7q\n{}\n", "x".repeat(2131));
    let world = world();
    let store = vault(&world.env, &["pw", "pw"]);
    for (name, value) in [
        ("CR_ONLY", json!("abcdefghijklm\rn")),
        ("KEY_FILE", json!(long)),
        ("ODD", json!(7)),
        ("ONE_LINE", json!("abcdefghijklmn")),
        ("SHORT", json!("ab\n")),
    ] {
        store.write("secret", name, &value).await.unwrap();
    }
    let day = day();
    let ran = cli(&[], &world.env, only(store.clone())).await;
    said(
        &ran,
        0,
        &format!(
            "secret CR_ONLY, 15 B, remembered {day}\nsecret KEY_FILE, 2.1 KiB, remembered {day}\nsecret ODD, ***, remembered {day}\nsecret ONE_LINE, ab***n, remembered {day}\nsecret SHORT, 3 B, remembered {day}\n"
        ),
        "",
    );
    let piped = cli(
        &[],
        &world.env,
        With {
            pipe: true,
            ..only(store)
        },
    )
    .await;
    let want: String = ["CR_ONLY", "KEY_FILE", "ODD", "ONE_LINE", "SHORT"]
        .iter()
        .map(|name| format!("secret {name}, remembered {day}\n"))
        .collect();
    said(&piped, 0, &want, "");
}

// ---- set NAME --from-file PATH ----

const LAB: &str = "LAB_KUBECONFIG";
const MARK: &str = "made-up-content-7q";

async fn store_file(content: &str) -> (Ran, World) {
    let world = world();
    world.put("in", content);
    let ran = cli(
        &["set", LAB, "--from-file", &world.at("in")],
        &world.env,
        only(vault(&world.env, &["pw", "pw"])),
    )
    .await;
    (ran, world)
}

async fn refused(path: &str, text: &str) {
    let world = world();
    let ran = cli(
        &["set", LAB, "--from-file", path],
        &world.env,
        only(vault(&world.env, &[])),
    )
    .await;
    said(&ran, 1, "", &format!("{text}; nothing changed\n"));
    assert!(!world.exists("st"));
}

#[tokio::test(flavor = "multi_thread")]
async fn from_file_keeps_the_content_as_it_is() {
    let content = format!("\u{feff}line one\r\n  {MARK}\n\n");
    let (ran, world) = store_file(&content).await;
    said(&ran, 0, "", &format!("remembered {LAB}, {} B\n", content.len()));
    assert_eq!(value_of(&world.env, "secret", LAB).await, content);
    assert_eq!(world.read("in"), content);
    assert_eq!(store_file("x").await.0.err, format!("remembered {LAB}, 1 B\n"));
    let big = "\u{1}".repeat(65536);
    let (full, world) = store_file(&big).await;
    assert_eq!(full.err, format!("remembered {LAB}, 64.0 KiB\n"));
    assert_eq!(value_of(&world.env, "secret", LAB).await, big);
}

#[tokio::test(flavor = "multi_thread")]
async fn from_file_follows_a_link() {
    let world = world();
    world.put("in", format!("{MARK}\n"));
    world.link(&world.at("in"), "link");
    let ran = cli(
        &["set", LAB, "--from-file", &world.at("link")],
        &world.env,
        only(vault(&world.env, &["pw", "pw"])),
    )
    .await;
    assert_eq!(ran.code, 0, "{ran:?}");
    assert_eq!(value_of(&world.env, "secret", LAB).await, format!("{MARK}\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn from_file_refuses_what_is_no_file_of_text() {
    let world = world();
    let make = |name: &str, content: &[u8]| {
        world.put(name, content);
        world.at(name)
    };
    let empty = make("empty", b"");
    refused(&empty, &format!("{empty}: the file is empty")).await;
    let large = make("large", &[b'x'; 65537]);
    refused(&large, &format!("{large}: the file is larger than 64 KiB")).await;
    for (name, content) in [("nul", &b"made\0"[..]), ("binary", &[0x61, 0xff, 0xfe])] {
        let file = make(name, content);
        refused(
            &file,
            &format!("{file}: the file holds a NUL character or text that is not UTF-8"),
        )
        .await;
    }
    refused(&world.base, &format!("{}: the file is not a regular file", world.base)).await;
    refused("/dev/zero", "/dev/zero: the file is not a regular file").await;
    refused(&world.at("none"), "PATH: the file cannot be read (ENOENT)").await;
    let odd = make("a\u{1b}[2J\n", b"");
    refused(&odd, &format!("{}\\u001b[2J\\u000a: the file is empty", world.at("a"))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn from_file_refuses_a_named_pipe_without_waiting_and_a_socket() {
    let world = world();
    let pipe = world.at("pipe");
    ksp_base::exec::run_sync("mkfifo", &[&pipe], &world.env, Duration::from_secs(10)).expect("mkfifo");
    refused(&pipe, &format!("{pipe}: the file is not a regular file")).await;
    let socket = world.at("s");
    let _server = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let ran = cli(&["set", LAB, "--from-file", &socket], &world.env, With::default()).await;
    assert!(
        ran.code == 1 && ran.err.starts_with("PATH: the file cannot be read ("),
        "{ran:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn from_file_names_no_path_that_it_could_not_open() {
    for given in [
        MARK.to_owned(),
        format!("-----BEGIN KEY-----\n{MARK}"),
        MARK.repeat(400),
    ] {
        let world = world();
        let ran = cli(
            &["set", LAB, "--from-file", &given],
            &world.env,
            only(vault(&world.env, &[])),
        )
        .await;
        assert!(
            ran.code == 1
                && ran.err.starts_with("PATH: the file cannot be read (E")
                && ran.err.ends_with("); nothing changed\n"),
            "{ran:?}"
        );
        assert!(!ran.err.contains(MARK) && !world.exists("st"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_forms_of_from_file_are_usage_errors() {
    let joined = format!("--from-file=/x/{MARK}");
    let forms: [&[&str]; 16] = [
        &["set", LAB, "--from-file"],
        &["set", LAB, "--from-file", ""],
        &["set", LAB, "--from-file="],
        &["set", LAB, &joined],
        &["set", LAB, MARK, "--from-file", "/x"],
        &["set", LAB, "--from-file", "/x", MARK],
        &["set", LAB, "--from-file", "/x", "--help"],
        &["set", LAB, "--from-file", "--help"],
        &["set", LAB, "--from-file", "-h"],
        &["set", LAB, "--help", "--from-file"],
        &["set", "--from-file", "/x"],
        &["set", "--from-file", "/x", LAB],
        &["set", "--from-file"],
        &["set", "--from-file=/x", LAB],
        &["set", LAB, "/x", "--from-file"],
        &["forget", LAB, "--from-file", "/x"],
    ];
    let world = world();
    for args in forms {
        let fake = Arc::new(Fake::default());
        let ran = cli(args, &world.env, only(fake.clone())).await;
        assert!(
            ran.code == 2 && ran.out.is_empty() && ran.err.starts_with(USAGE) && !ran.err.contains(MARK),
            "{args:?}: {ran:?}"
        );
        assert!(fake.calls.lock().unwrap().is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_usage_names_from_file() {
    let out = crate::common::run(&["--help"], &Env::new()).await.out;
    assert!(out.contains(&format!(
        "\n  secrets set NAME --from-file PATH{}remember the content of the file PATH for NAME\n",
        " ".repeat(9)
    )));
}

// What an old field, such as passwordEnv or bearerEnv, gets for a name that the store holds.
async fn old_field(env: &Env, name: &str) -> Result<String, String> {
    let sources = SecretSources::new(Sources::new(vault(env, &["pw"]), terminal(&[]), Env::new()));
    match sources.lookup(name, "web1").await {
        Ok(found) if found.from == "store" => Ok(found.value),
        Ok(found) => panic!("from {}", found.from),
        Err(missing) => Err(missing.error),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_field_gets_a_value_of_from_file_without_one_final_line_end() {
    for (content, value) in [
        ("made-up-7q\n", "made-up-7q"),
        ("made-up-7q\r\n", "made-up-7q"),
        ("made-up-7q\n\n", "made-up-7q\n"),
        ("made-up-7q", "made-up-7q"),
    ] {
        let (_, world) = store_file(content).await;
        assert_eq!(value_of(&world.env, "secret", LAB).await, content);
        assert_eq!(old_field(&world.env, LAB).await, Ok(value.to_owned()), "{content:?}");
    }
    let (_, world) = store_file("\n").await;
    assert_eq!(
        old_field(&world.env, LAB).await,
        Err(format!("{LAB} is empty; replace it with ksproxy secrets set {LAB}"))
    );
}

// ---- Logins: the list and forget PROJECT/TARGET ----

fn login(more: Value) -> Value {
    let mut value = json!({"version": 1, "url": MCP_URL, "issuer": "https://auth.example.com", "clientId": "client-1",
        "scopes": ["dns.read"], "accessToken": "ACCESS1", "refreshToken": "REFRESH1", "expiresAt": null, "revocationAddress": null});
    for (key, one) in more.as_object().unwrap() {
        if one == "<absent>" {
            value.as_object_mut().unwrap().shift_remove(key);
        } else {
            value[key] = one.clone();
        }
    }
    value
}

const REVOKE: &str = "http://127.0.0.1:9/revoke";

// A store with a login, made with the passphrase pw.
async fn login_store(more: Value, name: &str) -> World {
    let world = world();
    vault(&world.env, &["pw", "pw"])
        .write("login", name, &login(more))
        .await
        .unwrap();
    world
}

struct Body;

impl Chunks for Body {
    fn next(&mut self) -> Boxed<'_, Result<Option<Vec<u8>>, FetchError>> {
        Box::pin(async { Ok(None) })
    }
}

// Stands for fetch: notes each request and answers with a status, or with nothing.
#[derive(Default)]
struct Server {
    status: Option<u16>,
    seen: Mutex<Vec<(String, String, String)>>,
}

impl Server {
    fn new(status: u16) -> Arc<Server> {
        Arc::new(Server {
            status: Some(status),
            ..Server::default()
        })
    }

    // The fields of the form of each request.
    fn forms(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|(_, _, body)| body.clone())
            .collect()
    }
}

impl Fetch for Server {
    fn fetch<'a>(&'a self, request: FetchRequest<'a>) -> Boxed<'a, Result<Reply, FetchError>> {
        let body = String::from_utf8_lossy(request.body.unwrap_or_default()).into_owned();
        self.seen
            .lock()
            .unwrap()
            .push((request.method.to_owned(), request.url.to_owned(), body));
        let status = self.status;
        Box::pin(async move {
            match status {
                Some(status) => Ok(Reply {
                    status,
                    headers: Vec::new(),
                    body: Box::new(Body),
                }),
                None => Err(FetchError { reason: None }),
            }
        })
    }
}

async fn forget(world: &World, name: &str, server: &Arc<Server>) -> Ran {
    let with = With {
        fetch: Some(server.clone()),
        ..only(vault(&world.env, &["pw"]))
    };
    cli(&["forget", name], &world.env, with).await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_shows_a_login_before_the_secrets_with_its_address_and_no_token() {
    let world = store_with(&[CF]).await;
    let store = vault(&world.env, &["pw"]);
    store
        .write("login", NAME, &login(json!({"url": format!("{MCP_URL}?key=Q1")})))
        .await
        .unwrap();
    store
        .write(
            "login",
            "default/other",
            &login(json!({"url": "https://other.example.com/mcp"})),
        )
        .await
        .unwrap();
    let day = day();
    let ran = cli(&[], &world.env, only(store)).await;
    said(
        &ran,
        0,
        &format!(
            "login default/other, https://other.example.com/mcp, remembered {day}\nlogin {NAME}, {MCP_URL}, remembered {day}\nsecret {CF}, va***N, remembered {day}\n"
        ),
        "",
    );
    for word in ["ACCESS1", "REFRESH1", "Q1", "client-1"] {
        assert!(!ran.out.contains(word), "{word}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_without_an_address_is_listed_without_one_and_another_type_is_passed_over() {
    let world = world();
    let fake = Arc::new(Fake {
        items: vec![
            ("login", "shop/a", json!("not an object")),
            ("login", "shop/b", login(json!({"url": 5}))),
            (
                "login",
                "shop/c",
                login(json!({"url": "ftp://mcp.example.com/\u{1b}[2J"})),
            ),
            ("other", "x", json!(1)),
        ],
        ..Fake::default()
    });
    let day = day();
    let ran = cli(&[], &world.env, only(fake)).await;
    said(
        &ran,
        0,
        &format!("login shop/a, remembered {day}\nlogin shop/b, remembered {day}\nlogin shop/c, remembered {day}\n"),
        "",
    );
    let none = Arc::new(Fake {
        items: vec![("other", "x", json!(1))],
        ..Fake::default()
    });
    said(
        &cli(&[], &world.env, only(none)).await,
        0,
        "nothing is remembered\n",
        "",
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_tells_the_server_with_the_refresh_token_then_forgets() {
    let world = login_store(json!({"revocationAddress": REVOKE}), NAME).await;
    let server = Server::new(200);
    let before = files(&world).len();
    said(&forget(&world, NAME, &server).await, 0, &format!("forgot {NAME}\n"), "");
    let seen = server.seen.lock().unwrap().clone();
    assert_eq!(
        seen,
        [(
            "POST".to_owned(),
            REVOKE.to_owned(),
            "token=REFRESH1&token_type_hint=refresh_token&client_id=client-1".to_owned()
        )]
    );
    assert_eq!(files(&world).len(), before - 1);
    assert_eq!(value_of(&world.env, "login", NAME).await, Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_sends_the_access_token_without_a_refresh_token_and_no_client_id_without_one() {
    let world = login_store(json!({"revocationAddress": REVOKE, "refreshToken": null}), NAME).await;
    let server = Server::new(200);
    assert_eq!(forget(&world, NAME, &server).await.code, 0);
    assert_eq!(
        server.forms(),
        ["token=ACCESS1&token_type_hint=access_token&client_id=client-1"]
    );
    let world = login_store(
        json!({"revocationAddress": REVOKE, "clientId": "<absent>"}),
        "default/cloudflare",
    )
    .await;
    let server = Server::new(204);
    said(
        &forget(&world, "default/cloudflare", &server).await,
        0,
        "forgot default/cloudflare\n",
        "",
    );
    assert_eq!(server.forms(), ["token=REFRESH1&token_type_hint=refresh_token"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_removes_the_login_whatever_the_server_answered_and_says_why() {
    for (status, reason) in [
        (Some(500), "a server of the login gave an answer that cannot be used"),
        (Some(400), "a server of the login gave an answer that cannot be used"),
        (
            Some(302),
            "a server of the login answered with a redirect, which is not followed",
        ),
        (None, "a server of the login could not be reached"),
    ] {
        let world = login_store(json!({"revocationAddress": REVOKE}), NAME).await;
        let server = Arc::new(Server {
            status,
            ..Server::default()
        });
        let ran = forget(&world, NAME, &server).await;
        said(&ran, 0, &format!("forgot {NAME}\n"), &format!("{KEEP}: {reason}\n"));
        assert_eq!(server.forms().len(), 1);
        assert_eq!(value_of(&world.env, "login", NAME).await, Value::Null);
        assert!(!ran.err.contains("ACCESS1") && !ran.err.contains("REFRESH1"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_sends_nothing_to_an_address_that_is_no_web_address_or_to_none() {
    let server = Server::new(200);
    let not_web = "an address of the login is not an http or https address";
    let none = "it offers no revocation address";
    for (address, reason) in [
        (json!("ftp://auth.example.com/revoke"), not_web),
        (json!("http://user:pw@127.0.0.1:9/revoke"), not_web),
        (json!("http://127.0.0.1:9/re voke"), not_web),
        (json!(5), not_web),
        (json!(""), not_web),
        (json!(null), none),
        (json!("<absent>"), none),
    ] {
        let world = login_store(json!({"revocationAddress": address}), NAME).await;
        let ran = forget(&world, NAME, &server).await;
        said(&ran, 0, &format!("forgot {NAME}\n"), &format!("{KEEP}: {reason}\n"));
        assert_eq!(value_of(&world.env, "login", NAME).await, Value::Null);
    }
    assert!(server.forms().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_removes_a_damaged_login_and_one_of_a_wrong_shape_and_sends_nothing() {
    let server = Server::new(200);
    let told = format!("{KEEP}: the remembered login cannot be read\n");
    let world = login_store(json!({}), NAME).await;
    let file = vault(&world.env, &["pw"]).item_path("login", NAME).await.unwrap();
    std::fs::write(&file, "not a sealed file").unwrap();
    said(
        &forget(&world, NAME, &server).await,
        0,
        &format!("forgot {NAME}\n"),
        &told,
    );
    assert!(!std::path::Path::new(&file).exists());
    let shapes = [
        json!("text"),
        json!(null),
        login(json!({"accessToken": 5, "refreshToken": null})),
        login(json!({"refreshToken": 5})),
        login(json!({"clientId": 5})),
        login(json!({"refreshToken": ""})),
        login(json!({"refreshToken": "has space"})),
        login(json!({"refreshToken": null, "accessToken": ""})),
        login(json!({"refreshToken": null, "accessToken": "a b"})),
        login(json!({"refreshToken": "<absent>", "accessToken": "<absent>"})),
        login(json!({"refreshToken": "<absent>"})),
    ];
    for value in shapes {
        let world = self::world();
        vault(&world.env, &["pw", "pw"])
            .write("login", NAME, &value)
            .await
            .unwrap();
        let ran = forget(&world, NAME, &server).await;
        said(&ran, 0, &format!("forgot {NAME}\n"), &told);
    }
    assert!(server.forms().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_of_a_login_that_is_not_there_says_so() {
    let world = login_store(json!({}), NAME).await;
    let server = Server::new(200);
    said(
        &forget(&world, "shop/other", &server).await,
        1,
        "",
        "shop/other is not remembered\n",
    );
    said(
        &forget(&world, "default/cloudflare", &server).await,
        1,
        "",
        "default/cloudflare is not remembered\n",
    );
    assert_eq!(value_of(&world.env, "login", NAME).await["accessToken"], "ACCESS1");
    let none = self::world();
    said(
        &cli(&["forget", NAME], &none.env, With::default()).await,
        1,
        "",
        &format!("{NAME} is not remembered\n"),
    );
    assert!(files(&none).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_of_a_word_with_a_slash_that_is_no_login_name_says_so() {
    let world = world();
    let fake = Arc::new(Fake::default());
    let rule = "NAME: must be the name of a login, PROJECT/TARGET, as ksproxy secrets lists it";
    let long = format!("{}/x", "a".repeat(25));
    for bad in [
        "Shop/cloudflare",
        "shop/Cloud Flare",
        "shop/",
        "/cloudflare",
        "shop/a/b",
        "-x/cloudflare",
        "shop/-x",
        &long,
        "shop/\u{1b}[2J",
        "/",
    ] {
        let ran = cli(&["forget", bad], &world.env, only(fake.clone())).await;
        assert!(
            ran.code == 2 && ran.err.starts_with(&format!("{rule}\nUsage: ksproxy <command>\n")),
            "{bad}: {ran:?}"
        );
    }
    for args in [&["forget", "lower"][..], &["set", "a/b"]] {
        let ran = cli(args, &world.env, only(fake.clone())).await;
        assert!(
            ran.code == 2 && ran.err.starts_with("NAME: must be the name of an environment variable"),
            "{ran:?}"
        );
    }
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_shows_the_error_of_a_store_that_cannot_be_opened_and_sends_nothing() {
    let world = login_store(json!({}), NAME).await;
    let server = Server::new(200);
    let with = With {
        fetch: Some(server.clone()),
        ..only(vault(&world.env, &["x", "y", "z"]))
    };
    said(
        &cli(&["forget", NAME], &world.env, with).await,
        1,
        "",
        "the store is locked\n",
    );
    assert!(server.forms().is_empty());
}

fn value_read(value: Value) -> StoreRead {
    StoreRead::Value {
        value,
        written: WRITTEN.to_owned(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_reads_the_login_again_under_its_lock() {
    let world = world();
    world.dir("st/vault");
    let lock = world.at("st/vault/one");
    let server = Server::new(200);
    let run = async |fake: Arc<Fake>| {
        let with = With {
            fetch: Some(server.clone()),
            ..only(fake)
        };
        cli(&["forget", NAME], &world.env, with).await
    };
    let first = || value_read(login(json!({"revocationAddress": REVOKE})));
    let reads = |second: StoreRead| Mutex::new(VecDeque::from([first(), second]));
    // The token that is current after the lock is the one that is sent.
    let renewed = value_read(login(json!({"revocationAddress": REVOKE, "refreshToken": "REFRESH2"})));
    let fake = Arc::new(Fake {
        reads: reads(renewed),
        remove: Some(Ok(true)),
        path: Some(lock.clone()),
        ..Fake::default()
    });
    said(&run(fake.clone()).await, 0, &format!("forgot {NAME}\n"), "");
    assert_eq!(
        server.forms(),
        ["token=REFRESH2&token_type_hint=refresh_token&client_id=client-1"]
    );
    assert_eq!(*fake.calls.lock().unwrap(), ["read", "item_path", "read", "remove"]);
    assert!(!world.exists("st/vault/one.lock"));
    // Gone or unreadable at the second read: nothing is sent and nothing removed.
    for (second, text) in [
        (StoreRead::Missing, format!("{NAME} is not remembered")),
        (
            StoreRead::Failed {
                error: "the store cannot be read".to_owned(),
                damaged: false,
            },
            "the store cannot be read".to_owned(),
        ),
    ] {
        let fake = Arc::new(Fake {
            reads: reads(second),
            path: Some(lock.clone()),
            ..Fake::default()
        });
        said(&run(fake.clone()).await, 1, "", &format!("{text}\n"));
        assert!(!fake.calls.lock().unwrap().contains(&"remove"));
    }
    assert_eq!(server.forms().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_of_a_login_that_cannot_be_removed_says_so() {
    let world = world();
    let server = Server::new(200);
    let run = async |fake: Arc<Fake>| {
        cli(
            &["forget", NAME],
            &world.env,
            With {
                fetch: Some(server.clone()),
                ..only(fake)
            },
        )
        .await
    };
    let reads = || {
        Mutex::new(VecDeque::from([
            value_read(login(json!({}))),
            value_read(login(json!({}))),
        ]))
    };
    let told = format!("{KEEP}: it offers no revocation address\n");
    let fake = Arc::new(Fake {
        reads: reads(),
        remove: Some(Err("the store cannot be written")),
        ..Fake::default()
    });
    said(&run(fake).await, 1, "", &format!("{told}the store cannot be written\n"));
    let gone = Arc::new(Fake {
        reads: reads(),
        remove: Some(Ok(false)),
        ..Fake::default()
    });
    said(&run(gone).await, 1, "", &format!("{told}{NAME} is not remembered\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_takes_over_the_lock_of_a_dead_process_and_leaves_the_rest() {
    let world = login_store(json!({"revocationAddress": REVOKE}), NAME).await;
    let store = vault(&world.env, &["pw"]);
    let lock = format!("{}.lock", store.item_path("login", NAME).await.unwrap());
    let other = format!("{}.lock", store.item_path("login", "shop/other").await.unwrap());
    std::fs::write(&lock, format!("2147483646 {WRITTEN}\n")).unwrap();
    std::fs::write(&other, "1").unwrap();
    world.put("st/vault/clients.json", "{\"clients\":[]}");
    let server = Server::new(200);
    said(&forget(&world, NAME, &server).await, 0, &format!("forgot {NAME}\n"), "");
    assert_eq!(server.forms().len(), 1);
    assert!(
        !std::path::Path::new(&lock).exists()
            && std::path::Path::new(&other).exists()
            && world.exists("st/vault/clients.json")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_waits_for_the_lock_of_a_live_process_then_forgets_and_leaves_that_lock() {
    let world = login_store(json!({"revocationAddress": REVOKE}), NAME).await;
    let lock = format!(
        "{}.lock",
        vault(&world.env, &["pw"]).item_path("login", NAME).await.unwrap()
    );
    let text = format!("{} {}\n", std::process::id(), time::iso_string(time::now_ms()));
    std::fs::write(&lock, &text).unwrap();
    let server = Server::new(200);
    let with = With {
        fetch: Some(server.clone()),
        lock_wait: Some(Duration::from_millis(300)),
        ..only(vault(&world.env, &["pw"]))
    };
    said(
        &cli(&["forget", NAME], &world.env, with).await,
        0,
        &format!("forgot {NAME}\n"),
        "",
    );
    assert_eq!(std::fs::read_to_string(&lock).unwrap(), text);
    assert_eq!(server.forms().len(), 1);
    assert_eq!(value_of(&world.env, "login", NAME).await, Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn forget_and_the_list_of_logins_work_with_the_keychain() {
    let mut world = world();
    world
        .env
        .insert("DBUS_SESSION_BUS_ADDRESS".into(), "unix:path=/nowhere/bus".into());
    // The store is made as `ksproxy` itself would make it on this machine.
    let made = VaultAccess::new(world.env.clone(), terminal(&[])).unwrap();
    made.write("login", NAME, &login(json!({}))).await.unwrap();
    let listed = cli(&[], &world.env, With::default()).await;
    assert!(
        listed.out.starts_with(&format!("login {NAME}, {MCP_URL}, remembered ")),
        "{listed:?}"
    );
    said(
        &cli(&["forget", NAME], &world.env, With::default()).await,
        0,
        &format!("forgot {NAME}\n"),
        &format!("{KEEP}: it offers no revocation address\n"),
    );
    said(
        &cli(&[], &world.env, With::default()).await,
        0,
        "nothing is remembered\n",
        "",
    );
}
