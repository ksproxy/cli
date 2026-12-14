import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { tempDir } from './temp.js';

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
