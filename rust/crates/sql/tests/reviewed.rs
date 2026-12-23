//! Cases that a review found: what Node answers for each.

use ksp_sql::engines::sql::{Dialect, read_statement, sql_rule_warnings};
use ksp_sql::mysql::mysql_findings;

#[test]
fn sqlite_looks_for_into_two_words_before_the_bracket_after_an_alias() {
    // nameLead(words, open - 2): the alias part of INSERT INTO t AS x . y ( is judged from the bracket, not from AS.
    let statement = "insert into t as x . y ( 'a' ) values (1)";
    assert_eq!(read_statement(statement, Dialect::Sqlite).map(|w| w.len()), Ok(14));
    assert_eq!(
        sql_rule_warnings(&[statement.to_owned()], Dialect::Sqlite),
        Ok(Vec::new())
    );
}

// The cases of main 0.26.0 that read a property of a refusal, which the recorded calls do not hold.
#[test]
fn a_line_of_a_mysql_statement_that_starts_with_delimiter_is_refused_at_the_word() {
    let message = "a line of a mysql statement may not start with \"delimiter\": the mysql client reads such a line in its own way; write a space before it";
    for (text, at) in [
        ("select 1\ndelimiter , 2", 9),
        ("delimiters\nx", 0),
        (" \n delimiters\nx", 3),
        ("select '\u{1f600}'\nDELIMITER", 12),
        ("\t\r\n delimiters\nx", 4),
    ] {
        let error = read_statement(text, Dialect::Mysql).expect_err(text);
        assert_eq!(error.message, message, "{text:?}");
        assert_eq!(error.short, "client command line", "{text:?}");
        assert_eq!(error.at, Some(at), "{text:?}");
    }
    assert!(read_statement("select 1\n delimiter , 2", Dialect::Mysql).is_ok());
    assert!(read_statement("select 1\ndelimiter , 2", Dialect::Postgres).is_ok());
}

// Only postgres calls a function f as x.f: in mysql a listed name after a dot is a column, as in Node.
#[test]
fn a_column_of_mysql_with_a_listed_name_is_no_call() {
    for text in ["select a.sleep from t as a", "select t.load_file from t"] {
        let words = read_statement(text, Dialect::Mysql).expect(text);
        assert!(mysql_findings(&words).is_empty(), "{text}");
    }
}
