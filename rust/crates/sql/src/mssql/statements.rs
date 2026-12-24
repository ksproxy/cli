//! src/kinds/mssql/statements.js. T-SQL needs no ";" between two statements. So a word that can begin a statement, found
//! after the first word, passes only when a rule of the target writes it out, unless it is a word of the first statement
//! itself.

use crate::engines::sql::tsql_statements_at;

const MAIN_WRITES: [&str; 4] = ["insert", "update", "delete", "merge"];
const HINT_WORDS: [&str; 2] = ["hint", "plan"];
const MODULES: [&str; 5] = ["view", "procedure", "proc", "function", "trigger"];
const COLUMN_PROPERTIES: [&str; 6] = ["persisted", "rowguidcol", "not", "sparse", "masked", "hidden"];
/// The phrases that name the kind of object of a DROP.
const OBJECT_PHRASES: [&str; 26] = [
    "view",
    "procedure",
    "proc",
    "function",
    "trigger",
    "table",
    "index",
    "database",
    "schema",
    "type",
    "sequence",
    "synonym",
    "role",
    "user",
    "rule",
    "default",
    "assembly",
    "aggregate",
    "statistics",
    "security policy",
    "external table",
    "external data source",
    "external file format",
    "partition scheme",
    "partition function",
    "xml schema collection",
];
/// The statement words that are also names of permissions of GRANT, REVOKE and DENY.
const PERMISSIONS: [&str; 13] = [
    "insert",
    "update",
    "delete",
    "exec",
    "execute",
    "alter",
    "create",
    "send",
    "receive",
    "backup",
    "shutdown",
    "kill",
    "checkpoint",
];

/// The word at `i`, or "", which no word is.
fn word(words: &[String], i: usize) -> &str {
    words.get(i).map_or("", String::as_str)
}

/// The word `back` places before `i`, or "".
fn before(words: &[String], i: usize, back: usize) -> &str {
    i.checked_sub(back).map_or("", |at| word(words, at))
}

/// The index after the group in brackets that opens at i, or i when none opens there.
fn after_group(words: &[String], i: usize) -> usize {
    let mut depth = 0i64;
    for j in i..words.len() {
        match word(words, j) {
            "(" => depth += 1,
            ")" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return if word(words, i) == "(" { j + 1 } else { i };
        }
    }
    words.len()
}

/// Whether the "use" at i is that of USE HINT or USE PLAN in an option clause: the bracket that holds it follows option.
fn hint_use(words: &[String], i: usize) -> bool {
    if word(words, i) != "use" || !HINT_WORDS.contains(&word(words, i + 1)) {
        return false;
    }
    let mut depth = 0usize;
    for j in (0..i).rev() {
        match word(words, j) {
            ")" => depth += 1,
            "(" if depth == 0 => return before(words, j, 1) == "option",
            "(" => depth -= 1,
            _ => {}
        }
    }
    false
}

/// `tsql_statements_at` without the words of a hint: USE HINT and USE PLAN, and MERGE right before JOIN.
pub fn statements_at(words: &[String]) -> Vec<Vec<usize>> {
    let mut found = tsql_statements_at(words);
    found.retain(|at| {
        let i = at.first().copied().unwrap_or_default();
        !hint_use(words, i) && !(word(words, i) == "merge" && word(words, i + 1) == "join")
    });
    found
}

/// The index of the word that says what the statement does: the first word that is no "(", and after a WITH the word
/// after its list: NAME [(columns)] AS (query), or XMLNAMESPACES (...), with "," between them.
fn head_of(words: &[String], first: usize) -> usize {
    if word(words, first) != "with" {
        return first;
    }
    let mut i = first + 1;
    loop {
        i = after_group(words, i + 1);
        if word(words, i) == "as" {
            i = after_group(words, i + 1);
        }
        if word(words, i) != "," {
            return i;
        }
        i += 1;
    }
}

/// The one SET of ALTER DATABASE: right after the name, or after SCOPED CONFIGURATION and its FOR SECONDARY.
fn database_words(words: &[String], head: usize) -> Vec<usize> {
    let mut at = head + 3;
    if word(words, head + 2) == "scoped" && word(words, head + 3) == "configuration" {
        let secondary = word(words, head + 4) == "for" && word(words, head + 5) == "secondary";
        at = if secondary { head + 6 } else { head + 4 };
    }
    if word(words, at) == "set" { vec![at] } else { Vec::new() }
}

/// The ADD or DROP of ALTER ROLE name ... MEMBER, also of a server role.
fn role_words(words: &[String], head: usize) -> Vec<usize> {
    let at = if word(words, head + 1) == "role" {
        head + 3
    } else {
        head + 4
    };
    let member = ["add", "drop"].contains(&word(words, at)) && word(words, at + 1) == "member";
    if member { vec![at] } else { Vec::new() }
}

/// The words of ALTER TABLE name that belong to it: the first action right after the name, also after WITH CHECK or
/// WITH NOCHECK; SET with its bracket; after DROP COLUMN or CONSTRAINT the IF of IF EXISTS; and after ALTER COLUMN name
/// the ADD or DROP of a property of the column.
fn alter_table_words(words: &[String], head: usize, after: &[usize]) -> Vec<usize> {
    let mut name = head + 3;
    while word(words, name) == "." {
        name += if word(words, name + 1) == "." { 3 } else { 2 };
    }
    let Some(action) = after.iter().copied().find(|&i| i >= name) else {
        return Vec::new();
    };
    let verb = word(words, action);
    if verb == "set" {
        let bracket = action == name && word(words, name + 1) == "(";
        return if bracket { vec![action] } else { Vec::new() };
    }
    let mut between = words.get(name..action).unwrap_or_default().iter();
    if !["add", "drop", "alter", "enable", "disable"].contains(&verb)
        || !between.all(|word| ["with", "check", "nocheck"].contains(&word.as_str()))
    {
        return Vec::new();
    }
    if verb == "drop"
        && ["column", "constraint"].contains(&word(words, action + 1))
        && word(words, action + 2) == "if"
        && word(words, action + 3) == "exists"
    {
        return vec![action, action + 2];
    }
    let property = verb == "alter"
        && word(words, action + 1) == "column"
        && ["add", "drop"].contains(&word(words, action + 3))
        && COLUMN_PROPERTIES.contains(&word(words, action + 4));
    if property {
        vec![action, action + 3]
    } else {
        vec![action]
    }
}

/// The words of a create or alter that belong to it: the ALTER of CREATE OR ALTER, the SET of a database, the action on
/// a role and on a table, and DELETE and UPDATE after ON in a table with the SET that follows them.
fn definition_words(words: &[String], head: usize, after: &[usize]) -> Vec<usize> {
    let verb = word(words, head);
    let object = word(words, head + 1);
    if verb == "create"
        && object == "or"
        && word(words, head + 2) == "alter"
        && MODULES.contains(&word(words, head + 3))
    {
        return vec![head + 2];
    }
    if verb == "alter" && object == "database" {
        return database_words(words, head);
    }
    if verb == "alter" && (object == "role" || (object == "server" && word(words, head + 2) == "role")) {
        return role_words(words, head);
    }
    if object != "table" {
        return Vec::new();
    }
    let changes = |word: &str| word == "delete" || word == "update";
    let mut actions: Vec<usize> = after.to_vec();
    actions.retain(|&i| {
        (changes(word(words, i)) && before(words, i, 1) == "on")
            || (word(words, i) == "set" && before(words, i, 2) == "on" && changes(before(words, i, 1)))
    });
    if verb == "alter" {
        actions.extend(alter_table_words(words, head, after));
    }
    actions
}

/// The IF of DROP object IF EXISTS, right after the one phrase that names the kind of object.
fn drop_words(words: &[String], head: usize) -> Vec<usize> {
    let Some(at) = (head + 1..words.len()).find(|&i| word(words, i) == "if") else {
        return Vec::new();
    };
    let phrase = words.get(head + 1..at).unwrap_or_default().join(" ");
    let phrase = phrase.as_str();
    let named = word(words, at + 1) == "exists" && OBJECT_PHRASES.contains(&phrase);
    if named { vec![at] } else { Vec::new() }
}

/// Whether the words from..to hold a SELECT outside all brackets, also after the ")" of a bracket opened before them:
/// a second statement, or the source of an INSERT.
fn select_between(words: &[String], from: usize, to: usize) -> bool {
    let mut depth = 0i64;
    words.get(from..to).unwrap_or_default().iter().any(|word| {
        match word.as_str() {
            "(" => depth += 1,
            ")" => depth -= 1,
            _ => {}
        }
        depth <= 0 && word == "select"
    })
}

/// Whether the THEN at i is that of a WHEN clause of a merge: it stands in no CASE ... END.
fn when_then(words: &[String], i: Option<usize>) -> bool {
    let Some(i) = i.filter(|&i| word(words, i) == "then") else {
        return false;
    };
    let mut cases = 0usize;
    for word in words.iter().take(i) {
        match word.as_str() {
            "case" => cases += 1,
            "end" => cases = cases.saturating_sub(1),
            _ => {}
        }
    }
    cases == 0
}

/// The words of insert, update, delete and merge that belong to the statement.
fn write_words(words: &[String], head: usize, after: &[usize]) -> Vec<usize> {
    let verb = word(words, head);
    let mut own = Vec::new();
    // The INTO of the output list; one after a SELECT is that of a SELECT INTO.
    if let Some(output) = (head + 1..words.len()).find(|&i| word(words, i) == "output")
        && let Some(into) = after.iter().copied().find(|&i| i > output)
        && word(words, into) == "into"
        && !select_between(words, output + 1, into)
    {
        own.push(into);
    }
    if verb == "update" && word(words, head + 1) != "statistics" {
        own.extend(after.iter().copied().find(|&i| word(words, i) == "set"));
    }
    if verb == "insert" || verb == "merge" {
        let at = if word(words, head + 1) == "top" {
            after_group(words, head + 2)
        } else {
            head + 1
        };
        if word(words, at) == "into" {
            own.push(at);
        }
    }
    if verb == "merge" {
        own.extend(after.iter().copied().filter(|&i| {
            (MAIN_WRITES.contains(&word(words, i)) && when_then(words, i.checked_sub(1)))
                || (word(words, i) == "set" && before(words, i, 1) == "update" && when_then(words, i.checked_sub(2)))
        }));
    }
    own
}

/// The indexes of the statement words that belong to the statement that head names. after: those found after head.
fn own_words(words: &[String], head: usize, after: &[usize]) -> Vec<usize> {
    let verb = word(words, head);
    if MAIN_WRITES.contains(&verb) {
        return write_words(words, head, after);
    }
    // The INTO of the first SELECT alone; after "(" the first SELECT is the one inside it.
    if verb == "select" || verb == "(" {
        let into = after.first().copied().filter(|&into| word(words, into) == "into");
        return into
            .filter(|&into| !select_between(words, head + 1, into))
            .into_iter()
            .collect();
    }
    match verb {
        "create" | "alter" => definition_words(words, head, after),
        "drop" => drop_words(words, head),
        "grant" | "revoke" | "deny" => {
            let to = (head + 1..words.len()).find(|&i| ["on", "to", "from"].contains(&word(words, i)));
            // REVOKE GRANT OPTION FOR starts with a GRANT of its own.
            let option = (verb == "revoke" && word(words, head + 1) == "grant").then_some(head + 1);
            let permission = |i: usize| to.is_some_and(|to| i < to) && PERMISSIONS.contains(&word(words, i));
            let mut own = after.to_vec();
            own.retain(|&i| Some(i) == option || permission(i));
            own
        }
        _ => Vec::new(),
    }
}

/// The statement words that can start a second statement, each as `tsql_statements_at` gives it: all of them after the
/// first word, without those of the first statement. NEXT VALUE FOR starts no statement.
pub fn second_statements(words: &[String]) -> Vec<Vec<usize>> {
    let first = words.iter().position(|word| word != "(");
    let at_of = |at: &Vec<usize>| at.first().copied().unwrap_or_default();
    let mut found = statements_at(words);
    found.retain(|at| Some(at_of(at)) != first && word(words, at_of(at)) != "next");
    let Some(first) = first else {
        return found;
    };
    let head = head_of(words, first);
    let after: Vec<usize> = found.iter().map(at_of).filter(|&i| i > head).collect();
    let mut own = own_words(words, head, &after);
    // After a WITH the server takes no other statement than these.
    if MAIN_WRITES.contains(&word(words, head)) {
        own.push(head);
    }
    found.retain(|at| !own.contains(&at_of(at)));
    found
}
