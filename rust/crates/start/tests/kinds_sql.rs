//! The sessions of test/sql-session.test.js: `start` with postgres and mysql targets whose clients are made-up scripts.

#[path = "support/compare.rs"]
mod compare;
#[path = "support/fake.rs"]
mod fake;
#[path = "support/kinds.rs"]
mod kinds;
#[path = "support/session.rs"]
mod session;
#[path = "support/sql.rs"]
mod sql;
mod support;

use compare::{Call, Script, compare};
use kinds::{Provider, call, logged, ready, rows, session_files, stop, until};
use ksp_base::js;
use ksp_start::signals::Signal;
use ksp_start::start::StartOptions;
use serde_json::{Value, json};
use session::{World, run};
use sql::{MY_SECRET, MY_VAR, PG_SECRET, PG_VAR, fixed, my, names, pg, sql_world, starts, var, words};

fn options(pg: &[&str], mysql: &[&str]) -> StartOptions {
    let mut options = StartOptions::default();
    for (kind, list) in [("postgres", pg), ("mysql", mysql)] {
        if !list.is_empty() {
            let list = list.iter().map(|name| (*name).to_owned()).collect();
            options.named.kinds.insert(kind.into(), list);
        }
    }
    options
}

// The environment of an agent, which has no password.
fn agent(world: &World) -> ksp_base::Env {
    let mut env = world.env.clone();
    env.remove(PG_VAR);
    env.remove(MY_VAR);
    env
}

fn psql_words(port: &str, database: &str, server_ms: &str, read_only: bool) -> Vec<String> {
    let mut list: Vec<String> = [
        "--no-psqlrc",
        "--quiet",
        "--no-align",
        "--set",
        "ON_ERROR_STOP=1",
        "--set",
        "FETCH_COUNT=1000",
        "--pset",
        "footer=off",
        "--single-transaction",
        "--host",
        "db.internal",
        "--port",
        port,
        "--dbname",
        database,
        "--username",
        "agent_ro",
        "--no-password",
    ]
    .map(str::to_owned)
    .to_vec();
    if read_only {
        list.extend(["--command", "SET TRANSACTION READ ONLY"].map(str::to_owned));
    }
    list.push("--command".to_owned());
    list.push(format!("SET LOCAL statement_timeout = {server_ms}"));
    list.extend(["--command", "SET LOCAL standard_conforming_strings = on", "--command"].map(str::to_owned));
    list
}

fn pairs(value: &Value) -> Vec<(String, String)> {
    let list = value.as_array().expect("a list").iter();
    list.map(|one| {
        let text = |at: usize| one[at].as_str().expect("a text").to_owned();
        (text(0), text(1))
    })
    .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_gives_the_exact_call_refuses_before_any_start_and_shows_no_secret() {
    let (world, psql) = sql_world(&json!({ "targets": {
        "postgres": [pg(&json!({})), pg(&json!({ "name": "rw", "database": "shop2", "readOnly": false, "tls": "verify",
            "allow": ["regex(.*)"] }))],
        "mysql": [my(&json!({ "tls": "verify" })), my(&json!({ "name": "maria", "client": "mariadb", "readOnly": false,
            "tls": "verify", "allow": ["select ..."] }))],
    } }));
    let running = run(&world.env, options(&["shop", "rw"], &["crm", "maria"]), |host| {
        host.limits.opening_ms = 600_000;
    });
    ready(&running).await;
    let err = running.err.text();
    let lines = rows(&err);
    let star = "pg WARN shop allow[1]: \"*\" matches one value here (a number or a quoted string); write \\* for the SQL \
                star";
    assert!(lines.iter().any(|line| line == star), "{lines:?}");
    assert_eq!(err.matches("matches one value here").count(), 1);
    assert_eq!(
        logged(&world, "target_opening"),
        [
            "shop agent_ro@db.internal:5433/shop, read-only, TLS prefer",
            "rw agent_ro@db.internal:5433/shop2, read-write, TLS verify",
            "crm agent_ro@db.internal:3306/crm, read-only, TLS verify",
            "maria agent_ro@db.internal:3306/crm, read-write, TLS verify",
        ]
    );
    assert!(!err.contains("OPENING"), "{err}");
    for wanted in ["pg UP shop shop stand-in 3 rules", "my UP maria 1 rule"] {
        assert!(lines.iter().any(|line| line == wanted), "{wanted}: {lines:?}");
    }
    // The version of each server, and `--version` before it for each mysql target.
    let at_open = starts(&world);
    assert_eq!(at_open, 6);
    let env = agent(&world);
    let replies = std::sync::Mutex::new(Vec::new());
    let ask = |tool: &'static str, target: &str, query: Value, limit: Option<u64>| {
        let mut input = json!({ "target": target, "query": query });
        if let Some(limit) = limit {
            input["timeout_seconds"] = limit.into();
        }
        let (env, replies) = (&env, &replies);
        async move {
            let got = call(env, tool, input).await;
            replies.lock().expect("a lock").push(got.1.clone());
            got
        }
    };

    let statement = "SELECT * FROM orders WHERE id = 5;";
    let (is_error, shop) = ask("postgres_query", "shop", statement.into(), None).await;
    assert!(!is_error, "{shop}");
    assert!(shop.contains("client psql\n"), "{shop}");
    let mut wanted = psql_words("5433", "shop", "59000", true);
    wanted.push(statement.to_owned());
    assert_eq!(words(&shop), wanted);
    let pg_keys = [
        "PATH",
        "HOME",
        "LANG",
        "LC_ALL",
        "TMPDIR",
        "PGPASSWORD",
        "PGCONNECT_TIMEOUT",
        "PGAPPNAME",
        "PGOPTIONS",
        "PGSSLMODE",
        "PGSSLROOTCERT",
    ];
    assert!(
        names(&shop).iter().all(|name| pg_keys.contains(name)),
        "{:?}",
        names(&shop)
    );
    let got = ["PGPASSWORD", "PGCONNECT_TIMEOUT", "PGAPPNAME", "PGOPTIONS", "PGSSLMODE"].map(|name| var(&shop, name));
    let options = "-c default_transaction_read_only=on -c standard_conforming_strings=on";
    assert_eq!(got, ["[hidden]", "10", "ksproxy", options, "prefer"].map(Some));
    assert_eq!(var(&shop, "PGSSLROOTCERT"), None);

    let rw = ask("postgres_query", "rw", "delete from t".into(), Some(7)).await.1;
    assert_eq!(var(&rw, "PGOPTIONS"), Some("-c standard_conforming_strings=on"));
    assert_eq!(
        [var(&rw, "PGSSLMODE"), var(&rw, "PGSSLROOTCERT")],
        [Some("verify-full"), Some("system")]
    );
    let mut wanted = psql_words("5433", "shop2", "6000", false);
    wanted.push("delete from t".to_owned());
    assert_eq!(words(&rw), wanted);

    let query = "select `Name` from people where note = 'a -- b'";
    let crm = ask("mysql_query", "crm", query.into(), None).await.1;
    assert!(crm.contains("client mysql\n"), "{crm}");
    let execute = format!("--execute={query}");
    assert_eq!(
        words(&crm),
        [
            "--no-defaults",
            "--batch",
            "--quick",
            "--default-character-set=utf8mb4",
            "--local-infile=0",
            "--connect-timeout=10",
            "--host=db.internal",
            "--port=3306",
            "--database=crm",
            "--user=agent_ro",
            "--ssl-mode=VERIFY_IDENTITY",
            "--init-command=SET SESSION sql_select_limit=1000; SET SESSION TRANSACTION READ ONLY",
            &execute
        ]
    );
    assert_eq!(var(&crm, "MYSQL_PWD"), Some("[hidden]"));
    let login = var(&crm, "MYSQL_TEST_LOGIN_FILE").expect("a login file");
    assert!(
        login.starts_with("<ksproxy>/run/cmd-") && login.ends_with("/no-login-file.cnf"),
        "{login}"
    );
    assert_eq!(std::fs::read_dir(world.state("run")).expect("the folder").count(), 0);
    let my_keys = [
        "PATH",
        "HOME",
        "LANG",
        "LC_ALL",
        "TMPDIR",
        "MYSQL_PWD",
        "MYSQL_TEST_LOGIN_FILE",
    ];
    assert!(
        names(&crm).iter().all(|name| my_keys.contains(name)),
        "{:?}",
        names(&crm)
    );
    let maria = ask("mysql_query", "maria", "select 1".into(), None).await.1;
    assert!(maria.contains("client mariadb\n"), "{maria}");
    let got = words(&maria);
    assert_eq!(got[got.len() - 2], "--init-command=SET SESSION sql_select_limit=1000");
    assert_eq!(got[got.len() - 4..got.len() - 2], ["--ssl", "--ssl-verify-server-cert"]);
    assert_eq!(starts(&world), at_open + 4);

    let fixed = fixed();
    for (query, short) in pairs(&fixed["PG_FIXED"]) {
        let (is_error, text) = ask("postgres_query", "shop", query.as_str().into(), None).await;
        assert!(
            is_error && text.starts_with("REFUSED (postgres shop): "),
            "{query}: {text}"
        );
        assert!(
            ask("postgres_query", "rw", query.as_str().into(), None).await.0,
            "{query} {short}"
        );
    }
    for (query, _) in pairs(&fixed["MY_FIXED"]) {
        let text = ask("mysql_query", "crm", query.as_str().into(), None).await.1;
        assert!(text.starts_with("REFUSED (mysql crm): "), "{query}: {text}");
    }
    for (tool, target, query, why) in [
        (
            "postgres_query",
            "shop",
            "select 1; drop table t",
            "only one statement is allowed: \";\" may only end it",
        ),
        (
            "postgres_query",
            "shop",
            "\\! id",
            "a backslash is not allowed outside a quoted string: the database client reads it as its own command",
        ),
        (
            "postgres_query",
            "shop",
            "select E'\\x41'",
            "an escape string (E'...') is not allowed: write a plain quoted string",
        ),
        (
            "postgres_query",
            "shop",
            "delete from orders",
            "\"delete\" can change data or the schema, and this target is read-only",
        ),
        (
            "mysql_query",
            "crm",
            "system id",
            "\"system\" is a command of the mysql client, not SQL",
        ),
        (
            "mysql_query",
            "crm",
            "select 'a\\' or 1 -- '",
            "a backslash inside a quoted text is not allowed: mysql reads it as an escape",
        ),
        (
            "postgres_query",
            "shop",
            "select '\\''; delete from orders; -- '",
            "a backslash inside a quoted text is not allowed: postgres reads it as an escape when \
             standard_conforming_strings is off",
        ),
        (
            "mysql_query",
            "maria",
            "show tables",
            "not on the allowlist for this target. Allowed: select ...",
        ),
    ] {
        let kind = tool.split('_').next().unwrap_or_default();
        assert_eq!(
            ask(tool, target, query.into(), None).await.1,
            format!("REFUSED ({kind} {target}): {why}")
        );
    }
    assert_eq!(starts(&world), at_open + 4, "no refused statement started a client");

    let began = std::time::Instant::now();
    let flood = ask("postgres_query", "shop", "select flood from t".into(), Some(60))
        .await
        .1;
    assert!(
        began.elapsed() < std::time::Duration::from_secs(30),
        "stopped at the output limit"
    );
    let start = "exit code: null\n[stdout cut at 256 KiB: the rest was left out]\nnarrow it: fewer columns, a WHERE and \
                 a LIMIT, or count(*) first\n--- stdout ---\nyyyy";
    assert!(flood.starts_with(start), "{}", &flood[..flood.len().min(300)]);
    for (tool, target) in [("postgres_query", "shop"), ("mysql_query", "crm")] {
        let slow = ask(tool, target, "select slow from t".into(), Some(1)).await.1;
        assert_eq!(slow, "timed out after 1s");
    }
    assert_eq!(
        ask("postgres_query", "shop", "select * from fail".into(), None).await,
        (
            true,
            "exit code: 1\n--- stderr ---\nERROR:  relation \"fail\" does not exist".to_owned()
        )
    );
    assert_eq!(
        ask("postgres_query", "shop", json!(["select 1"]), None).await.1,
        "invalid arguments: command must be a string"
    );

    let notes = std::fs::read_to_string(world.state("session/AGENT.md")).expect("the notes");
    for part in [
        "- `postgres_query { target, query, timeout_seconds? }`",
        "### PostgreSQL target `shop` - shop stand-in",
        "### MySQL target `maria`",
    ] {
        assert!(notes.contains(part), "{part}: {notes}");
    }
    let session = world.session().expect("a session");
    let recorded = session["targets"].as_array().expect("targets");
    let of = |name: &str| recorded.iter().find(|t| t["name"] == name).expect("recorded");
    assert_eq!(
        of("shop"),
        &json!({
            "kind": "postgres", "name": "shop", "host": "db.internal", "port": 5433, "database": "shop",
            "user": "agent_ro", "passwordEnv": PG_VAR, "readOnly": true, "tls": "prefer", "caFile": null,
            "description": "shop stand-in", "allow": pg(&json!({}))["allow"], "program": psql, "state": "up",
        })
    );
    assert_eq!(of("maria")["family"], "mariadb");
    until("the live lines", || {
        rows(&running.out.text())
            .iter()
            .any(|line| line.starts_with("my crm DENIED"))
    })
    .await;
    let out = running.out.text();
    let files = session_files(&world);
    stop(running).await;

    let calls: Vec<Value> = world
        .log()
        .into_iter()
        .filter(|e| e["event"] == "call" && (e["tool"] == "postgres_query" || e["tool"] == "mysql_query"))
        .collect();
    assert_eq!(calls[0]["query"], statement);
    assert_eq!(calls[0]["ruleAt"], "allow[0]");
    let shorts: Vec<&str> = calls
        .iter()
        .filter(|e| e["decision"] == "refused" && e["tool"] == "mysql_query" && e["target"] == "crm")
        .filter_map(|e| e["short"].as_str())
        .collect();
    let expected: Vec<String> = pairs(&fixed["MY_FIXED"]).into_iter().map(|pair| pair.1).collect();
    assert_eq!(shorts[..expected.len()], expected);
    let mut everything = replies.lock().expect("a lock").clone();
    everything.extend([out, err, files]);
    everything.push(std::fs::read_to_string(world.state("logs/audit.log")).expect("the log"));
    for text in everything {
        for secret in [PG_SECRET, MY_SECRET] {
            assert!(
                !text.contains(secret),
                "the secret in: {}",
                &text[..text.len().min(300)]
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unlisted_statement_goes_to_the_reviewer_and_a_missing_client_skips_the_target() {
    let provider = Provider::start().await;
    let (world, _) = sql_world(&json!({
        "reviewers": { "r1": { "baseUrl": provider.base_url, "model": "m" } },
        "targets": {
            "postgres": [
                pg(&json!({ "allow": ["select 1"], "tls": "verify", "review": { "reviewer": "r1", "policy": "reads only" } })),
                pg(&json!({ "name": "unset", "passwordEnv": "SQL_TEST_NOT_SET" })),
            ],
            "mysql": [my(&json!({ "name": "gone", "client": "mariadb" }))],
        },
    }));
    std::fs::remove_file(world.folder.at("bin/mariadb")).expect("removed");
    let mut world = world;
    // PATH of this world only, so that no mariadb of the machine is found. Beside the stand-ins it holds what their
    // scripts may take from PATH: programs that /bin of a Mac has, which has no env, grep or sed there.
    let system = world.folder.at("system");
    std::fs::create_dir_all(&system).expect("made");
    for name in ["sh", "cat", "sleep"] {
        std::os::unix::fs::symlink(format!("/bin/{name}"), format!("{system}/{name}")).expect("a link");
    }
    let path = format!("{}:{system}", world.folder.at("bin"));
    world.env.insert("PATH".into(), path);
    let running = run(&world.env, options(&["shop", "unset"], &["gone"]), |_| {});
    ready(&running).await;
    let lines = rows(&running.err.text());
    for wanted in [
        "pg SKIPPED unset shop stand-in SQL_TEST_NOT_SET is not set",
        "my SKIPPED gone program mariadb was not found on PATH",
    ] {
        assert!(lines.iter().any(|line| line == wanted), "{wanted}: {lines:?}");
    }
    let env = agent(&world);
    let ask = async |query: &str| call(&env, "postgres_query", json!({ "target": "shop", "query": query })).await;
    let (is_error, reviewed) = ask("select 2 from t").await;
    assert!(!is_error, "{reviewed}");
    let request = provider.asked.lock().expect("a lock")[0].clone();
    let content = js::parse(request["messages"][1]["content"].as_str().expect("a text")).expect("JSON");
    assert_eq!(content["command"], json!(["select", "2", "from", "t"]));
    assert_eq!(words(&reviewed).last(), Some(&"select 2 from t"));
    assert_eq!(
        ask("select 'a b'").await.1,
        "REFUSED (postgres shop): not on the allowlist for this target. Allowed: select 1. It was not sent to the \
         reviewer: a word contains a space, a control character or a double quote."
    );
    let fixed = ask("select pg_ls_dir('.')").await.1;
    assert!(
        fixed.starts_with("REFUSED (postgres shop): the function pg_ls_dir "),
        "{fixed}"
    );
    assert_eq!(provider.count(), 1);
    assert_eq!(
        starts(&world),
        2,
        "the TLS check of shop at open, and the reviewed call"
    );
    stop(running).await;
    let review = world
        .log()
        .into_iter()
        .find(|e| e["tool"] == "postgres_query" && e["ruleAt"] == "review");
    assert_eq!(review.expect("an entry")["query"], "select 2 from t");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_statement_never_starts_a_client_and_never_reaches_the_reviewer() {
    let provider = Provider::start().await;
    let block = json!(["delete ...", "regex(.*secret.*)"]);
    let (world, _) = sql_world(&json!({
        "reviewers": { "r1": { "baseUrl": provider.base_url, "model": "m" } },
        "targets": {
            "postgres": [pg(&json!({ "readOnly": false, "allow": ["regex(.*)"], "block": block,
                "review": { "reviewer": "r1", "policy": "reads only" } }))],
            "mysql": [my(&json!({ "readOnly": false, "allow": ["select ...", "delete ..."], "block": block }))],
        },
    }));
    let running = run(&world.env, options(&["shop"], &["crm"]), |_| {});
    ready(&running).await;
    let warned = "my WARN crm allow[1]: this rule never allows anything: block[0] blocks every command it matches";
    let lines = rows(&running.err.text());
    assert!(lines.iter().any(|line| line == warned), "{lines:?}");
    let env = agent(&world);
    let at_open = starts(&world);
    for (tool, name, query, n, rule) in [
        ("postgres_query", "shop", "DELETE FROM orders", 0, "delete ..."),
        ("postgres_query", "shop", "select 'top secret'", 1, "regex(.*secret.*)"),
        ("mysql_query", "crm", "delete from t", 0, "delete ..."),
        ("mysql_query", "crm", "select secret from t", 1, "regex(.*secret.*)"),
    ] {
        let kind = tool.split('_').next().unwrap_or_default();
        let text = format!("REFUSED ({kind} {name}): blocked for this target by the rule block[{n}]: {rule}");
        assert_eq!(
            call(&env, tool, json!({ "target": name, "query": query })).await,
            (true, text)
        );
    }
    assert_eq!(starts(&world), at_open);
    assert_eq!(provider.count(), 0);
    assert!(
        !call(&env, "postgres_query", json!({ "target": "shop", "query": "select 1" }))
            .await
            .0
    );
    let listed = js::parse(&call(&env, "list_targets", json!({})).await.1).expect("JSON");
    assert!(js::stringify(&listed).contains(r#""block":["delete ...","regex(.*secret.*)"]"#));
    let notes = std::fs::read_to_string(world.state("session/AGENT.md")).expect("the notes");
    let line = "- Blocked statements: delete ...; regex(.*secret.*) (refused whatever is allowed, and never sent to a \
                reviewer)";
    assert_eq!(notes.matches(line).count(), 2, "{notes}");
    stop(running).await;
    let shorts: Vec<Value> = world
        .log()
        .into_iter()
        .filter(|e| e["event"] == "call" && e["decision"] == "refused")
        .map(|e| e["short"].clone())
        .collect();
    assert_eq!(shorts, vec![json!("blocked"); 4]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tls_check_that_fails_skips_the_target_with_the_reason_and_the_way_out() {
    let ca_world = fake::Folder::new();
    let ca = ca_world.at("db-ca.pem");
    let gone = ca_world.at("gone.pem");
    std::fs::write(&ca, "a made-up CA\n").expect("written");
    let bad = "bad-cert.example.com";
    let (world, _) = sql_world(&json!({ "targets": {
        "postgres": [
            pg(&json!({ "name": "good", "caFile": ca })),
            pg(&json!({ "name": "badcert", "host": bad, "tls": "verify" })),
            pg(&json!({ "name": "notls", "host": "no-tls.example.com", "tls": "require" })),
            pg(&json!({ "name": "oldpq", "host": "old-libpq.example.com", "tls": "verify" })),
            pg(&json!({ "name": "noca", "caFile": gone })),
            pg(&json!({ "name": "loose", "host": bad })),
        ],
        "mysql": [
            my(&json!({ "name": "mariareq", "client": "mariadb", "tls": "require" })),
            my(&json!({ "name": "mybad", "host": bad, "caFile": ca })),
            my(&json!({ "name": "here", "host": "localhost" })),
            my(&json!({ "name": "myloose", "host": bad })),
        ],
    } }));
    let pg_names = ["good", "badcert", "notls", "oldpq", "noca", "loose"];
    let running = run(
        &world.env,
        options(&pg_names, &["mariareq", "mybad", "here", "myloose"]),
        |_| {},
    );
    ready(&running).await;
    let err = running.err.text();
    let lines = rows(&err);
    for wanted in [
        "pg UP good shop stand-in 3 rules",
        "pg UP loose shop stand-in 3 rules",
        "my UP here 1 rule",
        "my UP myloose 1 rule",
    ] {
        assert!(lines.iter().any(|line| line == wanted), "{wanted}: {lines:?}");
    }
    let opening = logged(&world, "target_opening");
    for wanted in [
        "good agent_ro@db.internal:5433/shop, read-only, TLS verify with caFile".to_owned(),
        "here agent_ro@localhost:3306/crm, read-only, TLS prefer".to_owned(),
        format!("loose agent_ro@{bad}:5433/shop, read-only, TLS prefer"),
        format!("myloose agent_ro@{bad}:3306/crm, read-only, TLS prefer"),
    ] {
        assert!(opening.contains(&wanted), "{wanted}: {opening:?}");
    }
    let texts = fixed()["TLS_TEXT"].clone();
    let text = |name: &str| texts[name].as_str().expect("a text").to_owned();
    let no_ca = format!("caFile {gone} is not a file that can be read");
    for (label, name, reason, way) in [
        ("pg", "badcert", text("CERT"), Some(text("SYSTEM_WAY"))),
        ("pg", "notls", text("NO_TLS"), Some(text("NONE_WAY_require"))),
        ("pg", "oldpq", text("OLD_PSQL"), Some(text("OLD_WAY"))),
        ("pg", "noca", no_ca, None),
        ("my", "mariareq", text("MARIADB_REQUIRE"), Some(text("MARIADB_WAY"))),
        ("my", "mybad", text("CERT"), Some(text("CA_WAY"))),
    ] {
        let start = format!("{label} SKIPPED {name} ");
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with(&start) && line.ends_with(&reason)),
            "{name} {reason}: {lines:?}"
        );
        if let Some(way) = way {
            let said = format!("{label} {name} {way}");
            assert!(lines.contains(&said), "{said}: {lines:?}");
        }
    }
    let env = agent(&world);
    let ask = async |tool: &str, name: &str| call(&env, tool, json!({ "target": name, "query": "select 1" })).await;
    let good = ask("postgres_query", "good").await.1;
    assert_eq!(
        [var(&good, "PGSSLMODE"), var(&good, "PGSSLROOTCERT")],
        [Some("verify-full"), Some(ca.as_str())]
    );
    let loose = ask("postgres_query", "loose").await.1;
    assert_eq!(
        [var(&loose, "PGSSLMODE"), var(&loose, "PGSSLROOTCERT")],
        [Some("prefer"), None]
    );
    for name in ["here", "myloose"] {
        let answer = ask("mysql_query", name).await.1;
        assert!(!words(&answer).iter().any(|word| word.starts_with("--ssl")), "{answer}");
    }
    assert!(ask("postgres_query", "badcert").await.0);
    stop(running).await;
    for secret in [PG_SECRET, MY_SECRET] {
        assert!(!err.contains(secret));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_does_not_hold_read_only_warns_the_owner_and_never_the_agent() {
    let not_held = "this server does not hold read-only: use an account that may only read";
    let (world, _) = sql_world(&json!({ "targets": {
        "postgres": [
            pg(&json!({ "name": "crate", "host": "cratedb.internal" })),
            pg(&json!({ "name": "plain", "host": "postgres.internal" })),
            pg(&json!({ "name": "quest", "host": "questdb.internal", "readOnly": false })),
        ],
        "mysql": [my(&json!({ "name": "ti", "host": "tidb.internal" })), my(&json!({ "name": "maria", "host": "mariadb-srv.internal" }))],
    } }));
    let running = run(
        &world.env,
        options(&["crate", "plain", "quest"], &["ti", "maria"]),
        |_| {},
    );
    ready(&running).await;
    let err = running.err.text();
    let lines = rows(&err);
    for wanted in [format!("pg WARN crate {not_held}"), format!("my WARN ti {not_held}")] {
        assert!(lines.contains(&wanted), "{wanted}: {lines:?}");
    }
    assert_eq!(err.matches("does not hold read-only").count(), 2);
    for line in err.lines().filter(|line| line.contains(not_held)) {
        for part in ["internal", "agent_ro", "5433", "3306"] {
            assert!(!line.contains(part), "{line}");
        }
    }
    let env = agent(&world);
    let listed = call(&env, "list_targets", json!({})).await.1;
    let notes = std::fs::read_to_string(world.state("session/AGENT.md")).expect("the notes");
    let answer = call(&env, "mysql_query", json!({ "target": "ti", "query": "select 1" }))
        .await
        .1;
    for text in [&listed, &notes] {
        let lower = text.to_ascii_lowercase();
        for part in ["hold read-only", "cratedb", "tidb"] {
            assert!(!lower.contains(part), "{text}");
        }
    }
    assert!(
        answer.starts_with("exit code: 0") && !answer.contains("hold read-only"),
        "{answer}"
    );
    let limited = json!({ "target": "ti", "query": "select 1", "timeout_seconds": 30 });
    let limited = call(&env, "mysql_query", limited).await.1;
    let got = words(&limited);
    assert_eq!(
        got[got.len() - 2],
        "--init-command=SET SESSION sql_select_limit=1000; SET SESSION max_execution_time=CAST(IF(@@max_execution_time=0,\
         30000,LEAST(@@max_execution_time,30000)) AS UNSIGNED); SET SESSION TRANSACTION READ ONLY"
    );
    let maria = call(&env, "mysql_query", json!({ "target": "maria", "query": "select 1" }))
        .await
        .1;
    let got = words(&maria);
    assert_eq!(
        got[got.len() - 2],
        "--init-command=SET SESSION sql_select_limit=1000; SET SESSION max_statement_time=IF(@@max_statement_time=0,60,\
         LEAST(@@max_statement_time,60)); SET SESSION TRANSACTION READ ONLY"
    );
    stop(running).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs Node: KSPROXY_NODE"]
async fn a_session_with_postgres_and_mysql_targets_is_that_of_node() {
    let side = || {
        sql_world(&json!({ "targets": {
            "postgres": [pg(&json!({})), pg(&json!({ "name": "notls", "host": "no-tls.example.com", "tls": "require" }))],
            "mysql": [
                my(&json!({ "allow": ["select ..."] })),
                my(&json!({ "name": "ti", "host": "tidb.internal", "tls": "verify" })),
                my(&json!({ "name": "unset", "passwordEnv": "SQL_TEST_NOT_SET" })),
            ],
        } }))
        .0
    };
    let (ours, theirs) = (side(), side());
    let call = |kind: &'static str, name: &str, query: &str| Call {
        kind,
        name: name.to_owned(),
        input: json!({ "query": query }),
    };
    let script = Script {
        format: None,
        calls: vec![
            call("mysql", "crm", "select fail from t"),
            call("mysql", "crm", "delete from t"),
            call("postgres", "shop", "copy orders to program"),
        ],
        reconnects: ["shop", "crm", "notls"].map(str::to_owned).into(),
        stop: Signal::Interrupt,
    };
    compare(&ours, &theirs, &script).await;
}

// What open keeps for the calls (`extras.caBundle`): the bundle of the extra CAs.
#[tokio::test(flavor = "multi_thread")]
async fn the_bundle_of_the_extra_cas_that_open_keeps_reaches_every_call() {
    let cases = js::parse(include_str!("../../base/tests/certificates/cases.json")).expect("JSON");
    let pem = cases
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|case| case["result"][0]["pem"].as_str())
        .expect("a certificate")
        .to_owned();
    let folder = fake::Folder::new();
    let ca = folder.at("ca.pem");
    std::fs::write(&ca, &pem).expect("written");
    let (world, _) = sql_world(&json!({ "targets": {
        "postgres": [
            pg(&json!({ "tls": "verify" })),
            pg(&json!({ "name": "far", "tls": "verify", "tunnel": { "host": "bastion1" } })),
        ],
        "mysql": [my(&json!({ "tls": "verify" }))],
    } }));
    let flag = ksp_base::trust::CaFile {
        written: ca.clone(),
        path: ca.clone(),
    };
    let running = run(&world.env, options(&["shop", "far"], &["crm"]), |host| {
        host.extra_ca_files = vec![flag];
    });
    ready(&running).await;
    let env = agent(&world);
    let ask = async |tool: &str, name: &str| call(&env, tool, json!({ "target": name, "query": "select 1" })).await.1;
    for name in ["shop", "far"] {
        let answer = ask("postgres_query", name).await;
        let root = var(&answer, "PGSSLROOTCERT").unwrap_or_default();
        assert!(root.ends_with(".pem"), "{name}: {answer}");
        let root = root.replace("<ksproxy>", &world.state(""));
        let text = std::fs::read_to_string(&root).unwrap_or_default();
        assert!(text.contains(&pem), "{name}: {root}");
    }
    let answer = ask("mysql_query", "crm").await;
    assert!(
        words(&answer)
            .iter()
            .any(|word| word.starts_with("--ssl-ca=") && word.ends_with(".pem")),
        "{answer}"
    );
    stop(running).await;
}
