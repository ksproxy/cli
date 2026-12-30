import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { callTool } from '../src/server/tools.js';
import { rowRe } from './start-rows.js';
import {
  cleanupAll, launch, makeWorld, ready, stopWith,
} from './start-helpers.js';

after(() => cleanupAll());

const ENV_FILE = ['.', 'env'].join('');

const sessionOf = (world) => JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8'));
const warnLine = (run) => run.proc.stderr.text.split('\n').find((line) => /loc\s+WARN\s+repo/.test(line));

async function world(files, extra = {}) {
  const w = await makeWorld({ ssh: [], local: [{ name: 'repo', allow: ['ls ...', 'cat *'], ...extra }] });
  for (const file of files) {
    fs.mkdirSync(path.dirname(path.join(w.proj, file)), { recursive: true });
    fs.writeFileSync(path.join(w.proj, file), 'x\n');
  }
  return w;
}

test('protect is recorded in the session, and a plain folder gets no warning', async () => {
  const w = await world(['secrets/token'], { protect: ['secrets'] });
  const run = launch(w, { local: ['repo'] });
  await ready(run);
  assert.deepEqual(sessionOf(w).targets[0].protect, ['secrets']);
  assert.equal(warnLine(run), undefined, run.proc.stderr.text);

  const refused = await callTool('local_exec', { target: 'repo', command: 'cat secrets/token' }, w.env);
  assert.equal(refused.isError, true);
  assert.ok(
    refused.text.startsWith('REFUSED (local repo): the argument "secrets/token" is, lies inside or contains a path this target protects'),
    refused.text,
  );
  const ok = await callTool('local_exec', { target: 'repo', command: 'cat a.txt' }, w.env);
  assert.equal(ok.isError, false, ok.text);
  assert.equal(await stopWith(run), 0);
});

test('a target without protect has no protect in the session and no warning', async () => {
  const w = await world([]);
  const run = launch(w, { local: ['repo'] });
  await ready(run);
  assert.equal(Object.hasOwn(sessionOf(w).targets[0], 'protect'), false);
  assert.equal(warnLine(run), undefined, run.proc.stderr.text);
  assert.equal(await stopWith(run), 0);
});

test('secret-looking names at the top of the folder get no line, and a call that names one is still refused', async () => {
  const w = await world([ENV_FILE, 'server.pem']);
  const run = launch(w, { local: ['repo'] });
  await ready(run);
  assert.equal(warnLine(run), undefined, run.proc.stderr.text);
  assert.match(run.proc.stderr.text, rowRe('loc', 'UP', 'repo', 'a repo +2 rules'));
  const refused = await callTool('local_exec', { target: 'repo', command: `cat ${ENV_FILE}` }, w.env);
  assert.equal(refused.isError, true, refused.text);
  assert.equal(await stopWith(run), 0);
});
