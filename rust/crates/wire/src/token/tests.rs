use super::*;
use crate::testing::{Dir, mode_of, names_in};
use ksp_base::answers;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

const DAY: i64 = DAY_MS;
// 2026-11-22T10:00:00.000Z
const T0: i64 = 1_795_341_600_000;

const fn at(ms: i64) -> i64 {
    T0 + ms
}

fn iso(ms: i64) -> String {
    time::iso_string(ms)
}

fn world() -> (Dir, Env, String) {
    let dir = Dir::new("token");
    let (env, file) = (dir.env(), dir.path("st/listen/token.json"));
    (dir, env, file)
}

fn hex(text: &str) -> String {
    digest_of(text).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn read_json(file: &str) -> Value {
    js::parse(&fs::read_to_string(file).unwrap()).unwrap()
}

// A record as `new_token` writes it for the token, with some fields changed.
fn record_for(token: &str, changes: Value) -> Value {
    let mut record = json!({
        "version": 1,
        "sha256": hex(token),
        "created": iso(T0),
        "expires": iso(at(TOKEN_DAYS * DAY)),
        "revoked": null,
        "lastUsed": null,
        "lastAddress": null,
    });
    for (key, value) in changes.as_object().unwrap() {
        record[key] = value.clone();
    }
    record
}

fn write(file: &str, text: &str) {
    fs::create_dir_all(js::path::dirname(file)).unwrap();
    fs::write(file, text).unwrap();
}

fn size_of(file: &str) -> u64 {
    fs::metadata(file).unwrap().len()
}

fn one_off(token: &str) -> String {
    let last = if token.ends_with('A') { "B" } else { "A" };
    format!("{}{last}", &token[..token.len() - 1])
}

fn record_in(value: &Value) -> Record {
    parse_record(&js::stringify(value)).unwrap()
}

#[test]
fn the_recorded_answers() {
    answers::check("token", "expiryWarning", |a| {
        // Without a time it is the one of the recording, long before the end.
        Ok(expiry_warning(&record_in(&a[0]), T0).map_or(Value::Null, Into::into))
    });
    answers::check("token", "sameDigest", |a| {
        let bytes = |i: usize| answers::bytes(&a[i]).ok_or("no bytes");
        Ok(same_digest(&bytes(0)?, &bytes(1)?).into())
    });
    answers::check("token", "tokenPath", |a| {
        let env = a[0].as_object().ok_or("no object")?;
        let env: Env = env
            .iter()
            .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
            .collect();
        Ok(token_path(&env)?.into())
    });
}

#[test]
fn the_constants_and_the_folder_are_the_same_for_every_project() {
    assert_eq!(
        (TOKEN_PREFIX, TOKEN_DAYS, WARN_DAYS, USE_WRITE_MS, TOKEN_FILE_BYTES),
        ("ksp_", 365, 30, 60_000, 512)
    );
    assert_eq!(iso(T0), "2026-11-22T10:00:00.000Z");
    let env = Env::from([("KSPROXY_STATE_DIR".into(), "/st".into())]);
    let shop = paths::with_project(&env, Some("shop"));
    assert_eq!(paths::listen_dir(&shop).unwrap(), "/st/listen");
    assert_eq!(token_path(&env).unwrap(), "/st/listen/token.json");
    assert_eq!(token_path(&shop).unwrap(), "/st/listen/token.json");
}

#[test]
fn the_digest_is_sha256() {
    assert_eq!(
        hex("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn a_new_token_keeps_only_its_digest() {
    let (dir, env, file) = world();
    let token = new_token(&env, T0).unwrap();
    let random = token.as_str().strip_prefix(TOKEN_PREFIX).unwrap();
    assert_eq!(random.len(), 43);
    assert!(
        random
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    );
    assert_eq!(js::base64_decode(random).len(), 32);
    let text = fs::read_to_string(&file).unwrap();
    assert!(!text.contains(random));
    assert_eq!(read_json(&file), record_for(token.as_str(), json!({})));
    assert_eq!(read_json(&file)["expires"], "2027-11-22T10:00:00.000Z");
    assert_eq!(mode_of(&file), 0o600);
    assert_eq!(mode_of(dir.path("st/listen")), 0o700);
    assert_eq!(names_in(&dir.path("st/listen")), ["token.json"]);
    assert_ne!(new_token(&env, T0).unwrap().as_str(), token.as_str());
    assert_eq!(format!("{token:?}"), "Token(***)");
    let shown = format!("{:?}", token_state(&env, T0));
    assert!(shown.contains("2027-11-22") && !shown.contains(read_json(&file)["sha256"].as_str().unwrap()));
}

#[test]
fn a_new_token_replaces_the_old_one_for_every_project() {
    let (_dir, env, file) = world();
    let folder = js::path::dirname(&file);
    let first = new_token(&paths::with_project(&env, Some("shop")), T0).unwrap();
    assert_eq!(check_token(&env, Some(first.as_str()), T0), Verdict::Ok);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    let second = new_token(&env, T0).unwrap();
    assert_eq!(check_token(&env, Some(first.as_str()), T0), Verdict::Wrong);
    let ops = paths::with_project(&env, Some("ops"));
    assert_eq!(check_token(&ops, Some(second.as_str()), T0), Verdict::Ok);
    assert_eq!((mode_of(&file), mode_of(&folder)), (0o600, 0o700));
}

#[test]
fn a_token_that_cannot_be_written_is_an_error() {
    let (dir, env, _) = world();
    fs::write(dir.path("st"), "a file").unwrap();
    let error = new_token(&env, T0).unwrap_err();
    assert_eq!(
        error,
        format!("ENOTDIR: not a directory, mkdir '{}'", dir.path("st/listen"))
    );
}

#[test]
fn check_token_gives_each_of_its_answers() {
    let (_dir, env, file) = world();
    let check = |text: &str, now: i64| check_token(&env, Some(text), now);
    assert_eq!(check("ksp_x", T0), Verdict::Unreadable);
    let token = new_token(&env, T0).unwrap();
    let token = token.as_str();
    let end = at(TOKEN_DAYS * DAY);
    assert_eq!((check(token, T0), check(token, end - 1)), (Verdict::Ok, Verdict::Ok));
    assert_eq!(check_token(&env, None, T0), Verdict::Missing);
    assert_eq!(check("", T0), Verdict::Missing);
    let wrong = [
        one_off(token),
        token[..token.len() - 1].into(),
        format!("{token} "),
        token[TOKEN_PREFIX.len()..].into(),
        hex(token),
    ];
    for text in &wrong {
        assert_eq!(check(text, T0), Verdict::Wrong);
    }
    assert_eq!(check(token, end), Verdict::Expired);
    assert_eq!(check(&one_off(token), end), Verdict::Wrong);
    assert_eq!(revoke_token(&env, at(DAY)), Ok(Revoke::Revoked));
    assert_eq!(check(token, at(DAY)), Verdict::Revoked);
    assert_eq!(check(token, end), Verdict::Revoked);
    assert_eq!(check(&one_off(token), at(DAY)), Verdict::Wrong);
    fs::write(&file, "not json").unwrap();
    assert_eq!(check(token, T0), Verdict::Unreadable);
}

#[test]
fn a_file_that_is_no_record_never_lets_a_token_in() {
    let (_dir, env, file) = world();
    let token = "ksp_known";
    let digest = hex(token);
    let changed = |changes: Value| js::stringify(&record_for(token, changes));
    let without = |key: &str| {
        let mut record = record_for(token, json!({}));
        record.as_object_mut().unwrap().shift_remove(key);
        js::stringify(&record)
    };
    let bad = [
        "not json".into(),
        String::new(),
        "null".into(),
        format!("[{}]", changed(json!({}))),
        changed(json!({"version": 2})),
        without("version"),
        changed(json!({"sha256": digest[1..]})),
        changed(json!({"sha256": format!("{digest}0")})),
        changed(json!({"sha256": digest.to_ascii_uppercase()})),
        changed(json!({"sha256": format!("{}g", &digest[1..])})),
        changed(json!({"sha256": 7})),
        without("sha256"),
        changed(json!({"created": "yesterday"})),
        changed(json!({"created": "Sun, 22 Nov 2026 10:00:00 GMT"})),
        without("expires"),
        changed(json!({"expires": 4_070_908_800_000_i64})),
        changed(json!({"revoked": false})),
        without("revoked"),
        changed(json!({"revoked": "yes"})),
        changed(json!({"lastUsed": "now", "lastAddress": "127.0.0.1"})),
        changed(json!({"lastUsed": iso(T0), "lastAddress": "a b"})),
        changed(json!({"lastUsed": iso(T0), "lastAddress": "a".repeat(65)})),
        changed(json!({"lastUsed": iso(T0), "lastAddress": 7})),
        changed(json!({"lastUsed": iso(T0)})),
        changed(json!({"lastAddress": "127.0.0.1"})),
    ];
    for text in &bad {
        write(&file, text);
        assert_eq!(check_token(&env, Some(token), T0), Verdict::Unreadable, "{text}");
        assert_eq!(token_state(&env, T0), State::Unreadable, "{text}");
        assert_eq!(revoke_token(&env, T0), Ok(Revoke::Unreadable), "{text}");
        assert!(!note_use(&env, Some("127.0.0.1"), T0), "{text}");
        assert_eq!(&fs::read_to_string(&file).unwrap(), text);
    }
    write(&file, &changed(json!({})));
    assert_eq!(check_token(&env, Some(token), T0), Verdict::Ok);
    write(&file, &changed(json!({"extra": "kept out"})));
    assert_eq!(check_token(&env, Some(token), T0), Verdict::Ok);
    assert_eq!(revoke_token(&env, T0), Ok(Revoke::Revoked));
    assert_eq!(read_json(&file).get("extra"), None);
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert_eq!(check_token(&env, Some(token), T0), Verdict::Unreadable);
    assert_eq!(revoke_token(&env, T0), Ok(Revoke::Unreadable));
    assert!(!note_use(&env, Some("127.0.0.1"), T0));
}

#[test]
fn a_state_folder_that_is_a_file_is_unreadable_and_not_absent() {
    let (dir, env, _) = world();
    fs::write(dir.path("st"), "a file").unwrap();
    assert_eq!(token_state(&env, T0), State::Unreadable);
    assert_eq!(check_token(&env, Some("ksp_x"), T0), Verdict::Unreadable);
}

#[test]
fn same_digest_takes_any_length() {
    let (a, b) = (digest_of("a"), digest_of("b"));
    assert!(same_digest(&a, &a.clone()));
    assert!(!same_digest(&a, &b));
    assert!(!same_digest(&a, &a[1..]));
    assert!(!same_digest(&[], &a));
}

#[test]
fn token_state_gives_each_state_with_its_record() {
    let (_dir, env, file) = world();
    assert_eq!(token_state(&env, T0), State::None);
    assert!(!fs::exists(js::path::dirname(&file)).unwrap());
    let token = new_token(&env, T0).unwrap();
    let record = record_in(&record_for(token.as_str(), json!({})));
    assert_eq!(token_state(&env, T0), State::Ok(record.clone()));
    assert_eq!(token_state(&env, at(TOKEN_DAYS * DAY)), State::Expired(record));
    revoke_token(&env, at(2 * DAY)).unwrap();
    let state = token_state(&env, at(3 * DAY));
    let revoked = record_for(token.as_str(), json!({"revoked": iso(at(2 * DAY))}));
    assert_eq!(state, State::Revoked(record_in(&revoked)));
    assert_eq!(state.record().unwrap().to_json(), revoked);
    let words = [&State::None, &State::Unreadable, &state].map(|s| (s.word(), s.record().is_some()));
    assert_eq!(words, [("none", false), ("unreadable", false), ("revoked", true)]);
    let record = state.record().unwrap().clone();
    assert_eq!(
        (State::Ok(record.clone()).word(), State::Expired(record).word()),
        ("ok", "expired")
    );
}

#[test]
fn a_use_is_written_at_most_once_a_minute_and_in_place() {
    let (_dir, env, file) = world();
    assert!(!note_use(&env, Some("127.0.0.1"), T0));
    assert!(!fs::exists(&file).unwrap());
    let token = new_token(&env, T0).unwrap();
    let inode = fs::metadata(&file).unwrap().ino();
    let address = |file: &str| read_json(file)["lastAddress"].as_str().unwrap().to_owned();
    assert!(note_use(&env, Some("192.0.2.10"), at(1000)));
    let used = json!({"lastUsed": iso(at(1000)), "lastAddress": "192.0.2.10"});
    assert_eq!(read_json(&file), record_for(token.as_str(), used));
    assert!(!note_use(&env, Some("192.0.2.11"), at(1000 + USE_WRITE_MS - 1)));
    assert_eq!(address(&file), "192.0.2.10");
    assert!(note_use(&env, Some("192.0.2.11"), at(1000 + USE_WRITE_MS)));
    assert_eq!(address(&file), "192.0.2.11");
    assert_eq!(fs::metadata(&file).unwrap().ino(), inode);
    assert_eq!(mode_of(&file), 0o600);
    assert!(note_use(&env, Some("::1"), at(10 * USE_WRITE_MS)));
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.ends_with(' ') && text.trim_end_matches(' ').ends_with("}\n"));
    assert_eq!(address(&file), "::1");
    assert_eq!(
        check_token(&env, Some(token.as_str()), at(10 * USE_WRITE_MS)),
        Verdict::Ok
    );
    // A clock moved back by more than a minute writes again.
    assert!(note_use(&env, Some("192.0.2.12"), at(5 * USE_WRITE_MS)));
    assert_eq!(read_json(&file)["lastUsed"], iso(at(5 * USE_WRITE_MS)));
}

#[test]
fn an_address_that_is_no_short_printable_text_is_unknown() {
    let (_dir, env, file) = world();
    new_token(&env, T0).unwrap();
    let long = "a".repeat(65);
    let cases = [
        None,
        Some(""),
        Some("a b"),
        Some(&*long),
        Some("caf\u{e9}"),
        Some("x\ny"),
    ];
    for (i, address) in cases.into_iter().enumerate() {
        assert!(note_use(&env, address, at(i as i64 * USE_WRITE_MS)));
        assert_eq!(read_json(&file)["lastAddress"], "unknown", "{address:?}");
    }
    let zone = format!("fe80::1%en0{}", "a".repeat(53));
    assert!(note_use(&env, Some(&zone), at(100 * USE_WRITE_MS)));
    assert_eq!(read_json(&file)["lastAddress"], zone);
}

#[test]
fn a_use_noted_after_a_revoke_cannot_undo_it() {
    let (_dir, env, file) = world();
    let token = new_token(&env, T0).unwrap();
    let opened = fs::File::open(&file).unwrap();
    assert_eq!(revoke_token(&env, at(DAY)), Ok(Revoke::Revoked));
    let old = opened.metadata().unwrap();
    assert_ne!(old.ino(), fs::metadata(&file).unwrap().ino());
    assert_eq!(old.nlink(), 0);
    assert!(note_use(&env, Some("192.0.2.10"), at(DAY + 1)));
    assert_eq!(check_token(&env, Some(token.as_str()), at(DAY + 2)), Verdict::Revoked);
    assert_eq!(read_json(&file)["revoked"], iso(at(DAY)));
}

#[test]
fn revoke_none_revoked_already() {
    let (_dir, env, file) = world();
    assert_eq!(revoke_token(&env, T0), Ok(Revoke::None));
    assert!(!fs::exists(js::path::dirname(&file)).unwrap());
    let token = new_token(&env, T0).unwrap();
    note_use(&env, Some("192.0.2.10"), at(1000));
    assert_eq!(revoke_token(&env, at(DAY)), Ok(Revoke::Revoked));
    let revoked = json!({"revoked": iso(at(DAY)), "lastUsed": iso(at(1000)), "lastAddress": "192.0.2.10"});
    assert_eq!(read_json(&file), record_for(token.as_str(), revoked));
    assert_eq!(mode_of(&file), 0o600);
    assert_eq!(revoke_token(&env, at(2 * DAY)), Ok(Revoke::Already));
    assert_eq!(read_json(&file)["revoked"], iso(at(DAY)));
    new_token(&env, T0).unwrap();
    assert_eq!(revoke_token(&env, at(TOKEN_DAYS * DAY + DAY)), Ok(Revoke::Revoked));
}

#[test]
fn the_lines_of_each_state_never_hold_the_token() {
    let (_dir, env, _) = world();
    let token = new_token(&env, T0).unwrap();
    let lines = |now: i64| token_lines(token_state(&env, now).record().unwrap(), now);
    let made = "created 2026-11-22";
    assert_eq!(lines(T0), [made, "expires 2027-11-22", "revoked no", "last used never"]);
    note_use(&env, Some("192.0.2.10"), at(2 * DAY));
    let used = "last used 2026-11-24 from 192.0.2.10";
    assert_eq!(lines(at(3 * DAY)), [made, "expires 2027-11-22", "revoked no", used]);
    let end = at(TOKEN_DAYS * DAY);
    assert_eq!(lines(end), [made, "expired 2027-11-22", "revoked no", used]);
    revoke_token(&env, at(4 * DAY)).unwrap();
    assert_eq!(
        lines(at(5 * DAY)),
        [made, "expires 2027-11-22", "revoked 2026-11-26", used]
    );
    let all = [lines(T0), lines(at(5 * DAY)), lines(end)].concat().join("\n");
    assert!(!all.contains(token.as_str()) && !all.contains(&hex(token.as_str())));
}

#[test]
fn the_warning_comes_in_the_last_30_days_only() {
    let record = record_in(&record_for("ksp_known", json!({})));
    let left = |ms: i64| expiry_warning(&record, at(TOKEN_DAYS * DAY - ms));
    let text = Some("the token expires on 2027-11-22; type new-token to replace it".to_owned());
    assert_eq!((left(31 * DAY), left(30 * DAY + 1)), (None, None));
    assert_eq!((left(30 * DAY), left(1000)), (text.clone(), text));
    assert_eq!((left(0), left(-DAY)), (None, None));
    let revoked = record_in(&record_for("ksp_known", json!({"revoked": iso(T0)})));
    assert_eq!(expiry_warning(&revoked, at(TOKEN_DAYS * DAY - DAY)), None);
}

#[test]
fn every_write_gives_a_file_of_the_same_size() {
    let (_dir, env, file) = world();
    let token = new_token(&env, T0).unwrap();
    assert_eq!(size_of(&file), 512);
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("{\n  \"version\": 1,\n") && text.contains("\n}\n    ") && text.ends_with("   "));
    let zone = format!("fe80::1%en0{}", "a".repeat(53));
    for (i, address) in [Some("192.0.2.10"), Some(&*zone), Some("::1"), None]
        .into_iter()
        .enumerate()
    {
        assert!(note_use(&env, address, at((i as i64 + 1) * USE_WRITE_MS)));
        assert_eq!(size_of(&file), 512);
    }
    assert_eq!(revoke_token(&env, at(DAY)), Ok(Revoke::Revoked));
    assert_eq!(size_of(&file), 512);
    let last = json!({"revoked": iso(at(DAY)), "lastUsed": iso(at(4 * USE_WRITE_MS)), "lastAddress": "unknown"});
    assert_eq!(read_json(&file), record_for(token.as_str(), last));
}

#[test]
fn the_largest_record_fits() {
    let (_dir, env, file) = world();
    let last = 8_640_000_000_000_000;
    let first = last - TOKEN_DAYS * DAY;
    let token = new_token(&env, first).unwrap();
    let address = "\"\\".repeat(32);
    assert!(note_use(&env, Some(&address), last));
    assert_eq!(revoke_token(&env, last), Ok(Revoke::Revoked));
    assert_eq!(iso(last), "+275760-09-13T00:00:00.000Z");
    let end = iso(last);
    let record = record_for(
        token.as_str(),
        json!({"created": iso(first), "expires": end, "revoked": end, "lastUsed": end, "lastAddress": address}),
    );
    assert_eq!(read_json(&file), record);
    assert!(js::stringify_pretty(&record).len() < TOKEN_FILE_BYTES);
    assert_eq!(size_of(&file), 512);
}

#[test]
fn a_use_never_changes_the_size_of_a_strange_file() {
    let (_dir, env, file) = world();
    let record = record_for("ksp_known", json!({}));
    write(
        &file,
        &format!("{}\n{}", js::stringify_pretty(&record), " ".repeat(600)),
    );
    let size = size_of(&file);
    assert!(note_use(&env, Some("192.0.2.10"), T0));
    assert_eq!(size_of(&file), size);
    assert_eq!(read_json(&file)["lastAddress"], "192.0.2.10");
    // Longer than a width of `format!` can be, and with bytes that are no UTF-8 in a key that is not known.
    let mut text = js::stringify(&record).into_bytes();
    text.pop();
    text.extend_from_slice(b",\"extra\":\"\xff\xff\"}");
    text.resize(70_000, b' ');
    fs::write(&file, &text).unwrap();
    assert!(note_use(&env, Some("192.0.2.11"), T0));
    assert_eq!(size_of(&file), 70_000);
    assert_eq!(read_json(&file)["lastAddress"], "192.0.2.11");
    // No room for the last use: nothing is written.
    let short = js::stringify(&record);
    write(&file, &short);
    assert!(!note_use(&env, Some("192.0.2.10"), T0));
    assert_eq!(fs::read_to_string(&file).unwrap(), short);
    assert_eq!(check_token(&env, Some("ksp_known"), T0), Verdict::Ok);
}

// Revokes, and calls `make` right after each read with its number from 1, as another process would act between two
// steps. Gives the result and the count of the reads.
fn revoke_while(env: &Env, mut make: impl FnMut(usize)) -> (Revoke, usize) {
    let mut reads = 0;
    let result = revoke_with(env, at(DAY), || {
        let record = read_record(env);
        reads += 1;
        make(reads);
        record
    });
    (result.unwrap(), reads)
}

#[test]
fn a_revoke_starts_over_when_a_new_token_came_in_between() {
    let (_dir, env, file) = world();
    let first = new_token(&env, T0).unwrap();
    let mut second = None;
    let done = revoke_while(&env, |read| {
        if read == 1 {
            second = Some(new_token(&env, at(1000)).unwrap());
        }
    });
    assert_eq!(done, (Revoke::Revoked, 4));
    let second = second.unwrap();
    let check = |token: &Token| check_token(&env, Some(token.as_str()), at(DAY));
    assert_eq!((check(&second), check(&first)), (Verdict::Revoked, Verdict::Wrong));
    let expires = iso(at(1000 + TOKEN_DAYS * DAY));
    let changes = json!({"created": iso(at(1000)), "expires": expires, "revoked": iso(at(DAY))});
    assert_eq!(read_json(&file), record_for(second.as_str(), changes));
    assert_eq!(names_in(&js::path::dirname(&file)), ["token.json"]);
}

#[test]
fn a_revoke_finds_no_token_when_the_file_goes_in_between() {
    let (_dir, env, file) = world();
    new_token(&env, T0).unwrap();
    let done = revoke_while(&env, |read| {
        if read == 1 {
            fs::remove_file(&file).unwrap();
        }
    });
    assert_eq!(done, (Revoke::None, 3));
    assert!(names_in(&js::path::dirname(&file)).is_empty());
}

#[test]
fn the_third_try_of_a_revoke_fails_closed() {
    let (_dir, env, file) = world();
    let mut tokens = vec![new_token(&env, T0).unwrap()];
    let done = revoke_while(&env, |read| {
        if read % 2 == 1 {
            tokens.push(new_token(&env, at(read as i64 * 1000)).unwrap());
        }
    });
    assert_eq!(done, (Revoke::Revoked, 5));
    assert_eq!(tokens.len(), 4);
    assert_eq!(read_json(&file)["sha256"], hex(tokens[2].as_str()));
    assert_eq!(read_json(&file)["revoked"], iso(at(DAY)));
    let verdicts: Vec<Verdict> = tokens
        .iter()
        .map(|token| check_token(&env, Some(token.as_str()), at(DAY)))
        .collect();
    use Verdict::{Revoked, Wrong};
    assert_eq!(verdicts, [Wrong, Wrong, Revoked, Wrong]);
    assert_eq!(size_of(&file), 512);
}
