//! The made-up psql, mysql and mariadb of test/fixtures, as scripts, and a world whose PATH finds them.

#![allow(dead_code)]

use ksp_base::js;
use serde_json::{Value, json};

use crate::kinds::inventory;
use crate::session::World;

pub const PG_SECRET: &str = "pg-S3CR3T-71c3aa-unmistakable";
pub const MY_SECRET: &str = "my-S3CR3T-0d94f2-unmistakable";
pub const PG_VAR: &str = "SQL_TEST_PG_PASSWORD";
pub const MY_VAR: &str = "SQL_TEST_MY_PASSWORD";

// The report of a run: the name of the client, each word and each variable it got.
// What a Mac has only in /usr/bin is named from there: a test may give PATH nothing but the stand-ins and /bin.
const REPORT: &str = r#"printf 'client %s\n' "$name"
for word; do printf 'ARG %s\n' "$word"; done
/usr/bin/env | /usr/bin/grep -vE '^(PWD|SHLVL|OLDPWD|_)=' | /usr/bin/sed 's/^/ENV /'"#;

const PSQL: &str = r#"#!/bin/sh
name=psql
echo "psql $$" >> 'STARTS'
statement= host= before=
for word; do
  case "$before" in --command) statement=$word ;; --host) host=$word ;; esac
  before=$word
done
failed() { printf 'psql: error: connection to server at "%s" (192.0.2.10), port 5432 failed: %s\n' "$host" "$1" >&2; exit 2; }
case "$PGSSLMODE" in require|verify-full)
  case "$host" in no-tls*) failed 'server does not support SSL, but SSL was required' ;; esac
  if [ "$PGSSLMODE" = verify-full ]; then
    case "$host" in
      old-libpq*) [ "$PGSSLROOTCERT" != system ] || failed 'root certificate file "system" does not exist
Either provide the file or change sslmode to disable server certificate verification.' ;;
      bad-cert*) failed 'SSL error: certificate verify failed' ;;
    esac
  fi ;;
esac
if [ "$statement" = 'select version()' ]; then
  case "$host" in
    cratedb*) echo 'version'; echo 'CrateDB 6.5.0 (built 1a2b3c4/NA, Linux 6.1.0 amd64, OpenJDK 64-Bit Server VM 21.0.5+11)'; exit 0 ;;
    questdb*) echo 'version'; echo 'PostgreSQL 12.3, compiled by Visual C++ build 1914, 64-bit, QuestDB'; exit 0 ;;
    postgres*) echo 'version'; echo 'PostgreSQL 17.2 on x86_64-pc-linux-gnu, compiled by gcc, 64-bit'; exit 0 ;;
  esac
fi
case "$statement" in
  *slow*) exec sleep 60 ;;
  *flood*) exec /usr/bin/yes yyyyyyyyyyyyyyyy ;;
  *fail*) echo 'ERROR:  relation "fail" does not exist' >&2; exit 1 ;;
esac
REPORT
"#;

const MYSQL: &str = r#"#!/bin/sh
name=$(/usr/bin/basename "$0")
echo "$name $$" >> 'STARTS'
case "$name" in *mariadb*) mariadb=1 ;; *) mariadb= ;; esac
statement= host= foreign= verifies= requires=
for word; do
  case "$word" in
    --version)
      if [ -n "$mariadb" ]; then echo "$name  Ver 15.1 Distrib 10.11.19-MariaDB, for debian-linux-gnu (x86_64) using  EditLine wrapper"
      else echo "$name  Ver 8.4.3 for Linux on x86_64 (MySQL Community Server - GPL)"; fi
      exit 0 ;;
    --execute=*) statement=${word#--execute=} ;;
    --host=*) host=${word#--host=} ;;
  esac
  case "$word" in
    --ssl-mode=*) [ -z "$mariadb" ] || foreign=${foreign:-$word} ;;
    --ssl|--ssl-verify-server-cert) [ -n "$mariadb" ] || foreign=${foreign:-$word} ;;
  esac
  case "$word" in
    --ssl-verify-server-cert) [ -z "$mariadb" ] || verifies=1 ;;
    --ssl-mode=VERIFY_IDENTITY) [ -n "$mariadb" ] || verifies=1 ;;
    --ssl-mode=REQUIRED) [ -n "$mariadb" ] || requires=1 ;;
  esac
done
[ -z "$verifies" ] || requires=1
if [ -n "$foreign" ]; then
  echo "$name: unknown option '$foreign'" >&2; exit 2
fi
case "$host" in
  no-tls*) [ -z "$requires" ] || { echo 'ERROR 2026 (HY000): TLS/SSL error: SSL is required, but the server does not support it' >&2; exit 1; } ;;
  bad-cert*)
    if [ -n "$verifies" ]; then
      if [ -n "$mariadb" ]; then echo 'ERROR 2026 (HY000): TLS/SSL error: unable to get local issuer certificate' >&2
      else echo 'ERROR 2026 (HY000): SSL connection error: error:0A000086:SSL routines::certificate verify failed' >&2; fi
      exit 1
    fi ;;
esac
if [ "$statement" = 'select version()' ]; then
  case "$host" in
    tidb*) echo 'version()'; echo '8.0.11-TiDB-v8.5.0'; exit 0 ;;
    vitess*) echo 'version()'; echo '8.4.6-Vitess'; exit 0 ;;
    mariadb-srv*) echo 'version()'; echo '11.4.2-MariaDB-ubu2404'; exit 0 ;;
    mysql-srv*) echo 'version()'; echo '8.4.3'; exit 0 ;;
  esac
fi
case "$statement" in
  *slow*) exec sleep 60 ;;
  *flood*) exec /usr/bin/yes yyyyyyyyyyyyyyyy ;;
  *fail*) echo "ERROR 1146 (42S02): Table 'crm.fail' doesn't exist" >&2; exit 1 ;;
esac
REPORT
"#;

/// A world with these targets; PATH finds the made-up mysql and mariadb, `KSPROXY_PSQL` names the made-up psql.
pub fn sql_world(all: &Value) -> (World, String) {
    let mut world = World::new(&json!({ "targets": {} }));
    inventory(&world, all);
    let starts = world.folder.at("sql-starts.log");
    let script = |text: &str| text.replace("REPORT", REPORT).replace("STARTS", &starts);
    let bin = world.folder.at("bin");
    std::fs::create_dir_all(&bin).expect("made");
    let psql = world.folder.script("bin/psql", &script(PSQL));
    world.folder.script("bin/mysql", &script(MYSQL));
    world.folder.script("bin/mariadb", &script(MYSQL));
    let path = format!("{bin}:{}", world.env.get("PATH").cloned().unwrap_or_default());
    for (name, value) in [
        ("PATH", path.as_str()),
        ("KSPROXY_PSQL", psql.as_str()),
        (PG_VAR, PG_SECRET),
        (MY_VAR, MY_SECRET),
    ] {
        world.env.insert(name.to_owned(), value.to_owned());
    }
    (world, psql)
}

pub fn starts(world: &World) -> usize {
    world.folder.read("sql-starts.log").lines().count()
}

/// The words a client said it got.
pub fn words(answer: &str) -> Vec<&str> {
    answer.lines().filter_map(|line| line.strip_prefix("ARG ")).collect()
}

/// A variable a client said it got.
pub fn var<'a>(answer: &'a str, name: &str) -> Option<&'a str> {
    let start = format!("ENV {name}=");
    answer.lines().find_map(|line| line.strip_prefix(start.as_str()))
}

/// The names of the variables a client said it got.
pub fn names(answer: &str) -> Vec<&str> {
    answer
        .lines()
        .filter_map(|line| line.strip_prefix("ENV ")?.split_once('=').map(|(name, _)| name))
        .collect()
}

pub fn pg(extra: &Value) -> Value {
    with(
        json!({
            "name": "shop", "host": "db.internal", "port": 5433, "database": "shop", "user": "agent_ro",
            "passwordEnv": PG_VAR, "description": "shop stand-in",
            "allow": ["select \\* from orders where id = *", "select * from orders", "regex(.*)"],
        }),
        extra,
    )
}

pub fn my(extra: &Value) -> Value {
    with(
        json!({ "name": "crm", "host": "db.internal", "database": "crm", "user": "agent_ro", "passwordEnv": MY_VAR,
            "allow": ["regex(.*)"] }),
        extra,
    )
}

fn with(mut target: Value, extra: &Value) -> Value {
    for (key, value) in extra.as_object().into_iter().flatten() {
        target[key] = value.clone();
    }
    target
}

/// The fixed statements and TLS texts of test/sql-fixed.js.
pub fn fixed() -> Value {
    js::parse(include_str!("../data/sql-fixed.json")).expect("JSON")
}
