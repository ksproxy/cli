//! test/sql-dialects.test.js: the dialects cql, tsql and oracle of the reader, by the reader alone. The texts of its
//! fixtures are recorded answers (answers_sql.rs); here stands what those do not hold: the place of a refusal, the lists
//! for the kinds, and what a rule matches. Its texts made at random are those of random_reader.rs.

use ksp_base::allowlist::AllowError;
use ksp_base::js;
use ksp_sql::engines::sql::{
    CAPITALS_WARNING, CQLSH_LINE_WORDS, Dialect, NUMBER_NAME_WARNING, ORACLE_LINE_BYTES, ORACLE_SERVER_STARTS,
    SQLCMD_COMMANDS, TSQL_STATEMENT_PAIRS, TSQL_STATEMENT_WORDS, first_in_brackets, for_update_at, inline_routine_at,
    match_statement_rule, named_statement_words, pattern_capitals, pattern_number_name, plain_name, read_statement,
    sequence_next_at, split_rule, sql_block_rule_warnings, sql_rule_warnings, tsql_statements_at, value_length,
};

const ID: &str = "123e4567-e89b-12d3-a456-426655440000";
const NEW: [Dialect; 3] = [Dialect::Cql, Dialect::Tsql, Dialect::Oracle];

fn words(text: &str, dialect: Dialect) -> Vec<String> {
    read_statement(text, dialect).unwrap_or_else(|e| panic!("{dialect:?} {text:?}: {}", e.message))
}

fn refusal(text: &str, dialect: Dialect) -> AllowError {
    match read_statement(text, dialect) {
        Ok(words) => panic!("{dialect:?} {text:?} is read: {words:?}"),
        Err(error) => error,
    }
}

fn refused(text: &str, dialect: Dialect, short: &str, message: &str, at: Option<usize>) {
    let error = refusal(text, dialect);
    assert_eq!(
        (error.short.as_str(), error.message.as_str(), error.at),
        (short, message, at),
        "{dialect:?} {text:?}"
    );
}

fn allows(dialect: Dialect, rule: &str, text: &str) -> bool {
    match_statement_rule(&words(text, dialect), rule, dialect).expect(rule)
}

/// Whether a `*` for the value of a column takes the text.
fn by_id(dialect: Dialect, value: &str) -> bool {
    allows(
        dialect,
        "select \\* from t where id = *",
        &format!("select * from t where id = {value}"),
    )
}

fn starts_with(words: &[String], start: &[&str]) -> bool {
    start
        .iter()
        .enumerate()
        .all(|(i, word)| words.get(i).is_some_and(|w| w == word))
}

#[test]
fn cql_the_texts_of_its_refusals_with_their_place() {
    let cql = Dialect::Cql;
    let comment = "a comment is not allowed in a cql statement";
    refused("select 1 // x", cql, "comment", comment, Some(9));
    let open = "the quote $$ is not closed";
    refused("select $$a", cql, "unterminated quote", open, Some(7));
    let prefixed = "a prefixed string (a$$...) is not allowed: write a plain quoted string";
    refused("select a$$b$$", cql, "prefixed string", prefixed, Some(7));
    let touches = |shown: &str| {
        format!(
            "a number that touches a word is not allowed ({shown}): write a space after the number, or, when it is a name, quote it with \"...\""
        )
    };
    let short = "number touches a word";
    refused("select a from 2fa", cql, short, &touches("2fa"), Some(14));
    let shown = touches("d3-a456-426655440000and");
    refused(&format!("select {ID}and"), cql, short, &shown, Some(7));
    let sign = "a \"-\" right before a uuid is not allowed: the server may read the sign and the first digits as one number; write a space between them";
    refused(&format!("select -{ID}"), cql, "sign touches a uuid", sign, Some(8));
}

#[test]
fn a_statement_of_the_new_dialects_is_one_line_inside_a_quoted_text_too() {
    for (dialect, name) in NEW.into_iter().zip(["a cql", "a tsql", "an oracle"]) {
        let message = format!("{name} statement is one line: write it without a line break");
        for ch in ['\n', '\r', '\u{2028}', '\u{2029}'] {
            refused(&format!("select 'a{ch}b'"), dialect, "line break", &message, Some(9));
        }
        // The place is in UTF-16 units.
        refused("select '\u{1f600}\n'", dialect, "line break", &message, Some(10));
        for text in ["select 1\n", "\nselect 1", "select\r\n1", "select 1;\n"] {
            assert_eq!(refusal(text, dialect).short, "line break", "{text:?}");
        }
        for ch in ['\u{b}', '\u{c}', '\u{85}'] {
            assert_eq!(refusal(&format!("select 'a{ch}b'"), dialect).short, "control character");
        }
        for text in [
            "\u{feff}select 1",
            "re\u{17f}et",
            "select 1\u{2028}",
            "\u{3000}select 1",
        ] {
            assert_eq!(refusal(text, dialect).short, "character not allowed", "{text:?}");
        }
    }
}

#[test]
fn cql_the_words_that_cqlsh_takes_as_its_own_command() {
    let list = "help ? consistency serial describe desc show source capture login debug tracing expand paging exit quit clear cls history";
    assert_eq!(CQLSH_LINE_WORDS.join(" "), list);
    for word in CQLSH_LINE_WORDS {
        let text = format!("{} x;", js::upper(word));
        assert_eq!(words(&text, Dialect::Cql), [word, "x"]);
    }
}

#[test]
fn cql_a_star_takes_one_text_number_blob_or_uuid_never_a_name() {
    let cql = Dialect::Cql;
    let upper = js::upper(ID);
    for value in ["5", "-1.5", "'a b'", "$$a b$$", "$$$$", "0x00ff", "0x", ID, &upper] {
        assert!(by_id(cql, value), "{value}");
    }
    let spaced = format!("- {ID}");
    for value in ["a", "\"a\"", "null", "1e5", "1h", "? ", "[1]", "(1)", &spaced] {
        assert!(!by_id(cql, value), "{value}");
    }
    let blob = ["0x00ff".to_owned()];
    assert_eq!(value_length(&blob, 0, cql), 1);
    for other in [Dialect::Postgres, Dialect::Tsql, Dialect::Oracle] {
        assert_eq!(value_length(&blob, 0, other), 0, "a blob is a value only in cql");
    }
    let text = words("select a from t where b = 0x01", cql);
    let named = named_statement_words(&text, "select a from t where b = *", cql, 0).expect("a rule");
    assert_eq!(named.expect("a match").last(), Some(&false));
    let rule = format!("select a from t where id = {ID}");
    assert!(allows(cql, &rule, &format!("select a from t where id = {upper}")));
    assert!(!allows(cql, "select $$A$$ ...", "select $$a$$ from t"));
    let warnings = sql_rule_warnings(&["select * from *".to_owned()], cql).expect("a rule");
    assert_eq!(warnings.len(), 2);
    assert_eq!(plain_name("\"My\"\"Table\""), "my\"table");
}

/// Each source, and whether the warning says so.
fn patterns(dialect: Dialect, of: fn(&str, Dialect) -> bool, no: &[&str], yes: &[&str]) {
    for source in no {
        assert!(!of(source, dialect), "{source}");
    }
    for source in yes {
        assert!(of(source, dialect), "{source}");
    }
}

#[test]
fn cql_the_warnings_of_a_pattern_know_its_quotes_its_uuids_and_its_numbers() {
    let cql = Dialect::Cql;
    patterns(
        cql,
        pattern_capitals,
        &[
            "'Abc'",
            "\"Abc\"",
            r"\$\$Abc\$\$",
            r"\$\$a\$Abc\$\$",
            r"\$\$a'\$\$ , 'Abc'",
        ],
        &["Abc", r"\$\$a\$\$ Abc", r"\$Abc", "`Abc`", r"\\\$\$a\$\$ B"],
    );
    let (after, group, before) = (format!("id = {ID}.*"), format!("({ID}|x)"), format!("{ID} 2fa"));
    patterns(
        cql,
        pattern_number_name,
        &[
            ID,
            &after,
            &group,
            r"\$\$2fa\$\$",
            "'2fa'",
            "\"2fa\"",
            "1h30m",
            "0x00ff",
            "1e5",
            "[0-9a-f]+",
        ],
        &["2fa", "2024_sales", "1hour", r"\$\$a\$\$ 2fa", &before],
    );
    let rules = ["regex(.*DROP.*)".to_owned(), "regex(.* 2fa)".to_owned()];
    assert_eq!(
        sql_block_rule_warnings(&rules, cql).expect("rules"),
        [
            format!("block[0]: {CAPITALS_WARNING}"),
            format!("block[1]: {NUMBER_NAME_WARNING}")
        ]
    );
}

#[test]
fn a_backslash_in_a_quoted_text_is_a_plain_character_in_the_new_dialects() {
    let message = "a backslash is not allowed outside a quoted string: the database client reads it as its own command";
    for dialect in NEW {
        for text in [r"'DOMAIN\user'", r"'\'", r"'\\'", r"'\'''", r#""a\b""#] {
            assert_eq!(words(&format!("select {text}"), dialect), ["select", text]);
        }
        for text in [r"select 1 \", r"select a\b", r"select 'a' \", r"\! id"] {
            assert_eq!(refusal(text, dialect).message, message);
        }
        assert!(allows(dialect, r"select 'a\*b' , *", r"select 'a\*b', 1"));
    }
    assert_eq!(refusal(r"select 'a\b'", Dialect::Sqlite).short, "backslash");
}

#[test]
fn tsql_the_texts_of_its_refusals_with_their_place() {
    let tsql = Dialect::Tsql;
    let comment = "a comment is not allowed in a tsql statement";
    refused("select 1 /* a", tsql, "comment", comment, Some(9));
    let line = "a tsql statement is one line: write it without a line break";
    refused("select 1\n, 2", tsql, "line break", line, Some(8));
    assert_eq!(refusal("select 'a\\\nb'", tsql).short, "line break");
    let touches = "a number that touches a word is not allowed (1@x): write a space after the number, or, when it is a name, quote it with [...] or \"...\"";
    refused("select 1@x", tsql, "number touches a word", touches, Some(7));
    let open = "the quote [ is not closed";
    refused("select [a", tsql, "unterminated quote", open, Some(7));
    let prefixed = "a prefixed string (a[...) is not allowed: write a plain quoted string";
    refused("select a[b]", tsql, "prefixed string", prefixed, Some(7));
}

#[test]
fn tsql_a_star_takes_one_text_or_one_number_never_a_name_or_a_variable() {
    let tsql = Dialect::Tsql;
    for value in ["5", "-1.5", "'a b'", "N'a b'", "n''"] {
        assert!(by_id(tsql, value), "{value}");
    }
    for value in ["a", "[a]", "\"a\"", "@a", "@@version", "$5", "0x01", "$(a)", "N'a' 'b'"] {
        assert!(!by_id(tsql, value), "{value}");
    }
    let rule = "select a from t where b = N'X'";
    assert!(allows(tsql, rule, "select a from t where b = n'X'"));
    assert!(!allows(tsql, rule, "select a from t where b = 'X'"));
    // A rule sees a variable of sqlcmd.
    let variable = "select a from t where b = $ ( name )";
    assert!(allows(tsql, variable, "select a from t where b = $(NAME)"));
    assert_eq!(plain_name("[My]]Table]"), "my]table");
    assert_eq!(plain_name("[]"), "");
}

#[test]
fn tsql_the_warnings_of_a_pattern_know_its_quotes_and_its_numbers() {
    patterns(
        Dialect::Tsql,
        pattern_capitals,
        &[
            "'Abc'",
            "n'Abc'",
            "\"Abc\"",
            r"\[Abc\]",
            r"\[Abc]",
            r"\[a\]\]Bc\]",
            r"\[a]]Bc]",
            r"\[a'\] , 'Abc'",
        ],
        &[
            "Abc",
            "N'abc'",
            r"\[a\] Abc",
            r"\[a\]\]b\] Abc",
            "`Abc`",
            r"\\] A",
            r"[\]]] A",
        ],
    );
    patterns(
        Dialect::Tsql,
        pattern_number_name,
        &[r"\[2fa\]", r"\[a\]\]2fa\]", "'2fa'", "\"2fa\"", "0x00ff", "1e5", "2024"],
        &["2fa", "2024_sales", "1h", r"\[a\] 2fa"],
    );
}

fn statements(text: &str) -> Vec<Vec<usize>> {
    tsql_statements_at(&words(text, Dialect::Tsql))
}

#[test]
fn tsql_every_word_that_begins_a_statement_is_found_at_any_place_outside_quotes() {
    let list = "insert update delete merge into exec execute drop create alter truncate use set declare begin commit \
        rollback save shutdown kill dbcc backup restore deny grant revoke waitfor enable disable throw raiserror \
        print if while goto return open close fetch bulk reconfigure checkpoint openrowset openquery opendatasource \
        writetext updatetext send receive setuser dump load add revert deallocate disk";
    assert_eq!(TSQL_STATEMENT_WORDS.join(" "), list);
    for word in TSQL_STATEMENT_WORDS {
        assert_eq!(statements(&format!("select 1 {} x", js::upper(word))), [[2]]);
        assert_eq!(statements(&format!("{word} x")), [[0]]);
        let quoted = format!("select '{word}', N' {word} ', \"{word}\", [{word}], @{word}, #{word}, {word}_1 from t");
        assert!(statements(&quoted).is_empty(), "{quoted}");
    }
    for (text, at) in [
        ("select a from t exec xp_cmdshell 'dir'", vec![4]),
        ("select 'a'drop table t", vec![2]),
        ("select [a]drop table t", vec![2]),
        ("select (1)delete t", vec![4]),
        ("update t set a = 1", vec![0, 2]),
        ("select 1. kill 5", vec![3]),
        ("select t.open from t", vec![3]),
        ("(select 1) drop table t", vec![4]),
        ("select 1 select 2", vec![]),
    ] {
        let at: Vec<Vec<usize>> = at.into_iter().map(|i| vec![i]).collect();
        assert_eq!(statements(text), at, "{text}");
    }
}

#[test]
fn cql_a_batch_that_starts_with_begin_ends_with_apply_batch() {
    let cql = Dialect::Cql;
    let message = "a statement that starts with BEGIN must end with APPLY BATCH: cqlsh waits for the end of the batch and runs nothing";
    for text in [
        "begin batch",
        "begin",
        "BEGIN BATCH insert into t (a) values (1)",
        "begin batch insert into t (a) values (1) apply",
        "begin unlogged batch delete from t where a = 1;",
        "begin batch apply batch insert into t (a) values (1)",
        "begin batch insert into t (a) values ('apply batch')",
    ] {
        refused(text, cql, "unfinished batch", message, None);
    }
    for text in [
        "BEGIN BATCH insert into t (a) values (1) APPLY BATCH",
        "begin unlogged batch delete from t where a = 1 apply batch;",
        "select begin from t",
    ] {
        words(text, cql);
    }
    assert!(split_rule("begin batch ...", cql).is_ok());
    words("begin transaction", Dialect::Postgres);
}

#[test]
fn tsql_the_first_words_of_each_command_of_sqlcmd() {
    let list: [&[&str]; 8] = [
        &[":"],
        &["!", "!"],
        &["exit"],
        &["quit"],
        &["go"],
        &["reset"],
        &["ed"],
        &["on", "error"],
    ];
    assert_eq!(SQLCMD_COMMANDS, list);
    let command = |text: &str| {
        let words = words(text, Dialect::Tsql);
        SQLCMD_COMMANDS.iter().any(|start| starts_with(&words, start))
    };
    for text in [
        ":r file",
        " \t:connect db1",
        ":!!ls",
        "!!ls",
        "EXIT",
        "exit(select 7)",
        "Quit;",
        "GO 5",
        "RESET",
        "ed",
        "on error exit",
    ] {
        assert!(command(text), "{text}");
    }
    for text in [
        "select 1",
        "select 1 exit",
        "exits",
        "select ':r'",
        "[go]",
        "on x",
        "! a",
    ] {
        assert!(!command(text), "{text}");
    }
}

#[test]
fn oracle_the_texts_of_its_refusals_with_their_place() {
    let oracle = Dialect::Oracle;
    let comment = "a comment is not allowed in an oracle statement";
    refused("select 1 -- a", oracle, "comment", comment, Some(9));
    let sign = |c: char| format!("\"{c}\" is allowed only inside a name or a quoted text");
    refused("select $a from t", oracle, "sign outside a name", &sign('$'), Some(7));
    refused("#a", oracle, "sign outside a name", &sign('#'), Some(0));
    let doubled =
        "a '\"\"' inside a name in double quotes is not allowed: oracle has no escape for a double quote in a name";
    refused("select \"a\"\"b\" from t", oracle, "quote in name", doubled, Some(7));
    let prefixed = "a prefixed string (q'...) is not allowed: write a plain quoted string";
    refused("select q'[a]' from dual", oracle, "prefixed string", prefixed, Some(7));
    let touches = "a number that touches a word is not allowed (1$): write a space after the number, or, when it is a name, quote it with \"...\"";
    refused("select 1$ from t", oracle, "number touches a word", touches, Some(7));
    let goes_on = "an oracle statement may not end with \"-\": sqlplus reads such a line as one that goes on";
    refused("select 1 -", oracle, "line continuation", goes_on, None);
}

#[test]
fn oracle_a_block_of_plsql_is_refused() {
    let oracle = Dialect::Oracle;
    let message = "a PL/SQL block (BEGIN, DECLARE, CREATE of a procedure, function, type, trigger, package, library or Java source, WITH FUNCTION or WITH PROCEDURE) is not allowed: sqlplus runs one only after a line with \"/\", so nothing would run";
    let mut blocks: Vec<String> = [
        "begin",
        "BEGIN null",
        "declare x number",
        "with function f return number is",
        "WITH PROCEDURE p is",
        "create java source named x as class x",
        "create or replace java class x",
        "create or replace and compile java source x",
        "create or replace and resolve noforce java source x",
    ]
    .map(str::to_owned)
    .to_vec();
    for kind in ["procedure", "function", "type", "trigger", "package", "library"] {
        blocks.push(format!("create {kind} x"));
        blocks.push(format!("CREATE OR REPLACE {kind} x"));
        blocks.push(format!("create or replace editionable {kind} x"));
        blocks.push(format!("create noneditionable {kind} x"));
    }
    for text in blocks {
        refused(&text, oracle, "plsql block", message, None);
    }
    for text in [
        "create table type (a number)",
        "create or replace view v as select 1 a from dual",
        "create",
        "create index package on t (a)",
        "create table java (a number)",
        "create synonym library for x",
        "drop function f",
        "alter trigger t disable",
        "with a as (select 1 b from dual) select b from a",
        "with",
        "select begin from t",
        "call p(1)",
    ] {
        words(text, oracle);
    }
    words("create function f", Dialect::Postgres);
}

#[test]
fn oracle_a_star_takes_one_text_or_one_number_never_a_name() {
    let oracle = Dialect::Oracle;
    for value in ["5", "-1.5", "'a b'", "N'a b'"] {
        assert!(by_id(oracle, value), "{value}");
    }
    for value in ["a", "\"a\"", ":a", "&a", "1f", "1e5", "v$a"] {
        assert!(!by_id(oracle, value), "{value}");
    }
    // A rule sees the link to another database.
    assert!(!allows(oracle, "select a from t", "select a from t@other"));
    assert!(allows(oracle, "select a from t @ other", "select a from T@Other"));
}

#[test]
fn oracle_the_warnings_of_a_pattern_know_its_quotes_and_its_numbers() {
    patterns(
        Dialect::Oracle,
        pattern_capitals,
        &["'Abc'", "\"Abc\"", r"v\$session"],
        &["Abc", r"\[Abc\]", r"V\$session"],
    );
    patterns(
        Dialect::Oracle,
        pattern_number_name,
        &["\"2fa\"", "1f", "1.5d", "1e5", "2024"],
        &["2fa", "2024_sales", "1h", "0xff"],
    );
}

#[test]
fn oracle_the_statements_that_sqlplus_sends_to_the_server_and_its_longest_line() {
    let list: Vec<String> = ORACLE_SERVER_STARTS.iter().map(|start| start.join(" ")).collect();
    assert_eq!(
        list.join(","),
        "select,with,insert,update,delete,merge,create,alter,drop,truncate,grant,revoke,commit,rollback,savepoint,\
         set transaction,set role,set constraint,set constraints,explain,lock,comment,analyze,rename,audit,noaudit,\
         associate,disassociate,flashback,purge,call,validate,("
    );
    let server = |text: &str| {
        let words = words(text, Dialect::Oracle);
        ORACLE_SERVER_STARTS.iter().any(|start| starts_with(&words, start))
    };
    for text in [
        "SELECT 1 from dual",
        "(select 1 from dual)",
        "set role x",
        " \tselect 1 from dual",
    ] {
        assert!(server(text), "{text}");
    }
    for text in [
        "host;",
        "host(1)",
        "ho!id",
        "@file",
        "!ls",
        "set define on",
        "selects",
        "\"select\"",
        "/",
        "start x",
        "spool x",
    ] {
        assert!(!server(text), "{text}");
    }
    assert_eq!(ORACLE_LINE_BYTES, 4000);
}

#[test]
fn oracle_a_lock_of_rows_an_inline_routine_and_a_step_of_a_sequence_are_found() {
    let words = |text: &str| words(text, Dialect::Oracle);
    assert_eq!(for_update_at(&words("select a from t for update")), [[4, 5]]);
    assert_eq!(
        for_update_at(&words("select a from t FOR  UPDATE of a nowait")),
        [[4, 5]]
    );
    for text in [
        "select a from t",
        "select 'for update' from t",
        "select \"for\" update from t",
        "update t set a = 1",
        "select a from t for updates",
    ] {
        assert!(for_update_at(&words(text)).is_empty(), "{text}");
    }
    let inline = "insert into t with function f return number is";
    assert_eq!(inline_routine_at(&words(inline)), [[3, 4]]);
    assert_eq!(
        inline_routine_at(&words("select a from (WITH procedure p is)")),
        [[4, 5]]
    );
    for text in [
        "with a as (select 1 b from dual) select b from a",
        "select function from t",
        "select 'with function' from t",
        "with \"function\" as (select 1 b from dual) select b from \"function\"",
    ] {
        assert!(inline_routine_at(&words(text)).is_empty(), "{text}");
    }
    assert_eq!(sequence_next_at(&words("select seq.nextval from dual")), [[3]]);
    let two = "SELECT shop.seq . NEXTVAL, \"Seq\".\"NEXTVAL\" from dual";
    assert_eq!(sequence_next_at(&words(two)), [[5], [9]]);
    assert_eq!(sequence_next_at(&words("select seq.nextval@other from dual")), [[3]]);
    for text in [
        "select seq.currval from dual",
        "select nextval from t",
        "select 'seq.nextval' from dual",
        "select seq.nextvals from dual",
        "select nextval.a from t",
    ] {
        assert!(sequence_next_at(&words(text)).is_empty(), "{text}");
    }
}

#[test]
fn tsql_the_fetch_of_a_page_is_no_statement_the_fetch_of_a_cursor_is_one() {
    let page = "select a from t order by a offset 10 rows";
    for end in [
        "fetch next 5 rows only",
        "FETCH FIRST 1 ROW ONLY;",
        "fetch next (select max(b) from u) rows only option (recompile)",
        "fetch next (@n) rows only",
    ] {
        assert!(statements(&format!("{page} {end}")).is_empty(), "{end}");
    }
    for end in [
        "fetch next from c",
        "fetch c",
        "fetch first from c into @a",
        "fetch prior from c",
        "fetch next",
        "fetch next c",
        "fetch next 5",
        "fetch next 5 rows",
        "fetch next 5 only",
        "fetch next @c into @a",
        "fetch next (1",
        "fetch next (1) rows",
    ] {
        assert_eq!(statements(&format!("{page} {end}")).first(), Some(&vec![10]), "{end}");
    }
    assert_eq!(statements("select 1 as rows, 2 fetch next 5 rows only"), [[6]]);
    for end in ["fetch next from c", "drop table t"] {
        assert_eq!(statements(&format!("{page} fetch next 5 rows only {end}")).len(), 1);
    }
    assert_eq!(statements(&format!("{page} fetch next (exec p) rows only")).len(), 1);
}

#[test]
fn tsql_a_step_of_a_sequence_and_the_statements_of_two_words() {
    assert_eq!(statements("select next value for dbo.seq"), [[1, 2, 3]]);
    assert_eq!(
        statements("select 1 where 1 < (select next value for seq) drop table t"),
        [vec![7, 8, 9], vec![12]]
    );
    assert!(statements("select next value from t").is_empty());
    let list = [
        ["end", "conversation"],
        ["get", "conversation"],
        ["move", "conversation"],
        ["rename", "object"],
        ["rename", "database"],
        ["{", "call"],
    ];
    assert_eq!(TSQL_STATEMENT_PAIRS, list);
    for [first, second] in list {
        let (upper, next) = (js::upper(first), js::upper(second));
        assert_eq!(statements(&format!("select 1 {upper}  {next} x")), [[2, 3]]);
        let quoted = format!("select '{first} {second}', [{first} {second}], \"{first}\" \"{second}\" from t");
        assert!(statements(&quoted).is_empty(), "{quoted}");
        assert!(statements(&format!("select 1 {first} [{second}]")).is_empty());
    }
    for text in [
        "select case when a = 1 then 2 else 3 end from t",
        "select get, move, rename from t",
        "select {fn now()}",
        "select conversation from t",
    ] {
        assert!(statements(text).is_empty(), "{text}");
    }
    let alias = "select case a when 1 then 2 end conversation from t";
    assert_eq!(statements(alias), [[7, 8]]);
}

#[test]
fn the_first_word_that_is_no_open_bracket() {
    for (text, first) in [
        ("(select 1) union (select 2)", Some("select")),
        ("((SELECT 1))", Some("select")),
        ("select (1)", Some("select")),
        ("(exec p)", Some("exec")),
        ("([select] 1)", Some("[select]")),
        ("((", None),
    ] {
        assert_eq!(first_in_brackets(&words(text, Dialect::Tsql)), first, "{text}");
    }
}

#[test]
fn each_dialect_is_found_by_its_name() {
    for name in ["postgres", "mysql", "sqlite", "cql", "tsql", "oracle"] {
        assert_eq!(Dialect::of(name).map(Dialect::name), Some(name));
    }
    assert_eq!(Dialect::of("mssql"), None);
}
