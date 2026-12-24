// test/vault.test.js, and the answers of Node to random files (tests/cases/vault.mjs).

use super::*;
use crate::temp::Temp;
use ksp_base::answers::{self, Thrown};
use ksp_base::{Env, js, paths};
use serde_json::json;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::{FileTypeExt, PermissionsExt, symlink};

const KEY_TEXT: VaultError = VaultError("the key of the store is not 32 bytes");
const TYPE_TEXT: VaultError = VaultError("an unknown type of entry");
const NOT_REGULAR_TEXT: VaultError = VaultError("the file is not a regular file");
const NOT_ENTRY_TEXT: VaultError = VaultError("the file is not an entry of the store");
const NOW_TEXT: &str = "2026-12-04T10:00:00.000Z";
const LATER_TEXT: &str = "2026-12-05T11:30:00.000Z";
const NAME: &str = "CLOUDFLARE_API_TOKEN";
const MIB: usize = 1024 * 1024;

fn now() -> i64 {
    ksp_base::time::date_ms(&NOW_TEXT.into()).unwrap()
}

fn later() -> i64 {
    ksp_base::time::date_ms(&LATER_TEXT.into()).unwrap()
}

fn new_key() -> Vec<u8> {
    paths::random_bytes(32).unwrap()
}

// A store folder that does not exist yet, in a folder of its own.
fn store() -> (Temp, String) {
    let temp = Temp::new();
    let dir = temp.join("state/vault");
    (temp, dir)
}

fn put(dir: &str, key: &[u8], name: &str, value: &str, at: i64) {
    write_item(dir, key, "secret", name, &value.into(), at).unwrap();
}

fn item(kind: &str, name: &str, value: impl Into<Value>, written: &str) -> Item {
    Item {
        kind: kind.into(),
        name: name.into(),
        value: value.into(),
        written: written.into(),
    }
}

fn place(dir: &str, key: &[u8], name: &str) -> String {
    format!("{dir}/{}", item_file(key, "secret", name).unwrap())
}

fn read_json(file: &str) -> Value {
    js::parse(&fs::read_to_string(file).unwrap()).unwrap()
}

fn write_json(file: &str, value: &Value) {
    fs::write(file, js::stringify(value)).unwrap();
}

fn names(dir: &str) -> Vec<String> {
    let mut all: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

fn base_name(file: &str) -> String {
    file.rsplit('/').next().unwrap().to_owned()
}

fn mode(file: &str) -> u32 {
    fs::metadata(file).unwrap().permissions().mode() & 0o777
}

// The base64 text with one bit of its first byte changed.
fn flip_bit(text: &Value) -> Value {
    let mut bytes = js::base64_decode(text.as_str().unwrap());
    bytes[0] ^= 1;
    js::base64_encode(&bytes).into()
}

fn with(sealed: &Value, field: &str, value: Value) -> Value {
    let mut changed = sealed.clone();
    changed[field] = value;
    changed
}

fn sealed_text(key: &[u8], text: &str) -> Value {
    seal(key, "item", text.as_bytes()).unwrap()
}

#[test]
fn the_recorded_answers() {
    // A key that is no Buffer is no key of 32 bytes.
    let key = |value: &Value| answers::bytes(value).unwrap_or_default();
    let thrown = |error: VaultError| Thrown::from(error.0);
    let stored = |error: StoreError| match error {
        StoreError::Vault(error) => thrown(error),
        StoreError::System(text) => text.into(),
    };
    let text = |value: &Value| value.as_str().unwrap_or("undefined").to_owned();
    answers::check("vault", "itemFile", |a| {
        if a.get(2).is_some_and(|name| !name.is_string()) {
            // Rust has no name that is no text.
            return Err(thrown(NOT_ENTRY_TEXT));
        }
        item_file(&key(&a[0]), &text(&a[1]), &text(&a[2]))
            .map(Into::into)
            .map_err(thrown)
    });
    answers::check("vault", "readItem", |a| {
        let got = read_item(&text(&a[0]), &key(&a[1]), &text(&a[2]), &text(&a[3])).map_err(thrown)?;
        assert_eq!(got, None);
        Ok(Value::Null)
    });
    answers::check("vault", "removeItem", |a| {
        remove_item(&text(&a[0]), &key(&a[1]), &text(&a[2]), &text(&a[3]))
            .map(Into::into)
            .map_err(stored)
    });
    answers::check("vault", "listItems", |a| {
        let got = list_items(&text(&a[0]), &key(&a[1])).map_err(stored)?;
        assert_eq!(got, Listed::default());
        Ok(json!({"items": [], "damaged": []}))
    });
    answers::check("vault", "seal", |a| {
        seal(&key(&a[0]), &text(&a[1]), &answers::bytes(&a[2]).unwrap()).map_err(stored)
    });
    answers::check("vault", "unseal", |a| {
        unseal(&key(&a[0]), &a[1])
            .map(|plain| answers::from_bytes(&plain))
            .map_err(thrown)
    });
}

fn node_cases() -> impl Iterator<Item = Value> {
    let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases/vault.jsonl.gz").to_owned();
    // KSPROXY_VAULT_CASES: a larger file of the same script, which is not kept.
    let file = fs::File::open(std::env::var("KSPROXY_VAULT_CASES").unwrap_or(kept)).unwrap();
    BufReader::new(flate2::read::GzDecoder::new(file))
        .lines()
        .map(|line| js::parse(&line.unwrap()).unwrap())
}

// Both directions: what Node wrote opens here, and what is sealed here with the same nonce is the text of Node, byte for
// byte, so Node opens it.
#[test]
fn random_files_open_and_are_refused_as_in_node() {
    let temp = Temp::new();
    let mut counts = [0; 4];
    for case in node_cases() {
        let bytes = |field: &str| js::base64_decode(case[field].as_str().unwrap());
        let text = |field: &str| case[field].as_str().unwrap();
        let key = bytes("key");
        let nonce_of =
            |sealed: &Value| <[u8; 12]>::try_from(js::base64_decode(sealed["nonce"].as_str().unwrap())).unwrap();
        match text("t") {
            "seal" => {
                counts[0] += 1;
                let sealed = &case["sealed"];
                assert_eq!(&*unseal(&key, sealed).unwrap(), bytes("plain"));
                let ours = seal_with(&key, text("file"), &bytes("plain"), nonce_of(sealed)).unwrap();
                assert_eq!(js::stringify(&ours), js::stringify(sealed));
            }
            "write" => {
                counts[1] += 1;
                let (kind, name) = (text("type"), text("name"));
                let file = item_file(&key, kind, name).unwrap();
                assert_eq!(file, text("file"));
                fs::write(temp.join(&file), text("text")).unwrap();
                let read = read_item(temp.path(), &key, kind, name).unwrap().unwrap();
                fs::remove_file(temp.join(&file)).unwrap();
                let written = ksp_base::time::iso_string(case["at"].as_i64().unwrap());
                assert_eq!(read, item(kind, name, case["value"].clone(), &written));
                // The entry as `write_item` seals it, under the nonce of Node.
                let plain = entry_text(kind, name, &case["value"], case["at"].as_i64().unwrap());
                let sealed = js::parse(text("text")).unwrap();
                let ours = seal_with(&key, "item", &plain, nonce_of(&sealed)).unwrap();
                assert_eq!(format!("{}\n", js::stringify(&ours)), text("text"));
            }
            "read" => {
                counts[2] += 1;
                let (kind, name) = (text("type"), text("name"));
                let file = temp.join(&item_file(&key, kind, name).unwrap());
                fs::write(&file, bytes("bytes")).unwrap();
                let read = read_item(temp.path(), &key, kind, name);
                let listed = list_items(temp.path(), &key).unwrap();
                fs::remove_file(&file).unwrap();
                let told = [listed.items.len(), listed.damaged.len()];
                if let Some(strict) = case["strict"].as_str() {
                    assert_eq!((read.unwrap_err().0, told), (strict, [0, 1]));
                    continue;
                }
                assert_eq!(
                    told.map(Value::from),
                    [case["listed"].clone(), case["damaged"].clone()],
                    "{case:?}"
                );
                match read {
                    Err(error) => assert_eq!(case["e"], error.0, "{case:?}"),
                    Ok(got) => {
                        let got = got.unwrap();
                        let ours =
                            json!({"type": got.kind, "name": got.name, "value": got.value, "written": got.written});
                        assert_eq!(js::stringify(&ours), js::stringify(&case["r"]));
                    }
                }
            }
            _ => {
                counts[3] += 1;
                match unseal(&key, &js::parse(text("raw")).unwrap()) {
                    Ok(plain) => assert_eq!(case["r"], js::base64_encode(&plain)),
                    Err(error) => assert_eq!(case["e"], error.0, "{case:?}"),
                }
            }
        }
    }
    assert!(counts.iter().all(|count| *count > 100), "{counts:?}");
}

// vaultDir is the folder vault of the root state folder, for every project
#[test]
fn the_folder_is_the_same_for_every_project() {
    let env = Env::from_iter([("KSPROXY_STATE_DIR".to_owned(), "/st".to_owned())]);
    assert_eq!(paths::vault_dir(&env).unwrap(), "/st/vault");
    let plain = Env::new();
    assert_eq!(
        paths::vault_dir(&plain).unwrap(),
        format!("{}/vault", paths::root_state_dir(&plain).unwrap())
    );
    assert_eq!(
        paths::vault_dir(&paths::with_project(&env, Some("shop"))).unwrap(),
        "/st/vault"
    );
}

#[test]
fn a_round_trip() {
    let (_temp, dir) = store();
    let key = new_key();
    put(&dir, &key, NAME, "s3cret-value-1", now());
    let read = |kind: &str, name: &str| read_item(&dir, &key, kind, name).unwrap();
    assert_eq!(
        read("secret", NAME),
        Some(item("secret", NAME, "s3cret-value-1", NOW_TEXT))
    );
    put(&dir, &key, NAME, "s3cret-value-3", later());
    assert_eq!(
        read("secret", NAME),
        Some(item("secret", NAME, "s3cret-value-3", LATER_TEXT))
    );
    assert_eq!(names(&dir).len(), 1, "no temporary file is left");
    assert_eq!(read("secret", "JIRA_TOKEN"), None);
    assert_eq!(read("login", NAME), None, "the type is part of the file name");
    assert_eq!(remove_item(&dir, &key, "secret", NAME), Ok(true));
    assert_eq!(remove_item(&dir, &key, "secret", NAME), Ok(false));
    assert_eq!(read("secret", NAME), None);
    assert!(names(&dir).is_empty());
}

#[test]
fn a_value_is_any_json_value() {
    let (_temp, dir) = store();
    let key = new_key();
    let value = json!({"url": "https://web1.example.com/mcp", "n": [1, 2]});
    write_item(&dir, &key, "login", "shop/jira", &value, now()).unwrap();
    let read = read_item(&dir, &key, "login", "shop/jira").unwrap();
    assert_eq!(read, Some(item("login", "shop/jira", value, NOW_TEXT)));
}

// A value that could be written and then not be read again is not written.
#[test]
fn a_value_with_too_many_levels_is_not_written() {
    let (_temp, dir) = store();
    let key = new_key();
    let nested = |levels: usize| (0..levels).fold(json!("x"), |inner, _| json!([inner]));
    write_item(&dir, &key, "login", "a", &nested(126), now()).unwrap();
    assert!(read_item(&dir, &key, "login", "a").unwrap().is_some());
    let refused = write_item(&dir, &key, "login", "b", &nested(127), now());
    assert_eq!(refused, Err(StoreError::Vault(NOT_ENTRY_TEXT)));
    assert_eq!(names(&dir).len(), 1);
}

#[test]
fn no_value_or_name_in_the_clear_on_disk() {
    let (temp, dir) = store();
    let key = new_key();
    put(&dir, &key, NAME, "s3cret-value-1", now());
    put(&dir, &key, "JIRA_TOKEN", "s3cret-value-2", now());
    put(&dir, &key, NAME, "s3cret-value-1", later());
    let all = names(&dir);
    assert_eq!(all.len(), 2);
    // Nothing else anywhere under the state folder.
    assert_eq!(names(&temp.join("state")), ["vault"]);
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    for name in all {
        let file = format!("{dir}/{name}");
        let text = fs::read_to_string(&file).unwrap();
        for secret in [
            "s3cret-value-1",
            "s3cret-value-2",
            NAME,
            "JIRA_TOKEN",
            &js::base64_encode(&key),
            &hex,
        ] {
            assert!(!text.contains(secret), "in the clear");
        }
        let digits = name.strip_suffix(".json").unwrap();
        assert!(digits.len() == 64 && digits.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_eq!(mode(&file), 0o600);
    }
    assert_eq!((mode(&dir), mode(&temp.join("state"))), (0o700, 0o700));
    // Folders that were more open before are closed by a write.
    for folder in [&dir, &temp.join("state")] {
        fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
    }
    put(&dir, &key, NAME, "s3cret-value-1", now());
    assert_eq!((mode(&dir), mode(&temp.join("state"))), (0o700, 0o700));
}

#[test]
fn a_file_holds_its_five_fields_and_a_fresh_nonce() {
    let (_temp, dir) = store();
    let key = new_key();
    let file = place(&dir, &key, NAME);
    let mut both = Vec::new();
    for _ in 0..2 {
        put(&dir, &key, NAME, "s3cret-value-1", now());
        let sealed = read_json(&file);
        let keys: Vec<&String> = sealed.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["format", "file", "nonce", "data", "tag"]);
        assert_eq!((&sealed["format"], &sealed["file"]), (&json!(1), &json!("item")));
        let length = |field: &str| js::base64_decode(sealed[field].as_str().unwrap()).len();
        assert_eq!((length("nonce"), length("tag")), (12, 16));
        both.push(sealed);
    }
    assert_ne!(both[0]["nonce"], both[1]["nonce"]);
    assert_ne!(both[0]["data"], both[1]["data"]);
}

#[test]
fn seal_and_unseal() {
    let key = new_key();
    let plain = b"a check text";
    for file in ["item", "key", "check"] {
        let sealed = seal(&key, file, plain).unwrap();
        assert_eq!(sealed["file"], file);
        assert_eq!(&*unseal(&key, &sealed).unwrap(), plain);
    }
    assert_eq!(&*unseal(&key, &seal(&key, "check", b"").unwrap()).unwrap(), b"");
    let unknown = StoreError::Vault(VaultError("an unknown kind of sealed file"));
    assert_eq!(seal(&key, "other", plain), Err(unknown));
    let good = seal(&key, "key", plain).unwrap();
    let not_sealed = VaultError("not a sealed file of the store");
    let not_opened = VaultError("the file does not open with the key of the store");
    let nonce = js::base64_encode(&paths::random_bytes(16).unwrap());
    let short_tag = js::slice(good["tag"].as_str().unwrap(), 0, Some(12));
    let mut no_data = good.clone();
    no_data.as_object_mut().unwrap().shift_remove("data");
    for (bad, want) in [
        (Value::Null, not_sealed),
        ("text".into(), not_sealed),
        (json!([good]), not_sealed),
        (7.into(), not_sealed),
        (with(&good, "format", 2.into()), not_sealed),
        (with(&good, "format", "1".into()), not_sealed),
        (with(&good, "file", "check".into()), not_opened),
        (with(&good, "file", "other".into()), not_sealed),
        (with(&good, "nonce", 12.into()), not_sealed),
        (with(&good, "nonce", "not base64!".into()), not_sealed),
        (with(&good, "nonce", "abc".into()), not_sealed),
        (with(&good, "nonce", nonce.into()), not_sealed),
        (with(&good, "nonce", flip_bit(&good["nonce"])), not_opened),
        (no_data, not_sealed),
        (with(&good, "data", flip_bit(&good["data"])), not_opened),
        (with(&good, "tag", Value::Null), not_sealed),
        (with(&good, "tag", short_tag.into()), not_sealed),
        (with(&good, "tag", flip_bit(&good["tag"])), not_opened),
    ] {
        assert_eq!(unseal(&key, &bad), Err(want), "{bad:?}");
    }
    assert_eq!(unseal(&new_key(), &good), Err(not_opened));
    assert_eq!(unseal(&[0; 16], &good), Err(KEY_TEXT));
}

type Tamper = Box<dyn Fn(&str, &str, &[u8])>;

fn changed(change: impl Fn(&Value) -> Value + 'static) -> Tamper {
    Box::new(move |file, _, _| write_json(file, &change(&read_json(file))))
}

fn inside(text: &'static str) -> Tamper {
    Box::new(move |file, _, key| write_json(file, &sealed_text(key, text)))
}

// Each case changes the file of one entry: the read refuses it and the list names it.
#[test]
fn a_damaged_file() {
    let cases: Vec<(&str, Tamper)> = vec![
        ("one bit of data", changed(|s| with(s, "data", flip_bit(&s["data"])))),
        ("the tag", changed(|s| with(s, "tag", flip_bit(&s["tag"])))),
        ("file changed to key", changed(|s| with(s, "file", "key".into()))),
        ("format changed to 2", changed(|s| with(s, "format", 2.into()))),
        ("not JSON", Box::new(|file, _, _| fs::write(file, "not JSON").unwrap())),
        ("larger than 1 MiB", Box::new(|file, _, _| pad(file, MIB + 1))),
        (
            "another key",
            Box::new(|file, dir, _| {
                let other = new_key();
                put(dir, &other, NAME, "s3cret-value-1", now());
                fs::rename(place(dir, &other, NAME), file).unwrap();
            }),
        ),
        (
            "the file of JIRA_TOKEN copied over it",
            Box::new(|file, dir, key| assert!(fs::copy(place(dir, key, "JIRA_TOKEN"), file).is_ok())),
        ),
        (
            "a sealed key file in its place",
            Box::new(|file, _, key| {
                let text = br#"{"type":"secret","name":"CLOUDFLARE_API_TOKEN","value":"v","written":"x"}"#;
                write_json(file, &seal(key, "key", text).unwrap());
            }),
        ),
        (
            "a folder in its place",
            Box::new(|file, _, _| {
                fs::remove_file(file).unwrap();
                fs::create_dir(file).unwrap();
            }),
        ),
        (
            "a link to itself in its place",
            Box::new(|file, _, _| {
                fs::remove_file(file).unwrap();
                symlink(base_name(file), file).unwrap();
            }),
        ),
        ("sealed text not JSON", inside("not JSON")),
        ("sealed JSON null", inside("null")),
        ("sealed JSON array", inside("[]")),
        (
            "no value",
            inside(r#"{"type":"secret","name":"CLOUDFLARE_API_TOKEN","written":"x"}"#),
        ),
        (
            "type not a string",
            inside(r#"{"type":1,"name":"CLOUDFLARE_API_TOKEN","value":"v","written":"x"}"#),
        ),
        (
            "name not a string",
            inside(r#"{"type":"secret","name":null,"value":"v","written":"x"}"#),
        ),
        (
            "written not a string",
            inside(r#"{"type":"secret","name":"CLOUDFLARE_API_TOKEN","value":"v","written":5}"#),
        ),
        (
            "another name inside",
            inside(r#"{"type":"secret","name":"JIRA_TOKEN","value":"v","written":"x"}"#),
        ),
        (
            "another type inside",
            inside(r#"{"type":"login","name":"CLOUDFLARE_API_TOKEN","value":"v","written":"x"}"#),
        ),
    ];
    for (what, tamper) in cases {
        let (_temp, dir) = store();
        let key = new_key();
        put(&dir, &key, NAME, "s3cret-value-1", now());
        put(&dir, &key, "JIRA_TOKEN", "s3cret-value-2", now());
        let file = place(&dir, &key, NAME);
        tamper(&file, &dir, &key);
        // Its text is one of the fixed ones: a VaultError holds nothing else.
        assert!(read_item(&dir, &key, "secret", NAME).is_err(), "{what}");
        let listed = list_items(&dir, &key).unwrap();
        assert_eq!(
            listed.items,
            [item("secret", "JIRA_TOKEN", "s3cret-value-2", NOW_TEXT)],
            "{what}"
        );
        assert_eq!(listed.damaged, [base_name(&file)], "{what}");
    }
}

fn pad(file: &str, length: usize) {
    let mut text = fs::read_to_string(file).unwrap();
    text.push_str(&" ".repeat(length - text.len()));
    fs::write(file, text).unwrap();
}

#[test]
fn a_file_of_exactly_1_mib_is_still_read() {
    let (_temp, dir) = store();
    let key = new_key();
    put(&dir, &key, NAME, "s3cret-value-1", now());
    pad(&place(&dir, &key, NAME), MIB);
    assert_eq!(
        read_item(&dir, &key, "secret", NAME).unwrap().unwrap().value,
        "s3cret-value-1"
    );
}

#[test]
fn the_list_is_sorted_and_ignores_every_other_file() {
    let (_temp, dir) = store();
    let key = new_key();
    put(&dir, &key, "JIRA_TOKEN", "s3cret-value-2", now());
    put(&dir, &key, NAME, "s3cret-value-1", now());
    let value = json!({"url": "https://web1.example.com/mcp"});
    write_item(&dir, &key, "login", "shop/jira", &value, later()).unwrap();
    put(&dir, &key, "JIRA_TOKEN_2", "x", now());
    let name = item_file(&key, "secret", NAME).unwrap();
    for other in [
        "key.json".to_owned(),
        format!("{name}.123.0a1b2c3d4e5f.tmp"),
        "notes.txt".into(),
        format!("{}.json", "A".repeat(64)),
        format!("a{name}"),
        format!("{}\n", name),
    ] {
        fs::write(format!("{dir}/{other}"), "no item").unwrap();
    }
    let listed = list_items(&dir, &key).unwrap();
    assert!(listed.damaged.is_empty());
    let told: Vec<String> = listed.items.iter().map(|i| format!("{} {}", i.kind, i.name)).collect();
    assert_eq!(
        told,
        [
            "login shop/jira",
            "secret CLOUDFLARE_API_TOKEN",
            "secret JIRA_TOKEN",
            "secret JIRA_TOKEN_2"
        ]
    );
    assert_eq!(listed.items[0], item("login", "shop/jira", value, LATER_TEXT));
}

#[test]
fn a_link_to_nothing_counts_as_no_file() {
    let (_temp, dir) = store();
    let key = new_key();
    put(&dir, &key, "JIRA_TOKEN", "s3cret-value-2", now());
    let file = place(&dir, &key, NAME);
    symlink("nothing-here", &file).unwrap();
    assert_eq!(read_item(&dir, &key, "secret", NAME), Ok(None));
    let listed = list_items(&dir, &key).unwrap();
    assert_eq!(listed.items, [item("secret", "JIRA_TOKEN", "s3cret-value-2", NOW_TEXT)]);
    assert!(listed.damaged.is_empty());
    assert_eq!(
        remove_item(&dir, &key, "secret", NAME),
        Ok(true),
        "the link itself is removed"
    );
    assert!(fs::symlink_metadata(&file).is_err());
}

#[test]
fn a_missing_folder_and_a_file_in_its_place() {
    let (_temp, dir) = store();
    let key = new_key();
    assert_eq!(list_items(&dir, &key), Ok(Listed::default()));
    assert_eq!(read_item(&dir, &key, "secret", "JIRA_TOKEN"), Ok(None));
    assert_eq!(remove_item(&dir, &key, "secret", "JIRA_TOKEN"), Ok(false));
    assert!(fs::metadata(&dir).is_err(), "nothing is made");
    fs::create_dir_all(dir.rsplit_once('/').unwrap().0).unwrap();
    fs::write(&dir, "a file").unwrap();
    // As Node 24 answers: its own errors of the system, but for the read.
    let told = |text: &str| Err(StoreError::System(text.to_owned()));
    assert_eq!(
        list_items(&dir, &key).map(|_| ()),
        told(&format!("ENOTDIR: not a directory, scandir '{dir}'"))
    );
    let file = place(&dir, &key, "JIRA_TOKEN");
    let lstat = format!("ENOTDIR: not a directory, lstat '{file}'");
    assert_eq!(
        remove_item(&dir, &key, "secret", "JIRA_TOKEN").map(|_| ()),
        told(&lstat)
    );
    let mkdir = format!("EEXIST: file already exists, mkdir '{dir}'");
    assert_eq!(
        write_item(&dir, &key, "secret", "JIRA_TOKEN", &"v".into(), now()),
        told(&mkdir)
    );
    assert_eq!(
        read_item(&dir, &key, "secret", "JIRA_TOKEN"),
        Err(VaultError("the file cannot be read"))
    );
    // The root state folder cannot be made either.
    let under = format!("{dir}/a/vault");
    let written = write_item(&under, &key, "secret", "JIRA_TOKEN", &"v".into(), now());
    assert!(matches!(written, Err(StoreError::System(_))));
}

// The folder can be read and not changed: as Node says it. Root may do it all the same.
#[test]
fn a_folder_that_cannot_be_changed() {
    let (_temp, dir) = store();
    let key = new_key();
    put(&dir, &key, NAME, "s3cret-value-1", now());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    let removed = remove_item(&dir, &key, "secret", NAME);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    // SAFETY: geteuid only gives a number.
    if unsafe { libc::geteuid() } != 0 {
        let file = place(&dir, &key, NAME);
        let told = format!("EACCES: permission denied, unlink '{file}'");
        assert_eq!(removed, Err(StoreError::System(told)));
    }
}

#[test]
fn what_an_unlink_gave() {
    let failed = |number| Err(io::Error::from_raw_os_error(number));
    assert_eq!(unlinked(failed(libc::ENOENT), "f"), Ok(true));
    let told = "EPERM: operation not permitted, unlink 'f'".to_owned();
    assert_eq!(unlinked(failed(libc::EPERM), "f"), Err(StoreError::System(told)));
}

// A type and a name that join into the same text as another pair.
#[test]
fn a_file_is_bound_to_exactly_its_type_and_name() {
    let (_temp, dir) = store();
    let key = new_key();
    put(&dir, &key, "JIRA_TOKEN", "s3cret-value-2", now());
    let file = place(&dir, &key, "x\nJIRA_TOKEN");
    let text = r#"{"type":"secret\nx","name":"JIRA_TOKEN","value":"v","written":"x"}"#;
    write_json(&file, &sealed_text(&key, text));
    assert_eq!(read_item(&dir, &key, "secret", "x\nJIRA_TOKEN"), Err(NOT_ENTRY_TEXT));
    let listed = list_items(&dir, &key).unwrap();
    assert_eq!(listed.items, [item("secret", "JIRA_TOKEN", "s3cret-value-2", NOW_TEXT)]);
    assert_eq!(listed.damaged, [base_name(&file)]);
    assert_eq!(read_item(&dir, &key, "a", "b\nc"), Err(TYPE_TEXT));
}

#[test]
fn another_type_is_refused_and_listed_as_damaged() {
    let (_temp, dir) = store();
    let key = new_key();
    let refused = StoreError::Vault(TYPE_TEXT);
    for kind in ["other", "", "undefined", "Secret", "a\nb"] {
        assert_eq!(
            write_item(&dir, &key, kind, "JIRA_TOKEN", &"v".into(), now()),
            Err(refused.clone())
        );
        assert_eq!(read_item(&dir, &key, kind, "JIRA_TOKEN"), Err(TYPE_TEXT));
        assert_eq!(remove_item(&dir, &key, kind, "JIRA_TOKEN"), Err(refused.clone()));
        assert_eq!(item_file(&key, kind, "JIRA_TOKEN"), Err(TYPE_TEXT));
    }
    assert!(fs::metadata(&dir).is_err(), "nothing is written");
    fs::create_dir_all(&dir).unwrap();
    // The file of a type `other`, at the name that the hash gives it.
    let name = format!("{}.json", hashed_name(&key, "other", "JIRA_TOKEN"));
    let text = r#"{"type":"other","name":"JIRA_TOKEN","value":"v","written":"x"}"#;
    write_json(&format!("{dir}/{name}"), &sealed_text(&key, text));
    let listed = list_items(&dir, &key).unwrap();
    assert_eq!((listed.items.len(), listed.damaged), (0, vec![name]));
}

#[test]
fn every_function_refuses_a_key_of_another_length() {
    let (_temp, dir) = store();
    let good = seal(&new_key(), "item", b"x").unwrap();
    let refused = StoreError::Vault(KEY_TEXT);
    for length in [16, 31, 33, 0] {
        let key = vec![0; length];
        assert_eq!(seal(&key, "item", b"x"), Err(refused.clone()));
        assert_eq!(unseal(&key, &good), Err(KEY_TEXT));
        assert_eq!(item_file(&key, "secret", "JIRA_TOKEN"), Err(KEY_TEXT));
        let written = write_item(&dir, &key, "secret", "JIRA_TOKEN", &"v".into(), now());
        assert_eq!(written, Err(refused.clone()));
        assert_eq!(read_item(&dir, &key, "secret", "JIRA_TOKEN"), Err(KEY_TEXT));
        assert_eq!(remove_item(&dir, &key, "secret", "JIRA_TOKEN"), Err(refused.clone()));
        assert_eq!(list_items(&dir, &key), Err(refused.clone()));
    }
    assert!(fs::metadata(&dir).is_err());
}

#[test]
fn a_folder_or_a_pipe_at_the_place_of_an_entry_is_left_as_it_was() {
    let (_temp, dir) = store();
    let key = new_key();
    put(&dir, &key, "JIRA_TOKEN", "s3cret-value-2", now());
    let file = place(&dir, &key, NAME);
    let refused = StoreError::Vault(NOT_REGULAR_TEXT);
    let both = || {
        assert_eq!(
            write_item(&dir, &key, "secret", NAME, &"v".into(), now()),
            Err(refused.clone())
        );
        assert_eq!(remove_item(&dir, &key, "secret", NAME), Err(refused.clone()));
        assert_eq!(names(&dir).len(), 2, "no temporary file");
        let listed = list_items(&dir, &key).unwrap();
        assert_eq!(listed.items, [item("secret", "JIRA_TOKEN", "s3cret-value-2", NOW_TEXT)]);
        assert_eq!(listed.damaged, [base_name(&file)]);
    };
    fs::create_dir(&file).unwrap();
    both();
    fs::remove_dir(&file).unwrap();
    let pipe = std::ffi::CString::new(file.as_str()).unwrap();
    // SAFETY: mkfifo reads the text that the pointer names, which lives until it returns.
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    both();
    assert!(fs::symlink_metadata(&file).unwrap().file_type().is_fifo());
}

// The read order is that of the file names, which the key decides: each case in both orders.
#[test]
fn two_entries_are_sorted_whatever_their_file_names() {
    let key = new_key();
    let shop = |i: usize| format!("SHOP_KEY_{i:06}");
    for second in ["secret", "login"] {
        for want in [true, false] {
            let (_temp, dir) = store();
            let first = (0..)
                .find(|i| {
                    let one = item_file(&key, "secret", &shop(*i)).unwrap();
                    (one < item_file(&key, second, &shop(i + 1)).unwrap()) == want
                })
                .unwrap();
            put(&dir, &key, &shop(first), "v1", now());
            write_item(&dir, &key, second, &shop(first + 1), &"v2".into(), now()).unwrap();
            let listed = list_items(&dir, &key).unwrap();
            let mut expected = [
                item("secret", &shop(first), "v1", NOW_TEXT),
                item(second, &shop(first + 1), "v2", NOW_TEXT),
            ];
            if second == "login" {
                expected.reverse();
            }
            assert_eq!(listed.items, expected);
            assert!(listed.damaged.is_empty());
        }
    }
}

// Names are sorted as JavaScript sorts them: U+FF01 after an emoji.
#[test]
fn names_are_sorted_by_utf_16_units() {
    let (_temp, dir) = store();
    let key = new_key();
    put(&dir, &key, "\u{ff01}", "v", now());
    put(&dir, &key, "\u{1f600}", "v", now());
    let told: Vec<String> = list_items(&dir, &key)
        .unwrap()
        .items
        .into_iter()
        .map(|i| i.name.clone())
        .collect();
    assert_eq!(told, ["\u{1f600}", "\u{ff01}"]);
}

// Writers at once, each through a temporary file of its own: no entry is lost, and each file is whole at any time.
#[test]
fn writers_at_once_lose_nothing() {
    let (_temp, dir) = store();
    let key = new_key();
    std::thread::scope(|scope| {
        for writer in 0..4 {
            let (dir, key) = (&dir, &key);
            scope.spawn(move || {
                for i in 0..25 {
                    put(dir, key, &format!("OWN_{writer}_{i}"), "v", now());
                    put(dir, key, "SHARED", &format!("{writer}-{i}"), now());
                    assert!(read_item(dir, key, "secret", "SHARED").unwrap().is_some());
                }
            });
        }
    });
    let listed = list_items(&dir, &key).unwrap();
    assert_eq!(
        (listed.items.len(), listed.damaged.len(), names(&dir).len()),
        (101, 0, 101)
    );
}

// Each sign of ASCII and some others, as the only sign of a secret and in a login: as `js::stringify` writes the entry.
#[test]
fn an_entry_is_written_as_json() {
    let signs = (0..=0x7f).chain([0x80, 0xe9, 0x2028, 0xfeff, 0xffff, 0x1f600]);
    for sign in signs.filter_map(char::from_u32) {
        let text = sign.to_string();
        for value in [
            json!(text),
            json!(text.repeat(50)),
            json!({ text.clone(): [text, null, 1.5] }),
            json!(""),
        ] {
            let whole = json!({"type": "secret", "name": text, "value": value, "written": NOW_TEXT});
            assert_eq!(entry_text("secret", &text, &value, now()).text(), js::stringify(&whole));
        }
    }
}

#[test]
fn an_item_hides_its_value() {
    let shown = format!("{:?}", item("secret", "JIRA_TOKEN", "s3cret-value-2", NOW_TEXT));
    assert!(shown.contains("JIRA_TOKEN") && shown.contains("***") && !shown.contains("s3cret"));
}
