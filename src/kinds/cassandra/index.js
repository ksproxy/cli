import { decideNamed, fieldWarnings, withAt } from '../../rules/allowlist.js';
import { sayText } from '../../texts/say.js';
import { cqlshBin } from '../../inventory/paths.js';
import { jsonForms } from '../shared.js';
import { runClient } from '../engines/command.js';
import { blockedStatement, checkDbName, sqlServiceKind } from '../engines/sql-service.js';
import { readStatement, ruleStatement, splitRule } from '../engines/sql.js';
import { ICONS } from '../icons.js';

// The first words that pass on a read-only target; the server has no read-only setting.
const READ_WORDS = ['select', 'list', 'describe', 'desc'];
// The commands of cqlsh itself: they read and write files of this machine, change how cqlsh runs or open a debugger.
export const CQLSH_COMMANDS = [
  'capture', 'clear', 'cls', 'copy', 'debug', 'elapsed', 'exit', 'quit', 'expand', 'help', '?', 'history', 'login', 'paging', 'serial',
  'consistency', 'show', 'source', 'tracing', 'unicode', 'use',
];
const LETTERS = /^[a-z]+$/;
// Python's str.strip() takes these; the credentials file strips a value with it.
const PYTHON_SPACE = '[\\t\\n\\v\\f\\r\\x1c-\\x20\\x85\\xa0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000]';
const UNWRITABLE = new RegExp(`^${PYTHON_SPACE}|${PYTHON_SPACE}$|[\\r\\n]`);
// The line cqlsh prints first when its build is older than the server.
const VERSION_WARNING = /^WARNING: cqlsh was built against [^\n]*\n/;
const HELP_MS = 10000;
const HELP_MAX_BYTES = 65536;
const TEXT_LINE = '- One statement of CQL: a `;` only at the very end, no comments. Quote a string with single quotes and double a quote inside it, or write it between `$$`.';
const NO_KEYSPACE = '- This target has no keyspace: write a table as keyspace.table.';

// cqlsh with fixed options, the statement as one line of standard input with its ";", and the login in a private file
// of the folder of the call. HOME is that folder, so cqlsh reads and moves no file of the real home. With tls ksproxy
// makes the connection (relay) and cqlsh talks plain to a local port; else it connects to the tunnel, or to the server.
export function cqlshInvocation(target, statement, {
  password, timeoutMs, tunnel, relay,
}) {
  const to = relay ?? tunnel ?? { host: target.host, port: target.port };
  return {
    fixedArgs: [
      '--cqlshrc', 'cqlshrc', '--credentials', 'credentials', '--no-color', '--disable-history', '--connect-timeout', '5',
      '--request-timeout', String(Math.ceil(timeoutMs / 1000)), ...(target.keyspace === null ? [] : ['-k', target.keyspace]), to.host, String(to.port),
    ],
    words: [],
    childEnv: {},
    folderPaths: { HOME: '.' },
    input: `${statement}${statement.trimEnd().endsWith(';') ? '' : ';'}\n`,
    files: { cqlshrc: '', credentials: `[plain_text_auth]\nusername = ${target.user}\npassword = ${password}\n` },
  };
}

// What open checks before it connects: a password the credentials file can hold, and that the program is the cqlsh of
// Cassandra, which alone of the two has --disable-history.
async function checkCqlsh(target, program, { env, secrets, signal }) {
  if (UNWRITABLE.test(secrets[target.passwordEnv])) {
    return {
      error: 'the password starts or ends with a space or holds a line end, which the credentials file of cqlsh cannot hold',
      wayOut: 'change the password of the user',
    };
  }
  const help = await runClient({
    program, words: ['--help'], env, folderPaths: { HOME: '.' }, timeoutMs: HELP_MS, maxBytes: HELP_MAX_BYTES, signal,
  });
  if (help.exitCode !== 0) {
    return { error: `could not run ${program} --help`, wayOut: `ksproxy reads the help of cqlsh to know which program it is; check that ${program} runs` };
  }
  if (!help.stdout.includes('--disable-history')) {
    return {
      error: 'this cqlsh is not the one of Apache Cassandra: its --help has no --disable-history',
      wayOut: 'ksproxy runs the cqlsh of Apache Cassandra, for ScyllaDB too, not scylla-cqlsh: install it, or name it in KSPROXY_CQLSH',
    };
  }
  return {};
}

const kind = sqlServiceKind({
  key: 'cassandra',
  label: 'cass',
  glyph: ICONS.cass,
  word: 'cassandra',
  noun: 'cassandra target',
  countNoun: 'cassandra target',
  title: 'Cassandra',
  dialect: 'cql',
  defaultPort: 9042,
  sample: [{
    name: 'events-db',
    host: 'db.internal',
    port: 9042,
    keyspace: 'events',
    user: 'agent_ro',
    passwordEnv: 'EVENTS_DB_PASSWORD',
    description: 'events keyspace, read-only',
    allow: ['select \\* from clicks where day = *', 'describe tables'],
  }],
  extraKeys: [],
  extra: () => ({}),
  findings: () => [],
  program: (target, env) => cqlshBin(env),
  invocation: cqlshInvocation,
  versionQuery: 'select release_version from system.local',
  doctorQuery: 'select release_version from system.local',
  databaseKey: 'keyspace',
  checkDatabase: (value, at) => (value === undefined ? null : checkDbName(value, at)),
  tls: { modes: ['verify', 'require'], byDefault: 'off', withCaFile: 'verify' },
  relay: (target) => target.tls !== 'off',
  readOnlySetting: false,
  writing: (words) => (READ_WORDS.includes(words[0]) ? undefined : words[0]),
  textLine: (target) => (target.keyspace === null ? `${TEXT_LINE}\n${NO_KEYSPACE}` : TEXT_LINE),
  cleanStdout: (stdout) => stdout.replace(VERSION_WARNING, ''),
  serverOf: () => undefined,
  clientFamily: checkCqlsh,
  notHolding: [],
  printedForms: cqlshForms,
  notes: [
    '- The statement is CQL on one line. On a read-only target its first word is SELECT, LIST, DESCRIBE or DESC. The commands of cqlsh, such as COPY, SOURCE, USE and CONSISTENCY, are always refused.',
  ],
  tool: { name: 'cassandra_query' },
});

// What Python's repr writes for the control characters that cqlsh escapes.
const ESCAPES = { '\t': '\\t', '\n': '\\n', '\r': '\\r' };
const shown = (char) => ESCAPES[char] ?? `\\x${char.charCodeAt(0).toString(16).padStart(2, '0')}`;

// A value as cqlsh prints it where that is not the value itself: a backslash doubled, a control character as an escape,
// and inside a collection a "'" doubled. The value is taken as it is, and as JSON writes it (jsonForms), for a row of
// SELECT JSON. A password in a row that a call reads is shown in one of these forms, which the core hides.
export function cqlshForms(value) {
  const printed = [value, ...jsonForms([value])].flatMap((text) => {
    const doubled = text.replaceAll('\\', '\\\\');
    return [doubled, doubled.replaceAll("'", "''")].map((form) => form.replace(/[\x00-\x1f\x7f-\xa0]/g, shown));
  });
  return [...new Set(printed)].filter((form) => form !== value);
}

// The refusal that the kind adds to those of the SQL kinds, on every target, for the words of a statement, or null: a
// first word that is a command of cqlsh or not a word of letters.
function ownRefusal([first]) {
  if (CQLSH_COMMANDS.includes(first)) return { reason: `"${first}" is a command of cqlsh, not CQL`, short: 'client command' };
  return LETTERS.test(first) ? null : { reason: 'a cql statement must start with a word of letters', short: 'invalid statement' };
}

// The decision of the SQL kinds, with ownRefusal before the rules and after the reader and the block list.
function decide(target, input) {
  let words;
  try {
    words = readStatement(input, 'cql');
  } catch {
    return kind.decide(target, input);
  }
  const refusal = ownRefusal(words);
  if (refusal === null || blockedStatement(words, target, 'cql') !== null) return kind.decide(target, input);
  return { ...decideNamed(words, target.allow, () => withAt(refusal, [0])), argv: words };
}

// The opening line of the SQL kinds, without a keyspace that the entry does not name.
function openingMessage(target, ctx) {
  const line = kind.openingMessage(target, ctx);
  return target.keyspace === null ? line.replace(`:${target.port}/null,`, `:${target.port},`) : line;
}

const NEVER_ALLOWS = sayText('ruleNeverAllows');
const ALWAYS_REFUSED = sayText('cassClient');

// The warnings of the SQL kinds; for a rule whose statements ownRefusal refuses whatever the target says, the warning
// names that, in place of one that asks for "readOnly": false. A rule of "..." alone allows other statements too.
function ruleWarnings(target) {
  const own = fieldWarnings(target.allow, (_words, rule) => {
    const words = ruleStatement(splitRule(rule, 'cql'));
    const refusal = words.length === 0 ? null : ownRefusal(words);
    if (refusal === null) return { allowed: true };
    return { allowed: false, needs: refusal.short === 'client command' ? ALWAYS_REFUSED : refusal.reason };
  });
  const rules = own.map((warning) => warning.slice(0, warning.indexOf(':')));
  const others = kind.ruleWarnings(target).filter((warning) => !rules.some((rule) => warning.startsWith(`${rule}: ${NEVER_ALLOWS}`)));
  return [...others, ...own];
}

export default {
  ...kind, decide, openingMessage, ruleWarnings,
};
