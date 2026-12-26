// The rule test through a real ksproxy start --view, with a stand-in page: the tests come as lines of the page, the
// answers go back to it. A test never writes an audit entry, never runs a program, and no answer and no line of start
// holds a field of the connection.
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { rulesId } from '../src/rules/rules-id.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';

const ADDRESS = `http://127.0.0.1:52144/#k=${'ab'.repeat(32)}`;
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const HEALTH_KEY = ['KSPROXY', 'HEALTH', 'MS'].join('_');

const runs = new Set();
after(async () => {
  for (const run of runs) run.proc.emit('SIGINT');
  await Promise.allSettled([...runs].map((run) => run.done));
  cleanupAll();
});

// A stand-in for openPage that keeps what start sends and the onLine it was given.
function fakePage() {
  const page = { sent: [], onLine: null, closed: 0 };
  page.openPage = (options) => {
    page.onLine = options.onLine;
    return Promise.resolve({ address: ADDRESS, send: (line) => page.sent.push(line), close: () => { page.closed += 1; } });
  };
  // One test from the page, and start's answer to it. Start takes at most five tests a second: each test waits its turn.
  page.test = async (fields) => {
    await new Promise((resolve) => { setTimeout(resolve, 210); });
    const before = page.sent.length;
    const id = before + 1000;
    page.onLine({
      test: {
        id, input: null, logged: null, ...fields,
      },
    });
    const answers = page.sent.slice(before).filter((line) => line.tested?.id === id);
    assert.equal(answers.length, 1, JSON.stringify(page.sent.slice(before)));
    return answers[0].tested.answer;
  };
  return page;
}

const auditLines = (world) => (fs.existsSync(world.auditLog) ? fs.readFileSync(world.auditLog, 'utf8').split('\n').filter(Boolean).length : 0);
const MARKERS = ['mkhost-zq', 'mkuser-zq', 'mkcwd-zq'];

test('start --view answers the tests of its page: try, line and examples, with no audit entry and no connection field', async () => {
  const world = await makeWorld({
    ssh: [{
      name: 'web1', host: 'mkuser-zq@mkhost-zq.example', description: 'web box', allow: ['uptime', 'cat *'], block: ['cat /etc/shadow'],
    }],
  });
  const cwd = path.join(world.base, 'mkcwd-zq');
  fs.mkdirSync(cwd);
  const inventory = JSON.parse(fs.readFileSync(path.join(world.env[CONFIG_KEY], 'inventory.json'), 'utf8'));
  inventory.local = [{
    name: 'infra', cwd, description: 'a repo', allow: ['ls ...', 'cat *'], paths: ['mkcwd-zq'],
  }, {
    name: 'gone', cwd: path.join(world.base, 'not-there'), description: 'a folder that is not there', allow: ['ls'],
  }];
  fs.writeFileSync(path.join(world.env[CONFIG_KEY], 'inventory.json'), JSON.stringify(inventory));
  const page = fakePage();
  const run = launch(world, { all: true, web: true }, { openPage: page.openPage });
  runs.add(run);
  await ready(run);
  const errBefore = run.proc.stderr.text;
  const linesBefore = auditLines(world);
  const answers = [];
  const ask = async (fields) => {
    const answer = await page.test({ project: 'default', ...fields });
    answers.push(answer);
    return answer;
  };
  const tried = await ask({
    mode: 'try', kind: 'ssh', name: 'web1', input: 'cat /etc/hosts',
  });
  assert.deepEqual(tried, {
    ok: true, verdict: 'allowed', ruleAt: 'allow[1]', rule: 'cat *', by: 'allow', reason: null, marks: [{ from: 0, to: 3, role: 'match' }, { from: 4, to: 14, role: 'wild' }], why: null, text: 'cat /etc/hosts', ts: null,
  });
  assert.equal((await ask({
    mode: 'try', kind: 'ssh', name: 'web1', input: 'cat /etc/shadow',
  })).by, 'block');
  const local = await ask({
    mode: 'try', kind: 'local', name: 'infra', input: 'cat other/x',
  });
  assert.equal(local.verdict, 'refused');
  assert.equal((await ask({
    mode: 'try', kind: 'local', name: 'infra', input: 'ls',
  })).verdict, 'allowed');
  // A line: the rule text and its time come from the rules history that this start wrote.
  const v = rulesId('ssh', ['uptime', 'cat *'], ['cat /etc/shadow']);
  const line = await ask({
    mode: 'line', kind: 'ssh', name: 'web1', input: 'uptime', logged: { decision: 'allowed', ruleAt: 'allow[0]', rulesVersion: v },
  });
  assert.deepEqual([line.why, line.rule, line.text, typeof line.ts], [null, 'uptime', 'uptime', 'string']);
  assert.deepEqual(line.marks, [{ from: 0, to: 6, role: 'match' }]);
  const examples = await ask({ mode: 'examples', kind: 'ssh', name: 'web1' });
  assert.deepEqual(examples.examples.allowed.map((one) => one.input), ['uptime', 'cat x']);
  assert.deepEqual((await ask({ mode: 'examples', kind: 'local', name: 'infra' })).ok, true);
  // A target of this start that did not open: closed; a line of it says so too.
  assert.deepEqual(await ask({
    mode: 'try', kind: 'local', name: 'gone', input: 'ls',
  }), { ok: false, code: 'closed', error: 'the target is not open' });
  assert.equal((await ask({
    mode: 'line', kind: 'local', name: 'gone', input: 'ls', logged: { decision: 'allowed', ruleAt: 'allow[0]', rulesVersion: rulesId('local', ['ls'], []) },
  })).why, 'closed');
  // Unknown target, unknown project, and lines that are not a test: dropped, no answer.
  assert.equal((await page.test({
    project: 'default', mode: 'try', kind: 'ssh', name: 'nope', input: 'uptime',
  })).code, 'unknown_target');
  assert.equal((await page.test({
    project: 'ops', mode: 'try', kind: 'ssh', name: 'web1', input: 'uptime',
  })).code, 'unknown_target');
  const sentBefore = page.sent.length;
  page.onLine({ nonsense: true });
  page.onLine({
    test: {
      id: 1, mode: 'try', project: 'default', kind: 'ssh', name: 'web1', input: 'uptime', logged: null, more: 1,
    },
  });
  assert.equal(page.sent.length, sentBefore);
  // Nothing was logged, and start said nothing.
  assert.equal(auditLines(world), linesBefore);
  assert.equal(run.proc.stderr.text, errBefore);
  const json = JSON.stringify(answers);
  for (const marker of MARKERS) {
    assert.ok(!json.replaceAll('cat other/x', '').includes(marker), `${marker} in ${json}`);
    assert.ok(!run.proc.stderr.text.includes(marker), `${marker} in stderr`);
  }
  assert.equal(await stopWith(run), 0);
  // After the end the project has no tester.
  assert.equal((await page.test({
    project: 'default', mode: 'try', kind: 'ssh', name: 'web1', input: 'uptime',
  })).code, 'unknown_target');
});

function writeInventory(w, project, name) {
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify({
    ssh: [{
      name, host: `${name}.${project}.example`, description: `${project} box`, allow: [`${project}-only`],
    }],
  }));
}

test('several projects share one page: each test goes to the start of its project', async () => {
  const w = await makeWorld({ extraEnv: { [HEALTH_KEY]: '60000', NO_COLOR: '1' } });
  writeInventory(w, 'shop', 'web1');
  writeInventory(w, 'ops', 'web2');
  const page = fakePage();
  const proc = fakeProcess();
  proc.stderr.isTTY = true;
  const done = main(['start', '--project', 'shop,ops', '--all', '--view'], w.env, { process: proc, openPage: page.openPage, limits: { followMs: 50 } });
  runs.add({ proc, done });
  await waitFor(() => (proc.stdout.text.match(/Leave this running/g) ?? []).length >= 2, 20000, 'every project to be ready');
  const shop = await page.test({
    project: 'shop', mode: 'try', kind: 'ssh', name: 'web1', input: 'shop-only',
  });
  assert.deepEqual([shop.verdict, shop.rule], ['allowed', 'shop-only']);
  const ops = await page.test({
    project: 'ops', mode: 'try', kind: 'ssh', name: 'web2', input: 'shop-only',
  });
  assert.equal(ops.verdict, 'refused');
  assert.equal((await page.test({
    project: 'ops', mode: 'try', kind: 'ssh', name: 'web1', input: 'x',
  })).code, 'unknown_target');
  assert.equal((await page.test({
    project: 'default', mode: 'try', kind: 'ssh', name: 'web1', input: 'x',
  })).code, 'unknown_target');
  proc.emit('SIGINT');
  assert.equal(await done, 0);
});
