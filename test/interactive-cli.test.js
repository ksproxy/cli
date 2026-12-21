import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { main } from '../src/cli.js';
import { cameBack } from './screen-grid.js';
import { cleanupAll, fakeProcess, makeWorld } from './start-helpers.js';
import {
  CTRL_C, closeScreens, openScreen, showing, type,
} from './interactive-run.js';

// The flag of section 1 of the plan: ksproxy --interactive opens the screen only as the first word, with nothing
// after it, and only in a terminal. Every other command keeps its answer.

after(async () => {
  await closeScreens();
  cleanupAll();
});

const NEEDS = '--interactive needs a terminal\n';
const AFTER = '--interactive takes nothing after it: run ksproxy --interactive\n';

async function cli(args, env, extra = {}) {
  const proc = fakeProcess(extra);
  const code = await main(args, env, { process: proc });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

// A process whose three streams are terminals, but for the one named.
function terminals(notOne) {
  const tty = (stream) => Object.assign(stream, { isTTY: true });
  const proc = fakeProcess();
  tty(proc.stdout);
  tty(proc.stderr);
  proc.stdin = { isTTY: true, setRawMode: () => {} };
  if (notOne === 'stdin') proc.stdin = { isTTY: false };
  if (notOne === 'raw') proc.stdin = { isTTY: true };
  if (notOne === 'stdout') proc.stdout.isTTY = false;
  if (notOne === 'stderr') proc.stderr.isTTY = false;
  return proc;
}

test('ksproxy --interactive opens the screen on a terminal, and q quits it with 0 when no project of its own runs', async () => {
  const world = await makeWorld();
  const t = openScreen(world.env, { viaMain: true });
  await showing(t, 'PROJECT');
  await showing(t, 'enter targets');
  type(t, 'q');
  assert.equal(await t.done, 0);
  cameBack({
    output: t.grid, input: t.input, proc: t.proc, clock: { pending: 0 }, before: t.before,
  });
});

test('without a terminal, or with TERM=dumb, ksproxy --interactive says so and gives 1', async () => {
  const world = await makeWorld();
  for (const notOne of ['stdin', 'raw', 'stdout', 'stderr']) {
    const proc = terminals(notOne);
    // eslint-disable-next-line no-await-in-loop
    const code = await main(['--interactive'], world.env, { process: proc });
    assert.equal(code, 1, notOne);
    assert.equal(proc.stderr.text, NEEDS, notOne);
    assert.equal(proc.stdout.text, '', notOne);
  }
  const proc = terminals(null);
  assert.equal(await main(['--interactive'], { ...world.env, TERM: 'dumb' }, { process: proc }), 1);
  assert.equal(proc.stderr.text, NEEDS);
  // Through runCli of a stand-in process without a terminal: the same line, and the exit code 1.
  const plain = await cli(['--interactive'], world.env);
  assert.deepEqual(plain, { code: 1, stdout: '', stderr: NEEDS });
});

test('anything after --interactive is refused with 2, before the terminal is looked at', async () => {
  const world = await makeWorld();
  for (const args of [['start'], ['--project', 'shop'], ['--all'], ['']]) {
    // eslint-disable-next-line no-await-in-loop
    assert.deepEqual(await cli(['--interactive', ...args], world.env), { code: 2, stdout: '', stderr: AFTER }, args.join(' '));
  }
});

test('the flag counts only as the first word: start --interactive needs a terminal; --project shop --interactive and doctor --interactive give the errors of today', async () => {
  const world = await makeWorld();
  const start = await cli(['start', '--interactive'], world.env);
  assert.equal(start.code, 2);
  assert.ok(start.stderr.startsWith(`${NEEDS}Usage: ksproxy <command>`), start.stderr);
  const project = await cli(['--project', 'shop', '--interactive'], world.env);
  assert.equal(project.code, 2);
  assert.ok(project.stderr.startsWith('unknown command: --project\nUsage: ksproxy <command>'), project.stderr);
  const doctor = await cli(['doctor', '--interactive'], world.env);
  assert.equal(doctor.code, 2);
  assert.ok(doctor.stderr.startsWith('unknown option for doctor: --interactive\nUsage:'), doctor.stderr);
});

test('the usage text names the flag among the options', async () => {
  const help = await cli(['--help'], {});
  assert.equal(help.code, 0);
  const lines = help.stdout.split('\n');
  const at = lines.indexOf('Options:');
  assert.ok(at > 0);
  assert.ok(lines.slice(at).some((line) => /^ {2}--interactive {2,}\S/.test(line)), help.stdout);
});

test('a Ctrl-C on the full screen with no project of its own quits at once', async () => {
  const world = await makeWorld();
  const t = openScreen(world.env, { viaMain: true });
  await showing(t, 'PROJECT');
  type(t, CTRL_C);
  assert.equal(await t.done, 0);
  assert.equal(t.grid.alternate, false);
});
