# The cases of the JavaScript tests of the part sql

`replay` is `tests/replay.rs`: every call that the JavaScript test makes to a module of this part, against what Node answered (`tests/cases/record.sh` records them; of one function, the first 600 different calls of a test). The number is how many different calls. What a test asserts beyond these calls is named in its row.

The other tests:

- `tests/answers_*.rs`: the recorded answers of the Node version, one file for each module of `src/`.
- `tests/random_reader.rs`: the reader and the connection against Node on texts and targets made at random (`tests/random/reader.mjs`, `connection.mjs`): more than 500,000 statements for each of postgres, mysql and sqlite.
- `tests/random_kinds.rs`: the kinds against Node on random entries, targets and statements (`tests/random/kinds.mjs`).
- `tests/calls_*.rs`: `open`, `perform` and the doctor check with a stand-in client program.
- `tests/contract.rs`: `test/kind-contract.js` and the fixed texts of each kind.

## test/sql-reader.test.js

| Case | Covered by |
| --- | --- |
| the words of a statement: lower-cased words, quoted words as written, each mark its own word | `replay`, 23 |
| every refusal of the reader, with its short text, in both dialects | `replay`, 127 |
| mysql: an open square bracket outside quotes is refused, in a statement and in a rule; postgres and sqlite read it as before | `replay`, 22 |
| the words of the mysql client at the start of a statement are left to the fixed list of the mysql kind, in any case | `replay`, 431 |
| the reader never throws anything but AllowError, and gives words that are non-empty strings | `replay`, 1200 |
| a rule is split by the same reader: * one word, \* the SQL star, ... the rest and only last | `replay`, 14 |
| a rule matches the lower-cased words: the SQL star, one word, the rest, brackets and regex | `replay`, 60 |
| a * hole in a SQL rule matches one value: a number or one single-quoted string, never a name | `replay`, 170 |
| a hole next to rule words that look like part of a number takes the longest number, so it never allows more | `replay`, 13 |
| a sign belongs to a number only after a punctuation mark that is not a closing bracket, or at the start | `replay`, 17 |
| the bare star warning, and the warnings of an allow list by index | `replay`, 8 |
| a * hole where only a name can stand gets a warning, as it can never match | `replay`, 3 |
| a regex rule that can match more than one word gets a warning: a wide part repeated with no upper bound, a [^...] that keeps the quote | `replay`, 49 |
| the helpers of the fixed refusals: plainName, calledFunction, headWords and pairsAt | `replay`, 33 |
| the words of a sqlite statement: every quote form, a name in square brackets and a blob literal | `replay`, 19 |
| every refusal of the reader in sqlite, with its short text | `replay`, 100 |
| the sqlite reader never throws anything but AllowError, and lets no parameter mark or client end line through | `replay`, 1200 |
| a sqlite rule: every rule form, a star that takes a blob, and the warnings | `replay`, 86 |
| plainName and calledFunction read a sqlite name in square brackets, which has no escape | `replay`, 16 |
| sqlite: a single-quoted text where sqlite reads a name, or refuses it, is refused; where it reads a value, it is kept | `replay`, 411 |
| sqlite: a rule with a star where a name stands never matches, as the reader refuses the quoted text there | `replay`, 10 |
| sqlite: a star in the arguments of a virtual table gets its own warning, as the module reads them its own way | `replay`, 9 |
| sqlite: a rule that holds a single-quoted text where sqlite reads a name gets a warning, as it can never match | `replay`, 4 |
