import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { tempDir } from './temp.js';
import { makeWorld, cleanupAll } from './start-helpers.js';

const ROOT = fileURLToPath(new URL('..', import.meta.url));
const FILES = "'test/*.test.js'";

test('npm test loads the guard in every test file, also in one that does not import it, and once only in one that does', () => {
  const { scripts } = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
  for (const name of ['test', 'test:plain']) {
    assert.ok(scripts[name].startsWith('node --import ./test/guard.js --test ') && scripts[name].endsWith(` ${FILES}`), scripts[name]);
  }
  // The line of test:plain, run on two small files of this test. Each says what its process sees.
  const dir = fs.realpathSync(tempDir('ks-guard-'));
  const write = (name, imports) => {
    const file = path.join(dir, `${name}.test.js`);
    fs.writeFileSync(file, `import fs from 'node:fs';\n${imports}fs.writeFileSync(${JSON.stringify(path.join(dir, name))}, JSON.stringify([process.env.HOME, process.env.PATH]));\n`);
    return `'${file}'`;
  };
  const files = [write('plain', ''), write('importing', `import ${JSON.stringify(path.join(ROOT, 'test', 'temp.js'))};\n`)];
  const env = { ...process.env, HOME: path.join(dir, 'owner'), PATH: `${path.dirname(process.execPath)}:/usr/bin:/bin` };
  // Set by the runner of this file: with it the runner of the two files would not start them.
  delete env.NODE_TEST_CONTEXT;
  const run = spawnSync('/bin/sh', ['-c', scripts['test:plain'].replace(FILES, files.join(' '))], { cwd: ROOT, env, encoding: 'utf8' });
  assert.equal(run.status, 0, run.stdout + run.stderr);
  for (const name of ['plain', 'importing']) {
    const [home, search] = JSON.parse(fs.readFileSync(path.join(dir, name), 'utf8'));
    const guards = search.split(':').filter((folder) => /\/ksp-guard-[^/]+\/bin$/.test(folder));
    // One guard, the one of the process itself, first in its PATH: the runner that starts the files loads none.
    assert.deepEqual(guards, [search.split(':')[0]], `${name}: ${search}`);
    assert.equal(home, path.join(path.dirname(guards[0]), 'home'), name);
  }
  assert.equal(fs.existsSync(path.join(dir, 'owner')), false);
});

test('a test that makes a folder of a user in the home folder of the guard fails: a config, a state or a fonts folder', () => {
  const env = { ...process.env };
  delete env.NODE_TEST_CONTEXT;
  for (const name of ['.ksproxy', '.config', '.local', 'Library']) {
    const code = `require('node:fs').mkdirSync(require('node:path').join(process.env.HOME, ${JSON.stringify(name)}))`;
    const run = spawnSync(process.execPath, ['--import', path.join(ROOT, 'test', 'guard.js'), '-e', code], { cwd: ROOT, env, encoding: 'utf8' });
    assert.equal(run.status, 1, `${name}: ${run.stderr}`);
    assert.ok(run.stderr.includes(`in the home folder: ${name}`), run.stderr);
  }
});

test('the guard drops FORCE_COLOR, which the test runner sets in a terminal, from the process that loads it', () => {
  const env = { ...process.env, FORCE_COLOR: '1', NO_COLOR: '1' };
  delete env.NODE_TEST_CONTEXT;
  const run = spawnSync(process.execPath, ['--import', path.join(ROOT, 'test', 'guard.js'), '-e', 'console.log(JSON.stringify([process.env.FORCE_COLOR ?? null, process.env.NO_COLOR ?? null]))'], { cwd: ROOT, env, encoding: 'utf8' });
  assert.equal(run.status, 0, run.stderr);
  assert.deepEqual(JSON.parse(run.stdout), [null, '1']);
});

test('the world of a test gives the program an environment with NO_COLOR and without FORCE_COLOR: no warning of Node on stderr', async (t) => {
  const was = process.env.FORCE_COLOR;
  process.env.FORCE_COLOR = '1';
  t.after(() => {
    if (was === undefined) delete process.env.FORCE_COLOR;
    else process.env.FORCE_COLOR = was;
    cleanupAll();
  });
  const w = await makeWorld({ extraEnv: { NO_COLOR: '1' } });
  assert.equal(w.env.FORCE_COLOR, undefined);
  const run = spawnSync(process.execPath, [path.join(ROOT, 'bin', 'ksproxy.js'), '--version'], { cwd: ROOT, env: w.env, encoding: 'utf8' });
  assert.equal(run.status, 0, run.stderr);
  assert.doesNotMatch(run.stderr, /NO_COLOR/);
  assert.equal(run.stderr, '');
});
