use super::*;
use crate::answers::{self, Thrown};
use serde_json::{Value, json};
use std::io::Read as _;

fn text(value: &Value) -> &str {
    value.as_str().expect("a text")
}

fn strings_of(value: &Value) -> Strings {
    let pick = |list: &Value, all: &[&'static str]| -> Vec<&'static str> {
        let list = list.as_array().expect("a list");
        list.iter()
            .map(|n| *all.iter().find(|a| **a == text(n)).expect("a known name"))
            .collect()
    };
    const SCHEMES: [&str; 7] = [
        "postgres",
        "postgresql",
        "mysql",
        "mariadb",
        "mysql2",
        "redis",
        "rediss",
    ];
    const DRIVERS: [&str; 9] = [
        "psycopg",
        "psycopg2",
        "asyncpg",
        "pg8000",
        "pymysql",
        "mysqldb",
        "mysqlconnector",
        "aiomysql",
        "asyncmy",
    ];
    Strings {
        schemes: pick(&value["schemes"], &SCHEMES).leak(),
        drivers: if value["drivers"].is_null() {
            &[]
        } else {
            pick(&value["drivers"], &DRIVERS).leak()
        },
        jdbc: value["jdbc"] == true,
    }
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Nothing => "nothing",
        Level::Require => "require",
        Level::Verify => "verify",
        Level::Unknown => "unknown",
    }
}

fn read_json(read: &Result<ConnectionString, String>) -> Value {
    match read {
        Err(error) => json!({"error": error}),
        Ok(r) => json!({
            "scheme": r.scheme, "driver": r.driver, "jdbc": r.jdbc, "host": r.host, "ipv6": r.ipv6, "port": r.port,
            "user": r.user, "password": r.password, "database": r.database,
            "options": r.options.iter().map(|o| json!({"name": o.name, "key": o.key, "value": o.value})).collect::<Vec<_>>(),
        }),
    }
}

fn read_of(value: &Value) -> ConnectionString {
    let field = |name: &str| text(&value[name]).to_owned();
    ConnectionString {
        scheme: field("scheme"),
        driver: field("driver"),
        jdbc: value["jdbc"] == true,
        host: field("host"),
        ipv6: value["ipv6"] == true,
        port: value["port"].as_u64().map(|p| p as u16),
        user: field("user"),
        password: field("password"),
        database: field("database"),
        options: value["options"]
            .as_array()
            .expect("options")
            .iter()
            .map(|o| ConnectionOption {
                name: text(&o["name"]).into(),
                key: text(&o["key"]).into(),
                value: text(&o["value"]).into(),
            })
            .collect(),
    }
}

fn tls_json(asked: TlsAsked) -> Value {
    json!({"level": level_name(asked.level), "caFile": asked.ca_file, "clientCertificate": asked.client_certificate})
}

fn unused_json(unused: &Unused) -> Value {
    json!({"known": unused.known, "others": unused.others})
}

fn used_of(value: Option<&Value>) -> Used {
    let flag = |name: &str| value.is_some_and(|v| v[name] == true);
    Used {
        tls: flag("tls"),
        channel_binding: flag("channelBinding"),
        require_auth: flag("requireAuth"),
    }
}

fn unused_of(value: &Value) -> Unused {
    Unused {
        known: value["known"]
            .as_array()
            .expect("known")
            .iter()
            .map(|k| KNOWN_OPTIONS.iter().find(|o| **o == text(k)).copied().expect("known"))
            .collect(),
        others: value["others"].as_u64().expect("others") as usize,
    }
}

const MODULE: &str = "kinds.engines.connection-string";

#[test]
fn the_small_functions_answer_as_node() {
    answers::check(MODULE, "optionKey", |a| Ok(option_key(text(&a[0])).into()));
    answers::check(MODULE, "isTlsOption", |a| Ok(is_tls_option(text(&a[0])).into()));
    answers::check(MODULE, "laterForm", |a| {
        Ok(a[0].as_str().is_some_and(later_form).into())
    });
    answers::check(MODULE, "optionRefused", |a| Ok(option_refused(text(&a[0])).into()));
    answers::check(MODULE, "describe", |a| {
        let result = a[1].as_str().unwrap_or_else(|| text(&a[1]["error"]));
        Ok(describe(text(&a[0]), result).into())
    });
    answers::check(MODULE, "otherScheme", |a| {
        let schemes: Vec<&str> = a[0].as_array().ok_or("no list")?.iter().map(text).collect();
        Ok(other_scheme(&schemes).into())
    });
}

#[test]
fn the_tls_and_unused_functions_answer_as_node() {
    answers::check(MODULE, "tlsAsked", |a| Ok(tls_json(tls_asked(&read_of(&a[0])))));
    answers::check(MODULE, "channelBinding", |a| {
        Ok(level_name(channel_binding(&read_of(&a[0]))).into())
    });
    answers::check(MODULE, "unusedOptions", |a| {
        Ok(unused_json(&unused_options(&read_of(&a[0]), used_of(a.get(1)))))
    });
    answers::check(MODULE, "unusedNote", |a| {
        Ok(unused_note(&unused_of(&a[0])).map_or(Value::Null, Value::from))
    });
}

#[test]
fn read_connection_string_and_hidden_parts_answer_as_node() {
    answers::check(MODULE, "readConnectionString", |a| {
        let strings = strings_of(&a[1]);
        Ok(read_json(&read_connection_string(
            text(&a[0]),
            &strings,
            &Checks::default(),
        )))
    });
    answers::check(MODULE, "hiddenParts", |a| {
        let parts = a[0]
            .as_str()
            .map(|t| hidden_parts(t, default_forms))
            .unwrap_or_default();
        Ok::<_, Thrown>(parts.into())
    });
}

fn default_forms(value: &str) -> Vec<String> {
    crate::shared::json_forms(&[value])
}

/// Every call that test/connection-string.test.js makes: tests/data/make-connection-string-cases.mjs.
#[test]
fn every_call_of_the_javascript_tests_gives_the_same() {
    let file = std::fs::File::open(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/connection-string-cases.json.gz"
    ));
    let mut all = String::new();
    flate2::read::GzDecoder::new(file.unwrap())
        .read_to_string(&mut all)
        .unwrap();
    let mut count = 0;
    for line in all.lines() {
        let case: Value = crate::js::parse(line).unwrap();
        count += 1;
        let (f, a, want) = (text(&case["f"]), &case["a"], &case["r"]);
        let got = match f {
            "readConnectionString" => {
                let said = |part: &'static str| {
                    let checks = case["checks"].as_array().expect("checks");
                    let of: Vec<(String, Option<String>)> = checks
                        .iter()
                        .filter(|c| c[0] == part)
                        .map(|c| {
                            let value = c[1].as_str().map_or_else(|| c[1].to_string(), str::to_owned);
                            (value, c[2].as_str().map(str::to_owned))
                        })
                        .collect();
                    // A part that no check was run on must not be given to one.
                    move |value: &str| {
                        let (_, failed) = of
                            .iter()
                            .find(|(v, _)| v == value)
                            .unwrap_or_else(|| panic!("{part} {value}"));
                        failed.clone().map_or(Ok(()), Err)
                    }
                };
                let (host, port, user, database) = (said("host"), said("port"), said("user"), said("database"));
                let port = move |p: u16| port(&p.to_string());
                let has = |part: &str| case["checks"].as_array().expect("checks").iter().any(|c| c[0] == part);
                let checks = Checks {
                    host: has("host").then_some(&host),
                    port: has("port").then_some(&port),
                    user: has("user").then_some(&user),
                    database: has("database").then_some(&database),
                };
                read_json(&read_connection_string(text(&a[0]), &strings_of(&a[1]), &checks))
            }
            "hiddenParts" => {
                let printed = |value: &str| match case["forms"].as_array() {
                    None => default_forms(value),
                    Some(forms) => forms
                        .iter()
                        .find(|f| f[0] == value)
                        .unwrap_or_else(|| panic!("no forms of {value:?}"))[1]
                        .as_array()
                        .expect("forms")
                        .iter()
                        .map(|f| text(f).to_owned())
                        .collect(),
                };
                hidden_parts(text(&a[0]), printed).into()
            }
            "tlsAsked" => tls_json(tls_asked(&read_of(&a[0]))),
            "channelBinding" => level_name(channel_binding(&read_of(&a[0]))).into(),
            "unusedOptions" => unused_json(&unused_options(&read_of(&a[0]), used_of(a.get(1)))),
            "unusedNote" => unused_note(&unused_of(&a[0])).map_or(Value::Null, Value::from),
            other => panic!("{other}"),
        };
        assert_eq!(got.to_string(), want.to_string(), "{f} {a}");
    }
    assert!(count > 600, "{count}");
}

#[test]
fn the_constants_are_those_of_node() {
    assert_eq!(MAX_STRING_BYTES, 8192);
    assert_eq!(POSTGRES_STRINGS.schemes, ["postgres", "postgresql"]);
    let jdbc = [POSTGRES_STRINGS, MYSQL_STRINGS, REDIS_STRINGS].map(|s| s.jdbc);
    assert_eq!(jdbc, [true, true, false]);
    assert_eq!(MYSQL_STRINGS.drivers.len(), 5);
    assert_eq!(REDIS_STRINGS.schemes, ["redis", "rediss"]);
}

#[test]
fn require_auth_and_gss_required_read_their_option() {
    let read = |query: &str| {
        let text = format!("postgres://shop:x@db.example.test/shop?{query}");
        read_connection_string(&text, &POSTGRES_STRINGS, &Checks::default()).unwrap()
    };
    assert_eq!(require_auth(&read("")), RequireAuth::Nothing);
    assert_eq!(require_auth(&read("require_auth=")), RequireAuth::Nothing);
    assert_eq!(
        require_auth(&read("require_auth=scram-sha-256,md5")),
        RequireAuth::Require("scram-sha-256,md5".into())
    );
    assert_eq!(
        require_auth(&read("require_auth=!password,!md5")),
        RequireAuth::Require("!password,!md5".into())
    );
    for bad in [
        "require_auth=bogus",
        "require_auth=md5,md5",
        "require_auth=!md5,password",
        "require_auth=md5&require_auth=md5",
        "require_auth=&require_auth=",
    ] {
        assert_eq!(require_auth(&read(bad)), RequireAuth::Unknown, "{bad}");
    }
    assert!(gss_required(&read("gssencmode=Require")));
    assert!(gss_required(&read("GSSENCMODE=prefer&gssencmode=require")));
    assert!(!gss_required(&read("gssencmode=prefer")));
    assert!(is_ca_file_option("sslrootcert") && !is_ca_file_option("sslcert"));
}

/// What Node gives for names that follow a "=": a name stands only at the start or after a sign.
#[test]
fn a_name_behind_an_equals_sign_is_no_option_name() {
    for text in [
        "?=pass=Zq7-made",
        "x==pwd=Zq7-made",
        "a=b=token=Zq7-made",
        "==secret=Zq7",
    ] {
        assert_eq!(hidden_parts(text, json_printed), [text], "{text}");
    }
    assert_eq!(
        hidden_parts("pass=a=b;pwd=Zq7", json_printed),
        ["a=b", "a=b;pwd=Zq7", "Zq7", "pwd=Zq7", "pass=a=b;pwd=Zq7"]
    );
    assert_eq!(
        hidden_parts("&pass==Zq7,,token=", json_printed),
        ["=Zq7", "=Zq7,,token=", "&pass==Zq7,,token="]
    );
}

// Review: nothing that holds a password may print it, so that no message of another part can.
#[test]
fn debug_shows_no_password_user_or_option_value() {
    let text = "postgres://SHOWN-user:SHOWN-pw@db.example.test/shop?application_name=SHOWN-opt&require_auth=md5";
    let read = read_connection_string(text, &POSTGRES_STRINGS, &Checks::default()).unwrap();
    for shown in [
        format!("{read:?}"),
        format!("{:?}", read.options),
        format!("{:?}", require_auth(&read)),
        format!("{:?}", RequireAuth::Require("SHOWN".into())),
    ] {
        assert!(!shown.contains("SHOWN") && !shown.contains("md5"), "{shown}");
        assert!(shown.contains("***"), "{shown}");
    }
    assert!(format!("{read:?}").contains("db.example.test"));
}

// Review: in a broken string a part of the password can stand where the name of an option stands.
#[test]
fn debug_names_only_the_options_of_the_fixed_lists() {
    let text = "postgres://app@db.example.test/shop?user_x=1&password_x=ab&SHOWNcd=ef&sslmode=require";
    let read = read_connection_string(text, &POSTGRES_STRINGS, &Checks::default()).unwrap();
    let shown = format!("{:?}", read.options);
    assert!(
        !shown.to_ascii_lowercase().contains("shown") && !shown.contains("user_x"),
        "{shown}"
    );
    assert!(shown.contains("sslmode"), "{shown}");
}

#[test]
fn require_auth_is_written_without_its_value() {
    let all = [
        RequireAuth::Nothing,
        RequireAuth::Require("x".into()),
        RequireAuth::Unknown,
    ];
    assert_eq!(format!("{all:?}"), "[Nothing, Require(***), Unknown]");
}
