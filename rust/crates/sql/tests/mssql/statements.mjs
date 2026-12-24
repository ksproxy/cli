// Random word lists, and what statements.js and mssqlWriting of the Node version say of each.
// From the root of the tree: node rust/crates/sql/tests/mssql/statements.mjs | gzip -9n > rust/crates/sql/tests/mssql/statements.jsonl.gz
import { secondStatements, statementsAt } from '../../../../../src/kinds/mssql/statements.js';
import { mssqlWriting } from '../../../../../src/kinds/mssql/index.js';
import { TSQL_STATEMENT_PAIRS, TSQL_STATEMENT_WORDS } from '../../../../../src/kinds/engines/sql.js';

let seed = 29;
const next = (n) => {
  seed = (seed * 48271) % 2147483647;
  return seed % n;
};
const pick = (list) => list[next(list.length)];

const HEADS = [
  'select', 'insert', 'update', 'delete', 'merge', 'with x as (', 'with x ( a ) as (', 'with xmlnamespaces (',
  'create table t', 'create or alter view', 'create or alter', 'alter database d', 'alter database d scoped configuration',
  'alter database d scoped configuration for secondary', 'alter role r', 'alter server role r', 'alter table t',
  'alter table dbo . t', 'alter table dbo . . t', 'alter table t with check', 'alter table t with nocheck',
  'drop table', 'drop view', 'drop external table', 'drop security policy', 'drop', 'grant', 'revoke', 'revoke grant',
  'deny', '(', '( (', 'update statistics', 'insert into t', 'insert top ( 1 )', 'merge into t using u on a when',
  'merge top ( 1 ) into', 'values', 'if', 'begin',
];
const WORDS = [
  ...TSQL_STATEMENT_WORDS, ...TSQL_STATEMENT_WORDS, ...TSQL_STATEMENT_PAIRS.flat(),
  '(', '(', ')', ')', ',', '.', '*', '=', 'a', 't', "'x'", '[a]', '1', 'select', 'select', 'from', 'where', 'on', 'on', 'to',
  'as', 'with', 'check', 'nocheck', 'column', 'constraint', 'exists', 'exists', 'if', 'if', 'option', 'use', 'use', 'hint',
  'plan', 'merge', 'join', 'next', 'value', 'for', 'output', 'into', 'into', 'top', 'set', 'set', 'set', 'then', 'then',
  'case', 'end', 'end', 'when', 'matched', 'update', 'delete', 'insert', 'statistics', 'member', 'add', 'drop', 'alter',
  'scoped', 'configuration', 'secondary', 'role', 'table', 'view', 'external', 'security', 'policy', 'persisted',
  'rowguidcol', 'not', 'sparse', 'masked', 'hidden', 'enable', 'disable', 'trigger', 'procedure', 'grant', 'option',
];

const seen = new Set();
while (seen.size < 6000) {
  const words = pick(HEADS).split(' ');
  const long = next(14);
  for (let i = 0; i < long; i += 1) words.push(pick(WORDS));
  if (next(8) === 0) words.splice(next(words.length), 0, pick(WORDS));
  const key = JSON.stringify(words);
  if (seen.has(key)) continue;
  seen.add(key);
  process.stdout.write(`${JSON.stringify({
    words, at: statementsAt(words), second: secondStatements(words), writing: mssqlWriting(words) ?? null,
  })}\n`);
}
