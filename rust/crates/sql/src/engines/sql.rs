//! src/kinds/engines/sql.js, the SQL reader: one statement of plain SQL turned into words, or a refusal for what it
//! cannot judge. The dialect decides the quotes, the comments and the client words.

mod patterns;
mod reader;
mod rules;
mod sqlite_names;
mod words;

pub use patterns::{pattern_capitals, pattern_number_name, wide_pattern};
pub use reader::{read_statement, split_rule, statement_not_text, word_starts};
pub use rules::{
    Finding, Judged, judge_findings, match_sql_words, match_statement_rule, module_hole, name_hole,
    named_statement_words, rule_statement, sql_block_rule_warnings, sql_rule_warnings, star_warning, statement_tokens,
    value_length,
};
pub use sqlite_names::sqlite_name_at;
pub use words::{Held, called_function, called_functions, head_words, held_start, pairs_at, plain_name, with_first};

/// The most UTF-8 bytes of a statement or a rule.
pub const MAX_STATEMENT_BYTES: usize = 16384;
pub const STAR_WARNING: &str = "\"*\" matches one value here (a number or a quoted string); write \\* for the SQL star";
pub const NAME_HOLE_WARNING: &str = "\"*\" after FROM, JOIN, INTO, UPDATE, TABLE or DESCRIBE matches one value, never a name, so this rule can never match; write the name, or use a regex(...) rule";
pub const SQLITE_RULE_NAME_WARNING: &str = "a single-quoted text in this rule stands where sqlite reads a name (a table, a column or an alias), and the reader refuses a statement with it, so this rule can never match; quote the name with \"...\", backticks or [...]";
pub const MODULE_HOLE_WARNING: &str = "\"*\" in the brackets after USING of CREATE VIRTUAL TABLE matches one value, but the module reads its arguments its own way and may take a quoted text there as a name (fts5 reads content = 'users' as a table); write each argument, or use a regex(...) rule";
pub const WIDE_WARNING: &str = "this pattern can match more than one word: a part that can match a quote, or a space and other characters (\".\", \"\\S\", \"\\W\", \"[\\s\\S]\", \"[a-z ]\" or a group holding one), repeated with no upper bound (\"*\", \"+\", \"{n,}\"), and a \"[^...]\" class that does not leave out ', also match spaces and quotes, so '.*' can match a string and the SQL after it; write '[^']*' for one quoted string";
pub const CAPITALS_WARNING: &str = "the statement is matched in lower case outside quotes, so the capital letters of this pattern match only inside a quoted text; write the words in lower case";
pub const NUMBER_NAME_WARNING: &str = "this pattern writes a name that starts with digits and then letters, which a statement can hold only in quotes; write the quotes, or a class that holds them, right beside the name; with \".*\" on both sides it needs no change";
/// The rule word for the SQL star.
pub const LITERAL_STAR: &str = "\\*";
/// The rule word for the rest of the statement.
pub const REST: &str = "...";
pub const SQLITE_NAME_TEXT: &str = "a single-quoted text is allowed only where sqlite reads a value: here sqlite reads it as a name, such as a table, a column or an alias, or refuses it; quote a name with \"...\", backticks or [...]";
/// Words the mysql client takes as its own command at the start of a line when no statement is pending; it reads the
/// rest of the line as their arguments.
pub const MYSQL_CLIENT_WORDS: [&str; 29] = [
    "system",
    "source",
    "delimiter",
    "tee",
    "notee",
    "pager",
    "nopager",
    "edit",
    "use",
    "connect",
    "charset",
    "warnings",
    "nowarning",
    "prompt",
    "rehash",
    "status",
    "help",
    "quit",
    "exit",
    "go",
    "ego",
    "print",
    "resetconnection",
    "query_attributes",
    "ssl_session_data_print",
    "clear",
    "costs",
    "sandbox",
    "?",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Postgres,
    Mysql,
    Sqlite,
    /// Cassandra, through cqlsh. The reader of these three is that of leaf rust-029-sql-reader.
    Cql,
    /// SQL Server, through sqlcmd.
    Tsql,
    /// Oracle, through sqlplus.
    Oracle,
}

impl Dialect {
    pub fn of(name: &str) -> Option<Dialect> {
        match name {
            "postgres" => Some(Dialect::Postgres),
            "mysql" => Some(Dialect::Mysql),
            "sqlite" => Some(Dialect::Sqlite),
            "cql" => Some(Dialect::Cql),
            "tsql" => Some(Dialect::Tsql),
            "oracle" => Some(Dialect::Oracle),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Dialect::Postgres => "postgres",
            Dialect::Mysql => "mysql",
            Dialect::Sqlite => "sqlite",
            Dialect::Cql => "cql",
            Dialect::Tsql => "tsql",
            Dialect::Oracle => "oracle",
        }
    }
}
