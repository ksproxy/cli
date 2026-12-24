import { tsqlStatementsAt } from '../engines/sql.js';

// T-SQL needs no ";" between two statements. So a word that can begin a statement, found after the first word, passes
// only when a rule of the target writes it out, unless it is a word of the first statement itself.

const MAIN_WRITES = ['insert', 'update', 'delete', 'merge'];
const HINT_WORDS = ['hint', 'plan'];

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

// tsqlStatementsAt without the words of an option hint.
export function statementsAt(words) {
  return tsqlStatementsAt(words).filter(([i]) => !hintUse(words, i));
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

// The words of a create or alter of a table or a database that belong to it: DELETE and UPDATE after ON with the SET
// that follows them, the first action right after ALTER TABLE name, also after WITH CHECK or WITH NOCHECK, and the
// first SET of ALTER DATABASE.
function definitionWords(words, head, after) {
  if (words[head + 1] === 'database') return words[head] === 'alter' ? [after.find((i) => words[i] === 'set')] : [];
  if (words[head + 1] !== 'table') return [];
  const actions = after.filter((i) => (['delete', 'update'].includes(words[i]) && words[i - 1] === 'on')
    || (words[i] === 'set' && words[i - 2] === 'on' && ['delete', 'update'].includes(words[i - 1])));
  if (words[head] !== 'alter') return actions;
  let name = head + 3;
  while (words[name] === '.') name += 2;
  const action = after.find((i) => i >= name);
  const between = words.slice(name, action);
  const taken = ['add', 'drop', 'alter', 'enable', 'disable'].includes(words[action]) && between.every((word) => ['with', 'check', 'nocheck'].includes(word));
  return taken ? [...actions, action] : actions;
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

// Whether the EXEC at i runs a procedure by its name. With a bracket or a variable it runs a text as SQL, and so does
// sp_executesql, so that one may hold any statement.
function runsProcedure(words, i) {
  let at = i + 1;
  if (words[at] === '(' || words[at]?.startsWith('@')) return false;
  const parts = [words[at]];
  while (words[at + 1] === '.') {
    at += 2;
    parts.push(words[at]);
  }
  return !parts.some((part) => part?.replace(/^[["]|[\]"]$/g, '').toLowerCase() === 'sp_executesql');
}

// The words of insert, update, delete and merge that belong to the statement.
function writeWords(words, head, after) {
  const verb = words[head];
  const own = [];
  const output = words.indexOf('output', head + 1);
  const into = output === -1 ? undefined : after.find((i) => i > output);
  // The INTO of the output list; one after a SELECT is that of a SELECT INTO.
  if (words[into] === 'into' && !selectBetween(words, output + 1, into)) own.push(into);
  if (verb === 'update') own.push(after.find((i) => words[i] === 'set'));
  if (verb === 'insert' || verb === 'merge') own.push(words[head + 1] === 'top' ? afterGroup(words, head + 2) : head + 1);
  if (verb === 'insert') {
    const run = after.find((i) => words[i] === 'exec' || words[i] === 'execute');
    const sourced = words.slice(head + 1, run).some((word) => ['values', 'default', 'select'].includes(word));
    if (!sourced && run !== undefined && runsProcedure(words, run)) own.push(run);
  }
  if (verb === 'merge') {
    own.push(...after.filter((i) => (words[i - 1] === 'then' && MAIN_WRITES.includes(words[i]))
      || (words[i] === 'set' && words[i - 2] === 'then' && words[i - 1] === 'update')));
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
  if (['grant', 'revoke', 'deny'].includes(verb)) {
    const to = words.findIndex((word, i) => i > head && ['on', 'to', 'from'].includes(word));
    return after.filter((i) => i < to);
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
  const own = new Set([...(head !== first && MAIN_WRITES.includes(words[head]) ? [head] : []), ...ownWords(words, head, found.map(([i]) => i).filter((i) => i > head))]);
  return found.filter(([i]) => !own.has(i));
}
