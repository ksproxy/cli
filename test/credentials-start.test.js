import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { askCall } from '../src/server/broker.js';
import { main } from '../src/cli/cli.js';
import { askControl } from '../src/server/control.js';
import { callSocketPath, controlSocketPath } from '../src/inventory/paths.js';
import {
  cleanupAll, fakeProcess, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';

// The sources of credentials through start, a call, a reconnect and doctor: the value reaches the program, never a
// line, an answer or the log.

after(() => cleanupAll());

const FROM_ENV = 'made-up-from-env-1';
const FROM_FILE = 'made-up-from-file-2';
const FROM_BASH = 'made-up-from-bash-3';

async function world(targets, more = {}, extraEnv = {}) {
  const w = await makeWorld({ extraEnv: { NO_COLOR: '1', ...extraEnv } });
  delete w.env.KSPROXY_PROJECT;
  fs.writeFileSync(path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json'), JSON.stringify({ targets, ...more }));
  return w;
}

const call = (w, kind, name, input) => askCall(callSocketPath(w.env), {
  kind, name, input, timeoutSeconds: 20,
}, 30000, kind);

test('env of a command target takes env, file and bash sources; they are hidden, also at a reconnect', async () => {
  const w = await world({}, {}, { SRC_ENV: FROM_ENV });
  const valueFile = path.join(w.base, 'value');
  fs.writeFileSync(valueFile, `${FROM_FILE}\n`);
  fs.writeFileSync(path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json'), JSON.stringify({
    targets: {
      command: [{
        name: 'report',
        program: 'printenv',
        allow: ['A', 'B', 'C', 'SRC_ENV'],
        env: {
          A: { from: 'env', key: 'SRC_ENV' },
          B: { from: 'file', key: valueFile },
          C: { from: 'bash', args: `printf %s ${FROM_BASH.slice(0, 8)}""${FROM_BASH.slice(8)}` },
        },
      }],
    },
  }));
  const run = launch(w, { all: true });
  await ready(run);
  for (const name of ['A', 'B', 'C']) {
    const answer = await call(w, 'command', 'report', name);
    assert.deepEqual(answer, { text: 'exit code: 0\n--- stdout ---\n[hidden]', isError: false }, name);
  }
  // The variable of an env source is a credential: the program never gets it under its own name.
  assert.match((await call(w, 'command', 'report', 'SRC_ENV')).text, /^exit code: 1/);

  fs.writeFileSync(valueFile, `${FROM_FILE}-again\n`);
  const messages = [];
  await askControl(controlSocketPath(w.env), 'report', (message) => messages.push(message));
  assert.match(JSON.stringify(messages), /report[^"]* UP/);
  const again = await call(w, 'command', 'report', 'B');
  assert.equal(again.text, 'exit code: 0\n--- stdout ---\n[hidden]');

  assert.equal(await stopWith(run), 0);
  const shown = `${run.proc.stdout.text}${run.proc.stderr.text}${fs.readFileSync(w.auditLog, 'utf8')}`;
  for (const value of [FROM_ENV, FROM_FILE, FROM_BASH]) assert.ok(!shown.includes(value), value);
  assert.doesNotMatch(shown, /is old/);
});

test('each target logs in with the plain user name of its own credentials', async () => {
  const server = http.createServer((req, res) => res.end(
    `user ${Buffer.from(req.headers.authorization.slice('Basic '.length), 'base64').toString().split(':')[0]}`,
  ));
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  after(() => server.close());
  const target = (name, user) => ({
    name,
    baseUrl: `http://127.0.0.1:${server.address().port}/`,
    allow: ['GET /...'],
    credentials: { user, password: { from: 'env', key: 'WEB_PASSWORD' } },
  });
  const w = await world({ http: [target('web-a', 'viewer'), target('web-b', 'root')] }, {}, { WEB_PASSWORD: FROM_ENV });
  const run = launch(w, { all: true });
  await ready(run);
  const answers = [];
  for (const name of ['web-a', 'web-b']) answers.push((await call(w, 'http', name, { method: 'GET', path: '/who' })).text);
  assert.equal(await stopWith(run), 0);
  assert.match(answers[0], /user viewer$/);
  assert.match(answers[1], /user root$/);
});

test('a source without a value skips the target with the key of credentials and the source', async () => {
  const w = await world({
    command: [
      {
        name: 'no-env', program: 'true', allow: ['x'], env: { A: { from: 'env', key: 'NOT_SET_HERE' } },
      },
      {
        name: 'no-file', program: 'true', allow: ['x'], env: { A: { from: 'file', key: '/no/such/file' } },
      },
      {
        name: 'no-bash', program: 'true', allow: ['x'], env: { A: { from: 'bash', args: 'exit 3' } },
      },
      {
        name: 'no-secret', program: 'true', allow: ['x'], env: { A: { from: 'secret', key: 'NOT_REMEMBERED' } },
      },
      {
        name: 'fine', program: 'true', allow: ['x'],
      },
    ],
  });
  const run = launch(w, { all: true });
  await ready(run);
  assert.equal(await stopWith(run), 0);
  const text = `${run.proc.stdout.text}${run.proc.stderr.text}`;
  assert.match(text, /no-env .*env\["A"\]: env NOT_SET_HERE is not set/);
  assert.match(text, /no-file .*env\["A"\]: the file cannot be read \(ENOENT\)/);
  assert.match(text, /no-bash .*env\["A"\]: bash: the command failed \(exit code 3\)/);
  assert.match(text, /no-secret .*env\["A"\]: secrets NOT_REMEMBERED is not set; run ksproxy secrets set NOT_REMEMBERED/);
});

test('start and doctor warn for the old fields, those of a reviewer and of a port forward too', async () => {
  const w = await world({
    command: [{
      name: 'report', program: 'true', allow: ['x'], env: { A: { fromEnv: 'OLD_A' } }, review: { reviewer: 'r1', policy: 'reads only' },
    }],
  }, {
    reviewers: { r1: { baseUrl: 'https://web1.example.com', model: 'm', keyEnv: 'OLD_KEY' } },
    portforwards: {
      ssh: [{
        name: 'pf1', to: '127.0.0.1:5432', localPort: 18977, host: 'web1.example.com', identityFile: '/keys/none',
      }],
    },
  }, { OLD_A: FROM_ENV, OLD_KEY: FROM_FILE });
  const lines = [
    /WARN.*env\["A"\]\.fromEnv is old; write "env": \{ "A": \{ "from": "secret", "key": "OLD_A" \} \}/,
    /WARN.*reviewer "r1": keyEnv is old; write "credentials": \{ "apiKey": /,
    /WARN.*portforward "pf1": identityFile is old; write "credentials": /,
  ];
  const run = launch(w, { all: true });
  await ready(run);
  const messages = [];
  await askControl(controlSocketPath(w.env), 'report', (message) => messages.push(message));
  assert.doesNotMatch(JSON.stringify(messages), /is old/);
  assert.equal(await stopWith(run), 0);
  const started = `${run.proc.stdout.text}${run.proc.stderr.text}`;
  for (const wanted of lines) {
    assert.equal(started.split('\n').filter((line) => wanted.test(line)).length, 1, `${wanted} in ${started}`);
  }

  const proc = fakeProcess();
  await main(['doctor', '--all'], w.env, { process: proc });
  const checked = `${proc.stdout.text}${proc.stderr.text}`;
  for (const wanted of lines) assert.match(checked, wanted);
});

test('doctor reads a source of credentials', async () => {
  const w = await world({
    command: [{
      name: 'report', program: 'true', allow: ['x'], env: { A: { from: 'env', key: 'SRC_ENV' } },
    }],
  }, {}, { SRC_ENV: FROM_ENV });
  const proc = fakeProcess();
  assert.equal(await main(['doctor'], w.env, { process: proc }), 0, proc.stdout.text);
  assert.match(proc.stdout.text, /1 of 1 targets OK/);
  assert.ok(!proc.stdout.text.includes(FROM_ENV));
});
