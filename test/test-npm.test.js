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

// The node of this process first, so that the launcher runs on it too.
const run = (out, more = {}) => spawnSync(process.execPath, [path.join(ROOT, 'scripts', 'test-npm.mjs'), out], {
  encoding: 'utf8', env: { PATH: `${path.dirname(process.execPath)}:${process.env.PATH}`, HOME: process.env.HOME, ...more }, timeout: 240000,
});
const WAYS = ['npm install -g', 'the agent line of a Node install', 'npx', 'npx with an empty cache', 'npm install -g --ignore-scripts', 'npx --ignore-scripts', 'npx --omit=optional'];
const passed = (got) => {
  assert.equal(got.status, 0, `${got.stdout}${got.stderr}`);
  for (const way of WAYS) assert.ok(`\n${got.stdout}`.includes(`\nok: ${way}\n`), `${way}\n${got.stdout}`);
};

test('every way of installing gives the program, and without the optional package one line', () => {
  passed(run(packed(version)));
});

// As on Node 22.14.0, which has the flag of the launcher and no process.execve: the launcher stays as the parent.
test('the same on a Node without process.execve, where the program is a child of the launcher', () => {
  passed(run(packed(version), { NODE_OPTIONS: '--import=data:text/javascript,process.execve=undefined' }));
});

test('a program of another version fails it', () => {
  const got = run(packed('0.0.0'));
  assert.equal(got.status, 1, got.stdout);
  assert.match(got.stderr, /0\.0\.0/);
});
