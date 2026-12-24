import { tsqlStatementsAt } from '../engines/sql.js';

// T-SQL needs no ";" between two statements. So a word that can begin a statement, found after the first word, passes
// only when a rule of the target writes it out, unless it is a word of the first statement itself.

const MAIN_WRITES = ['insert', 'update', 'delete', 'merge'];
const HINT_WORDS = ['hint', 'plan'];
const MODULES = ['view', 'procedure', 'proc', 'function', 'trigger'];
const COLUMN_PROPERTIES = ['persisted', 'rowguidcol', 'not', 'sparse', 'masked', 'hidden'];
// The phrases that name the kind of object of a DROP.
const OBJECT_PHRASES = [
  ...MODULES, 'table', 'index', 'database', 'schema', 'type', 'sequence', 'synonym', 'role', 'user', 'rule', 'default', 'assembly',
  'aggregate', 'statistics', 'security policy', 'external table', 'external data source', 'external file format',
  'partition scheme', 'partition function', 'xml schema collection',
];
// The statement words that are also names of permissions of GRANT, REVOKE and DENY.
const PERMISSIONS = ['insert', 'update', 'delete', 'exec', 'execute', 'alter', 'create', 'send', 'receive', 'backup', 'shutdown', 'kill', 'checkpoint'];

// The index after the group in brackets that opens at i, or i when none opens there.
function afterGroup(words, i) {
  let depth = 0;
  for (let j = i; j < words.length; j += 1) {
    if (words[j] === '(') depth += 1;
    else if (words[j] === ')') depth -= 1;
    if (depth === 0) return words[i] === '(' ? j + 1 : i;
  }
  return words.length;
}

// Whether the "use" at i is that of USE HINT or USE PLAN in an option clause: the bracket that holds it follows option.
function hintUse(words, i) {
  if (words[i] !== 'use' || !HINT_WORDS.includes(words[i + 1])) return false;
  let depth = 0;
  for (let j = i - 1; j >= 0; j -= 1) {
    if (words[j] === ')') depth += 1;
    else if (words[j] === '(') {
      if (depth === 0) return words[j - 1] === 'option';
      depth -= 1;
    }
  }
  return false;
}

// tsqlStatementsAt without the words of a hint: USE HINT and USE PLAN, and MERGE right before JOIN.
export function statementsAt(words) {
  return tsqlStatementsAt(words).filter(([i]) => !hintUse(words, i) && !(words[i] === 'merge' && words[i + 1] === 'join'));
}

// The index of the word that says what the statement does: the first word that is no "(", and after a WITH the word
// after its list: NAME [(columns)] AS (query), or XMLNAMESPACES (...), with "," between them.
function headOf(words, first) {
  if (words[first] !== 'with') return first;
  let i = first + 1;
  for (;;) {
    i = afterGroup(words, i + 1);
    if (words[i] === 'as') i = afterGroup(words, i + 1);
    if (words[i] !== ',') return i;
    i += 1;
  }
}

// The one SET of ALTER DATABASE: right after the name, or after SCOPED CONFIGURATION and its FOR SECONDARY.
function databaseWords(words, head) {
  let at = head + 3;
  if (words[head + 2] === 'scoped' && words[head + 3] === 'configuration') {
    at = words[head + 4] === 'for' && words[head + 5] === 'secondary' ? head + 6 : head + 4;
  }
  return words[at] === 'set' ? [at] : [];
}

// The ADD or DROP of ALTER ROLE name ... MEMBER, also of a server role.
function roleWords(words, head) {
  const at = words[head + 1] === 'role' ? head + 3 : head + 4;
  return ['add', 'drop'].includes(words[at]) && words[at + 1] === 'member' ? [at] : [];
}

// The words of ALTER TABLE name that belong to it: the first action right after the name, also after WITH CHECK or
// WITH NOCHECK; SET with its bracket; after DROP COLUMN or CONSTRAINT the IF of IF EXISTS; and after ALTER COLUMN name
// the ADD or DROP of a property of the column.
function alterTableWords(words, head, after) {
  let name = head + 3;
  while (words[name] === '.') name += words[name + 1] === '.' ? 3 : 2;
  const action = after.find((i) => i >= name);
  const verb = words[action];
  if (verb === 'set') return action === name && words[name + 1] === '(' ? [action] : [];
  const between = words.slice(name, action);
  if (!['add', 'drop', 'alter', 'enable', 'disable'].includes(verb) || !between.every((word) => ['with', 'check', 'nocheck'].includes(word))) return [];
  if (verb === 'drop' && ['column', 'constraint'].includes(words[action + 1]) && words[action + 2] === 'if' && words[action + 3] === 'exists') return [action, action + 2];
  const property = verb === 'alter' && words[action + 1] === 'column' && ['add', 'drop'].includes(words[action + 3]) && COLUMN_PROPERTIES.includes(words[action + 4]);
  return property ? [action, action + 3] : [action];
}

// The words of a create or alter that belong to it: the ALTER of CREATE OR ALTER, the SET of a database, the action on
// a role and on a table, and DELETE and UPDATE after ON in a table with the SET that follows them.
function definitionWords(words, head, after) {
  const verb = words[head];
  const object = words[head + 1];
  if (verb === 'create' && object === 'or' && words[head + 2] === 'alter' && MODULES.includes(words[head + 3])) return [head + 2];
  if (verb === 'alter' && object === 'database') return databaseWords(words, head);
  if (verb === 'alter' && (object === 'role' || (object === 'server' && words[head + 2] === 'role'))) return roleWords(words, head);
  if (object !== 'table') return [];
  const actions = after.filter((i) => (['delete', 'update'].includes(words[i]) && words[i - 1] === 'on')
    || (words[i] === 'set' && words[i - 2] === 'on' && ['delete', 'update'].includes(words[i - 1])));
  return verb === 'alter' ? [...actions, ...alterTableWords(words, head, after)] : actions;
}

// The IF of DROP object IF EXISTS, right after the one phrase that names the kind of object.
function dropWords(words, head) {
  const at = words.indexOf('if', head + 1);
  const named = at !== -1 && words[at + 1] === 'exists' && OBJECT_PHRASES.includes(words.slice(head + 1, at).join(' '));
  return named ? [at] : [];
}

// Whether the words from..to hold a SELECT outside all brackets, also after the ")" of a bracket opened before them:
// a second statement, or the source of an INSERT.
function selectBetween(words, from, to) {
  let depth = 0;
  return words.slice(from, to).some((word) => {
    if (word === '(') depth += 1;
    if (word === ')') depth -= 1;
    return depth <= 0 && word === 'select';
  });
}

// Whether the THEN at i is that of a WHEN clause of a merge: it stands in no CASE ... END.
function whenThen(words, i) {
  if (words[i] !== 'then') return false;
  let cases = 0;
  for (const word of words.slice(0, i)) {
    if (word === 'case') cases += 1;
    else if (word === 'end' && cases > 0) cases -= 1;
  }
  return cases === 0;
}

// The words of insert, update, delete and merge that belong to the statement.
function writeWords(words, head, after) {
  const verb = words[head];
  const own = [];
  const output = words.indexOf('output', head + 1);
  const into = output === -1 ? undefined : after.find((i) => i > output);
  // The INTO of the output list; one after a SELECT is that of a SELECT INTO.
  if (words[into] === 'into' && !selectBetween(words, output + 1, into)) own.push(into);
  if (verb === 'update' && words[head + 1] !== 'statistics') own.push(after.find((i) => words[i] === 'set'));
  if (verb === 'insert' || verb === 'merge') {
    const at = words[head + 1] === 'top' ? afterGroup(words, head + 2) : head + 1;
    if (words[at] === 'into') own.push(at);
  }
  if (verb === 'merge') {
    own.push(...after.filter((i) => (MAIN_WRITES.includes(words[i]) && whenThen(words, i - 1))
      || (words[i] === 'set' && words[i - 1] === 'update' && whenThen(words, i - 2))));
  }
  return own;
}

// The indexes of the statement words that belong to the statement that head names. after: those found after head.
function ownWords(words, head, after) {
  const verb = words[head];
  if (MAIN_WRITES.includes(verb)) return writeWords(words, head, after);
  // The INTO of the first SELECT alone; after "(" the first SELECT is the one inside it.
  if (verb === 'select' || verb === '(') {
    const [into] = after;
    return words[into] === 'into' && !selectBetween(words, head + 1, into) ? [into] : [];
  }
  if (verb === 'create' || verb === 'alter') return definitionWords(words, head, after);
  if (verb === 'drop') return dropWords(words, head);
  if (['grant', 'revoke', 'deny'].includes(verb)) {
    const to = words.findIndex((word, i) => i > head && ['on', 'to', 'from'].includes(word));
    // REVOKE GRANT OPTION FOR starts with a GRANT of its own.
    const option = verb === 'revoke' && words[head + 1] === 'grant' ? head + 1 : undefined;
    return after.filter((i) => i === option || (i < to && PERMISSIONS.includes(words[i])));
  }
  return [];
}

// The statement words that can start a second statement, each as tsqlStatementsAt gives it: all of them after the
// first word, without those of the first statement. NEXT VALUE FOR starts no statement.
export function secondStatements(words) {
  const first = words.findIndex((word) => word !== '(');
  const found = statementsAt(words).filter(([i]) => i !== first && words[i] !== 'next');
  const head = headOf(words, first);
  // After a WITH the server takes no other statement than these.
  const own = new Set([...(MAIN_WRITES.includes(words[head]) ? [head] : []), ...ownWords(words, head, found.map(([i]) => i).filter((i) => i > head))]);
  return found.filter(([i]) => !own.has(i));
}
