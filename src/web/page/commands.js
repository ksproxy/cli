// The text of the Commands screen, as data: every command and option that `ksproxy --help` lists, each with its syntax (the
// help line, on one line), one plain sentence, its options, and one or two examples to copy. Pure: no node, no timer, no
// network, and nothing here is ever run; the page only shows these texts and copies them. A test (test/web-page-commands.test.js)
// compares this list with the real help text, so a command or option that the help gains or loses must change here too.
// Hosts in the examples are only web1, db1 and the loopback address (the screens of the page may hold no other address).
// Two sentences are those of --help (SHARED of words.js); the others say more than the narrow column of the help holds.

import { SHARED } from './words.js';

// The groups, in the order of the screen.
export const GROUPS = Object.freeze(['Set up', 'Run', 'Log', 'Agents', 'Network', 'Secrets', 'Global options']);

// The flags of a text: -n, --denied, -v, --verbose. A word without a dash in front is no flag.
export const flagsOf = (text) => [...text.matchAll(/(?<![\w-])--?[A-Za-z][\w-]*/g)].map((found) => found[0]);

// A kind in the table of a command: the flag (or the name, for check), the label of the kind in src/kinds (its icon is
// found by that label), and a short phrase.
const kind = (flag, label, what) => Object.freeze({ flag, label, what });
const KIND_ROWS = [
  ['ssh', 'ssh', 'a server, over ssh'], ['kube', 'kube', 'a Kubernetes cluster'], ['local', 'loc', 'a program on this machine'],
  ['http', 'http', 'a web service'], ['command', 'cmd', 'a fixed command'], ['es', 'es', 'Elasticsearch'], ['mq', 'mq', 'RabbitMQ'],
  ['redis', 'rds', 'Redis'], ['pg', 'pg', 'PostgreSQL'], ['mysql', 'my', 'MySQL'],
];
const KIND_ROWS_AFTER = [['mongo', 'mgo', 'MongoDB'], ['kafka', 'kfk', 'Kafka']];
const START_KINDS = Object.freeze({
  head: 'flag',
  rows: Object.freeze([...KIND_ROWS, ...KIND_ROWS_AFTER].map(([name, label, what]) => kind(`--${name}`, label, what))
    .concat([kind('--portforward', 'fwd', 'a port forward of your own')])),
});
const CHECK_KINDS = Object.freeze({
  head: 'name',
  rows: Object.freeze([...KIND_ROWS, ['sqlite', 'sqlt', 'a SQLite file'], ['oracle', 'ora', 'Oracle'], ...KIND_ROWS_AFTER, ['cassandra', 'cass', 'Cassandra'], ['mcp', 'mcp', 'an MCP server'], ['mssql', 'ms', 'SQL Server']].map(([name, label, what]) => kind(name, label, what))),
});

// The fields of a log format (the same as the fields of src/log/log-format.js) and the word json.
const FORMATS = Object.freeze({
  fields: Object.freeze(['id', 'time', 'date', 'kind', 'project', 'target', 'name', 'status', 'duration', 'command']),
  word: 'json',
});

const option = (flag, what) => Object.freeze({ flag, what });
const sentenceOf = (text) => `${text[0].toUpperCase()}${text.slice(1)}.`;
const PROJECT_OF = sentenceOf(SHARED.project);
const PROJECT_OPTION = option('--project NAME', PROJECT_OF);

// One command: id (also its name in a copy button), group, name (what a person types to find it), syntax, one sentence, options,
// the table of kinds or the log fields when it has them, and examples. `flag: true` marks an option of the program
// itself, which has no options of its own.
function command(id, group, name, syntax, what, more) {
  const { flag = false } = more;
  return Object.freeze({
    id, group, name, syntax: flag ? syntax : `ksproxy ${syntax}`, what, flag,
    options: Object.freeze(more.options ?? []), kinds: more.kinds ?? null, formats: more.formats ?? null,
    examples: Object.freeze(more.examples.map((text) => Object.freeze({ text }))),
  });
}

const LOG_FORMAT_OPTION = option('--log-format FORMAT', sentenceOf(SHARED.logFormat.replace('{pattern}', '{time} {status} {name} {command}')));

export const COMMANDS = Object.freeze([
  command('init', 'Set up', 'init', 'init [--project NAME]', 'Writes a sample inventory file for you to edit. It never overwrites a file.', {
    options: [PROJECT_OPTION],
    examples: ['ksproxy init', 'ksproxy init --project billing'],
  }),
  command('start', 'Run', 'start',
    'start [--ssh a,b] [--kube x,y] [--local a,b] [--all] [-v|--verbose] [--view] [-i|--interactive] [--http x,y] [--command a,b] [--es x,y] [--mq a,b] [--redis x,y] [--pg a,b] [--mysql x,y] [--mongo a,b] [--kafka x,y] [--portforward a,b] [--project NAME] [--extra-ca-file FILE]...',
    'Opens the targets you choose and stays in the foreground, so your agent can use them.', {
      options: [
        option('--all', 'Open every target, without asking which.'),
        option('-v, --verbose', 'Show more lines while it runs.'),
        option('-i, --interactive', 'Show a full screen: the targets, and the log with the id of each call. Needs a terminal; not with --log-format.'),
        option('--view', 'Print the address of a read-only page for your browser: the targets, the log and the names of the secrets.'),
        PROJECT_OPTION,
        option('--extra-ca-file FILE', 'Trust the certificates in FILE too. You can give it more than once.'),
      ],
      kinds: START_KINDS,
      examples: ['ksproxy start --ssh web1', 'ksproxy start --ssh web1 --pg db1 --view'],
    }),
  command('start-projects', 'Run', 'start --project a,b', 'start ... --project a,b', 'Runs several projects in one start.', {
    options: [option('--project a,b', 'The names of the projects, with a comma between them.')],
    examples: ['ksproxy start --all --project billing,shop'],
  }),
  command('start-all-projects', 'Run', 'start --all-projects', 'start ... --all-projects', 'Runs every project in one start.', {
    options: [option('--all-projects', 'Every project that has an inventory file.')],
    examples: ['ksproxy start --all-projects --all'],
  }),
  command('start-log-format', 'Run', 'start --log-format', 'start ... --log-format FORMAT', 'Prints the log lines as a pattern of fields, or as json.', {
    options: [LOG_FORMAT_OPTION],
    formats: FORMATS,
    examples: ['ksproxy start --all --log-format \'{time} {status} {name} {command}\'', 'ksproxy start --all --log-format json'],
  }),
  command('doctor', 'Run', 'doctor', 'doctor ... [NAME...]', 'Checks each target that start would open, then closes it.', {
    examples: ['ksproxy doctor --ssh web1', 'ksproxy doctor web1 db1'],
  }),
  command('validate', 'Run', 'validate', 'validate [--project NAME | --all-projects]', 'Checks the inventory and that each secret and variable is set, without connecting or running a command.', {
    options: [PROJECT_OPTION, option('--all-projects', 'Every project that has an inventory file.')],
    examples: ['ksproxy validate', 'ksproxy validate --project billing'],
  }),
  command('portforward', 'Run', 'portforward', 'portforward [--project a,b | --all-projects] [--all | NAME...]',
    'Opens your own ports, without targets, and stays in the foreground.', {
      options: [
        option('--project a,b', 'The names of the projects, with a comma between them.'),
        option('--all-projects', 'Every project that has an inventory file.'),
        option('--all', 'Open every port forward.'),
      ],
      examples: ['ksproxy portforward --all', 'ksproxy portforward --project billing db1'],
    }),
  command('status', 'Run', 'status', 'status [--project NAME]', 'Shows every running session and the state of each target.', {
    options: [PROJECT_OPTION],
    examples: ['ksproxy status', 'ksproxy status --project billing'],
  }),
  command('list', 'Run', 'list', 'list [--project NAME] [KIND]', 'Lists every target that the inventory files define, by project and kind.', {
    options: [PROJECT_OPTION],
    examples: ['ksproxy list', 'ksproxy list --project billing pg'],
  }),
  command('reconnect', 'Run', 'reconnect', 'reconnect [--project NAME] TARGET', 'Connects one target of the running session again.', {
    options: [PROJECT_OPTION],
    examples: ['ksproxy reconnect db1', 'ksproxy reconnect --project billing db1'],
  }),
  command('check', 'Run', 'check', 'check [--project NAME] <ssh|kube|local|http|command|es|mq|redis|pg|mysql|sqlite|oracle|mongo|kafka|cassandra|mcp|mssql> <name> <command...>',
    'Says whether a command would be allowed. It runs nothing.', {
      options: [PROJECT_OPTION],
      kinds: CHECK_KINDS,
      examples: ['ksproxy check ssh web1 uptime', 'ksproxy check pg db1 "select 1"'],
    }),
  command('log', 'Log', 'log', 'log [-n N] [--denied] [--json] [--from ADDRESS] [--project NAME]', 'Shows the last log lines, 50 by default.', {
    options: [
      option('-n N', 'How many lines to show, from 1 to 5000.'),
      option('--denied', 'Show only the calls that were refused.'),
      option('--json', 'Print each line as JSON.'),
      option('--from ADDRESS', 'Show only the calls that came from this address.'),
      PROJECT_OPTION,
    ],
    examples: ['ksproxy log', 'ksproxy log -n 20 --denied --from 127.0.0.1'],
  }),
  command('log-format', 'Log', 'log --log-format', 'log ... --log-format FORMAT', 'Shows the lines as a pattern of fields, or as json (the same as --json).', {
    options: [LOG_FORMAT_OPTION],
    formats: FORMATS,
    examples: ['ksproxy log --log-format \'{time} {status} {name} {command}\'', 'ksproxy log --log-format json'],
  }),
  command('mcp', 'Agents', 'mcp', 'mcp [--project NAME | --all-projects]', 'Runs the MCP server on standard input and output. Your agent starts it.', {
    options: [PROJECT_OPTION, option('--all-projects', 'Every project that has an inventory file.')],
    examples: ['ksproxy mcp', 'ksproxy mcp --all-projects'],
  }),
  command('mcp-template', 'Agents', 'mcp-template', 'mcp-template <claude|codex|gemini|cline|json> [--project NAME | --all-projects]', 'Prints the command, or the JSON, that adds ksproxy to your agent.', {
    options: [PROJECT_OPTION, option('--all-projects', 'Every project that has an inventory file.')],
    examples: ['ksproxy mcp-template claude', 'ksproxy mcp-template json --all-projects'],
  }),
  command('token', 'Network', 'token', 'token', 'Shows when the network token was made, when it expires and when it was last used.', {
    examples: ['ksproxy token'],
  }),
  command('token-revoke', 'Network', 'token revoke', 'token revoke', 'Revokes the network token at once.', {
    examples: ['ksproxy token revoke'],
  }),
  command('expose', 'Network', 'expose', 'expose (--all | --ssh a,b ... | ENTRY[,ENTRY...]) --listen HOST:PORT [--project a,b | --all-projects] [--new-token] [--tls-cert FILE --tls-key FILE]',
    'Serves targets of the running sessions over HTTP on the local network.', {
      options: [
        option('--all', 'Every target of the default project, or of the projects of --project or --all-projects. In its place, a list of entries such as default/ssh serves only those.'),
        option('--ssh a,b', 'Only these targets of one project. Each kind that has a flag of start takes it here too.'),
        option('--project a,b', 'These projects, in place of the default. It goes with --all; one project alone also with the flag of a kind.'),
        option('--all-projects', 'Every project that has an inventory file. It goes with --all.'),
        option('--listen HOST:PORT', 'The IP address of this machine and the port to listen on, such as 127.0.0.1:8443. A program needs the token to use it.'),
        option('--new-token', 'Make a new token.'),
        option('--tls-cert FILE', 'The certificate file, for an encrypted address. It goes with --tls-key.'),
        option('--tls-key FILE', 'The key file of the certificate.'),
      ],
      examples: ['ksproxy expose --all --listen 127.0.0.1:8443', 'ksproxy expose default/ssh --listen 127.0.0.1:8443'],
    }),
  command('secrets', 'Secrets', 'secrets', 'secrets', 'Lists the names that the store remembers, with a hint or size of each.', {
    examples: ['ksproxy secrets'],
  }),
  command('secrets-set', 'Secrets', 'secrets set', 'secrets set NAME [VALUE]', 'Remembers VALUE for NAME, or asks you to type it, hidden.', {
    examples: ['ksproxy secrets set DB_PASSWORD'],
  }),
  command('secrets-set-file', 'Secrets', 'secrets set --from-file', 'secrets set NAME --from-file PATH', 'Remembers the content of the file PATH for NAME.', {
    options: [option('--from-file PATH', 'A file of up to 64 KiB of text. It is kept as it is, and never deleted.')],
    examples: ['ksproxy secrets set WEB1_KEY --from-file web1.pem'],
  }),
  command('secrets-forget', 'Secrets', 'secrets forget', 'secrets forget NAME', 'Forgets the remembered value of NAME.', {
    examples: ['ksproxy secrets forget DB_PASSWORD'],
  }),
  command('help', 'Global options', '--help', '-h, --help', 'Shows the help.', { flag: true, examples: ['ksproxy --help', 'ksproxy -h'] }),
  command('version', 'Global options', '--version', '--version', 'Shows the version.', { flag: true, examples: ['ksproxy --version'] }),
  command('project', 'Global options', '--project', '--project NAME', PROJECT_OF, {
    flag: true,
    examples: ['ksproxy status --project billing'],
  }),
]);

// All the text of a command in lower case, for the filter: its group, name, syntax, sentence, the flags and sentences of its
// options, its kinds, its fields and its examples.
export function commandText(one) {
  const { kinds, formats } = one;
  return [one.group, one.name, one.syntax, one.what,
    ...one.options.flatMap((o) => [o.flag, o.what]),
    ...(kinds === null ? [] : kinds.rows.flatMap((k) => [k.flag, k.label, k.what])),
    ...(formats === null ? [] : [...formats.fields, formats.word]),
    ...one.examples.map((e) => e.text)].join('\n').toLowerCase();
}

// The commands that the filter keeps: plain text, any case, anywhere in the text of the command; no sign is a pattern.
export const matchCommands = (query, list = COMMANDS) => {
  const wanted = query.toLowerCase();
  return list.filter((one) => wanted === '' || commandText(one).includes(wanted));
};

// What a copy button copies: `cmd:ID` is the syntax of a command, and `cmd:ID:N` its example N (from 0). Null for none.
export function commandCopy(what) {
  const [, id, n] = what.split(':');
  const found = COMMANDS.find((one) => one.id === id);
  if (found === undefined) return null;
  return n === undefined ? found.syntax : (found.examples[Number(n)]?.text ?? null);
}
