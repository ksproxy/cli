// Everything an AI agent can receive from ksproxy, recorded in test/golden/agent-answers.txt, so that a rewording shows
// every changed line. After a change that is meant, write the file again with UPDATE_GOLDEN=1.
import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { KINDS, kindByKey } from '../src/kinds/index.js';
import { ownKind } from '../src/kinds/own.js';
import { answerOf } from '../src/kinds/mcp/answer.js';
import { exportTools, indexTools, toolsFileText } from '../src/kinds/mcp/export.js';
import {
  CONNECTING_WHY, answerCall, callTool, keepTunnel, noSessionText, reviewRoute, toolDefinitions,
} from '../src/server/tools.js';
import { CALL_FAILED, callRefusal } from '../src/server/broker.js';
import { handleMessage, instructionsFor } from '../src/server/mcp.js';
import { writeSession } from '../src/server/session.js';
import { allProjects } from '../src/inventory/all-projects.js';
import { FOLDER_HOLDS_PROTECTED } from '../src/kinds/local/folder.js';
import { agentMdText } from '../src/cli/agent-md.js';
import { tempDir } from './temp.js';

const GOLDEN = path.join(path.dirname(fileURLToPath(import.meta.url)), 'golden');
const WRITE = process.env.UPDATE_GOLDEN === '1';

function golden(name, text) {
  const file = path.join(GOLDEN, name);
  if (WRITE) {
    fs.mkdirSync(GOLDEN, { recursive: true });
    fs.writeFileSync(file, text);
    return;
  }
  const expected = fs.readFileSync(file, 'utf8');
  if (text === expected) return;
  const a = text.split('\n');
  const b = expected.split('\n');
  const at = a.findIndex((line, i) => line !== b[i]);
  const line = at === -1 ? Math.min(a.length, b.length) : at;
  assert.fail(`${name} differs from the recorded output at line ${line + 1}:\nnow:      ${a[line]}\nrecorded: ${b[line]}`);
}

let base;
let work;
let env;
let server;
let port;

const out = [];
const say = (...lines) => out.push(...lines);
const section = (title) => say('', `======== ${title} ========`);
// Inputs that were meant to be refused and were not: a mistake of this test.
const allowedByMistake = [];

// Temp paths as names, and a long run of one text as its count.
function tidy(text) {
  return String(text)
    .split(work).join('<folder>')
    .split(base).join('<tmp>')
    .replace(/(.)\1{39,}/g, (all, ch) => `<${JSON.stringify(ch)} x ${all.length}>`)
    .replace(/(.{2,8}?)\1{15,}/g, (all, piece) => `<${JSON.stringify(piece)} x ${all.length / piece.length}>`)
    .replace(/^(.*)(?:\n\1$){3,}/gm, (all, line) => `${line}\n<the line before, ${all.split('\n').length} times in all>`);
}

const shownInput = (input) => tidy(JSON.stringify(input, (key, value) => (typeof value === 'bigint' ? `${value}n` : value)));

before(async () => {
  base = fs.realpathSync(tempDir('ks-ga-', os.tmpdir()));
  work = path.join(base, 'work');
  for (const dir of ['sub', 'secrets', 'docs', 'guarded']) fs.mkdirSync(path.join(work, dir), { recursive: true });
  for (const [name, text] of [['a.txt', 'a\n'], ['.env', 'x\n'], ['docs/a.md', 'a\n'], ['guarded/k', 'k\n'], ['p.sed', 'p\n']]) {
    fs.writeFileSync(path.join(work, name), text);
  }
  fs.writeFileSync(path.join(work, 'big.txt'), `${'y'.repeat(99)}\n`.repeat(3000));
  fs.writeFileSync(path.join(base, 'outside.txt'), 'o\n');
  fs.symlinkSync(path.join(base, 'outside.txt'), path.join(work, 'link'));
  fs.symlinkSync(path.join(base, 'nothing-here'), path.join(work, 'dangling'));
  fs.symlinkSync('/proc/self', path.join(work, 'procl'));
  fs.symlinkSync(path.join(base, 'st'), path.join(work, 'stlink'));
  const manifests = path.join(base, 'manifests');
  fs.mkdirSync(path.join(manifests, 'dir'), { recursive: true });
  fs.writeFileSync(path.join(manifests, 'app.yaml'), 'kind: Pod\n');
  fs.mkdirSync(path.join(base, 'files'));
  fs.writeFileSync(path.join(base, 'files', 'app.properties'), 'a=b\n');
  fs.writeFileSync(path.join(base, 'files', 'server.pem'), 'p\n');
  fs.mkdirSync(path.join(base, 'files', 'linked'));
  fs.symlinkSync(path.join(base, 'outside.txt'), path.join(base, 'files', 'linked', 'l'));
  execFileSync('mkfifo', [path.join(base, 'files', 'pipe')]);
  fs.writeFileSync(path.join(base, 'db.sqlite'), '');
  fs.mkdirSync(path.join(base, 'st'));
  fs.writeFileSync(path.join(base, 'st', 'x.yaml'), 'kind: Pod\n');
  env = {
    PATH: '/usr/bin:/bin', HOME: path.join(base, 'home'), KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg'),
  };
  server = net.createServer();
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  port = server.address().port;
});

after(async () => {
  await new Promise((resolve) => server.close(resolve));
});

// ---- the agent notes of one target ----

function mcpTarget(extra = {}) {
  return {
    kind: 'mcp', name: 'jira', description: 'Jira', allow: ['jira_get', { tool: 'jira_add', arguments: { key: 'regex(SHOP-[0-9]+)' } }],
    block: [], arguments: {}, timeoutSeconds: 60, tools: ['jira_get', 'jira_add'], state: 'up', ...extra,
  };
}

const sql = (kind, extra = {}) => ({
  kind, name: `${kind}-db`, description: 'shop data', allow: ['select \\* from t where id = *'], state: 'up', ...extra,
});

// For every kind a plain target and the variants that change lines of its notes, as [title, fields] over the plain one.
function sectionCases() {
  const blocked = { block: ['drop ...'] };
  const review = { review: true };
  const down = { state: 'down' };
  const common = [['with block rules', blocked], ['with review', review]];
  const sqlCases = [...common, ['changes allowed', { readOnly: false }]];
  const httpCases = [['with block rules', { block: ['DELETE /...'] }], ['with review', review], ['allow any', { allow: 'any' }]];
  return {
    ssh: [
      {
        name: 'web1', description: 'web box', allow: ['uptime', 'df -h'], state: 'up',
      },
      [...common, ['allow any', { allow: 'any' }], ['empty allowlist, no description', { allow: [], description: '' }],
        ['a regex rule', { allow: ['regex(uptime)'] }], ['a rule with a word that is not plain', { allow: ['grep "a|b" x'] }],
        ['jumps', { jumps: ['ssh bastion1'] }], ['jumps and a rule that is not plain', { jumps: ['ssh bastion1'], allow: ['regex(a)'] }],
        ['jumps and init', { jumps: ['ssh bastion1'], init: ['sh'], allow: ['regex(a)'] }], ['init', { init: ['sh'] }], ['down', down]],
    ],
    kubernetes: [
      {
        name: 'lab', description: 'lab cluster', allow: ['get ...'], manifestRoots: [], state: 'up',
      },
      [...common, ['manifest folders', { manifestRoots: ['/srv/lab/manifests'] }], ['file folders', { fileRoots: ['/srv/lab/config'] }], ['down', down]],
    ],
    local: [
      {
        name: 'infra', description: 'terraform repo', allow: ['git status'], cwd: '/srv/infra', state: 'up',
      },
      [...common.slice(0, 1), ['with review', { review: true, programs: ['git', 'ls'] }], ['paths', { paths: ['docs', 'out/*'] }],
        ['paths and programs', { paths: ['docs'], listedPrograms: ['cat', 'ls'] }],
        ['paths and review', { paths: ['docs'], review: true, programs: ['ls'] }], ['down', down]],
    ],
    http: [{
      name: 'api', description: 'an api', allow: ['GET /v1/...'], state: 'up',
    }, httpCases],
    command: [{
      name: 'deploy', description: 'deploy tool', allow: ['status'], state: 'up',
    }, common],
    elasticsearch: [{
      name: 'es-logs', description: 'logs', allow: ['GET /_cat/...'], state: 'up',
    }, httpCases],
    rabbitmq: [{
      name: 'mq1', description: 'queues', allow: ['GET /api/overview'], state: 'up',
    }, httpCases],
    redis: [{
      name: 'cache', description: 'cache', allow: ['GET *'], state: 'up',
    }, [...common, ['allow any', { allow: 'any' }]]],
    postgres: [sql('postgres'), sqlCases],
    mysql: [sql('mysql'), sqlCases],
    sqlite: [sql('sqlite'), sqlCases],
    oracle: [sql('oracle'), sqlCases],
    mongodb: [{
      name: 'docs', description: 'documents', allow: ['find orders'], writes: false, joins: false, database: 'shop', state: 'up',
    }, [...common, ['writes on', { writes: true }], ['joins on', { joins: true }]]],
    kafka: [{
      name: 'events', description: 'events', allow: ['topics --list'], writes: false, state: 'up',
    }, [...common, ['writes on', { writes: true }]]],
    cassandra: [sql('cassandra', { keyspace: 'events' }), [...sqlCases, ['no keyspace', { keyspace: null }]]],
    mcp: [mcpTarget(), [['block rules and fixed arguments', { block: ['jira_delete'], arguments: { project: 'SHOP' } }], ['no tools', { tools: [] }], ['empty allowlist', { allow: [] }]]],
    mssql: [sql('mssql'), sqlCases],
  };
}

const OWN = ownKind({
  name: 'vault', program: '/usr/local/bin/vault', args: ['kv'], description: 'Run one vault command.',
});

test('golden agent: the notes and the tool definition of every kind', () => {
  const cases = sectionCases();
  assert.deepEqual(Object.keys(cases), KINDS.map((kind) => kind.key));
  for (const kind of KINDS) {
    const [plain, variants] = cases[kind.key];
    section(`${kind.key}: agent notes`);
    for (const [title, extra] of [['plain', {}], ...variants]) {
      say(`-- ${title}`, kind.agentSection({ kind: kind.key, ...plain, ...extra }));
    }
    section(`${kind.key}: tool definition`);
    say(JSON.stringify(kind.tool.definition, null, 2), `bullet: ${kind.toolBullet}`, `cut hint: ${kind.cutHint ?? '(none)'}`);
  }
  section('a kind of the owner');
  say(OWN.agentSection({ name: 'v1', description: '', allow: ['get *'] }), JSON.stringify(OWN.tool.definition, null, 2), OWN.toolBullet);
  section('tools/list');
  say('every kind, when the inventory cannot be read:', JSON.stringify(toolDefinitions(null).map((tool) => tool.name)));
  say('an empty inventory:', JSON.stringify(toolDefinitions({}), null, 2));
});

// ---- the refusals of decide ----

// kind, then groups of [title of the target, target, inputs]; every input is meant to be refused.
function refusals(kind, groups, decideEnv = env) {
  for (const [title, target, inputs] of groups) {
    say(`-- target: ${title}`);
    for (const input of inputs) {
      const decision = kind.decide({ name: 't', ...target }, input, decideEnv);
      say(`input: ${shownInput(input)}`);
      if (decision.allowed) {
        allowedByMistake.push(`${kind.key} ${title} ${shownInput(input)}`);
        say('  ALLOWED');
        continue;
      }
      say(`  reason: ${tidy(decision.reason)}`, `  short: ${tidy(decision.short)}`);
      const route = reviewRoute(kind, decision, true);
      if (route?.note) say(`  note: ${tidy(route.note)}`);
    }
  }
}

const long = (n, ch = 'a') => ch.repeat(n);
const SLOW = 'regex((a+)+b)';
const many = (n, word = 'a') => Array(n).fill(word).join(' ');

// The refusals of the block list, which every kind that reads words shares.
function blockCases(word) {
  return [
    ['a block word rule', { allow: [], block: [`${word} x`] }, [`${word} x`]],
    ['a block regex rule, a long command', { allow: [], block: [`regex(${word} y)`] }, [`${word} ${long(1100)}`]],
    ['a block regex rule that cannot be tried', { allow: [], block: ['regex(()'] }, [`${word} x`]],
    ['a slow block regex rule', { allow: [], block: [SLOW] }, [`${long(40)}c`]],
  ];
}

function sshRefusals() {
  const t = (extra) => ({ allow: ['uptime', 'cat *', 'ls ...'], ...extra });
  refusals(kindByKey('ssh'), [
    ['rules', t({}), ['reboot', '', '   ', long(4097), 'ls;id', 'ls "x"', 'ls \u0001', 'ls é', '-V', 'ls\nid', 5,
      `reboot ${many(64)}`, `reboot ${long(201)}`, 'reboot ==x', '=reboot', 'reboot a:=b', 'A=1']],
    ['empty allowlist', t({ allow: [] }), ['uptime']],
    ['jumps', t({ jumps: ['ssh bastion1'] }), ['ls a|b']],
    ['jumps, a rule that names a word that is not plain', t({ jumps: ['ssh bastion1'], allow: ['regex(ls a\\|b)'] }), ['ls a|b']],
    ['jumps, the word "=x"', t({ jumps: ['ssh bastion1'] }), ['ls =x']],
    ['init, the word "a==b"', t({ init: ['sh'] }), ['ls a==b']],
    ['jumps not usable', t({ jumps: [] }), ['uptime']],
    ['init not usable', t({ init: [] }), ['uptime']],
    ['jumps with "any"', { allow: 'any', jumps: ['ssh bastion1'] }, ['uptime']],
    ['init with "any"', { allow: 'any', init: ['sh'] }, ['uptime']],
    ['any', { allow: 'any' }, ['', '  ', long(4097), 'a\u0000b', 'a\nb', '-x', 5]],
    ['a slow regex rule', { allow: [SLOW] }, [`${long(40)}c`, `${long(40)}!`]],
    ...blockCases('rm'),
    ['any with a block rule', { allow: 'any', block: ['rm ...'] }, ['rm -rf /']],
  ]);
}

function kubeRefusals() {
  const roots = [path.join(base, 'manifests')];
  const fileRoots = [path.join(base, 'files')];
  const t = (extra) => ({
    allow: ['get ...'], manifestRoots: roots, fileRoots, protected: [], ...extra,
  });
  const open = t({ allow: ['regex(.*)'] });
  const state = path.join(base, 'st');
  refusals(kindByKey('kubernetes'), [
    ['get only', t({}), [[], ['get', ''], ['get', 'a\nb'], 'get pods', ['delete', 'pod', 'x'], ['describe', 'pod']]],
    ['empty allowlist', t({ allow: [] }), [['get', 'pods']]],
    ['the gate', open, [
      ['-n', 'web', 'get'], ['config', 'view'], ['exec', 'p'], ['create', 'token', 'x'], ['cluster-info', 'dump'], ['auth', 'reconcile'],
      ['apply', 'edit-last-applied'], ['get', 'secrets'], ['get', 'pods', '--'], ['get', '--', 'x'], ['get', '--server=https://example.com'],
      ['get', '--kubeconfig=x'], ['get', '-ojson'], ['get', '--raw=/x'], ['get', 'pods', '-o', 'go-template=x'], ['get', 'pods', '-o'],
      ['apply', '-f'], ['apply', '-f', '-'], ['apply', '-f', 'https://example.com/a.yaml'], ['apply', '-f', path.join(base, 'manifests', 'no.yaml')],
      ['apply', '-f', path.join(base, 'outside.txt')], ['apply', '-f', path.join(base, 'manifests', 'dir')],
      ['create', 'configmap', 'c', '--from-file='], ['create', 'secret', 'generic', 'c', '--from-file=/x'], ['apply', '--from-file=/x'],
      ['create', 'configmap', 'c', '--from-file=a,b'], ['create', 'configmap', 'c', '--from-file==b'],
      ['create', 'configmap', 'c', `--from-file=${path.join(base, 'outside.txt')}`],
      ['create', 'configmap', 'c', `--from-file=${path.join(base, 'files', 'none')}`],
      ['create', 'configmap', 'c', '--from-file=rel'],
      ['create', 'configmap', 'c', `--from-file=${path.join(base, 'files', 'server.pem')}`],
      ['create', 'configmap', 'c', `--from-file=${path.join(base, 'files', 'linked')}`],
      ['create', 'configmap', 'c', `--from-file=${path.join(base, 'files', 'pipe')}`],
      ['get', '/proc/1'], ['get', `${state}/x`], ['get', 'a=../'.repeat(700)],
      ['cp', 'a', 'pod:/b'], ['port-forward', 'pod/x', './x'], ['kustomize', '--x=1'], ['kustomize'],
    ]],
    ['the gate, rules that write the verb', t({ allow: ['cp ...', 'kustomize ...', 'edit ...'] }), [
      ['cp', 'a', 'pod:/b'], ['edit', './x'], ['kustomize', '--enable-helm=true'], ['kustomize'], ['edit', 'x', '-v=9'],
    ]],
    ['a flag value of kustomize', t({ allow: ['kustomize . ...'] }), [['kustomize', '.', '-n=web']]],
    ['-f inside a combined word that a rule writes', t({ allow: ['get -Af x'] }), [['get', '-Af', 'x']]],
    ['no manifest and file folders', t({ allow: ['regex(.*)'], manifestRoots: [], fileRoots: [] }), [
      ['apply', '-f', 'a.yaml'], ['create', 'configmap', 'c', '--from-file=/x'],
    ]],
    ['ksproxy\'s own files as a manifest', t({ allow: ['regex(.*)'], manifestRoots: [base] }), [['apply', '-f', path.join(base, 'st', 'x.yaml')]]],
    ['protected files cannot be read', t({ allow: ['regex(.*)'], protectedProblem: true }), [
      ['create', 'configmap', 'c', `--from-file=${path.join(base, 'files', 'app.properties')}`],
    ]],
    ['protected file', t({ allow: ['regex(.*)'], protected: [path.join(base, 'files', 'app.properties')] }), [
      ['create', 'configmap', 'c', `--from-file=${path.join(base, 'files', 'app.properties')}`],
      ['create', 'configmap', 'c', `--from-file=${path.join(base, 'files')}`],
    ]],
    ['block', t({ block: ['get pods'] }), [['get', 'pods']]],
  ]);
  say(`not reviewed: ${kindByKey('kubernetes').notForReview(['delete'])}`);
}

function localRefusals() {
  const t = (extra) => ({
    cwd: work, allow: ['cat *', 'git status'], protected: [], ...extra,
  });
  const open = t({ allow: ['cat ...'] });
  const reviewed = t({ review: true, programs: ['ls', 'cat'], allow: ['git status'] });
  const listed = t({ allow: ['git status'], paths: ['docs'], listedPrograms: ['cat', 'sed', 'tar', 'find'] });
  refusals(kindByKey('local'), [
    ['rules', t({}), ['rm x', '', long(4097), 'cat a|b', 'cat \u0001', 'cat -n', 'cat ~x', 'cat ../x', 'cat link', 'cat dangling',
      'cat procl/x', `cat ${long(300)}`, `cat ${long(600)}`, 'cat .env', 'cat stlink/x', `cat ${path.join(base, 'outside.txt')}`, '-x', 'cat "a"']],
    ['a protected path', t({ allow: ['cat ...'], protect: ['guarded'] }), ['cat guarded/k']],
    ['a regex rule that writes "~"', t({ allow: ['regex(cat ~x)'] }), ['cat ~x']],
    ['a regex rule of another program', t({ allow: ['regex(cat x|dog y)'] }), ['dog y']],
    ['no list', t({ allow: 'any' }), ['ls']],
    ['empty allowlist', t({ allow: [] }), ['ls']],
    ['no usable rule', t({ allow: ['* x'] }), ['ls']],
    ['folder missing', t({ cwd: path.join(base, 'none') }), ['ls']],
    ['folder not acceptable', t({ cwd: '/' }), ['ls']],
    ['regex rules', t({ allow: ['regex(cat (\\S+))'] }), ['dog x', 'cat ~x', 'cat -o~x', 'cat ../x']],
    ['two programs, one regex', t({ allow: ['regex((cat|dog) x)', 'regex(cat .*)'] }), ['dog y']],
    ['paths', t({ allow: ['cat ...'], paths: ['docs'] }), ['cat a.txt']],
    ['listed programs', listed, ['ls', 'cat a.txt', 'cat /etc/x', 'sed -f p.sed docs/a.md', 'sed e docs/a.md', 'tar --checkpoint-action=x docs', 'tar -cf host:docs', 'find docs -exec x']],
    ['review', reviewed, ['rm x', 'ls -a=1', 'ls a|b', 'ls ../x', 'ls -l']],
    ['review and paths', t({ review: true, programs: ['ls'], paths: ['docs'], allow: ['git status'] }), ['ls a.txt']],
    ['block', t({ block: ['cat a.txt'] }), ['cat a.txt']],
    ['a rule with a wildcard', open, ['cat --x=1']],
  ]);
}

function commandRefusals(kind) {
  const t = (extra) => ({
    program: '/usr/bin/true', args: ['-x', 'kv'], allow: ['status', 'run ...', 'get *'], ...extra,
  });
  refusals(kind, [
    ['rules', t({}), ['stop', '', long(4097), 'a;b', 'a\u0001', '-v', 'run -x', 'run /proc/1', `run ${path.join(base, 'st')}/x`,
      `run ${base}`, `run ${'a=../'.repeat(700)}`, `stop ${many(64)}`]],
    ['empty allowlist', t({ allow: [] }), ['status']],
    ['block', t({ block: ['status'] }), ['status']],
  ]);
}

const HTTP_REQUEST_FAULTS = [
  5, { method: 'GET', path: '/', headers: {} }, { method: 1, path: '/' }, { method: 'CONNECT', path: '/' }, { method: 'G3T', path: '/' },
  { method: 'GET', path: 1 }, { method: 'GET', path: `/${long(2100)}` }, { method: 'GET', path: '/a b' }, { method: 'GET', path: 'a' },
  { method: 'GET', path: '/a?b' }, { method: 'GET', path: '/a\\b' }, { method: 'GET', path: '/a@b' }, { method: 'GET', path: '/a;b' },
  { method: 'GET', path: '/a//b' }, { method: 'GET', path: '/a/..' }, { method: 'GET', path: '/a%z' }, { method: 'GET', path: '/a%2F' },
  { method: 'GET', path: '/a%C0%AE' }, { method: 'GET', path: '/a<b' }, { method: 'GET', path: '/aé' },
  { method: 'GET', path: '/', query: 'a=1' }, { method: 'GET', path: '/', query: Object.fromEntries(Array.from({ length: 51 }, (_, i) => [`q${i}`, 1])) },
  { method: 'GET', path: '/', query: { '': 1 } }, { method: 'GET', path: '/', query: { a: null } }, { method: 'GET', path: '/', query: { a: long(2049) } },
  { method: 'POST', path: '/', body: 'x' }, { method: 'POST', path: '/', body: JSON.parse(`${'['.repeat(70)}${']'.repeat(70)}`) },
  { method: 'POST', path: '/', body: [1n] }, { method: 'POST', path: '/', body: [long(70000)] },
];

// The refusals that the three kinds on the http engine share.
function httpShared(kind, base1) {
  refusals(kind, [
    ['the reader', { allow: [`GET ${base1}`] }, HTTP_REQUEST_FAULTS],
    ['rules', { allow: [`GET ${base1}`, `POST ${base1}/w +body`, `GET ${base1}/z +body`, 'regex(PUT .*)'] }, [
      { method: 'DELETE', path: `${base1}/x` }, { method: 'PURGE', path: `${base1}/x` }, { method: 'POST', path: `${base1}/w` },
      { method: 'GET', path: base1, body: {} }, { method: 'GET', path: base1, query: { _method: 'x' } },
      { method: 'POST', path: `${base1}/other`, body: {} },
      { method: 'PUT', path: base1, query: { _method: 'x' } },
      { method: 'DELETE', path: `${base1}/x`, query: { q: long(300) } },
    ]],
    ['a body is needed', { allow: [`PURGE ${base1} +body`] }, [{ method: 'PURGE', path: base1 }]],
    ['a rule that does not name a method', { allow: ['regex(.*)'] }, [
      { method: 'PURGE', path: base1 }, { method: 'GET', path: base1, body: {} }, { method: 'GET', path: base1, query: { _method: 'x' } },
    ]],
    ['any', { allow: 'any' }, [{ method: 'PURGE', path: base1 }, { method: 'HEAD', path: base1, body: {} }]],
    ['empty allowlist', { allow: [] }, [{ method: 'GET', path: base1 }]],
    ['block', { allow: [], block: [`GET ${base1}`] }, [{ method: 'GET', path: base1 }]],
    ['block regex', { allow: [], block: ['regex(GET .*)'] }, [{ method: 'GET', path: `/${long(1100)}` }, { method: 'GET', path: base1, query: { a: 1 } }]],
  ]);
}

function esRefusals() {
  const kind = kindByKey('elasticsearch');
  httpShared(kind, '/logs');
  const deep = JSON.parse(`${'{"a":'.repeat(40)}1${'}'.repeat(40)}`);
  const req = (method, p, extra = {}) => ({ method, path: p, ...extra });
  refusals(kind, [
    ['fixed refusals', { allow: ['regex(.*)'] }, [
      req('GET', '/_bulk'), req('POST', '/_nodes/shutdown'), req('GET', '/_nodes/reload_secure_settings'), req('GET', '/_search/pipeline'),
      req('GET', '/_search/template'), req('GET', '/_msearch/template'), req('GET', '/_plugins/geospatial'),
      req('PUT', '/_cluster/settings'), req('POST', '/_cluster/reroute'), req('PUT', '/_cluster/decommission'), req('PUT', '/_cluster/routing'),
      req('PUT', '/_query/settings'), req('GET', '/logs/_search', { query: { source: 'x' } }),
      req('DELETE', '/_all'), req('DELETE', '/'), req('DELETE', '/logs'), req('DELETE', '/_data_stream/a'),
      req('PUT', '/logs/_mapping'), req('DELETE', '/logs/_search'), req('PUT', '/logs/_count'),
      req('POST', '/_aliases', { body: { actions: [{ remove_index: {} }] } }), req('POST', '/logs/_search', { body: { search_pipeline: 'x' } }),
      req('POST', '/logs/_search', { body: { wrapper: 'x' } }), req('POST', '/logs/_search', { body: { script_fields: {} } }),
      req('POST', '/logs/_search', { body: deep }),
    ]],
  ]);
}

function mqRefusals() {
  const kind = kindByKey('rabbitmq');
  httpShared(kind, '/api/overview');
  const req = (method, p) => ({ method, path: p });
  refusals(kind, [
    ['fixed refusals', { allow: ['regex(.*)'] }, [
      req('GET', '/'), req('GET', '/metrics'), req('PUT', '/api/definitions'), req('PUT', '/api/users/a'), req('POST', '/api/queues/%2F/q/get'),
      req('DELETE', '/api/queues/%2F/q/contents'), req('POST', '/api/exchanges/%2F/e/publish'),
    ]],
  ]);
}

function redisRefusals() {
  const t = (extra) => ({ allow: ['GET *', 'CONFIG GET *'], ...extra });
  refusals(kindByKey('redis'), [
    ['rules', t({}), ['SET a b', '', long(4097), many(65), 'GET \u0001', 'GET "a"', '1GET', 5]],
    ['closed commands', { allow: ['regex(.*)'] }, [
      'EVAL x 0', 'FLUSHALL', 'MONITOR', 'AUTH x', 'SYNC', 'PSYNC ? -1', 'CLIENT REPLY OFF', 'CLIENT REPLY SKIP', 'REPLCONF ACK 1', 'REPLCONF GETACK *',
      'CONFIG GET *pass*', 'CONFIG GET requirepass', 'CONFIG', 'CONFIG SET a b', 'CLIENT KILL x', 'ACL SETUSER x', 'XREAD BLOCK 0 STREAMS s 0',
      'XREADGROUP GROUP g c BLOCK 0 STREAMS s >', 'CLUSTER RESET', 'SCRIPT LOAD x',
    ]],
    ['empty allowlist', t({ allow: [] }), ['GET a']],
    ['block', t({ block: ['GET a'] }), ['GET a']],
  ]);
}

// The refusals of the statement reader and of the rules, which the SQL kinds share.
function sqlShared(kind, extra = {}, writes = ['delete from t', 'select * into u from t', 'with a as (delete from t) select 1']) {
  const t = (more) => ({ allow: ['select \\* from t', 'select * from t'], ...extra, ...more });
  refusals(kind, [
    ['the reader', t({}), [5, '', ';', long(70000), 'select \u0001', 'select 1; select 2', 'select "a', "select 'a", 'select 1 -- x', 'select 1 /* x */',
      'select 1abc', 'select \\a', 'select {', 'select é€', 'select 1 `', "select e'a'", "select _utf8'a'", "select u&'a'", 'select $$a$$', 'select $1', 'select a$', 'select #1']],
    ['rules', t({}), ['select id from t']],
    ['empty allowlist', t({ allow: [] }), ['select 1']],
    ['read-only', t({ allow: ['regex(.*)'] }), writes],
    ['block', t({ block: ['select \\* from secrets'] }), ['select * from secrets']],
  ]);
}

function postgresRefusals() {
  const kind = kindByKey('postgres');
  sqlShared(kind);
  refusals(kind, [
    ['dialect', { allow: ['select 1'] }, ["select 'a\\b'", "select $tag$a$tag$"]],
    ['fixed lists', { allow: ['regex(.*)'], readOnly: false }, [
      "copy t from '/x'", 'do language plpgsql', 'create extension x', 'create service account a', 'set role admin', 'begin',
      "select pg_read_file('x')", 'select pg_sleep(1)',
    ]],
  ]);
}

function mysqlRefusals() {
  const kind = kindByKey('mysql');
  sqlShared(kind);
  refusals(kind, [
    ['dialect', { allow: ['select 1'] }, ['select /*! 1 */', "select 'a\\b'", 'select [a]', 'use x\ny', 'select 1\ndelimiter x', 'select 1 # x']],
    ['fixed lists', { allow: ['regex(.*)'], readOnly: false }, [
      "load data infile '/x' into table t", "select 1 into outfile '/x'", 'tee x', 'shutdown', 'commit', 'set global x = 1', 'create user a',
      "select load_file('/x')", 'select sleep(1)', 'set statement max_statement_time = 1 select 1', 'set statement x = (select 1) for update t set a = 1 for',
    ]],
  ]);
}

function sqliteRefusals() {
  const kind = kindByKey('sqlite');
  const file = path.join(base, 'db.sqlite');
  sqlShared(kind, { file, onServer: true });
  refusals(kind, [
    ['a function that writes', { allow: ['regex(.*)'], onServer: true }, ['select optimize(t) from t']],
    ['dialect', { allow: ['select 1'], onServer: true }, [
      'select [a]] from t', "select 'a\\b'", 'select @x', "select * from 'users'", 'select 1\ngo', '.tables\nselect 1', '.tables',
    ]],
    ['fixed lists', { allow: ['regex(.*)'], readOnly: false, onServer: true }, [
      '.tables', "attach 'a' as b", 'vacuum', 'pragma journal_mode = wal', "select readfile('x')", 'select load_extension(1)',
      'select * from bytecode', 'select * from sha3_query', 'select * from pragma_optimize', 'select * from sqlite_dbpage', 'select * from zipfile', 'select * from fsdir',
    ]],
    ['the file is ksproxy\'s own', { allow: [], file: path.join(base, 'st', 'x.db'), protected: [path.join(base, 'st')] }, ['select 1']],
    ['the file cannot be resolved', { allow: [], file: path.join(work, 'dangling'), protected: [] }, ['select 1']],
  ]);
}

function oracleRefusals() {
  const kind = kindByKey('oracle');
  sqlShared(kind);
  refusals(kind, [
    ['dialect', { allow: ['regex(.*)'], readOnly: false }, [
      'select "a""b" from t', 'select q\'[a]\' from dual', 'select $a from dual', 'select 1 -', 'begin null end', 'describe t',
      `select '${long(4100)}' from dual`,
    ]],
    ['the database reads a character as a quote', {
      allow: ['regex(.*)'], state: 'up', kept: { characterSet: 'WE8MSWIN1252', quotes: [8217] },
    }, ["select 'a’b' from dual"]],
    ['the database could not be asked', { allow: ['regex(.*)'], state: 'up' }, ["select 'é' from dual"]],
    ['read-only', { allow: ['regex(.*)'] }, ['commit', 'select 1 from t for update', 'select s.nextval from dual', 'with function f return number is select 1 from dual']],
  ]);
}

function mssqlRefusals() {
  const kind = kindByKey('mssql');
  sqlShared(kind);
  refusals(kind, [
    ['dialect', { allow: ['regex(.*)'], readOnly: false }, ['exit', ':r x', 'go', 'select 1 drop table t', "select 'a' \n"]],
    ['read-only', { allow: ['regex(.*)'] }, ['update t set a = 1', 'select 1 delete from t']],
  ]);
}

function cassandraRefusals() {
  const kind = kindByKey('cassandra');
  sqlShared(kind, {}, ['delete from t', 'insert into t (a) values (1)']);
  refusals(kind, [
    ['dialect', { allow: ['regex(.*)'] }, [
      'begin batch insert into t (a) values (1)', 'copy t to \'/x\'', '( select 1', 'select -123e4567-e89b-12d3-a456-426614174000 from t',
      "select u$$a$$ from t", 'select $$a from t', 'select 1 // x', 'select 1 \n from t',
    ]],
  ]);
}

function mongoRefusals() {
  const kind = kindByKey('mongodb');
  const t = (extra) => ({
    allow: ['find orders'], writes: false, joins: false, ...extra,
  });
  const c = (command) => ({ command });
  const nest = (n) => JSON.parse(`${'{"a":'.repeat(n)}1${'}'.repeat(n)}`);
  refusals(kind, [
    ['the reader', t({}), [
      { command: { find: 'orders' }, x: 1 }, c('find'), c({}), c({ find: 'orders', f: nest(25) }), c(JSON.parse('{"find":"o","__proto__":1}')),
      c({ find: 'o', 'a\u0000': 1 }), c({ find: 'o', a: Number.POSITIVE_INFINITY }), c({ find: 'o', a: long(70000) }), c({ 'a b': 1 }),
      c({ constructor: 1 }), c({ find: { $oid: 'x' } }), c({ find: 'a b' }), c({ aggregate: 'orders' }), c({ aggregate: 'orders', pipeline: [{}] }),
      c({ find: 'o', lsid: 1 }), c({ explain: 'x' }), c({ explain: { explain: { find: 'o' } } }),
    ]],
    ['rules', t({}), [c({ find: 'users' }), c({ delete: 'orders' }), c({ insert: 'orders' })]],
    ['empty allowlist', t({ allow: [] }), [c({ find: 'orders' })]],
    ['closed things', t({ allow: ['regex(.*)'] }), [
      c({ find: 'o', filter: { $where: 'x' } }), c({ aggregate: 'o', pipeline: [{ $currentOp: {} }] }), c({ eval: 1 }), c({ collMod: 'o' }),
      c({ create: 'v', viewOn: 'o' }), c({ aggregate: 'o', pipeline: [{ $lookup: {} }] }),
    ]],
    ['writes on', t({ allow: ['regex(.*)'], writes: true }), [c({ eval: 1 }), c({ collMod: 'o' }), c({ collMod: 'o', viewOn: 'x' }), c({ Insert: 'o' }), c({ create: 'v', viewOn: 'o' })]],
    ['a rule names the command, no writes', t({ allow: ['eval', 'aggregate o +key:$out', 'aggregate p +key:$merge'] }), [
      c({ eval: 1 }), c({ aggregate: 'o', pipeline: [{ $out: 'x' }] }),
    ]],
    ['why it is not reviewed', t({ writes: true, joins: true }), [c({ insert: 'o' }), c({ aggregate: 'o', pipeline: [{ $lookup: {} }] })]],
    ['block', t({ block: ['find orders'] }), [c({ find: 'orders' })]],
  ]);
}

function kafkaRefusals() {
  const kind = kindByKey('kafka');
  const programs = Object.fromEntries(['topics', 'groups', 'configs', 'console-consumer'].map((word) => [word, `/opt/kafka/bin/kafka-${word}`]));
  const t = (extra) => ({
    allow: ['topics --list', 'groups ...'], writes: false, programs, binDir: path.join(base, 'none'), ...extra,
  });
  refusals(kind, [
    ['rules', t({}), ['topics --describe', '', long(4097), 'topics a;b', 'topics \u0001', '-x', 'produce x', 'topics --bootstrap-server x', 'topics --zookeeper x',
      'groups /tmp/x', 'groups @x', 'groups --delete', 'topics --create', `topics --describe ${many(64)}`]],
    ['rules that name what stays closed', t({
      allow: ['Foo x', 'topics --bootstrap-server x', 'topics --zookeeper ...', 'topics --command-property ...', 'groups --delete ...', 'console-consumer ...'],
    }), ['Foo x', 'topics --bootstrap-server x', 'topics --zookeeper x', 'topics --command-property a b', 'groups --delete --group g', 'console-consumer --topic t']],
    ['writes on', t({ writes: true, allow: ['regex(groups .*)', 'regex(topics (--list|--describe) .*)', 'topics ...'] }), ['groups --delete --group g']],
    ['writes on, a wildcard', t({ writes: true }), ['groups --delete']],
    ['a client outside the table, writes off', t({ allow: ['console-consumer ...'] }), ['console-consumer x']],
    ['a client not found at open', t({ allow: ['acls --list'] }), ['acls --list']],
    ['a client not found at a call', t({ writes: true, allow: ['regex(dump-log .*)'] }), ['dump-log x']],
    ['a write flag not named where it stands', t({ writes: true, allow: ['regex(groups (\\S+|--delete x))'] }), ['groups --delete']],
    ['empty allowlist', t({ allow: [] }), ['topics --list']],
    ['block', t({ block: ['topics --list'] }), ['topics --list']],
  ]);
}

function mcpRefusals() {
  const kind = kindByKey('mcp');
  const t = (extra) => mcpTarget(extra);
  const call = (tool, args) => ({ tool, arguments: args });
  refusals(kind, [
    ['rules', t({}), [5, { tool: 'x', extra: 1 }, { tool: 'a b' }, call('x', 5), call('x', JSON.parse(`{"a":${'['.repeat(70)}${']'.repeat(70)}}`)),
      call('x', { a: 1n }), call('x', { a: long(1100000) }), call('jira_delete', {}), call('jira_add', { key: 'OPS-1' })]],
    ['empty allowlist', t({ allow: [] }), [call('jira_get', {})]],
    ['a fixed argument', t({ arguments: { project: 'SHOP' } }), [call('jira_get', { project: 'OPS' })]],
    ['block', t({ block: ['jira_get'] }), [call('jira_get', {})]],
    ['block with a regex value', t({ block: [{ tool: 'jira_get', arguments: { q: SLOW } }] }), [call('jira_get', { q: long(1100) }), call('jira_get', { q: `${long(40)}c` })]],
    ['block that cannot be tried', t({ block: [{ tool: 'jira_get', arguments: { q: 'regex(()' } }] }), [call('jira_get', { q: 'x' })]],
  ]);
}

// A regex rule too long or too open to name its words: more words than the count of the naming can follow.
function longRuleRefusals() {
  const rule = `regex(${'(?:\\S+ )?'.repeat(40)}-w)`;
  refusals(kindByKey('ssh'), [['a regex rule too open to name its words', { allow: [rule] }, [`${many(40, 'a!')} -w`]]]);
  const open = `regex(r${' [^a]+'.repeat(10)} -f)`;
  refusals(kindByKey('command'), [['a regex rule too open, no other refusal', { program: '/usr/bin/true', args: [], allow: [open] }, [
    `r -y ${Array.from({ length: 28 }, (_, i) => `x${i}`).join(' ')} -f`,
  ]]]);
}

test('golden agent: the refusals of every kind', () => {
  const run = {
    ssh: sshRefusals,
    kubernetes: kubeRefusals,
    local: localRefusals,
    http: () => httpShared(kindByKey('http'), '/v1'),
    command: () => commandRefusals(kindByKey('command')),
    elasticsearch: esRefusals,
    rabbitmq: mqRefusals,
    redis: redisRefusals,
    postgres: postgresRefusals,
    mysql: mysqlRefusals,
    sqlite: sqliteRefusals,
    oracle: oracleRefusals,
    mongodb: mongoRefusals,
    kafka: kafkaRefusals,
    cassandra: cassandraRefusals,
    mcp: mcpRefusals,
    mssql: mssqlRefusals,
  };
  assert.deepEqual(Object.keys(run), KINDS.map((kind) => kind.key));
  for (const kind of KINDS) {
    section(`${kind.key}: refusals`);
    run[kind.key]();
  }
  section('a regex rule too open: refusals');
  longRuleRefusals();
  section('a kind of the owner: refusals');
  commandRefusals(OWN);
});

// ---- the answers of the server ----

const quiet = { write: () => {} };

function answer(title, result) {
  say(`-- ${title}${result.isError ? ' (error)' : ''}`, tidy(result.text));
}

function sessionOf(targets, extra = {}) {
  return {
    version: 1, pid: process.pid, startedAt: '2026-01-02T03:04:05.000Z', targets, ...extra,
  };
}

test('golden agent: the answers of the server', async () => {
  section('no session');
  const none = { ...env, KSPROXY_STATE_DIR: path.join(base, 'empty') };
  answer('list_targets', await callTool('list_targets', {}, none, { stderr: quiet }));
  answer('a call', await callTool('ssh_exec', { server: 'web1', command: 'uptime' }, none, { stderr: quiet }));
  say(noSessionText({ ...none, KSPROXY_PROJECT: 'shop' }), instructionsFor(none));

  section('a session');
  const local = {
    kind: 'local', name: 'infra', description: 'a repo', cwd: work, path: '/usr/bin:/bin', protected: [], state: 'up',
    allow: ['cat ...', 'false', 'sleep *', 'nope-program', 'ls none'],
  };
  const ssh = {
    kind: 'ssh', name: 'web1', description: 'web box', allow: ['uptime'], host: 'web1.example.com', socket: path.join(base, 'no-socket'), state: 'connecting',
  };
  const redis = {
    kind: 'redis', name: 'cache', description: '', allow: ['GET *'], block: ['GET x'], review: true, maxOutputKiB: 512, state: 'up',
  };
  const jira = mcpTarget();
  writeSession(path.join(base, 'st', 'session'), sessionOf([local, ssh, redis, jira]));
  const call = (title, name, args, options = {}) => callTool(name, args, env, { stderr: quiet, ...options })
    .then((result) => answer(title, result));
  const exec = (command, more = {}) => ({ target: 'infra', command, ...more });
  await call('list_targets', 'list_targets', {});
  await call('unknown tool', 'nope', {});
  await call('unknown tool of an MCP server', 'jira__nope', {});
  await call('arguments that are no object', 'local_exec', 5);
  await call('a name that is no string', 'local_exec', { target: 5, command: 'ls' });
  await call('a command that is no string', 'local_exec', exec(5));
  await call('args that are no list', 'kubectl', { cluster: 'lab', args: 'get' });
  await call('a request that is no object', 'mcp_call', { target: 'jira' });
  await call('a bad timeout', 'local_exec', exec('false', { timeout_seconds: 0 }));
  await call('a call that cannot be logged', 'http_request', {
    target: 'api', method: 'GET', get path() { throw new Error('no'); },
  });
  await call('unknown target', 'local_exec', { target: 'nope', command: 'ls' });
  await call('unknown target, none open', 'kubectl', { cluster: 'lab', args: ['get'] });
  await call('not exposed', 'local_exec', exec('false'), { only: () => false });
  await call('connecting', 'ssh_exec', { server: 'web1', command: 'uptime' });
  await call('a brokered call, no call socket', 'redis_command', { target: 'cache', command: 'GET a' });
  await call('refused', 'local_exec', exec('rm x'));
  writeSession(path.join(base, 'st', 'session'), sessionOf([{ ...local, review: true, programs: ['ls'], allow: ['cat ...'] }]));
  for (const [title, reply] of [['the reviewer refuses', { allowed: false, short: 'unsure' }], ['the reviewer says nothing', null]]) {
    await call(title, 'local_exec', exec('ls a.txt'), { review: async () => reply });
  }
  await call('not sent to the reviewer', 'local_exec', exec('rm x'), { review: async () => null });
  writeSession(path.join(base, 'st', 'session'), sessionOf([local]));
  await call('exit code 0, stdout', 'local_exec', exec('cat a.txt'));
  await call('exit code 1, nothing', 'local_exec', exec('false'));
  await call('stderr', 'local_exec', exec('ls none'));
  await call('could not start', 'local_exec', exec('nope-program'));
  await call('timed out', 'local_exec', exec('sleep 30', { timeout_seconds: 1 }));
  await call('cut, with the end of the stream', 'local_exec', exec('cat big.txt'));
  const stop = setTimeout(() => fs.rmSync(path.join(base, 'st', 'session', 'session.json')), 300);
  await call('the session stops during a program', 'local_exec', exec('sleep 30'), { watchSession: true });
  clearTimeout(stop);

  section('list_targets: states');
  writeSession(path.join(base, 'st', 'session'), sessionOf([
    { ...local, cwd: path.join(base, 'none') }, { ...redis, state: 'up' },
    {
      kind: 'kubernetes', name: 'lab', description: 'lab', allow: ['get ...'], proxyPort: port, manifestRoots: [], tunnel: null, state: 'up',
    },
    { ...jira, state: 'connecting' },
  ]));
  await call('list_targets', 'list_targets', {});
});

// One brokered call with a stand-in for perform of its kind.
async function brokered(title, key, {
  target = {}, input = 'GET a', perform, review = async () => null, open = {}, signal = new AbortController().signal, kind = {}, timeoutSeconds = 5,
} = {}) {
  const real = kindByKey(key);
  const made = { ...real, ...kind, perform: perform ?? (async () => ({ exitCode: 0, stdout: 'ok\n', stderr: '' })) };
  const entry = {
    target: {
      name: 't1', allow: ['GET *'], ...target,
    },
    secrets: {},
    opened: {},
    ...open,
  };
  const calls = new Map([[`${key}:t1`, entry]]);
  answer(title, await answerCall({
    kind: key, name: 't1', input, timeoutSeconds,
  }, {
    calls, session: sessionOf([]), env, signal, review, stderr: quiet, kinds: KINDS.map((one) => (one.key === key ? made : one)),
  }));
}

const result = (stdout, more = {}) => async () => ({
  exitCode: 0, stdout, stderr: '', ...more,
});

test('golden agent: the answers of a brokered call', async () => {
  section('brokered calls');
  answer('not a brokered kind', await answerCall({
    kind: 'ssh', name: 't1', input: 'x', timeoutSeconds: 1,
  }, { calls: new Map(), env }));
  answer('not open', await answerCall({
    kind: 'redis', name: 't1', input: 'x', timeoutSeconds: 1,
  }, { calls: new Map(), env, stderr: quiet }));
  await brokered('connecting', 'redis', { open: { connecting: true } });
  await brokered('invalid arguments', 'redis', { input: 5 });
  await brokered('refused', 'redis', { input: 'SET a b' });
  await brokered('the reviewer refuses', 'redis', { input: 'SET a b', target: { review: true }, review: async () => ({ allowed: false, short: 'no' }) });
  await brokered('the reviewer cannot be asked', 'redis', { input: 'SET a b', target: { review: true }, review: async () => { throw new Error('x'); } });
  await brokered('not sent to the reviewer', 'redis', { input: `SET a ${long(201)}`, target: { review: true } });
  const stopped = new AbortController();
  stopped.abort();
  await brokered('the session stopped before the call', 'redis', { signal: stopped.signal });
  await brokered('reconnected during the review', 'redis', { open: { cut: stopped } });
  const tunnel = {};
  keepTunnel(tunnel, { down: true, hold: () => () => {} });
  await brokered('the tunnel is down', 'redis', { open: { opened: { tunnel } } });
  await brokered('the server refused the credential', 'mcp', {
    input: { tool: 'jira_get' }, target: { allow: ['jira_get'], block: [], arguments: {} }, kind: { refusedReason: () => 'token rejected' },
  });
  await brokered('perform throws', 'redis', { perform: async () => { throw new Error('x'); } });
  await brokered('no result', 'redis', { perform: async () => null });
  const running = new AbortController();
  await brokered('the session stops during the call', 'redis', {
    signal: running.signal, perform: () => { running.abort(); return new Promise(() => {}); },
  });
  const cut = new AbortController();
  await brokered('a reconnect cuts the call', 'redis', { open: { cut }, perform: () => { cut.abort(); return new Promise(() => {}); } });
  await brokered('perform never ends', 'redis', { timeoutSeconds: 1, perform: () => new Promise(() => {}) });
  await brokered('timed out with output', 'redis', { perform: result('line\nhalf', { timedOut: true, exitCode: null }) });
  await brokered('stderr and exit code 1', 'redis', { perform: result('', { exitCode: 1, stderr: 'bad\n' }) });
  await brokered('the output cannot be shown', 'redis', {
    kind: { hiddenNow: (() => { let n = 0; return () => { n += 1; if (n > 1) throw new Error('x'); return []; }; })() },
  });
  section('cut lines of a brokered call');
  const big = `${'z'.repeat(99)}\n`.repeat(3000);
  for (const kind of KINDS.filter((one) => one.brokered === true)) {
    const inputs = {
      http: [{ method: 'GET', path: '/a' }, ['GET /a']],
      elasticsearch: [{ method: 'GET', path: '/a' }, ['GET /a']],
      rabbitmq: [{ method: 'GET', path: '/api/a' }, ['GET /api/a']],
      redis: ['GET a', ['GET *']],
      command: ['status', ['status']],
      kafka: ['topics --list', ['topics --list']],
      mongodb: [{ command: { find: 'o' } }, ['find o']],
      sqlite: ['select 1', ['select 1']],
      mcp: [{ tool: 'jira_get' }, ['jira_get']],
    }[kind.key] ?? ['select 1', ['select 1']];
    await brokered(`${kind.key}: stdout cut at the limit`, kind.key, {
      input: inputs[0],
      target: {
        allow: inputs[1], block: [], arguments: {}, args: [], onServer: true, programs: { topics: '/opt/kafka/bin/kafka-topics' },
      },
      perform: result(big),
      kind: { hiddenForms: () => [], hiddenNow: () => [], refusedReason: () => null },
    });
  }
  await brokered('both streams cut', 'redis', { perform: result(big, { stderr: big }) });
  await brokered('stopped: the end is left out', 'redis', { perform: result('a\nb\n', { truncated: true }) });
  await brokered('stopped with nothing', 'redis', { perform: result('', { truncated: true }) });
  await brokered('cut again to fit the answer', 'redis', { perform: result('\u0001'.repeat(300000)) });
});

// The texts that the clients inside ksproxy write themselves, with servers on the loopback address.
test('golden agent: the replies of the clients of ksproxy', async () => {
  section('http client');
  const web = http.createServer((req, res) => {
    if (req.url === '/redirect') res.writeHead(302, { location: 'https://example.com/' }).end();
    else if (req.url === '/cut') {
      res.writeHead(200, { 'content-type': 'text/plain', 'content-length': '100' });
      res.write('half', () => res.destroy());
    } else res.writeHead(req.url === '/ok' ? 200 : 404, { 'content-type': 'text/plain' }).end('body');
  });
  await new Promise((resolve) => web.listen(0, '127.0.0.1', resolve));
  const spare = net.createServer();
  await new Promise((resolve) => spare.listen(0, '127.0.0.1', resolve));
  const closed = spare.address().port;
  await new Promise((resolve) => spare.close(resolve));
  const real = kindByKey('http');
  for (const [title, p, to] of [['ok', '/ok', web.address().port], ['not found', '/no', web.address().port],
    ['redirect', '/redirect', web.address().port], ['cut off', '/cut', web.address().port], ['not reached', '/ok', closed]]) {
    await brokered(title, 'http', {
      input: { method: 'GET', path: p }, target: { allow: ['GET /...'], auth: null }, perform: real.perform,
      open: { opened: { target: { baseUrl: `http://127.0.0.1:${to}/` } } },
    });
  }
  web.closeAllConnections();
  await new Promise((resolve) => web.close(resolve));

  section('redis client');
  let reply = '';
  const redis = net.createServer((socket) => {
    socket.on('error', () => {});
    socket.once('data', () => socket.end(reply));
  });
  await new Promise((resolve) => redis.listen(0, '127.0.0.1', resolve));
  const send = async (title, text, more = {}, to = redis.address().port) => {
    reply = text;
    await brokered(title, 'redis', {
      target: {
        host: '127.0.0.1', port: to, tls: false, db: 0, userEnv: null, ...more,
      },
      perform: kindByKey('redis').perform,
    });
  };
  for (const text of ['$-1\r\n', '*0\r\n', '%0\r\n', '~0\r\n', '*1\r\n:1\r\n', '#t\r\n', '-ERR no\r\n', '', '?\r\n', ':x\r\n', ',x\r\n',
    '#x\r\n', '(x\r\n', '_x\r\n', '$x\r\n', '$-2\r\n', '+a\rb\r\n', '$1\r\nabc', '=2\r\nab\r\n', '*1\r\n'.repeat(200), '$999999999\r\n']) {
    await send(`reply ${tidy(JSON.stringify(text))}`, text);
  }
  await send('the database is not selected', '-ERR\r\n', { db: 2 });
  await send('not reached', '', {}, closed);
  await new Promise((resolve) => redis.close(resolve));

  section('other clients');
  await brokered('sqlite: the file is guarded at the run', 'sqlite', {
    input: 'select 1', target: { allow: ['select 1'], onServer: true, file: path.join(base, 'st', 'x.db'), protected: [path.join(base, 'st')] },
    perform: (target, ...rest) => kindByKey('sqlite').perform({ ...target, onServer: false }, ...rest),
  });
  await brokered('kafka: the client is gone', 'kafka', {
    input: 'topics --list', target: { allow: ['topics --list'], programs: {}, binDir: path.join(base, 'none'), writes: false },
    perform: kindByKey('kafka').perform,
  });
});

test('golden agent: the fixed texts of failures', async () => {
  section('the failures of a brokered call');
  for (const why of [...Object.values(CALL_FAILED), CONNECTING_WHY, FOLDER_HOLDS_PROTECTED]) {
    say(callRefusal(why, 'redis', 'cache').text);
  }
  say(callRefusal(CALL_FAILED.notOpen).text);

  section('the answers of an MCP server');
  const options = { maxBytes: 1000, seconds: 5, hidden: [] };
  const outcomes = [
    {
      result: {
        content: [5, { type: 'text' }, { type: 'image', data: 'aaaa' }, { type: 'resource', resource: { blob: 'aaaa', mimeType: 'a/b' } },
          { type: 'resource_link', uri: 'https://example.com/a' }, { type: 'odd' }],
      },
    },
    { result: { structuredContent: JSON.parse(`${'['.repeat(1100)}${']'.repeat(1100)}`) } },
    { result: { structuredContent: { a: 1n } } },
    { timedOut: true }, { rpcError: { message: '' } }, { rpcError: { message: 'boom' } }, { httpError: { status: 429, retryAfter: 3 } }, { httpError: {} },
    { unreachable: true }, { unreachable: true, reason: 'refused' }, { cutOff: true }, { ended: { code: 1, signal: null } }, { ended: { code: null, signal: 'SIGKILL' } }, { ended: { code: null, signal: null } },
    { inputRequired: true }, { tooLarge: true }, {},
  ];
  for (const outcome of outcomes) say(answerOf(outcome, options).stdout || answerOf(outcome, options).stderr);
  const forbidden = (scope) => answerOf({ httpError: { status: 403, challenge: { error: 'insufficient_scope', scope } } }, { ...options, oauth: true }).stderr;
  say(forbidden('read:a write:b'), forbidden(undefined));

  section('the call of an MCP tool that is not sent');
  const kind = kindByKey('mcp');
  const listed = indexTools([
    { name: 'jira_get', inputSchema: { type: 'object', properties: { key: {} } } }, { name: 'twice' }, { name: 'twice' },
  ]);
  const live = {
    refused: null, listed, hidden: [], client: {},
  };
  const perform = async (tool, args, target = {}, state = live) => {
    const made = await kind.perform(mcpTarget(target), {}, {
      input: { tool, arguments: args }, opened: { live: state, target: mcpTarget(target) }, timeoutMs: 1000, maxBytes: 100,
    });
    say(made.stderr);
  };
  await perform('jira_get', {}, {}, { ...live, refused: 'x' });
  await perform('nope', {});
  await perform('twice', {});
  await perform('jira_get', {}, { block: ['jira_get'] });
  await perform('jira_get', { other: 1 });
  await perform('jira_get', {}, { allow: [{ tool: 'jira_get', arguments: { project: 'SHOP' } }], arguments: { project: 'SHOP' } });
});

test('golden agent: the MCP protocol', async () => {
  section('MCP protocol');
  const send = async (message) => say(`-- ${JSON.stringify(message)}`, tidy(JSON.stringify(await handleMessage(message, env, {
    backend: { instructions: () => instructionsFor(env), tools: () => [], call: async () => { throw new Error('boom'); } },
  }))));
  await send(5);
  await send({ jsonrpc: '2.0', id: {}, method: 'ping' });
  await send({ jsonrpc: '2.0', id: 1, method: 'initialize' });
  await send({ jsonrpc: '2.0', id: 1, method: 'nope' });
  await send({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: {} });
  await send({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'x' } });
});

// The tools of an MCP server, as the agent gets them.
test('golden agent: the server of every project', async () => {
  section('the tools of an MCP server');
  const listed = indexTools([
    { name: 'jira_get', description: 'Get an issue.', inputSchema: { type: 'object', properties: { key: { type: 'string' } } } },
    { name: 'jira_add', inputSchema: { type: 'object' } },
  ]);
  const { exported } = exportTools(mcpTarget(), listed, []);
  say(JSON.stringify(exported, null, 2));

  section('every project');
  const root = { ...env, KSPROXY_STATE_DIR: path.join(base, 'all-st'), KSPROXY_CONFIG_DIR: path.join(base, 'all-cfg') };
  const all = allProjects(root);
  say(all.instructions());
  const run = async (name, args) => {
    const found = all.projectOfCall(name, args);
    const made = found.answer ?? await (found.list ?? found.run)({ stderr: quiet });
    answer(`${name} ${JSON.stringify(args)}`, made);
  };
  await run('list_targets', {});
  await run('list_targets', { project: 5 });
  await run('list_targets', { project: 'shop' });
  await run('list_targets', { project: 'default' });
  await run('ssh_exec', {});
  await run('ssh_exec', { server: 'web1' });
  await run('ssh_exec', { server: 'shop/web1', command: 'uptime' });
  await run('vault_exec', { target: 'default/v1', command: 'x' });
  await run('jira__nope', {});

  const config = path.join(base, 'all-cfg');
  fs.mkdirSync(path.join(config, 'projects'), { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(config, 'projects', 'shop.json'), '{', { mode: 0o600 });
  const dir = path.join(base, 'all-st', 'projects', 'shop', 'session');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const jira = mcpTarget();
  writeSession(dir, sessionOf([jira], { project: 'shop' }));
  fs.writeFileSync(path.join(dir, 'mcp-tools.json'), toolsFileText(
    [{ target: jira, live: { exported } }], { pid: process.pid, processStartedAt: null }, () => {},
  ), { mode: 0o600 });
  say('tools/list:', tidy(JSON.stringify(all.tools(), null, 2)));
  await run('list_targets', {});
  await run('ssh_exec', { server: 'shop/web1', command: 'uptime' });
});

// ---- the agent notes of a whole session ----

test('golden agent: AGENT.md of a session with every kind', () => {
  const cases = sectionCases();
  const targets = KINDS.map((kind) => ({ kind: kind.key, ...cases[kind.key][0] }));
  section('AGENT.md: every kind');
  say(agentMdText(sessionOf(targets)));
  section('AGENT.md: a project, one target with a larger output limit');
  say(agentMdText(sessionOf([{ ...targets[0], maxOutputKiB: 512 }], { project: 'shop' })));
});

test('golden agent: every answer is as recorded', () => {
  assert.deepEqual(allowedByMistake, []);
  golden('agent-answers.txt', `${out.join('\n')}\n`);
});
