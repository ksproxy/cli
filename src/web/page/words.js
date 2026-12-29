// The single list of the words of the page. Every text of its own that a screen shows stands here, and views.js takes
// it from here. Titles and labels begin with a capital, values do not. The words of the CLI are used where there is one.
// The server side of the page and ksproxy --help take their shared texts from here too: this file imports nothing, so the
// browser and Node both read it (docs/LANGUAGE.md, "The one list of texts").

export const WORDS = Object.freeze({
  brand: 'ksproxy',
  menu: Object.freeze({
    overview: 'Overview', targets: 'Targets', logs: 'Logs', secrets: 'Secrets', agents: 'Agents', commands: 'Commands',
  }),
  // The columns of the log table, in order.
  columns: Object.freeze({
    time: 'Time', kind: 'Kind', name: 'Name', status: 'Status', duration: 'Duration', command: 'Command',
  }),
  filters: Object.freeze({ project: 'Project', name: 'Name', status: 'Status' }),
  search: 'Search',
  filter: 'Filter',
  allowed: 'allowed',
  denied: 'denied',
  pause: 'Pause',
  resume: 'Resume',
  close: 'Close',
  copy: 'Copy',
  copyJson: 'Copy JSON',
  copyShown: 'Copy what is shown',
  pretty: 'Pretty format',
  asRun: 'As run',
  theme: 'Theme',
  themes: Object.freeze({ system: 'System', light: 'Light', dark: 'Dark' }),
  copied: '✓',
  noLogs: 'No log lines',
  noSecrets: 'No secrets',
  noCommands: 'No commands',
  // The Commands screen: the titles of its parts (the text of the commands is in commands.js) and the label of its filter.
  commands: Object.freeze({
    filter: 'Filter commands', syntax: 'Syntax', options: 'Options', examples: 'Examples', flag: 'Flag', purpose: 'For', fields: 'Fields',
  }),
  charts: Object.freeze({
    minute: 'Calls per minute', hour: 'Calls per hour', ten: 'Last 10 minutes',
  }),
  projects: 'Projects',
  forwards: 'Port forwards',
  listener: 'Listener',
  settings: 'Settings',
  // The two views of Settings, and the text of a value that the JSON view does not show (with the legend under it: "[hidden]" = not shown).
  settingsView: Object.freeze({ table: 'Table', json: 'JSON' }),
  hidden: '[hidden]',
  notShown: 'not shown',
  rules: 'Rules',
  // The two blocks of the Rules panel, the line that stands in place of the rules of an allow list that is any, and the two
  // links under Block, which open Logs on the denied calls of the target (their tooltips are in why).
  ruleBlocks: Object.freeze({ allow: 'Allow', block: 'Block' }),
  everything: 'Everything is allowed',
  ruleLinks: Object.freeze({ noRule: 'No rule', check: 'ksproxy check' }),
  // The tooltips of the two links of Rules.
  why: Object.freeze({
    noRule: 'Refused because no rule of the inventory allows the call, or the allowlist is empty',
    builtIn: 'Refused by a check of ksproxy itself: a shell trick, a refused flag, a write on a read-only target, or a word that no rule names',
  }),
  // The rule test: its title and the name of the flask button of a record, the three verdicts, the label of the field of each kind,
  // the words that stand for no rule, a check and the reviewer, the line of a rule that was pressed (the one that decided, when it is another), the two things that the
  // marks mean, the fixed word of a test that gave no answer, and the short reasons that marks are not there (names and tooltips
  // of the info icon: names and tooltips only; only the one for a target that is not open is also a line).
  test: 'Test',
  testThis: 'Test this',
  verdicts: Object.freeze({ allowed: 'Allowed', refused: 'Refused', reviewer: 'Reviewer' }),
  inputs: Object.freeze({ command: 'Command', query: 'Query', request: 'Request' }),
  tags: Object.freeze({ none: 'no rule', check: 'ksproxy check', review: 'reviewer' }),
  pin: Object.freeze({ decides: 'decides' }),
  legend: Object.freeze({ matched: 'matched', refused: 'refused' }),
  unavailable: 'Unavailable',
  noMarks: 'Kind has no marks',
  notHighlighted: 'Not highlighted:',
  notHighlightedWhy: Object.freeze({
    differs: 'the result differs now', clipped: 'only part is logged', closed: 'is not open in this session',
  }),
  secretsOf: 'Secrets',
  // The state of a secret, and of one whose project another terminal runs.
  secret: Object.freeze({
    set: 'set', missing: 'missing', notUsed: 'not used', unknown: 'not known here',
  }),
  secretColumns: Object.freeze({
    name: 'Name', state: 'State', source: 'Source', since: 'Since', usedBy: 'Used by',
  }),
  // Where a secret comes from: the words of the code and the words shown.
  sources: Object.freeze({
    env: 'variable', command: 'command', store: 'store', typed: 'question',
  }),
  secretActions: Object.freeze({ set: 'Set', reconnect: 'Reconnect', forget: 'Forget' }),
  // The detail of one record.
  detail: Object.freeze({
    rule: 'Rule', reason: 'Reason', from: 'From', reviewer: 'Reviewer', size: 'Size',
  }),
  agents: Object.freeze({
    program: 'Program', machine: 'Machine', projects: 'Projects', file: 'File', folder: 'Folder', all: 'All', claude: 'Claude Code', json: 'JSON', here: 'This', other: 'Other', full: 'Full paths',
  }),
  // The nouns of a count, in the plural; the singular is the same word without its s: 1 call, 3 calls.
  nouns: Object.freeze({
    call: 'calls', project: 'projects', secret: 'secrets', target: 'targets', command: 'commands',
  }),
  // The pages of a table: the dropdown says Page 2, and the range reads 101–200 of 262. The pill on the dropdown counts the new
  // lines that wait on page 1, and its tooltip says so.
  pager: Object.freeze({ page: 'Page', previous: 'Previous page', next: 'Next page' }),
  of: 'of',
  newLine: 'new line is on page 1',
  newLines: 'new lines are on page 1',
  // The size of the output of a call: out 37B, err 0B.
  bytes: Object.freeze({ out: 'out', err: 'err' }),
  states: Object.freeze({ up: 'up', down: 'down' }),
  // The file and the folder of the text of Agents.
  files: Object.freeze({
    claude: '~/.claude.json', any: 'any', here: 'where it runs', own: 'your agent\'s own file',
  }),
  network: 'Network',
  networkColumns: Object.freeze({
    address: 'From', program: 'Program', state: 'State', last: 'Last', calls: 'Calls', projects: 'Projects',
  }),
  clientStates: Object.freeze({ connected: 'connected', not: 'not connected', wrong: 'wrong token' }),
  never: 'never',
  // Warnings of a danger, at most 8 words each.
  warnings: Object.freeze({
    plain: 'Not encrypted', token: 'Token needed', notListening: 'not listening',
  }),
  token: 'Token',
  // The texts of a stream that is not there.
  messages: Object.freeze({
    ended: 'Session stopped. Run ksproxy start again.',
    lost: 'No connection to the page. Trying again.',
    tabs: 'Too many tabs',
    key: 'Key needed',
  }),
});

// The text of a project that the page cannot use: the server side sends it as the project's error, so for a screen it is
// data. Never the error itself, which can name a path or a value of the file.
export const PROJECT_ERRORS = Object.freeze({ unreadable: 'could not read the inventory', notValid: 'not valid' });

// The sentences that ksproxy --help and the Commands screen share, in the form of the help: the page adds the capital and
// the full stop (commands.js). {pattern} is the pattern of a log line: each of the two fills it.
export const SHARED = Object.freeze({
  project: 'use the project NAME (projects/NAME.json), or default (inventory.json)',
  logFormat: "the log lines as a pattern of fields, such as '{pattern}', or json",
});

// A count with its noun in the right number: counted(1, 'call') is 1 call, counted(3, 'call') is 3 calls.
export const counted = (n, name) => `${n} ${n === 1 ? WORDS.nouns[name].slice(0, -1) : WORDS.nouns[name]}`;

// Every text of the list, one by one.
export function allWords(list = WORDS) {
  return Object.values(list).flatMap((one) => (typeof one === 'string' ? [one] : allWords(one)));
}
