use super::*;
use serde_json::{Value, json};

const LABEL: &str = "redis \"cache\"";

fn check(entry: Value) -> Result<Option<UriEnv>, String> {
    check_uri_env(entry.as_object().unwrap(), LABEL, &LOGINS).map_err(|e| e.0)
}

fn says(entry: Value, what: &str) {
    assert_eq!(check(entry.clone()), Err(format!("{LABEL}: {what}")), "{entry}");
}

fn taken(tls_named: bool) -> Result<Option<UriEnv>, String> {
    Ok(Some(UriEnv {
        uri_env: "SHOP_CACHE_URI".into(),
        tls_named,
    }))
}

#[test]
fn an_entry_without_uri_env_is_none() {
    assert_eq!(check(json!({"host": "cache.example.com", "port": 6379})), Ok(None));
}

// test/redis-uri-env.test.js, test/sql-uri-env.test.js and test/sql-user-env.test.js: the rules of the entry
#[test]
fn an_entry_with_uri_env_is_taken_and_says_whether_it_names_tls() {
    assert_eq!(check(json!({"uriEnv": "SHOP_CACHE_URI"})), taken(false));
    assert_eq!(check(json!({"uriEnv": "SHOP_CACHE_URI", "tls": false})), taken(true));
    assert_eq!(
        check(json!({"uriEnv": "SHOP_CACHE_URI", "userEnv": "U", "passwordEnv": "P"})),
        taken(false)
    );
    assert_eq!(
        check(json!({"uriEnv": "SHOP_CACHE_URI", "passwordEnv": "P"})),
        taken(false)
    );
}

#[test]
fn the_string_names_the_server_and_each_part_has_a_variable_of_its_own() {
    says(
        json!({"uriEnv": "U", "host": "cache.internal"}),
        "give uriEnv or host, not both",
    );
    says(json!({"uriEnv": "U", "port": 6379}), "give uriEnv or port, not both");
    says(json!({"uriEnv": "U", "host": null}), "give uriEnv or host, not both");
    for login in ["user", "userEnv"] {
        let mut entry = json!({"uriEnv": "SHOP_CACHE_URI"});
        entry[login] = json!("X_USER");
        says(
            entry,
            &format!(
                "{login} next to uriEnv needs passwordEnv; the password in the string belongs to the user in the string"
            ),
        );
    }
    let both = "each need a variable of their own";
    says(
        json!({"uriEnv": "SHOP_CACHE_URI", "passwordEnv": "SHOP_CACHE_URI"}),
        &format!("uriEnv: names the same variable as passwordEnv; the connection string and the password {both}"),
    );
    says(
        json!({"uriEnv": "SHOP_CACHE_URI", "userEnv": "SHOP_CACHE_URI", "passwordEnv": "P"}),
        &format!("uriEnv: names the same variable as userEnv; the connection string and the user name {both}"),
    );
    says(
        json!({"uriEnv": "U", "userEnv": "SHOP_CACHE_P", "passwordEnv": "SHOP_CACHE_P"}),
        &format!("userEnv: names the same variable as passwordEnv; the user name and the password {both}"),
    );
    says(
        json!({"uriEnv": "not a name"}),
        "uriEnv: must be the name of an environment variable (capitals, digits and \"_\") that does not start with KSPROXY_",
    );
    says(
        json!({"uriEnv": "HOME"}),
        "uriEnv: HOME is a variable the session needs; name a variable that must hold only the connection string",
    );
}

#[test]
fn the_logins_that_a_kind_names_are_the_ones_that_need_a_password() {
    let entry = json!({"uriEnv": "SHOP_CACHE_URI", "user": "agent"});
    let got = check_uri_env(entry.as_object().unwrap(), LABEL, &["userEnv"]);
    assert_eq!(got.map_err(|e| e.0), taken(false));
}

// Only what JavaScript compares as equal is one variable named twice.
#[test]
fn two_fields_that_are_no_texts_are_not_one_variable() {
    let entry = json!({"uriEnv": "SHOP_CACHE_URI", "userEnv": {}, "passwordEnv": {}});
    assert_eq!(check(entry), taken(false));
}

#[test]
fn the_texts_of_a_string_are_hidden_under_names_that_are_no_variable() {
    assert_eq!(
        hidden_entries("SHOP_DB_URI", &["a".into(), "b".into()]),
        [
            ("SHOP_DB_URI hidden 0".to_owned(), "a".to_owned()),
            ("SHOP_DB_URI hidden 1".to_owned(), "b".to_owned())
        ]
    );
    assert!(hidden_entries("U", &[]).is_empty());
}

// test/connection-string.test.js and the SQL and redis kinds: withTarget keeps everything but the target
#[test]
fn an_opened_entry_takes_the_filled_target_and_keeps_the_rest() {
    let object = |value: serde_json::Value| value.as_object().cloned().unwrap_or_default();
    let opened = Opened {
        target: object(serde_json::json!({"host": null})),
        extras: object(serde_json::json!({"program": "/bin/true"})),
        held: Some(std::sync::Arc::new(7_u8)),
        notes: vec!["n".into()],
        ..Opened::default()
    };
    let same = with_target(&opened, &opened.target.clone());
    assert!(matches!(same, Cow::Borrowed(_)));
    let filled = object(serde_json::json!({"host": "db1"}));
    let other = with_target(&opened, &filled);
    assert_eq!(
        (&other.target, &other.extras, &other.notes),
        (&filled, &opened.extras, &opened.notes)
    );
    assert!(
        other
            .held
            .as_ref()
            .is_some_and(|held| held.downcast_ref::<u8>() == Some(&7))
    );
}
