import './guard.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { TARGETS } from '../scripts/build-binary.mjs';
import { packNpm } from '../scripts/pack-npm.mjs';
import { tempDir } from './temp.js';

// scripts/test-npm.mjs, which the release runs on all four systems, here with a shell script in place of the program.

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { version } = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
const standIn = (says) => `#!/bin/sh
if [ "$1" = --version ]; then echo ${says}; exit 0; fi
while read -r line; do
  id=\${line#*'"id":'}; id=\${id%%[,\\}]*}
  printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"local_exec"}]}}\\n' "$id"
done
`;

function packed(says) {
  const dist = tempDir('ksp-dist-');
  for (const target of TARGETS) {
    const stage = tempDir('ksp-stage-');
    fs.writeFileSync(path.join(stage, 'ksproxy'), standIn(says), { mode: 0o755 });
    for (const name of ['LICENSE', 'LICENSE-third-party']) fs.writeFileSync(path.join(stage, name), 'text\n');
    execFileSync('tar', ['-czf', path.join(dist, `ksproxy-${target}.tar.gz`), '-C', stage, 'ksproxy', 'LICENSE', 'LICENSE-third-party']);
  }
  const out = path.join(tempDir('ksp-pack-'), 'out');
  packNpm({ dist, out, say: () => {} });
  return out;
}

const run = (out) => spawnSync(process.execPath, [path.join(ROOT, 'scripts', 'test-npm.mjs'), out], {
  encoding: 'utf8', env: { PATH: process.env.PATH, HOME: process.env.HOME }, timeout: 240000,
});

test('every way of installing gives the program, and without the optional package one line', () => {
  const got = run(packed(version));
  assert.equal(got.status, 0, `${got.stdout}${got.stderr}`);
  for (const way of ['npm install -g', 'the agent line of a Node install', 'npx', 'npx with an empty cache', 'npm install -g --ignore-scripts', 'npx --ignore-scripts', 'npx --omit=optional']) {
    assert.ok(got.stdout.includes(`\nok: ${way}\n`) || got.stdout.startsWith(`ok: ${way}\n`), `${way}\n${got.stdout}`);
  }
});

test('a program of another version fails it', () => {
  const got = run(packed('0.0.0'));
  assert.equal(got.status, 1, got.stdout);
  assert.match(got.stderr, /0\.0\.0/);
});
