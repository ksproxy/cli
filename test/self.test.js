import './guard.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { PARTS, runEntry } from '../src/cli/entry.js';
import { IN_PROGRAM, PART_VARIABLE, ownFile } from '../src/cli/self.js';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

// A stand-in for process and for the parts that runEntry loads.
function world(env, argv = ['/usr/bin/ksproxy', '/usr/bin/ksproxy']) {
  const seen = { cli: [], page: [], askpass: [], written: '' };
  const proc = {
    env, argv, on: () => {}, exitCode: undefined, stdout: { write: (text) => { seen.written += text; } },
  };
  const parts = {
    cli: async () => ({ runCli: (words) => { seen.cli.push([words, { ...env }]); } }),
    page: async () => ({ runPage: (p) => { seen.page.push([p, { ...env }]); } }),
    askpass: async () => ({
      main: async (words, e, write) => {
        seen.askpass.push([words, { ...e }]);
        write('answer\n');
        return 1;
      },
    }),
  };
  return { proc, parts, seen };
}

test('from npm and from the tree, this is not a program file', () => {
  assert.equal(IN_PROGRAM, false);
  assert.equal(PART_VARIABLE, 'KSPROXY_PART');
});

test('ownFile: the path of a file of ksproxy, or null inside a program file', () => {
  const url = new URL('../bin/ksproxy.js', import.meta.url);
  assert.equal(ownFile(url), path.join(ROOT, 'bin', 'ksproxy.js'));
  assert.equal(ownFile(url, false), path.join(ROOT, 'bin', 'ksproxy.js'));
  assert.equal(ownFile(url, true), null);
});

test('runEntry from npm: the command line with its words; KSPROXY_PART does nothing and stays', async () => {
  const env = { KSPROXY_PART: 'askpass', NODE_OPTIONS: '--no-warnings' };
  const w = world(env, ['/usr/bin/node', '/x/bin/ksproxy.js', 'start', '--view']);
  await runEntry(w.proc, { parts: w.parts });
  assert.deepEqual(w.seen.cli, [[['start', '--view'], { KSPROXY_PART: 'askpass', NODE_OPTIONS: '--no-warnings' }]]);
  assert.deepEqual([w.seen.page, w.seen.askpass], [[], []]);
});

test('runEntry inside a program file without the variable, or with another value: the command line, the variable gone', async () => {
  for (const env of [{ NODE_OPTIONS: '--no-warnings' }, { KSPROXY_PART: 'other', NODE_OPTIONS: '--no-warnings' }, { KSPROXY_PART: '', NODE_OPTIONS: '--no-warnings' }]) {
    const w = world(env, ['/p/ksproxy', '/p/ksproxy', 'mcp']);
    await runEntry(w.proc, { inProgram: true, parts: w.parts });
    assert.deepEqual(w.seen.cli, [[['mcp'], { NODE_OPTIONS: '--no-warnings' }]]);
  }
});

test('runEntry inside a program file, part page: the page runs, and neither the variable nor the NODE_OPTIONS of start stays', async () => {
  const env = { KSPROXY_PART: 'page', NODE_OPTIONS: '"--permission"', HOME: '/h' };
  const w = world(env);
  await runEntry(w.proc, { inProgram: true, parts: w.parts });
  assert.deepEqual(w.seen.page, [[w.proc, { HOME: '/h' }]]);
  assert.deepEqual(w.seen.cli, []);
});

test('runEntry inside a program file, part askpass: the helper with its words, its output and its exit code', async () => {
  const env = { KSPROXY_PART: 'askpass', NODE_OPTIONS: '--no-warnings' };
  const w = world(env, ['/p/ksproxy', '/p/ksproxy', '42', 'Password:']);
  await runEntry(w.proc, { inProgram: true, parts: w.parts });
  assert.deepEqual(w.seen.askpass, [[['42', 'Password:'], { NODE_OPTIONS: '--no-warnings' }]]);
  assert.equal(w.seen.written, 'answer\n');
  assert.equal(w.proc.exitCode, 1);
  assert.deepEqual(w.seen.cli, []);
});

test('the parts that runEntry loads are those of ksproxy', async () => {
  assert.equal(typeof (await PARTS.cli()).runCli, 'function');
  assert.equal(typeof (await PARTS.page()).runPage, 'function');
  assert.equal(typeof (await PARTS.askpass()).main, 'function');
  const w = world({ KSPROXY_PART: 'askpass' });
  await runEntry(w.proc, { inProgram: true });
  assert.equal(w.proc.exitCode, 0);
});

test('bin/ksproxy.js hands the process to runEntry, after the listener of SIGUSR1', () => {
  const text = fs.readFileSync(path.join(ROOT, 'bin', 'ksproxy.js'), 'utf8');
  assert.match(text, /process\.on\('SIGUSR1'[\s\S]*await import\('\.\.\/src\/cli\/entry\.js'\)[\s\S]*await runEntry\(process\)/);
});
