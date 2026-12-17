// The single list of the words of the page. Every text of its own that a screen shows stands here, and views.js takes
// it from here. Titles and labels begin with a capital, values do not. The words of the CLI are used where there is one.

export const WORDS = Object.freeze({
  brand: 'ksproxy',
  menu: Object.freeze({
    overview: 'Overview', targets: 'Targets', logs: 'Logs', secrets: 'Secrets', agents: 'Agents',
  }),
  // The columns of the log table, in order.
  columns: Object.freeze({
    time: 'Time', kind: 'Kind', name: 'Name', status: 'Status', duration: 'Duration', command: 'Command',
  }),
  filters: Object.freeze({ project: 'Project', name: 'Name', status: 'Status' }),
  search: 'Search',
  filter: 'Filter',
  calls: 'calls',
  allowed: 'allowed',
  denied: 'denied',
  pause: 'Pause',
  resume: 'Resume',
  older: 'Older',
  copy: 'Copy',
  copyJson: 'Copy JSON',
  copied: '✓',
  noLogs: 'No logs',
  noSecrets: 'No secrets',
  charts: Object.freeze({
    minute: 'Calls per minute', hour: 'Calls per hour', ten: 'Calls, last 10 minutes', logs: 'Logs shown',
  }),
  projects: 'Projects',
  forwards: 'Port forwards',
  listener: 'Listener',
  settings: 'Settings',
  rules: 'Rules',
  // The names of the rules of a target.
  rule: Object.freeze({
    allow: 'allow', block: 'block', builtIn: 'built-in', reviewer: 'reviewer',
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
    program: 'Program', machine: 'Machine', projects: 'Projects', file: 'File', folder: 'Folder', all: 'All', claude: 'Claude Code', json: 'JSON', here: 'This', other: 'Other', check: 'Check', full: 'Full paths',
  }),
  summary: Object.freeze({ of: 'of', projects: 'projects', running: 'running' }),
  states: Object.freeze({ up: 'up', down: 'down' }),
  // The file and the folder of the text of Agents, and the two words of Check: the tool it calls and the status of its line.
  files: Object.freeze({
    claude: '~/.claude.json', any: 'any', here: 'the folder where the command runs', own: 'your agent\'s own file',
  }),
  check: Object.freeze({ waiting: 'list_targets', done: 'LIST' }),
  network: 'Network',
  networkColumns: Object.freeze({
    address: 'Address', program: 'Program', state: 'State', last: 'Last call', calls: 'Calls', projects: 'Projects',
  }),
  clientStates: Object.freeze({ connected: 'connected', not: 'not connected', wrong: 'wrong token' }),
  never: 'never',
  // Warnings of a danger, at most 8 words each.
  warnings: Object.freeze({
    open: 'Open to every program on this machine', plain: 'Not encrypted', token: 'Token needed', notListening: 'not listening',
  }),
  token: 'Token',
  // The texts of a stream that is not there.
  messages: Object.freeze({
    ended: 'Start has ended. Run it again and open its new address.',
    lost: 'No connection to the page. Trying again.',
    tabs: 'too many tabs',
    key: 'Key needed',
  }),
});

// Every text of the list, one by one.
export function allWords(list = WORDS) {
  return Object.values(list).flatMap((one) => (typeof one === 'string' ? [one] : allWords(one)));
}
