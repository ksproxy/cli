//! Cases that a review found: what Node answers for each.

use ksp_sql::engines::sql::{Dialect, read_statement, sql_rule_warnings};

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
