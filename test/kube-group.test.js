import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { closeCluster, portListening, probeVersion } from '../src/kinds/kubernetes/cluster.js';
import {
  alive, cleanupAll, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';

// The proxy of a cluster runs in a process group of its own, so that a Ctrl-C meant for something else never reaches
// it: in the interactive screen, several starts run in one process, and a Ctrl-C at the terminal goes to the group of
// that process. The screen is played by test/fixtures/screen-start.js, which runs start inside itself, in a group of its
// own. No test signals the group of this process.

const screen = fileURLToPath(new URL('./fixtures/screen-start.js', import.meta.url));
const groupOf = (pid) => execFileSync('ps', ['-o', 'pgid=', '-p', String(pid)], { encoding: 'utf8' }).trim();

const groups = new Set();
after(() => {
  for (const pid of groups) {
    try {
      process.kill(-pid, 'SIGKILL');
    } catch {
      // the group is gone already
    }
  }
  cleanupAll();
});

// The stand-in of the screen with the env of the world, in a process group of its own: what it writes on stdout and
// stderr, and its exit.
function openScreen(world, mode = '') {
  const child = spawn(process.execPath, [screen, mode], { env: world.env, detached: true, stdio: ['pipe', 'pipe', 'pipe'] });
  groups.add(child.pid);
  const run = { child, out: '', err: '' };
  child.stdout.setEncoding('utf8');
  child.stderr.setEncoding('utf8');
  child.stdout.on('data', (text) => { run.out += text; });
  child.stderr.on('data', (text) => { run.err += text; });
  run.exited = new Promise((resolve) => {
    child.once('exit', (code, signal) => resolve({ code, signal }));
  });
  return run;
}

// The pid of the proxy that the screen said, once it said it.
async function proxyOf(run) {
  await waitFor(() => /^proxy \d+$/m.test(run.out), 20000, `the proxy of the screen: ${run.err}`);
  return Number(run.out.match(/^proxy (\d+)$/m)[1]);
}

const pidFile = (world) => path.join(world.socketDir, 'kube-lab.pid');

test('a Ctrl-C to the group of the screen leaves the proxy of a start in it alive, and the stop of that start ends it', async () => {
  const world = await makeWorld({ ssh: [], kubernetes: [{}] });
  const port = world.kube[0].proxyPort;
  const run = openScreen(world);
  const pid = await proxyOf(run);
  await waitFor(() => run.out.includes('ready\n'), 20000, `the session in the screen: ${run.err}`);
  // The proxy leads a group of its own, not that of the screen.
  assert.equal(groupOf(pid), String(pid));
  assert.notEqual(groupOf(pid), groupOf(run.child.pid));
  assert.equal(JSON.parse(fs.readFileSync(pidFile(world), 'utf8')).pid, pid);

  process.kill(-run.child.pid, 'SIGINT');
  await waitFor(() => run.out.includes('sigint\n'), 10000, 'the screen to get the Ctrl-C');
  // A signal to a group reaches each of its processes at once: a proxy of that group would now be gone, or end before it
  // could answer. This one answers, and the start in the screen runs on.
  assert.equal(await probeVersion(port), 'up');
  assert.ok(alive(pid));
  assert.ok(!run.out.includes('exit'), run.out);

  run.child.stdin.write('stop\n');
  await waitFor(() => run.out.includes('exit 0\n'), 20000, `the start to end: ${run.err}`);
  await waitFor(() => !alive(pid), 10000, 'the proxy to be gone');
  assert.equal(await portListening(port), false);
  assert.equal(fs.existsSync(pidFile(world)), false);
  assert.deepEqual(await run.exited, { code: 0, signal: null });
});

test('a start in the screen that fails half way, with its cluster up, ends the proxy', async () => {
  const world = await makeWorld({ ssh: [], kubernetes: [{}] });
  const port = world.kube[0].proxyPort;
  const run = openScreen(world, 'fail-at-up');
  const pid = await proxyOf(run);
  await waitFor(() => run.out.includes('exit '), 20000, `the start to end: ${run.err}`);
  assert.equal(run.out, `proxy ${pid}\nexit 1\n`);
  assert.match(run.err, /CLOSING +error: a made-up failure/);
  assert.ok(!run.err.includes('READY'), run.err);
  await waitFor(() => !alive(pid), 10000, 'the proxy to be gone');
  assert.equal(await portListening(port), false);
  assert.equal(fs.existsSync(pidFile(world)), false);
  assert.deepEqual(await run.exited, { code: 0, signal: null });
});

test('a proxy that a killed screen left is found by its pid file and stopped by the next start, as before', async () => {
  const world = await makeWorld({ ssh: [], kubernetes: [{}] });
  const port = world.kube[0].proxyPort;
  const run = openScreen(world);
  const pid = await proxyOf(run);
  await waitFor(() => run.out.includes('ready\n'), 20000, `the session in the screen: ${run.err}`);
  process.kill(-run.child.pid, 'SIGKILL');
  assert.deepEqual(await run.exited, { code: null, signal: 'SIGKILL' });
  // The kill of the whole group of the screen does not reach the proxy: it runs on, and its pid file stays.
  assert.equal(await probeVersion(port), 'up');
  assert.equal(JSON.parse(fs.readFileSync(pidFile(world), 'utf8')).pid, pid);

  const next = launch(world, { all: true });
  await ready(next);
  assert.match(next.proc.stderr.text, /^closed 1 proxy process\(es\) left by an earlier run\n/m);
  await waitFor(() => !alive(pid), 10000, 'the leftover proxy to be gone');
  const fresh = JSON.parse(fs.readFileSync(pidFile(world), 'utf8')).pid;
  assert.notEqual(fresh, pid);
  assert.equal(groupOf(fresh), String(fresh));
  assert.equal(await probeVersion(port), 'up');
  assert.equal(await stopWith(next), 0);
  await waitFor(() => !alive(fresh), 10000, 'the new proxy to be gone');
  assert.equal(fs.existsSync(pidFile(world)), false);
});

// The first line that a stream gives.
function firstLine(stream) {
  return new Promise((resolve) => {
    let text = '';
    stream.setEncoding('utf8');
    stream.on('data', (chunk) => {
      text += chunk;
      if (text.includes('\n')) resolve(text.slice(0, text.indexOf('\n')));
    });
  });
}

test('closeCluster ends the whole group of the proxy, so that a program the proxy started ends with it', async () => {
  // A proxy in a group of its own, as openCluster starts it, that started a program of its own, as kubectl starts the
  // credential plugin of a kubeconfig.
  const script = [
    "const { spawn } = require('node:child_process');",
    "const plugin = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1e6)'], { stdio: 'ignore' });",
    "process.stdout.write(plugin.pid + '\\n');",
    'setInterval(() => {}, 1e6);',
  ].join('\n');
  const child = spawn(process.execPath, ['-e', script], { detached: true, stdio: ['ignore', 'pipe', 'ignore'] });
  groups.add(child.pid);
  const plugin = Number(await firstLine(child.stdout));
  assert.equal(groupOf(plugin), String(child.pid));
  const exited = new Promise((resolve) => {
    child.once('exit', (code, signal) => resolve(signal));
  });
  await closeCluster({ child }, process.env, { graceMs: 5000 });
  assert.equal(await exited, 'SIGTERM');
  await waitFor(() => !alive(plugin), 10000, 'the program of the proxy to be gone');
});
