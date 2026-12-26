// test/vault-access.test.js. The cases with the real terminal are in src/terminal/.

use super::*;
use crate::fakes::{BUS, env, items, log};
use crate::temp::Temp;
use ksp_base::opening_line::Exclusive;
use ksp_base::traits::{Boxed, Stop};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;
use tokio::sync::Notify;

const NAME: &str = "CLOUDFLARE_API_TOKEN";
const NOW_TEXT: &str = "2026-12-04T10:00:00.000Z";
const VALUE: &str = "a-made-up-value-0123456789";
const FAST: Numbers = Numbers { n: 1024, r: 8, p: 1 };

type OnAsk = Box<dyn Fn(&FakeTerminal, &str) + Send + Sync>;

// A terminal with a queue of answers: the prompts and notes are kept, and one more question than answers fails the test.
#[derive(Default)]
struct FakeTerminal {
    no_questions: bool,
    answers: Mutex<VecDeque<Typed>>,
    asked: Mutex<Vec<String>>,
    notes: Mutex<Vec<String>>,
    held: AtomicUsize,
    turn: tokio::sync::Mutex<()>,
    stopped: AtomicBool,
    // The end of a turn is a stop.
    stop_at_end: bool,
    // A file whose being there is a stop.
    stop_file: Option<String>,
    on_ask: Option<OnAsk>,
    // The answers wait for it.
    gate: Option<Notify>,
}

fn queue(answers: &[&str]) -> Mutex<VecDeque<Typed>> {
    let typed = |text: &&str| match *text {
        "^C" => Typed::Cancelled,
        "too long" => Typed::TooLong,
        text => Typed::Text(text.to_owned()),
    };
    Mutex::new(answers.iter().map(typed).collect())
}

fn types(answers: &[&str]) -> Arc<FakeTerminal> {
    Arc::new(FakeTerminal {
        answers: queue(answers),
        ..FakeTerminal::default()
    })
}

fn no_terminal() -> Arc<FakeTerminal> {
    Arc::new(FakeTerminal {
        no_questions: true,
        ..FakeTerminal::default()
    })
}

impl FakeTerminal {
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    fn notes(&self) -> Vec<String> {
        self.notes.lock().unwrap().clone()
    }
}

impl Exclusive for FakeTerminal {
    fn run<'a>(&'a self, work: Box<dyn FnOnce(bool) + Send + 'a>) -> Boxed<'a, ()> {
        Box::pin(async move { work(false) })
    }
}

impl OwnerTerminal for FakeTerminal {
    fn can_ask(&self) -> bool {
        !self.no_questions
    }

    fn exclusive(&self, hidden: bool) -> Boxed<'_, Box<dyn Turn + '_>> {
        assert!(hidden, "the questions of a passphrase are one hidden block");
        Box::pin(async {
            let held = self.turn.lock().await;
            self.held.fetch_add(1, Ordering::SeqCst);
            Box::new(FakeTurn(self, held)) as Box<dyn Turn + '_>
        })
    }

    fn note(&self, text: &str) {
        self.notes.lock().unwrap().push(text.to_owned());
    }

    fn ctrl_c_cancels<'a>(
        &'a self,
        _stop: Option<Stop>,
        _before_block: Option<Arc<dyn Fn() + Send + Sync>>,
        work: Boxed<'a, ()>,
    ) -> Boxed<'a, ()> {
        work
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst) || self.stop_file.as_ref().is_some_and(|file| fs::exists(file).unwrap())
    }
}

struct FakeTurn<'a>(&'a FakeTerminal, #[allow(dead_code)] tokio::sync::MutexGuard<'a, ()>);

impl Drop for FakeTurn<'_> {
    fn drop(&mut self) {
        if self.0.stop_at_end {
            self.0.stop();
        }
    }
}

impl Turn for FakeTurn<'_> {
    fn ask<'a>(&'a mut self, prompt: &'a str, _stop: Option<Stop>) -> Boxed<'a, Typed> {
        Box::pin(async move {
            self.0.asked.lock().unwrap().push(prompt.to_owned());
            if let Some(gate) = &self.0.gate {
                gate.notified().await;
            }
            let answer = self.0.answers.lock().unwrap().pop_front();
            if let Some(on_ask) = &self.0.on_ask {
                on_ask(self.0, prompt);
            }
            answer.expect("no question more than the test expects")
        })
    }

    fn note(&mut self, text: &str) {
        self.0.note(text);
    }

    fn ended(&self) -> bool {
        self.0.stopped()
    }
}

fn settings(platform: &'static str) -> Settings {
    Settings {
        platform,
        now: || 1_796_378_400_000,
        scrypt: FAST,
    }
}

fn access(env: &Env, platform: &'static str, terminal: Arc<FakeTerminal>) -> VaultAccess {
    VaultAccess::with(env.clone(), terminal, settings(platform)).unwrap()
}

fn value(text: &str) -> StoreRead {
    StoreRead::Value {
        value: text.into(),
        written: NOW_TEXT.to_owned(),
    }
}

fn failed(error: &str) -> StoreRead {
    StoreRead::Failed {
        error: error.to_owned(),
        damaged: false,
    }
}

fn no<T>(error: &str) -> Result<T, String> {
    Err(error.to_owned())
}

fn vault_folder(env: &Env) -> String {
    vault_dir(env).unwrap()
}

fn key_file(env: &Env) -> String {
    format!("{}/key.json", vault_folder(env))
}

fn read_key(env: &Env) -> Value {
    js::parse(&fs::read_to_string(key_file(env)).unwrap()).unwrap()
}

fn write_key(env: &Env, text: &str) {
    fs::write(key_file(env), text).unwrap();
}

fn names(dir: &str) -> Vec<String> {
    let mut all: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

fn root() -> bool {
    // SAFETY: geteuid only gives a number.
    unsafe { libc::geteuid() == 0 }
}

fn chmod(path: &str, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

// A store made with the passphrase pw, without a keychain.
async fn passphrase_store(value: &str) -> (Temp, Env) {
    let temp = Temp::new();
    let env = env(&temp, &[]);
    let vault = access(&env, "linux", types(&["pw", "pw"]));
    vault.write("secret", NAME, &value.into()).await.unwrap();
    (temp, env)
}

const PLATFORMS: [(&str, &str); 2] = [("darwin", "security"), ("linux", "secret-tool")];

// A store made with the keychain of the platform.
async fn keychain_store(platform: &'static str) -> (Temp, Env) {
    let temp = Temp::new();
    let bus = [("DBUS_SESSION_BUS_ADDRESS", BUS)];
    let env = env(&temp, if platform == "linux" { &bus } else { &[] });
    access(&env, platform, types(&[]))
        .write("secret", NAME, &"v1".into())
        .await
        .unwrap();
    (temp, env)
}

fn plus(env: &Env, name: &str, value: &str) -> Env {
    let mut env = env.clone();
    env.insert(name.to_owned(), value.to_owned());
    env
}

#[tokio::test]
async fn the_first_write_makes_a_store_with_the_keychain() {
    for (platform, program) in PLATFORMS {
        let temp = Temp::new();
        let env = env(&temp, &[("DBUS_SESSION_BUS_ADDRESS", BUS)]);
        let terminal = types(&[]);
        let vault = access(&env, platform, terminal.clone());
        assert!(!vault.exists());
        assert_eq!(vault.write("secret", NAME, &"v1".into()).await, Ok(()));
        assert!(vault.exists());
        let record = read_key(&env);
        let fields: Vec<&String> = record.as_object().unwrap().keys().collect();
        assert_eq!(fields, ["version", "unlock", "program", "account", "check"]);
        assert_eq!((&record["version"], &record["unlock"]), (&json!(1), &json!("keychain")));
        assert_eq!(
            (&record["program"], &record["check"]["file"]),
            (&json!(program), &json!("check"))
        );
        let account = record["account"].as_str().unwrap();
        assert!(is_account(account));
        let kept = items(&temp);
        assert_eq!(kept[0].0, format!("ksproxy {account}"));
        let key = js::base64_decode(&kept[0].1);
        assert_eq!((key.len(), &*unseal(&key, &record["check"]).unwrap()), (32, &b""[..]));
        let mode = |file: &str| fs::metadata(file).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&key_file(&env)), mode(&vault_folder(&env))), (0o600, 0o700));
        assert!(!names(&vault_folder(&env)).iter().any(|name| name.contains(".tmp")));
        let again = access(&env, platform, terminal.clone());
        assert_eq!(again.read("secret", NAME).await, value("v1"));
        assert_eq!(again.read("secret", "JIRA_TOKEN").await, StoreRead::Missing);
        // A save, a load to check it, and a load to unlock; the key is on the standard input of the save alone.
        let calls = log(&temp);
        assert_eq!(calls.len(), 3);
        for (i, call) in calls.iter().enumerate() {
            let (arguments, input) = call.split_once("|=").unwrap();
            assert!(arguments.starts_with(program) && !arguments.contains(&kept[0].1));
            assert_eq!(input.contains(&kept[0].1), i == 0);
        }
        assert!(!fs::read_to_string(key_file(&env)).unwrap().contains(&kept[0].1));
        assert!(terminal.asked().is_empty());
    }
}

#[tokio::test]
async fn a_keychain_that_fails_is_locked() {
    for (platform, _) in PLATFORMS {
        let (temp, env) = keychain_store(platform).await;
        let unreachable = plus(&env, "FAKE_KEYCHAIN_MODE", "unreachable");
        let vault = |env: &Env| access(env, platform, types(&[]));
        assert_eq!(
            vault(&unreachable).read("secret", NAME).await,
            failed(LOCKED_UNREACHABLE)
        );
        assert_eq!(
            vault(&unreachable).write("secret", NAME, &"v2".into()).await,
            no(LOCKED_UNREACHABLE)
        );
        let item = temp.join(&format!("items/{}", items(&temp)[0].0));
        // A key that fails the check, one that is not 32 bytes, and none.
        for key in [&[9; 32][..], &[9; 16][..]] {
            fs::write(&item, js::base64_encode(key)).unwrap();
            assert_eq!(vault(&env).read("secret", NAME).await, failed(LOCKED_NO_KEY));
        }
        fs::remove_file(&item).unwrap();
        assert_eq!(vault(&env).read("secret", NAME).await, failed(LOCKED_NO_KEY));
    }
}

#[tokio::test]
async fn a_keychain_of_another_machine_cannot_be_reached() {
    let (_temp, mac) = keychain_store("darwin").await;
    let mac = plus(&mac, "DBUS_SESSION_BUS_ADDRESS", BUS);
    assert_eq!(
        access(&mac, "linux", types(&[])).read("secret", NAME).await,
        failed(LOCKED_UNREACHABLE)
    );
    let (_temp, linux) = keychain_store("linux").await;
    let linux = plus(&linux, "DBUS_SESSION_BUS_ADDRESS", "");
    assert_eq!(
        access(&linux, "linux", types(&[])).read("secret", NAME).await,
        failed(LOCKED_UNREACHABLE)
    );
}

// A keychain that does not answer, one that gives another text back, and one that took the key and does not give it:
// a store with a passphrase, whose key is a new one.
#[tokio::test]
async fn a_keychain_that_does_not_keep_the_key_gives_a_passphrase_store() {
    for mode in ["unreachable", "other", "no-load"] {
        for (platform, _) in PLATFORMS {
            let temp = Temp::new();
            let env = env(
                &temp,
                &[("DBUS_SESSION_BUS_ADDRESS", BUS), ("FAKE_KEYCHAIN_MODE", mode)],
            );
            let terminal = types(&["pw", "pw"]);
            let vault = access(&env, platform, terminal.clone());
            if (mode, platform) == ("other", "linux") {
                continue; // the stand-in of secret-tool has no such mode
            }
            assert_eq!(vault.write("secret", NAME, &"v1".into()).await, Ok(()));
            assert_eq!(terminal.asked(), [ASK_NEW_PASSPHRASE, ASK_AGAIN]);
            let record = read_key(&env);
            assert_eq!(record["unlock"], "passphrase");
            let salt = js::base64_decode(record["scrypt"]["salt"].as_str().unwrap());
            let derived = derive("pw".to_owned().into(), FAST, salt).await.unwrap();
            let key = unseal(&derived, &record["key"]).unwrap();
            assert_eq!(key.len(), 32);
            let saved = items(&temp);
            assert_eq!(saved.len(), usize::from(mode != "unreachable"));
            assert!(saved.iter().all(|(_, text)| *text != js::base64_encode(&key)));
            assert_eq!(vault.write("secret", "JIRA_TOKEN", &"v2".into()).await, Ok(()));
            let again = access(&env, platform, types(&["pw"]));
            assert_eq!(again.read("secret", NAME).await, value("v1"));
            assert_eq!(again.read("secret", "JIRA_TOKEN").await, value("v2"));
        }
    }
}

#[tokio::test]
async fn making_asks_twice_and_keeps_no_passphrase() {
    let temp = Temp::new();
    let env = env(&temp, &[]);
    let terminal = types(&["", "pw-of-shop", "pw-of-shop"]);
    let vault = access(&env, "linux", terminal.clone());
    assert_eq!(vault.write("secret", NAME, &VALUE.into()).await, Ok(()));
    assert_eq!(terminal.asked(), [ASK_NEW_PASSPHRASE, ASK_NEW_PASSPHRASE, ASK_AGAIN]);
    assert_eq!(terminal.notes(), [NEEDS_PASSPHRASE]);
    assert!(log(&temp).is_empty(), "no keychain program ran");
    let text = fs::read_to_string(key_file(&env)).unwrap();
    let record = read_key(&env);
    assert_eq!(text, format!("{}\n", js::stringify(&record)));
    let fields: Vec<&String> = record.as_object().unwrap().keys().collect();
    assert_eq!(fields, ["version", "unlock", "scrypt", "key"]);
    let numbers = &record["scrypt"];
    let fields: Vec<&String> = numbers.as_object().unwrap().keys().collect();
    assert_eq!(fields, ["N", "r", "p", "salt"]);
    assert_eq!(
        (&numbers["N"], &numbers["r"], &numbers["p"]),
        (&json!(1024), &json!(8), &json!(1))
    );
    assert_eq!(js::base64_decode(numbers["salt"].as_str().unwrap()).len(), 16);
    assert_eq!(record["key"]["file"], "key");
    assert!(!text.contains("pw-of-shop") && !text.contains(&js::base64_encode(b"pw-of-shop")));
    // The same object goes on with the key it made.
    assert_eq!(vault.read("secret", NAME).await, value(VALUE));
    assert_eq!(terminal.asked().len(), 3);
    let all = names(&vault_folder(&env));
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|name| {
        !fs::read_to_string(format!("{}/{name}", vault_folder(&env)))
            .unwrap()
            .contains(VALUE)
    }));
}

#[tokio::test]
async fn a_new_passphrase_that_is_not_given_locks() {
    for (answers, notes) in [
        (&["a", "b", "a", "b", "a", "b"][..], &[PASSPHRASES_DIFFER; 3][..]),
        (&["", "too long", ""], &[NEEDS_PASSPHRASE; 3]),
        (&["^C"], &[]),
        (&["pw", "^C"], &[]),
    ] {
        let temp = Temp::new();
        let env = env(&temp, &[]);
        let terminal = types(answers);
        let vault = access(&env, "linux", terminal.clone());
        assert_eq!(vault.write("secret", NAME, &"v1".into()).await, no(LOCKED));
        assert_eq!(terminal.notes(), notes);
        assert!(!vault.exists());
        // A first question, and the same again, for each try.
        let pairs = [ASK_NEW_PASSPHRASE, ASK_AGAIN].into_iter().cycle();
        if notes.first() == Some(&PASSPHRASES_DIFFER) {
            assert_eq!(terminal.asked(), pairs.take(answers.len()).collect::<Vec<_>>());
        }
        // The failure is kept, and without a store a read is still missing.
        assert_eq!(vault.write("secret", NAME, &"v1".into()).await, no(LOCKED));
        assert_eq!(vault.read("secret", NAME).await, StoreRead::Missing);
        assert_eq!(terminal.asked().len(), answers.len());
    }
    let temp = Temp::new();
    let env = env(&temp, &[]);
    let vault = access(&env, "linux", no_terminal());
    assert_eq!(vault.write("secret", NAME, &"v1".into()).await, no(LOCKED_NO_TERMINAL));
    assert!(!vault.exists());
}

#[tokio::test]
async fn unlocking_takes_three_tries() {
    let (_temp, env) = passphrase_store("v1").await;
    for (answers, notes, opens) in [
        (&["pw"][..], 0, true),
        (&["wrong", "wrong", "pw"], 2, true),
        (&["wrong", "", "too long"], 3, false),
        (&["^C"], 0, false),
        (&["wrong", "^C"], 1, false),
    ] {
        let terminal = types(answers);
        let vault = access(&env, "linux", terminal.clone());
        let want = if opens { value("v1") } else { failed(LOCKED) };
        assert_eq!(vault.read("secret", NAME).await, want);
        assert_eq!(terminal.asked(), vec![ASK_PASSPHRASE; answers.len()]);
        assert_eq!(terminal.notes(), vec![WRONG_PASSPHRASE; notes]);
        if !opens {
            // Later calls ask nothing more.
            assert_eq!(vault.read("secret", NAME).await, failed(LOCKED));
            assert_eq!(vault.write("secret", NAME, &"v2".into()).await, no(LOCKED));
            assert_eq!(vault.remove("secret", NAME).await, no(LOCKED));
            assert_eq!(vault.list().await, no(LOCKED));
            assert_eq!(vault.item_path("secret", NAME).await, no(LOCKED));
            assert_eq!(vault.names_if_open(), None);
        }
        assert_eq!(terminal.asked().len(), answers.len());
    }
    let vault = access(&env, "linux", no_terminal());
    assert_eq!(vault.read("secret", NAME).await, failed(LOCKED_NO_TERMINAL));
}

#[tokio::test]
async fn two_reads_at_once_ask_once() {
    let (_temp, env) = passphrase_store("v1").await;
    let terminal = types(&["pw"]);
    let vault = access(&env, "linux", terminal.clone());
    let (a, b) = tokio::join!(vault.read("secret", NAME), vault.read("secret", NAME));
    assert_eq!((a, b), (value("v1"), value("v1")));
    assert_eq!((terminal.asked().len(), terminal.held.load(Ordering::SeqCst)), (1, 1));
    assert_eq!(terminal.asked(), [ASK_PASSPHRASE]);
}

#[tokio::test]
async fn a_wrapped_key_of_another_length_cannot_be_read() {
    let (_temp, env) = passphrase_store("v1").await;
    let mut record = read_key(&env);
    let salt = js::base64_decode(record["scrypt"]["salt"].as_str().unwrap());
    let derived = derive("pw".to_owned().into(), FAST, salt).await.unwrap();
    record["key"] = seal(&derived, "key", &[0; 16]).unwrap();
    write_key(&env, &js::stringify(&record));
    let vault = access(&env, "linux", types(&["pw"]));
    assert_eq!(vault.read("secret", NAME).await, failed(LOCKED_BAD_FILE));
    // A sealed key that no passphrase opens is a wrong passphrase.
    record["key"]["nonce"] = "AAAA".into();
    write_key(&env, &js::stringify(&record));
    let terminal = types(&["pw", "pw", "pw"]);
    assert_eq!(
        access(&env, "linux", terminal.clone()).read("secret", NAME).await,
        failed(LOCKED)
    );
    assert_eq!(terminal.notes(), [WRONG_PASSPHRASE; 3]);
}

// Numbers that scrypt of Node refuses (N must be below 2^16 for r = 1): nothing is asked, and nothing opens.
#[tokio::test]
async fn numbers_that_node_refuses() {
    let (_temp, env) = passphrase_store("v1").await;
    let mut record = read_key(&env);
    for (n, r, p) in [(1 << 16, 1, 1), (1 << 18, 1, 1), (1 << 18, 1, 2)] {
        record["scrypt"] = json!({"N": n, "r": r, "p": p, "salt": record["scrypt"]["salt"]});
        write_key(&env, &js::stringify(&record));
        let vault = access(&env, "linux", types(&[]));
        assert!(vault.needs_passphrase(), "as Node takes the record");
        assert_eq!(vault.read("secret", NAME).await, failed(LOCKED_BAD_FILE));
        let silent = access(&env, "linux", no_terminal());
        assert_eq!(silent.read("secret", NAME).await, failed(LOCKED_NO_TERMINAL));
    }
    let salt = || vec![7; 16];
    let numbers = |n, r| Numbers { n, r, p: 1 };
    assert!(
        derive("pw".to_owned().into(), numbers(1 << 15, 1), salt())
            .await
            .is_some()
    );
    assert!(
        derive("pw".to_owned().into(), numbers(1 << 16, 1), salt())
            .await
            .is_none()
    );
}

// Every store has a key, a salt and an account of its own.
#[tokio::test]
async fn two_stores_share_nothing() {
    let mut seen = std::collections::HashSet::new();
    for _ in 0..3 {
        let (_temp, env) = passphrase_store("v1").await;
        let record = read_key(&env);
        let salt = js::base64_decode(record["scrypt"]["salt"].as_str().unwrap());
        assert!(seen.insert(salt.clone()));
        let derived = derive("pw".to_owned().into(), FAST, salt).await.unwrap();
        assert!(seen.insert(unseal(&derived, &record["key"]).unwrap().to_vec()));
        let (temp, _env) = keychain_store("darwin").await;
        let (account, key) = items(&temp).remove(0);
        assert!(seen.insert(account.into_bytes()) && seen.insert(js::base64_decode(&key)));
    }
}

// Whether a key.json is taken, and as what, from raw text; and stores that Node made with a passphrase.
#[tokio::test]
async fn a_key_file_is_taken_or_refused_as_in_node() {
    let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases/vault_access.jsonl.gz").to_owned();
    // KSPROXY_VAULT_ACCESS_CASES: a larger file of the same script, which is not kept.
    let file = fs::File::open(std::env::var("KSPROXY_VAULT_ACCESS_CASES").unwrap_or(kept)).unwrap();
    let temp = Temp::new();
    let own = env(&temp, &[]);
    fs::create_dir_all(vault_folder(&own)).unwrap();
    let mut counts = [0; 2];
    for line in BufReader::new(flate2::read::GzDecoder::new(file)).lines() {
        let case = js::parse(&line.unwrap()).unwrap();
        if case["t"] == "record" {
            counts[0] += 1;
            write_key(&own, case["raw"].as_str().unwrap());
            let vault = access(&own, "linux", no_terminal());
            assert_eq!(case["needs"], vault.needs_passphrase(), "{case:?}");
            assert_eq!(
                vault.read("secret", NAME).await,
                failed(case["error"].as_str().unwrap()),
                "{case:?}"
            );
            continue;
        }
        counts[1] += 1;
        let temp = Temp::new();
        let env = env(&temp, &[]);
        fs::create_dir_all(vault_folder(&env)).unwrap();
        for (name, text) in case["files"].as_object().unwrap() {
            fs::write(format!("{}/{name}", vault_folder(&env)), text.as_str().unwrap()).unwrap();
        }
        let vault = access(&env, "linux", types(&[case["passphrase"].as_str().unwrap()]));
        let StoreRead::Value { value, .. } = vault.read("secret", "JIRA_TOKEN").await else {
            panic!("{case:?}");
        };
        assert_eq!(value, case["value"]);
    }
    assert!(counts[0] >= 4000 && counts[1] >= 40, "{counts:?}");
    fs::remove_file(key_file(&own)).unwrap();
    fs::create_dir(key_file(&own)).unwrap();
    assert_eq!(
        access(&own, "linux", types(&[])).read("secret", NAME).await,
        failed(LOCKED_BAD_FILE)
    );
}

#[tokio::test]
async fn without_a_store_nothing_runs_and_nothing_is_asked() {
    let temp = Temp::new();
    let env = env(&temp, &[("DBUS_SESSION_BUS_ADDRESS", BUS)]);
    for (platform, _) in PLATFORMS {
        let vault = access(&env, platform, types(&[]));
        vault.forget_lock();
        assert!(!vault.exists() && !vault.needs_passphrase());
        assert_eq!(vault.read("secret", NAME).await, StoreRead::Missing);
        assert_eq!(vault.remove("secret", NAME).await, Ok(false));
        assert_eq!(vault.list().await, Ok(Listed::default()));
        assert_eq!(vault.names_if_open(), Some(Vec::new()));
    }
    assert!(names(temp.path()).is_empty(), "no folder was made and no program ran");
}

#[tokio::test]
async fn the_functions_on_a_store() {
    let (_temp, env) = keychain_store("darwin").await;
    let vault = access(&env, "darwin", types(&[]));
    let login = json!({"url": "https://web1.example.com/mcp"});
    assert_eq!(vault.names_if_open(), None, "not opened yet");
    assert_eq!(vault.write("secret", "JIRA_TOKEN", &"v2".into()).await, Ok(()));
    assert_eq!(vault.write("login", "shop/jira", &login).await, Ok(()));
    let listed = vault.list().await.unwrap();
    let told: Vec<_> = listed
        .items
        .iter()
        .map(|i| (i.kind.as_str(), i.name.as_str(), &i.value))
        .collect();
    let (v1, v2) = (json!("v1"), json!("v2"));
    assert_eq!(
        told,
        [
            ("login", "shop/jira", &login),
            ("secret", NAME, &v1),
            ("secret", "JIRA_TOKEN", &v2)
        ]
    );
    let since = NOW_TEXT.to_owned();
    let secret = |name: &str| Remembered {
        name: name.to_owned(),
        since: since.clone(),
    };
    assert_eq!(vault.names_if_open(), Some(vec![secret(NAME), secret("JIRA_TOKEN")]));
    assert!(listed.items.iter().all(|item| item.written == NOW_TEXT));
    assert!(listed.damaged.is_empty());
    let file = vault.item_path("secret", NAME).await.unwrap();
    assert!(file.starts_with(&vault_folder(&env)) && fs::exists(&file).unwrap());
    assert_eq!(vault.remove("secret", "JIRA_TOKEN").await, Ok(true));
    assert_eq!(vault.remove("secret", "JIRA_TOKEN").await, Ok(false));
    assert_eq!(vault.read("secret", "JIRA_TOKEN").await, StoreRead::Missing);
    // A damaged entry: the text of a secret, of a login and of another type, and its place in the list.
    let damaged = [file, vault.item_path("login", "shop/jira").await.unwrap()];
    for file in &damaged {
        fs::write(file, "damaged").unwrap();
    }
    let told = format!("{NAME}: the remembered value cannot be read; replace it with ksproxy secrets set {NAME}");
    assert_eq!(vault.read("secret", NAME).await, failed(&told));
    let told = StoreRead::Failed {
        error: "the remembered login of shop/jira cannot be read; the next login replaces it".to_owned(),
        damaged: true,
    };
    assert_eq!(vault.read("login", "shop/jira").await, told);
    let told = "shop/jira: the remembered value cannot be read";
    assert_eq!(vault.read("other", "shop/jira").await, failed(told));
    let listed = vault.list().await.unwrap();
    assert!(listed.items.is_empty());
    let mut damaged = listed.damaged.clone();
    damaged.sort();
    let mut files = Vec::new();
    for (kind, name) in [("secret", NAME), ("login", "shop/jira")] {
        let file = vault.item_path(kind, name).await.unwrap();
        files.push(file.rsplit_once('/').unwrap().1.to_owned());
    }
    files.sort();
    assert_eq!(damaged, files);
    // An unknown type, and a folder at the place of an entry.
    for (kind, told) in [
        ("other", "an unknown type of entry"),
        ("secret", "the file is not a regular file"),
    ] {
        if kind == "secret" {
            fs::create_dir(vault.item_path("secret", "A").await.unwrap()).unwrap();
        } else {
            assert_eq!(vault.item_path(kind, "A").await, no(told));
        }
        assert_eq!(vault.write(kind, "A", &"v".into()).await, no(told));
        assert_eq!(vault.remove(kind, "A").await, no(told));
    }
}

#[tokio::test]
async fn the_file_of_an_entry_makes_the_store() {
    let temp = Temp::new();
    let env = env(&temp, &[]);
    let vault = access(&env, "darwin", types(&[]));
    let file = vault.item_path("secret", NAME).await.unwrap();
    assert!(vault.exists() && !fs::exists(&file).unwrap());
    let parent = std::path::Path::new(&file).parent().unwrap();
    assert_eq!(parent, std::path::Path::new(&vault_folder(&env)));
}

#[tokio::test]
async fn an_error_of_the_file_system_is_a_fixed_text() {
    let (_temp, env) = keychain_store("darwin").await;
    let vault = access(&env, "darwin", types(&[]));
    assert_eq!(vault.read("secret", NAME).await, value("v1"));
    let file = vault.item_path("secret", NAME).await.unwrap();
    let dir = vault_folder(&env);
    let moved = format!("{dir}.moved");
    fs::rename(&dir, &moved).unwrap();
    fs::write(&dir, "not a folder").unwrap();
    assert!(vault.exists());
    assert_eq!(vault.write("secret", NAME, &"v2".into()).await, no(STORE_NOT_WRITTEN));
    assert_eq!(vault.remove("secret", NAME).await, no(STORE_NOT_WRITTEN));
    assert_eq!(vault.list().await, no(STORE_NOT_READ));
    assert_eq!(vault.names_if_open(), None);
    assert_eq!(vault.read("secret", NAME).await, failed(STORE_NOT_READ));
    fs::remove_file(&dir).unwrap();
    fs::rename(&moved, &dir).unwrap();
    if root() {
        return; // root reads and changes a folder whatever its mode
    }
    chmod(&dir, 0o000);
    let fresh = access(&env, "darwin", types(&[]));
    let told = (
        vault.list().await,
        vault.read("secret", NAME).await,
        fresh.exists(),
        fresh.read("secret", NAME).await,
    );
    chmod(&dir, 0o500);
    let removed = vault.remove("secret", NAME).await;
    chmod(&dir, 0o700);
    assert_eq!(
        told,
        (
            no(STORE_NOT_READ),
            failed(STORE_NOT_READ),
            true,
            failed(LOCKED_BAD_FILE)
        )
    );
    assert_eq!(removed, no(STORE_NOT_WRITTEN));
    chmod(&file, 0o000);
    let read = vault.read("secret", NAME).await;
    chmod(&file, 0o600);
    assert_eq!(read, failed(STORE_NOT_READ));
    assert_eq!(vault.read("secret", NAME).await, value("v1"));
}

#[tokio::test]
async fn two_makers_at_once_make_one_key() {
    for platform in ["darwin", "linux"] {
        for _ in 0..5 {
            let temp = Temp::new();
            let env = env(&temp, &[]);
            let maker = |name: &'static str, text: &'static str| {
                let vault = access(
                    &env,
                    platform,
                    types(if platform == "linux" { &["pw", "pw", "pw"] } else { &[] }),
                );
                tokio::spawn(async move {
                    vault.write("secret", name, &text.into()).await.unwrap();
                    vault
                })
            };
            let (one, two) = (maker(NAME, "v1"), maker("JIRA_TOKEN", "v2"));
            for vault in [one.await.unwrap(), two.await.unwrap()] {
                assert_eq!(vault.read("secret", NAME).await, value("v1"));
                assert_eq!(vault.read("secret", "JIRA_TOKEN").await, value("v2"));
            }
            assert_eq!(names(&vault_folder(&env)).len(), 3, "one key.json and two entries");
        }
    }
}

// The other maker writes key.json while this one asks for a passphrase, so this one loses at the link.
#[tokio::test]
async fn the_store_of_another_maker_is_unlocked() {
    let temp = Temp::new();
    let env = env(&temp, &[]);
    let (_other, made) = passphrase_store("v1").await;
    let (from, to) = (key_file(&made), key_file(&env));
    let terminal = Arc::new(FakeTerminal {
        answers: queue(&["own", "own", "pw"]),
        on_ask: Some(Box::new(move |_, prompt| {
            if prompt == ASK_AGAIN {
                fs::create_dir_all(to.rsplit_once('/').unwrap().0).unwrap();
                fs::copy(&from, &to).unwrap();
            }
        })),
        ..FakeTerminal::default()
    });
    let vault = access(&env, "linux", terminal.clone());
    assert_eq!(vault.write("secret", "JIRA_TOKEN", &"v2".into()).await, Ok(()));
    assert_eq!(terminal.asked(), [ASK_NEW_PASSPHRASE, ASK_AGAIN, ASK_PASSPHRASE]);
    assert_eq!(fs::read(key_file(&env)).unwrap(), fs::read(key_file(&made)).unwrap());
    assert_eq!(names(&vault_folder(&env)).len(), 2, "no temporary file");
    let again = access(&env, "linux", types(&["pw"]));
    assert_eq!(again.read("secret", "JIRA_TOKEN").await, value("v2"));
}

// A file at the place of a folder, which comes while the passphrase is typed; and a folder that cannot be made.
#[tokio::test]
async fn a_store_that_cannot_be_made() {
    for place in ["vault", "state"] {
        let temp = Temp::new();
        let env = env(&temp, &[]);
        let state = temp.join("state");
        let terminal = Arc::new(FakeTerminal {
            answers: queue(&["pw", "pw"]),
            on_ask: Some(Box::new(move |_, prompt| {
                if prompt == ASK_AGAIN {
                    return;
                }
                if place == "vault" {
                    fs::create_dir(&state).unwrap();
                    fs::write(format!("{state}/vault"), "not a folder").unwrap();
                } else {
                    fs::write(&state, "not a folder").unwrap();
                }
            })),
            ..FakeTerminal::default()
        });
        let vault = access(&env, "linux", terminal.clone());
        assert!(!vault.exists());
        for _ in 0..2 {
            assert_eq!(vault.write("secret", NAME, &"v1".into()).await, no(STORE_NOT_MADE));
        }
        assert_eq!(terminal.asked().len(), 2);
    }
    if root() {
        return; // root makes a folder in a folder that is read-only
    }
    let temp = Temp::new();
    let parent = temp.join("read-only");
    let env = plus(&env(&temp, &[]), "KSPROXY_STATE_DIR", &format!("{parent}/state"));
    fs::create_dir(&parent).unwrap();
    chmod(&parent, 0o500);
    let vault = access(&env, "darwin", types(&[]));
    assert!(!vault.exists());
    let told = (
        vault.write("secret", NAME, &"v1".into()).await,
        vault.item_path("secret", NAME).await,
    );
    chmod(&parent, 0o700);
    assert_eq!(told, (no(STORE_NOT_MADE), no(STORE_NOT_MADE)));
    assert!(names(&parent).is_empty());
    assert_eq!(items(&temp).len(), 1, "the keychain took the key");
}

// key.json is written through a temporary file and a hard link; neither failure leaves the temporary file.
#[tokio::test]
async fn a_key_file_that_cannot_be_linked() {
    let temp = Temp::new();
    let env = env(&temp, &[]);
    let mut vault = access(&env, "darwin", types(&[]));
    let folder = vault_folder(&env);
    let record = json!({"version": 1});
    assert!(matches!(vault.publish(&record), Published::Made));
    assert!(matches!(vault.publish(&record), Published::Lost));
    assert_eq!(names(&folder), ["key.json"]);
    vault.key_path = temp.join("state/none/key.json");
    assert!(matches!(vault.publish(&record), Published::Failed));
    // A name that is too long.
    vault.key_path = format!("{folder}/{}", "k".repeat(300));
    assert!(matches!(vault.publish(&record), Published::Failed));
    assert_eq!(names(&folder), ["key.json"]);
    // A file system without hard links.
    let refused = Err(io::Error::from_raw_os_error(libc::EPERM));
    assert!(matches!(linked(refused), Published::Failed));
}

// A stop of start while a keychain program ran, before key.json is written, and after the store was unlocked.
#[tokio::test]
async fn after_a_stop_nothing_is_made() {
    for (platform, words) in [
        ("darwin", ["-i", "find-generic-password"]),
        ("linux", ["store", "lookup"]),
    ] {
        for (calls, word) in (1..).zip(words) {
            let temp = Temp::new();
            let env = env(
                &temp,
                &[("DBUS_SESSION_BUS_ADDRESS", BUS), ("FAKE_KEYCHAIN_AFTER", word)],
            );
            let terminal = Arc::new(FakeTerminal {
                stop_file: Some(temp.join("stopped")),
                ..FakeTerminal::default()
            });
            let vault = access(&env, platform, terminal);
            assert_eq!(vault.write("secret", NAME, &"v1".into()).await, no(LOCKED));
            assert!(names(&vault_folder(&env)).is_empty());
            assert_eq!(log(&temp).len(), calls);
        }
    }
    let temp = Temp::new();
    let own = env(&temp, &[]);
    let terminal = Arc::new(FakeTerminal {
        answers: queue(&["pw-new", "pw-new"]),
        on_ask: Some(Box::new(|terminal, prompt| {
            if prompt == ASK_AGAIN {
                terminal.stop();
            }
        })),
        ..FakeTerminal::default()
    });
    assert_eq!(
        access(&own, "linux", terminal)
            .write("secret", NAME, &"v1".into())
            .await,
        no(LOCKED)
    );
    assert!(names(&vault_folder(&own)).is_empty());

    // Once the passphrase was given, while the key is computed.
    let own = env(&temp, &[]);
    let terminal = Arc::new(FakeTerminal {
        answers: queue(&["pw-new", "pw-new"]),
        stop_at_end: true,
        ..FakeTerminal::default()
    });
    assert_eq!(
        access(&own, "linux", terminal.clone())
            .write("secret", NAME, &"v1".into())
            .await,
        no(LOCKED)
    );
    assert_eq!(terminal.asked().len(), 2);
    assert!(names(&vault_folder(&own)).is_empty());

    let (_temp, env) = passphrase_store("v1").await;
    let terminal = types(&["pw"]);
    let vault = access(&env, "linux", terminal.clone());
    assert_eq!(vault.read("secret", NAME).await, value("v1"));
    terminal.stop();
    assert_eq!(vault.write("secret", "OTHER_TOKEN", &"v2".into()).await, no(LOCKED));
    assert_eq!(names(&vault_folder(&env)).len(), 2);
    terminal.stopped.store(false, Ordering::SeqCst);
    assert_eq!(vault.write("secret", "OTHER_TOKEN", &"v2".into()).await, Ok(()));
}

// The stop ends the block while the key is computed, and is not kept waiting by it.
#[tokio::test]
async fn a_stop_while_a_key_is_computed() {
    let (_temp, env) = passphrase_store("v1").await;
    let mut record = read_key(&env);
    record["scrypt"]["N"] = (1 << 13).into();
    write_key(&env, &js::stringify(&record));
    let terminal = Arc::new(FakeTerminal {
        answers: queue(&["pw"]),
        on_ask: Some(Box::new(|terminal, _| terminal.stop())),
        ..FakeTerminal::default()
    });
    let whole = Instant::now();
    let mut turn = terminal.exclusive(true).await;
    terminal.stop();
    let never = std::future::pending::<()>();
    assert_eq!(while_open(&mut *turn, never).await, None);
    drop(turn);
    assert!(whole.elapsed() < Duration::from_secs(5));
    assert_eq!(
        access(&env, "linux", terminal.clone()).read("secret", NAME).await,
        failed(LOCKED)
    );
    assert!(terminal.notes().is_empty());
}

#[tokio::test]
async fn whether_a_read_would_ask() {
    let (_temp, env) = passphrase_store("v1").await;
    let terminal = types(&["pw"]);
    let vault = access(&env, "linux", terminal.clone());
    assert_eq!(vault.names_if_open(), None, "not opened yet");
    // On an object that was never used, forget_lock does nothing.
    vault.forget_lock();
    assert!(vault.needs_passphrase() && vault.needs_passphrase() && terminal.asked().is_empty());
    assert_eq!(vault.read("secret", NAME).await, value("v1"));
    assert!(!vault.needs_passphrase(), "the key is held");
    let locked = access(&env, "linux", types(&["^C"]));
    assert_eq!(locked.read("secret", NAME).await, failed(LOCKED));
    assert!(!locked.needs_passphrase(), "a failure is kept");
    let silent = access(&env, "linux", no_terminal());
    assert!(silent.needs_passphrase());
    assert_eq!(silent.read("secret", NAME).await, failed(LOCKED_NO_TERMINAL));
    assert!(!silent.needs_passphrase());
    assert_eq!(silent.names_if_open(), None, "no key was made");
    for (platform, _) in PLATFORMS {
        let (temp, env) = keychain_store(platform).await;
        let before = log(&temp).len();
        assert!(!access(&env, platform, types(&[])).needs_passphrase());
        assert_eq!(log(&temp).len(), before);
    }
}

// While the first question waits: a read would ask, `forget_lock` drops nothing, and a second read joins the first.
#[tokio::test]
async fn while_the_question_waits() {
    let (_temp, env) = passphrase_store("v1").await;
    let terminal = Arc::new(FakeTerminal {
        answers: queue(&["pw"]),
        gate: Some(Notify::new()),
        ..FakeTerminal::default()
    });
    let vault = Arc::new(access(&env, "linux", terminal.clone()));
    let read = || {
        let vault = vault.clone();
        tokio::spawn(async move { vault.read("secret", NAME).await })
    };
    let first = read();
    while terminal.asked().is_empty() {
        tokio::task::yield_now().await;
    }
    assert!(vault.needs_passphrase());
    vault.forget_lock();
    let second = read();
    terminal.gate.as_ref().unwrap().notify_one();
    assert_eq!(
        (first.await.unwrap(), second.await.unwrap()),
        (value("v1"), value("v1"))
    );
    assert_eq!(terminal.asked().len(), 1);
    assert!(!vault.needs_passphrase());
}

// A read that is dropped at its question holds nothing: the turn at the terminal ends and the next read asks anew.
#[tokio::test]
async fn a_dropped_read_holds_nothing() {
    let (_temp, env) = passphrase_store("v1").await;
    let terminal = Arc::new(FakeTerminal {
        answers: queue(&["pw"]),
        gate: Some(Notify::new()),
        ..FakeTerminal::default()
    });
    let vault = access(&env, "linux", terminal.clone());
    let dropped = tokio::time::timeout(Duration::from_millis(50), vault.read("secret", NAME)).await;
    assert!(dropped.is_err() && vault.needs_passphrase());
    terminal.gate.as_ref().unwrap().notify_one();
    assert_eq!(vault.read("secret", NAME).await, value("v1"));
    assert_eq!(terminal.held.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_forgotten_lock_is_asked_again() {
    let (_temp, env) = passphrase_store("v1").await;
    for first in [&["wrong", "wrong", "wrong"][..], &["^C"], &["wrong", "^C"]] {
        let terminal = types(&[first, &["pw"]].concat());
        let vault = access(&env, "linux", terminal.clone());
        assert_eq!(vault.read("secret", NAME).await, failed(LOCKED));
        assert!(!vault.needs_passphrase(), "a failure is kept");
        vault.forget_lock();
        assert!(vault.needs_passphrase());
        assert_eq!(vault.read("secret", NAME).await, value("v1"));
        vault.forget_lock();
        assert!(!vault.needs_passphrase(), "a held key is never forgotten");
        assert_eq!(vault.read("secret", NAME).await, value("v1"));
        assert_eq!(terminal.asked().len(), first.len() + 1);
    }
    // A store that was not made.
    let temp = Temp::new();
    let env = env_of_new(&temp);
    let terminal = types(&["^C", "pw", "pw"]);
    let vault = access(&env, "linux", terminal.clone());
    assert_eq!(vault.write("secret", NAME, &"v1".into()).await, no(LOCKED));
    assert!(!vault.exists() && !vault.needs_passphrase());
    vault.forget_lock();
    assert_eq!(vault.write("secret", NAME, &"v1".into()).await, Ok(()));
    assert_eq!(terminal.asked(), [ASK_NEW_PASSPHRASE, ASK_NEW_PASSPHRASE, ASK_AGAIN]);
}

fn env_of_new(temp: &Temp) -> Env {
    env(temp, &[])
}

#[tokio::test]
async fn the_other_failures_are_never_forgotten() {
    let passphrase = passphrase_store("v1").await;
    let mac = keychain_store("darwin").await;
    let linux = keychain_store("linux").await;
    let missing = keychain_store("darwin").await;
    fs::remove_dir_all(missing.0.join("items")).unwrap();
    let bad = passphrase_store("v1").await;
    write_key(&bad.1, "not json");
    let bus = plus(&mac.1, "DBUS_SESSION_BUS_ADDRESS", BUS);
    for (temp, env, platform, terminal, text) in [
        (&passphrase.0, &passphrase.1, "linux", no_terminal(), LOCKED_NO_TERMINAL),
        (&mac.0, &bus, "linux", types(&[]), LOCKED_UNREACHABLE),
        (&linux.0, &linux.1, "darwin", types(&[]), LOCKED_UNREACHABLE),
        (&missing.0, &missing.1, "darwin", types(&[]), LOCKED_NO_KEY),
        (&bad.0, &bad.1, "linux", types(&[]), LOCKED_BAD_FILE),
    ] {
        let vault = access(env, platform, terminal);
        assert_eq!(vault.read("secret", NAME).await, failed(text));
        let ran = log(temp).len();
        vault.forget_lock();
        assert_eq!(vault.read("secret", NAME).await, failed(text));
        assert_eq!(log(temp).len(), ran, "no keychain program ran again");
    }
}

// The numbers for a new store, made and opened once with them, and the time and the system of this machine.
#[tokio::test]
async fn the_defaults() {
    assert_eq!(SCRYPT, Numbers { n: 131_072, r: 8, p: 1 });
    let temp = Temp::new();
    let env = env(&temp, &[("FAKE_KEYCHAIN_MODE", "unreachable")]);
    let before = now_ms();
    let vault = VaultAccess::new(env.clone(), types(&["pw", "pw"])).unwrap();
    vault.write("secret", NAME, &"v1".into()).await.unwrap();
    let StoreRead::Value { written, .. } = vault.read("secret", NAME).await else {
        panic!("no value");
    };
    assert!(ksp_base::time::date_ms(&written.into()).unwrap() >= before);
    let written = read_key(&env);
    let numbers = &written["scrypt"];
    assert_eq!(
        (&numbers["N"], &numbers["r"], &numbers["p"]),
        (&json!(131_072), &json!(8), &json!(1))
    );
}

// As the browser login and a reconnect hold it.
#[tokio::test]
async fn through_the_trait_of_ksp_base() {
    let (_temp, env) = keychain_store("darwin").await;
    let vault: Arc<dyn Store> = Arc::new(access(&env, "darwin", types(&[])));
    assert_eq!(vault.write("login", "shop/jira", &json!({"a": 1})).await, Ok(()));
    assert!(matches!(
        vault.read("login", "shop/jira").await,
        StoreRead::Value { .. }
    ));
    assert_eq!(vault.read("secret", NAME).await, value("v1"));
    let file = vault.item_path("login", "shop/jira").await.unwrap();
    assert!(fs::exists(file).unwrap());
    assert_eq!(vault.item_path("other", "a").await, no("an unknown type of entry"));
}

// The texts are those of Node, letter for letter: the other tests compare with the constants.
#[test]
fn the_texts_are_those_of_node() {
    for (text, node) in [
        (LOCKED, "the store is locked"),
        (
            LOCKED_NO_TERMINAL,
            "the store is locked: no terminal to ask for the passphrase",
        ),
        (
            LOCKED_UNREACHABLE,
            "the store is locked: the keychain cannot be reached here",
        ),
        (LOCKED_NO_KEY, "the store is locked: the keychain does not hold its key"),
        (LOCKED_BAD_FILE, "the store is locked: vault/key.json cannot be read"),
        (ASK_PASSPHRASE, "passphrase of the ksproxy store (hidden): "),
        (WRONG_PASSPHRASE, "wrong passphrase"),
        (ASK_NEW_PASSPHRASE, "new passphrase for the ksproxy store (hidden): "),
        (ASK_AGAIN, "the same passphrase again (hidden): "),
        (PASSPHRASES_DIFFER, "the two passphrases differ"),
        (NEEDS_PASSPHRASE, "the store needs a passphrase"),
        (
            STORE_NOT_MADE,
            "the store cannot be made: vault/key.json cannot be written",
        ),
        (STORE_NOT_WRITTEN, "the store cannot be written"),
        (STORE_NOT_READ, "the store cannot be read"),
    ] {
        assert_eq!(text, node);
    }
}

// The cases of the list of a key.json that cannot be read, one by one (the recording holds others like them), and a
// check that is a sealed file of another kind. Nothing is asked: the terminal here has no answer to give.
#[tokio::test]
async fn each_key_file_that_cannot_be_read_is_locked_with_its_own_text_and_asks_nothing() {
    let (_temp, env) = passphrase_store("v1").await;
    let good = read_key(&env);
    let mut bad: Vec<String> = ["not json", "null", "7", "[]"].map(str::to_owned).to_vec();
    let mut change = |field: &str, inner: Option<&str>, value: Value| {
        let mut record = good.clone();
        match inner {
            Some(inner) => record[field][inner] = value,
            None => record[field] = value,
        }
        bad.push(js::stringify(&record));
    };
    change("version", None, json!(2));
    change("unlock", None, json!("other"));
    change("scrypt", None, Value::Null);
    change("scrypt", None, json!("fast"));
    for n in [3 * 1024, 3, 512, 1 << 21, 1 << 19] {
        change("scrypt", Some("N"), json!(n));
    }
    change("scrypt", Some("N"), json!(1024.5));
    for r in [9, 0, 17] {
        change("scrypt", Some("r"), json!(r));
    }
    for p in [3, 0, 5] {
        change("scrypt", Some("p"), json!(p));
    }
    for salt in [json!(js::base64_encode(&[0; 8])), json!("not base64!"), json!(16)] {
        change("scrypt", Some("salt"), salt);
    }
    change("key", None, Value::Null);
    change("key", None, json!("sealed"));
    change("key", Some("file"), json!("check"));
    change("key", Some("format"), json!(2));
    change("key", Some("tag"), json!(7));
    let mut large = good.clone();
    for (name, value) in [("N", 1 << 20), ("r", 16), ("p", 4)] {
        large["scrypt"][name] = json!(value);
    }
    bad.push(js::stringify(&large));
    let mut check = good["key"].clone();
    check["file"] = json!("check");
    for (program, account, check) in [
        ("other", json!("store-0123456789abcdef"), &good["key"]),
        ("security", json!("store-0123"), &check),
        ("security", json!(7), &check),
        // A check that is a sealed file of another kind.
        ("security", json!("store-0123456789abcdef"), &good["key"]),
    ] {
        bad.push(js::stringify(
            &json!({"version": 1, "unlock": "keychain", "program": program, "account": account, "check": check}),
        ));
    }
    for text in bad {
        write_key(&env, &text);
        let terminal = types(&[]);
        let vault = access(&env, "linux", terminal.clone());
        assert_eq!(vault.read("secret", NAME).await, failed(LOCKED_BAD_FILE), "{text}");
        assert!(terminal.asked().is_empty(), "{text}");
    }
}

// The numbers at the upper borders pass the check: without a terminal nothing is derived, and the text is that of it.
#[tokio::test]
async fn the_numbers_at_the_upper_borders_are_taken() {
    let (_temp, env) = passphrase_store("v1").await;
    let good = read_key(&env);
    for numbers in [
        &[("N", 1 << 18)][..],
        &[("r", 8)],
        &[("p", 2)],
        &[("N", 1 << 18), ("r", 8), ("p", 2)],
    ] {
        let mut record = good.clone();
        for (name, value) in numbers {
            record["scrypt"][*name] = json!(value);
        }
        write_key(&env, &js::stringify(&record));
        let vault = access(&env, "linux", no_terminal());
        assert_eq!(
            vault.read("secret", NAME).await,
            failed(LOCKED_NO_TERMINAL),
            "{numbers:?}"
        );
    }
}

// The other maker writes key.json while this one saves its key in the keychain, so this one loses at the link: it
// unlocks the store of the other, and its own key stays in the keychain, unused.
#[tokio::test]
async fn a_key_file_made_by_another_maker_first_is_unlocked_with_its_key() {
    let (other, made) = keychain_store("darwin").await;
    let temp = Temp::new();
    let env = env(&temp, &[]);
    let script = temp.join("late-security");
    let text = format!(
        "#!/bin/sh\nif [ \"$1\" = -i ] && [ ! -e '{key}' ]; then\n  mkdir -p '{folder}' '{items}'\n  cp '{from_items}'/* '{items}'/\n  cp '{from_folder}'/* '{folder}'/\nfi\nexec /bin/sh '{fake}' \"$@\"\n",
        key = key_file(&env),
        folder = vault_folder(&env),
        items = temp.join("items"),
        from_items = other.join("items"),
        from_folder = vault_folder(&made),
        fake = env["KSPROXY_SECURITY"],
    );
    ksp_base::started::spawn_alone(|| {
        fs::write(&script, text).unwrap();
        chmod(&script, 0o755);
    });
    let late = access(&plus(&env, "KSPROXY_SECURITY", &script), "darwin", types(&[]));
    assert_eq!(late.write("secret", "JIRA_TOKEN", &"v2".into()).await, Ok(()));
    assert_eq!(items(&temp).len(), 2, "the loser saved a key that stays unused");
    assert_eq!(late.read("secret", NAME).await, value("v1"));
    let second = access(&env, "darwin", types(&[]));
    assert_eq!(second.read("secret", "JIRA_TOKEN").await, value("v2"));
}

// An empty KSPROXY_SECURITY names no stand-in: the program of the system would be run.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a test would reach the real keychain")]
fn an_empty_stand_in_of_the_keychain_is_none() {
    let temp = Temp::new();
    let env = plus(&env(&temp, &[]), "KSPROXY_SECURITY", "");
    access(&env, "darwin", types(&[])).no_real_keychain_in_a_test();
}
