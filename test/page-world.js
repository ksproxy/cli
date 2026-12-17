import { logFields } from '../src/audit.js';
import {
  countsLine, forwardLine, helloLine, listenerLine, logLine, pathsLine, projectLine, projectsLine, recordLine, rememberedLine, secretsLine, targetLine,
} from '../src/web/lines.js';

// Made-up lines of the stream of the web page, as src/web/state.js gives them, for the tests of the page. Built with the
// functions of src/web/lines.js, so that every line has the shape of a real one. Every name is made up.

// A fixed time, in local time, so that the hours and minutes of the charts are the same everywhere.
export const NOW = new Date(2026, 11, 15, 14, 2, 30).getTime();
export const MINUTE = 60 * 1000;
export const HOUR = 60 * MINUTE;
const SINCE = new Date(2026, 11, 15, 13, 41, 0).toISOString();

// The entry of a call, and the line of the log of an entry of project at the place at, ms before NOW.
export const call = (extra = {}) => ({
  tool: 'ssh_exec', kind: 'ssh', target: 'web1', command: 'uptime', decision: 'allowed', rule: 'uptime', exitCode: 0, durationMs: 300, ...extra,
});

export function logOf(project, entry, at, ago = 0) {
  const ms = NOW - ago;
  const cells = logFields({ ts: new Date(ms).toISOString(), ...entry }, { project: project === 'default' ? null : project, several: true });
  return logLine({
    project, at, ms, cells,
  });
}

const targetOf = (project, kind, name, state, extra = {}) => targetLine({
  project,
  kind,
  name,
  description: `the ${name} target`,
  state,
  since: SINCE,
  otherRules: false,
  running: 0,
  fields: [{ name: 'readOnly', value: 'true' }, { name: 'maxOutputKiB', value: '256' }],
  rules: { allow: ['select count(*) from invoices', 'uptime'], block: ['delete from invoices'] },
  // The entry as written, as jsonOf gives it: what is not shown is [hidden], a list one [hidden].
  json: {
    name, host: '[hidden]', readOnly: true, maxOutputKiB: 256, options: '[hidden]', auth: { tokenEnv: 'BILLING_TOKEN', headerName: '[hidden]' }, allow: ['select count(*) from invoices', 'uptime'], block: ['delete from invoices'], futureField: { host: '[hidden]' },
  },
  ...extra,
});

const minutes = (list) => list.map(([ago, allowed, denied]) => ({ at: Math.floor((NOW - ago) / MINUTE) * MINUTE, allowed, denied }));
const hours = (list) => list.map(([ago, allowed, denied]) => ({ at: NOW - (NOW % HOUR) - ago * HOUR, allowed, denied }));

export function countsOf(project, kind, name, extra = {}) {
  return countsLine({
    project,
    kind,
    name,
    hours: hours([[0, 7, 1], [1, 21, 2]]).map((b) => [b.at, b.allowed, b.denied]),
    minutes: minutes([[0, 2, 0], [2 * MINUTE, 3, 1], [30 * MINUTE, 4, 0]]).map((b) => [b.at, b.allowed, b.denied]),
    rules: [['allow[0]', 20, 0], ['allow', 3, 0], ['block[0]', 0, 2], ['no-rule', 0, 4], ['built-in', 0, 1], ['reviewer', 2, 1]],
    ...extra,
  });
}

// One project, billing, that runs here with three targets, a port forward and secrets.
// Made-up paths of node and of the script: never real ones.
export const NODE_PATH = '/opt/node/bin/node';
export const BIN_PATH = '/opt/ksproxy/bin/ksproxy.js';

export function oneProject() {
  return [
    helloLine({ stopping: false }),
    pathsLine({ node: NODE_PATH, bin: BIN_PATH }),
    projectsLine({ names: ['billing'], problem: false }),
    projectLine({
      project: 'billing', word: 'running here', own: true, error: null, startedAt: SINCE, calls: 5, lastCall: SINCE, more: 0,
      targets: [{ kind: 'pg', name: 'billing-db' }, { kind: 'rds', name: 'cache' }, { kind: 'http', name: 'invoices-api' }], forwards: ['grafana-ui'],
    }),
    targetOf('billing', 'pg', 'billing-db', 'up'),
    targetOf('billing', 'rds', 'cache', 'down'),
    targetOf('billing', 'http', 'invoices-api', 'up', { rules: null, fields: [], json: null }),
    forwardLine({
      project: 'billing', name: 'grafana-ui', description: 'the dashboards', port: 3000, state: 'up', open: true,
    }),
    countsOf('billing', 'pg', 'billing-db'),
    countsOf('billing', 'rds', 'cache'),
    secretsLine({
      project: 'billing',
      known: true,
      items: [
        { name: 'BILLING_DB_PASSWORD', source: 'store', since: '2026-12-04', state: 'set', usedBy: [{ kind: 'pg', name: 'billing-db' }] },
        { name: 'CACHE_PASSWORD', source: 'typed', since: '2026-12-15', state: 'set', usedBy: [{ kind: 'rds', name: 'cache' }] },
        { name: 'INVOICES_API_KEY', source: 'command', since: null, state: 'missing', usedBy: [{ kind: 'http', name: 'invoices-api' }] },
      ],
    }),
    rememberedLine({ items: [{ name: 'OLD_API_TOKEN', since: '2026-09-30' }, { name: 'CACHE_PASSWORD', since: '2026-09-30' }] }),
    listenerLine({
      record: {
        addresses: ['192.0.2.20:7443'],
        tls: false,
        clients: [
          { from: '192.0.2.31', client: 'claude-code 2.1', open: 1, lastCall: SINCE, calls: 35, wrong: 0, projects: ['billing'] },
          { from: '192.0.2.44', client: 'example-agent 0.4', open: 0, lastCall: null, calls: 0, wrong: 0, projects: [] },
          { from: '192.0.2.50', client: 'unknown', open: 0, lastCall: null, calls: 0, wrong: 3, projects: [] },
        ],
      },
      token: { state: 'ok', created: SINCE, expires: new Date(NOW + 2 * 24 * HOUR).toISOString() },
    }),
    logOf('billing', call({ kind: 'pg', target: 'billing-db', command: 'select count(*) from invoices' }), '1:1:100', 5000),
    logOf('billing', call({ kind: 'rds', target: 'cache', command: 'ttl session:88', durationMs: 600 }), '1:1:200', 9000),
    logOf('billing', call({ decision: 'refused', short: 'not on allowlist', reason: 'no', command: 'reboot', kind: 'ssh', target: 'web1' }), '1:1:300', 12000),
    logOf('billing', call({ kind: 'http', tool: 'http_request', target: 'invoices-api', command: 'GET /v1/invoices/9999', exitCode: 1, httpStatus: 404 }), '1:1:400', 20000),
  ];
}

// Three projects: billing and default run, shop is stopped and another terminal's, with the secrets not known there.
export function manyProjects() {
  return [
    ...oneProject().filter((l) => l.t !== 'projects'),
    projectsLine({ names: ['billing', 'default', 'shop'], problem: false }),
    projectLine({
      project: 'default', word: 'running elsewhere', own: false, error: null, startedAt: SINCE, calls: 9, lastCall: SINCE, more: 0,
      targets: [{ kind: 'kube', name: 'k8s-dev' }, { kind: 'ssh', name: 'web1' }, { kind: 'ssh', name: 'web2' }], forwards: [],
    }),
    targetOf('default', 'kube', 'k8s-dev', 'up'),
    targetOf('default', 'ssh', 'web1', 'up'),
    targetOf('default', 'ssh', 'web2', 'down'),
    countsOf('default', 'kube', 'k8s-dev'),
    countsOf('default', 'ssh', 'web1'),
    secretsLine({
      project: 'default',
      known: false,
      items: [{ name: 'CRM_DB_PASSWORD', source: null, since: null, state: null, usedBy: [{ kind: 'ssh', name: 'web1' }] }],
    }),
    projectLine({
      project: 'shop', word: 'stopped', own: false, error: 'cannot read the inventory', startedAt: null, calls: 0, lastCall: null, more: 0, targets: [], forwards: [],
    }),
    logOf('default', call({ target: 'web1', command: 'df -h /data', exitCode: 1 }), '1:2:100', 3000),
    logOf('default', call({ kind: 'kube', tool: 'kubectl', target: 'k8s-dev', args: ['get', 'pods', '-n', 'web'] }), '1:2:200', 1000),
  ];
}

// No project at all.
export const noProject = () => [helloLine({ stopping: false }), projectsLine({ names: [], problem: false })];

// A record line of one entry, with its detail.
export const recordOf = (project, at, entry) => recordLine({
  project, at, cells: logFields({ ts: new Date(NOW).toISOString(), ...entry }, { project, several: true, verbose: true, plain: true }), entry,
});

// The two things of the browser that the folding of panels needs, as stand-ins for env.panels and env.matchMedia: a store that
// keeps what was set (and every set, in `sets`), and a matchMedia that says whether the screen is a phone.
export function panelEnv(initial = { c: [], o: [] }, phone = false) {
  const held = { value: initial, sets: [] };
  return {
    held,
    panels: { get: () => held.value, set: (panels) => { held.value = panels; held.sets.push(panels); } },
    matchMedia: (query) => ({ media: query, matches: phone && query === '(max-width: 480px)' }),
  };
}

// An answer of the rule test as the page holds it (test-parts.js answerOf): an allowed one with marks, made up.
export const testAnswer = (extra = {}) => ({
  verdict: 'allowed',
  ruleAt: 'allow[0]',
  rule: 'select count(*) from invoices',
  reason: null,
  marks: [{ from: 0, to: 6, role: 'match' }, { from: 7, to: 15, role: 'match' }],
  why: null,
  text: 'select count(*) from invoices',
  ts: new Date(NOW - 3600000).toISOString(),
  ...extra,
});

// The state of the test popup of the target billing/pg/billing-db, open; change sets more of it.
export const testState = (change = {}) => ({
  open: true,
  rule: null,
  input: 'select count(*) from invoices',
  answer: null,
  asked: 'select count(*) from invoices',
  examples: null,
  busy: false,
  project: 'billing',
  kind: 'pg',
  name: 'billing-db',
  state: null,
  note: false,
  ...change,
});

// The record of a line of the log that has the version of its rules, as the server gives it.
export const ruledRecord = (extra = {}) => recordOf('billing', '1:1:100', call({
  tool: 'postgres_query', kind: 'pg', target: 'billing-db', query: 'select count(*) from invoices', rule: 'select count(*) from invoices', ruleAt: 'allow[0]', rulesVersion: 'abcdef012345', ...extra,
}));
