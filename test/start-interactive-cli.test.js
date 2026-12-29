import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import path from 'node:path';
import { fakeSsh } from './start-helpers.js';
import { main } from '../src/cli/cli.js';
import { appendAudit } from '../src/log/audit.js';
import {
  cleanupAll, fakeProcess, makeWorld, waitFor,
} from './start-helpers.js';

after(cleanupAll);

const FULL = '\u001b[?1049h';
const LEAVE = '\u001b[?1049l';

// A process whose input and error are terminals: raw mode and resume are no-ops, data is what the test types.
function terminalProcess() {
  const proc = fakeProcess();
  proc.stdin = Object.assign(new EventEmitter(), {
    isTTY: true, setRawMode() {}, resume() {}, pause() {},
  });
  Object.assign(proc.stderr, { isTTY: true, columns: 100, rows: 20 });
  Object.assign(proc.stdout, { isTTY: true, columns: 100, rows: 20 });
  return proc;
}

test('--interactive with --log-format is a usage error, and so is a start without a terminal or with TERM=dumb', async () => {
  const world = await makeWorld();
  const flat = fakeProcess();
  assert.equal(await main(['start', '--all', '--interactive', '--log-format', 'json'], world.env, { process: flat }), 2);
  assert.ok(flat.stderr.text.includes('--interactive cannot be used with --log-format'));
  const plain = fakeProcess();
  assert.equal(await main(['start', '--all', '--interactive'], world.env, { process: plain }), 2);
  assert.ok(plain.stderr.text.startsWith('--interactive needs a terminal\n'));
  const dumb = terminalProcess();
  assert.equal(await main(['start', '--all', '--interactive'], { ...world.env, TERM: 'dumb' }, { process: dumb }), 2);
  assert.ok(dumb.stderr.text.startsWith('--interactive needs a terminal\n'));
  assert.ok(!dumb.stderr.text.includes(FULL));
  const help = fakeProcess();
  await main(['--help'], world.env, { process: help });
  assert.ok(`${help.stdout.text}${help.stderr.text}`.includes('[-i|--interactive]'));
});

test('-i is the short form of --interactive, for start only: the same answers, and the other commands answer -i as before', async () => {
  const world = await makeWorld();
  const answer = async (args, env = world.env, proc = fakeProcess()) => ({ code: await main(args, env, { process: proc }), err: proc.stderr.text });
  for (const [long, short] of [
    [['start', '--all', '--interactive', '--log-format', 'json'], ['start', '--all', '-i', '--log-format', 'json']],
    [['start', '--all', '--interactive'], ['start', '--all', '-i']],
  ]) assert.deepEqual(await answer(short), await answer(long));
  assert.equal((await answer(['start', '--all', '-i', '--log-format', 'json'])).err.split('\n')[0], '--interactive cannot be used with --log-format');
  const dumb = (args) => answer(args, { ...world.env, TERM: 'dumb' }, terminalProcess());
  assert.deepEqual(await dumb(['start', '--all', '-i']), await dumb(['start', '--all', '--interactive']));
  for (const command of ['doctor', 'status', 'list', 'check']) {
    const long = await answer([command, '--interactive']);
    const short = await answer([command, '-i']);
    assert.equal(short.code, long.code, command);
    assert.equal(short.err.split('\n')[0], long.err.split('\n')[0].replace('--interactive', '-i'), command);
  }
  assert.match((await answer(['doctor', '-i'])).err, /^unknown option for doctor: "-i"\n/);
});

test('start --interactive: the normal screen first, the full screen once ready, the terminal given back at Ctrl-C, CLOSING after it', async (t) => {
  const world = await makeWorld();
  // An ssh that says a line on standard error: it is a line of the normal screen, never written by the ssh itself.
  const noisy = path.join(world.base, 'noisy-ssh.js');
  fs.writeFileSync(noisy, [
    '#!/usr/bin/env node',
    "const { spawnSync } = require('node:child_process');",
    "if (process.argv.includes('-M')) process.stderr.write('Warning: from the ssh of web1\\n');",
    `const done = spawnSync(process.execPath, [${JSON.stringify(fakeSsh)}, ...process.argv.slice(2)], { stdio: 'inherit' });`,
    'process.exit(done.status);',
    '',
  ].join('\n'), { mode: 0o755 });
  world.env.KSPROXY_SSH = noisy;
  const proc = terminalProcess();
  const done = main(['start', '--all', '--interactive'], world.env, { process: proc });
  // A failed assertion must not leave start running, which would hang the test run.
  t.after(() => proc.stdin.emit('data', Buffer.from('\u0003')));
  await waitFor(() => proc.stderr.text.includes(FULL), 20000, 'the full screen');
  assert.ok(proc.stdout.text.includes('Leave this running'));
  assert.ok(proc.stderr.text.includes('ssh: Warning: from the ssh of web1\n'));
  assert.ok(proc.stderr.text.includes('web1'));
  appendAudit(world.auditLog, {
    ts: new Date().toISOString(), kind: 'ssh', target: 'web1', decision: 'allowed', callId: 'eeeeeeeeeeeeeeee', command: 'uptime', event: 'call_start',
  });
  await waitFor(() => proc.stderr.text.includes('STARTED'), 5000, 'a STARTED row on the screen');
  proc.stdin.emit('data', Buffer.from('\u0003'));
  assert.equal(await done, 0);
  assert.ok(proc.stderr.text.includes(LEAVE));
  assert.ok(proc.stderr.text.indexOf(LEAVE) < proc.stderr.text.lastIndexOf('CLOSING'));
  assert.ok(!proc.stderr.text.includes('tail'));
});

test('start --interactive through startMany: the screen opens once, q then y stops it', async () => {
  const world = await makeWorld();
  const proc = terminalProcess();
  const done = main(['start', '--all-projects', '--all', '--interactive'], world.env, { process: proc });
  await waitFor(() => proc.stderr.text.includes(FULL), 20000, 'the full screen');
  assert.equal(proc.stderr.text.split(FULL).length, 2);
  proc.stdin.emit('data', Buffer.from('q'));
  proc.stdin.emit('data', Buffer.from('y'));
  assert.equal(await done, 0);
  assert.ok(proc.stderr.text.includes(LEAVE));
});

test('a terminal that cannot be used makes start end with the reason and exit 1', async () => {
  const world = await makeWorld();
  const proc = terminalProcess();
  proc.stdin.setRawMode = () => { throw new Error('no raw mode'); };
  assert.equal(await main(['start', '--all', '--interactive'], world.env, { process: proc }), 1);
  assert.ok(proc.stderr.text.includes('error: no raw mode'));
  assert.ok(!proc.stderr.text.includes(FULL) || proc.stderr.text.includes(LEAVE));
});

test('what start tells the screen: the validated target of a name it has, nothing for one it has not, and the reconnect handle', async () => {
  const world = await makeWorld();
  const proc = fakeProcess();
  const seen = { targets: [], registered: null, opened: 0, closed: 0, connect: {} };
  const screen = {
    targets: (list) => seen.targets.push(list),
    register: (info) => { seen.registered = info; },
    connect: (part) => Object.assign(seen.connect, part),
    open: () => { seen.opened += 1; },
    close: () => { seen.closed += 1; },
  };
  const done = main(['start', '--all'], world.env, { process: proc, screen });
  await waitFor(() => seen.opened === 1, 20000, 'the screen to be opened');
  assert.equal(seen.registered.project, null);
  assert.equal(seen.registered.item('web1').kind, 'ssh');
  assert.equal(seen.registered.item('nobody'), null);
  assert.equal(typeof seen.registered.reconnect, 'function');
  assert.equal(typeof seen.registered.ruleText, 'function');
  assert.deepEqual(seen.targets.flat().map((item) => item.target), ['web1']);
  assert.deepEqual(seen.connect, { local: 'ksproxy mcp-template claude' });
  proc.emit('SIGINT');
  assert.equal(await done, 0);
  assert.ok(seen.closed >= 1);
});

// The text of the box of the key a as the screen last drew it: the fake terminal gets whole rows, so the rows written since
// the key are read.
const others = (serves) => `  ksproxy expose ${serves} --listen HOST:PORT`;
const drawnSince = async (proc, from, text) => {
  await waitFor(() => proc.stderr.text.slice(from).includes(text), 5000, `${text} on the screen`);
  return proc.stderr.text.slice(from);
};

test('start -i --view of a named project: a shows the address of its page, the command for this project and the expose line, and ended once the page has ended', async () => {
  const world = await makeWorld();
  const config = world.env.KSPROXY_CONFIG_DIR;
  fs.mkdirSync(path.join(config, 'projects'), { recursive: true });
  fs.copyFileSync(path.join(config, 'inventory.json'), path.join(config, 'projects', 'shop.json'));
  const proc = terminalProcess();
  let ended = null;
  const openPage = async ({ onEnd }) => {
    ended = onEnd;
    return { address: 'http://127.0.0.1:52144/#k=4fa9', send() {}, close() {} };
  };
  const done = main(['start', '--all', '-i', '--view', '--project', 'shop'], world.env, { process: proc, openPage });
  try {
    await waitFor(() => proc.stderr.text.includes(FULL), 20000, 'the full screen');
    const from = proc.stderr.text.length;
    proc.stdin.emit('data', Buffer.from('a'));
    const box = await drawnSince(proc, from, 'in a second terminal');
    assert.ok(box.includes('  http://127.0.0.1:52144/#k=4fa9'), box);
    assert.ok(box.includes('  ksproxy mcp-template claude --project shop'), box);
    assert.ok(box.includes(others('--project shop --all')), box);
    assert.ok(!box.includes(LEAVE), 'the full screen stays');
    const later = proc.stderr.text.length;
    ended();
    await drawnSince(proc, later, '  stopped');
  } finally {
    proc.stdin.emit('data', Buffer.from('\u0003'));
    assert.equal(await done, 0);
  }
});

test('start -i --all-projects --view: a shows the page of every project, and no token, and ended once it has ended', async () => {
  const world = await makeWorld();
  const proc = terminalProcess();
  let ended = null;
  const openPage = async ({ onEnd }) => {
    ended = onEnd;
    return { address: 'http://127.0.0.1:52144/#k=4fa9', send() {}, close() {} };
  };
  const done = main(['start', '--all-projects', '--all', '-i', '--view'], world.env, { process: proc, openPage });
  try {
    await waitFor(() => proc.stderr.text.includes(FULL), 20000, 'the full screen');
    const from = proc.stderr.text.length;
    proc.stdin.emit('data', Buffer.from('a'));
    const box = await drawnSince(proc, from, 'in a second terminal');
    assert.ok(box.includes('  http://127.0.0.1:52144/#k=4fa9'), box);
    assert.ok(box.includes('  ksproxy mcp-template claude --all-projects'), box);
    assert.ok(box.includes(others('--all-projects --all')), box);
    assert.ok(!box.includes('Token') && !box.includes('Bearer'), box);
    const later = proc.stderr.text.length;
    ended();
    await drawnSince(proc, later, '  stopped');
  } finally {
    proc.stdin.emit('data', Buffer.from('\u0003'));
    assert.equal(await done, 0);
  }
});

test('start --view of one project tells the screen the address of the page, and ended once the page ends by itself', async () => {
  const world = await makeWorld();
  const proc = terminalProcess();
  const told = [];
  let ended = null;
  let opened = 0;
  const screen = {
    targets() {}, register() {}, connect: (part) => told.push(part), open: () => { opened += 1; }, close() {},
  };
  const openPage = async ({ onEnd }) => {
    ended = onEnd;
    return { address: 'http://127.0.0.1:52144/#k=4fa9', send() {}, close() {} };
  };
  const done = main(['start', '--all', '--view'], world.env, { process: proc, screen, openPage });
  try {
    await waitFor(() => opened === 1, 20000, 'the screen to be opened');
    ended();
    assert.deepEqual(told.filter((part) => 'web' in part), [{ web: 'http://127.0.0.1:52144/#k=4fa9' }, { web: 'ended' }]);
  } finally {
    proc.emit('SIGINT');
    assert.equal(await done, 0);
  }
});

test('start -i of a list of projects and of the default: a shows the expose line for those projects', async () => {
  for (const [flags, serves] of [[['--project', 'default,shop'], '--project default,shop --all'], [[], '--all']]) {
    const world = await makeWorld();
    const config = world.env.KSPROXY_CONFIG_DIR;
    fs.mkdirSync(path.join(config, 'projects'), { recursive: true });
    fs.copyFileSync(path.join(config, 'inventory.json'), path.join(config, 'projects', 'shop.json'));
    const proc = terminalProcess();
    const done = main(['start', '--all', '-i', ...flags], world.env, { process: proc });
    try {
      await waitFor(() => proc.stderr.text.includes(FULL), 20000, 'the full screen');
      const from = proc.stderr.text.length;
      proc.stdin.emit('data', Buffer.from('a'));
      await drawnSince(proc, from, others(serves));
    } finally {
      proc.stdin.emit('data', Buffer.from('\u0003'));
      assert.equal(await done, 0);
    }
  }
});

test('start --interactive: h shows the earlier rows of the log, written with -v as start -v writes them', async () => {
  const world = await makeWorld();
  fs.mkdirSync(path.dirname(world.auditLog), { recursive: true });
  appendAudit(world.auditLog, {
    ts: '2026-01-02T03:04:05.000Z', kind: 'ssh', target: 'web1', decision: 'allowed', callId: 'abababababababab', command: 'earlier-call', event: 'call', exitCode: 0, rule: 'earlier-rule',
  });
  const proc = terminalProcess();
  proc.stderr.columns = 140;
  const done = main(['start', '--all', '--interactive', '-v'], world.env, { process: proc });
  await waitFor(() => proc.stderr.text.includes(FULL), 20000, 'the full screen');
  try {
    assert.ok(!proc.stderr.text.includes('earlier-call'));
    proc.stdin.emit('data', Buffer.from('h'));
    await waitFor(() => proc.stderr.text.includes('earlier-call  (rule: earlier-rule)'), 5000, 'the earlier row');
  } finally {
    proc.stdin.emit('data', Buffer.from('\u0003'));
    assert.equal(await done, 0);
  }
});

const INSTALLED = 'installed the font for the icons: ';

test('start --interactive installs the font of the icons once, says so on one line before the screen, and not again', async () => {
  const world = await makeWorld();
  const file = path.join(world.env.HOME, '.local', 'share', 'fonts', 'ksproxy-icons.ttf');
  const run = async () => {
    const proc = terminalProcess();
    const done = main(['start', '--all', '-i'], world.env, { process: proc, platform: 'linux' });
    try {
      await waitFor(() => proc.stderr.text.includes(FULL), 20000, 'the full screen');
    } finally {
      proc.stdin.emit('data', Buffer.from('\u0003'));
      assert.equal(await done, 0);
    }
    return proc.stderr.text;
  };
  const first = await run();
  assert.equal(first.split(INSTALLED).length, 2);
  assert.ok(first.includes(`${INSTALLED}"${file}"\n`), first);
  assert.ok(first.indexOf(INSTALLED) < first.indexOf(FULL));
  assert.ok(fs.statSync(file).isFile());
  assert.ok(!(await run()).includes(INSTALLED));
});

test('only start --interactive installs the font: plain start, list, status, doctor, mcp-template and a refused start do not', async () => {
  const world = await makeWorld();
  const local = path.join(world.env.HOME, '.local');
  const library = path.join(world.env.HOME, 'Library');
  for (const args of [['list'], ['status'], ['doctor'], ['mcp-template', 'claude'], ['start', '--all', '-i', '--log-format', 'json'], ['start', '--all', '-i']]) {
    const proc = fakeProcess();
    await main(args, world.env, { process: proc, platform: 'linux' });
    assert.ok(!`${proc.stdout.text}${proc.stderr.text}`.includes(INSTALLED), args.join(' '));
  }
  const proc = fakeProcess();
  const done = main(['start', '--all'], world.env, { process: proc, platform: 'linux' });
  await waitFor(() => proc.stdout.text.includes('Leave this running'), 20000, 'start to be ready');
  proc.emit('SIGINT');
  assert.equal(await done, 0);
  assert.ok(!`${proc.stdout.text}${proc.stderr.text}`.includes(INSTALLED));
  assert.ok(!fs.existsSync(local) && !fs.existsSync(library));
});

test('a start -i that ends before the screen opens installs no font and says no line about it', async () => {
  const cases = [
    [['start', '--local', 'nope', '-i'], () => {}],
    [['start', '--all', '-i'], (world) => fs.rmSync(path.join(world.env.KSPROXY_CONFIG_DIR, 'inventory.json'))],
    [['start', '--project', 'nosuch', '--all', '-i'], () => {}],
  ];
  for (const [args, prepare] of cases) {
    const world = await makeWorld();
    prepare(world);
    const proc = terminalProcess();
    assert.notEqual(await main(args, world.env, { process: proc, platform: 'linux' }), 0, args.join(' '));
    assert.ok(!`${proc.stdout.text}${proc.stderr.text}`.includes(INSTALLED), args.join(' '));
    assert.ok(!proc.stderr.text.includes(FULL), args.join(' '));
    assert.ok(!fs.existsSync(path.join(world.env.HOME, '.local')), args.join(' '));
  }
});

test('the line about the font has no control character of the folder name', async () => {
  const world = await makeWorld();
  world.env.XDG_DATA_HOME = path.join(world.env.HOME, 'da\u001b[31m\nta');
  const proc = terminalProcess();
  const done = main(['start', '--all', '-i'], world.env, { process: proc, platform: 'linux' });
  try {
    await waitFor(() => proc.stderr.text.includes(FULL), 20000, 'the full screen');
  } finally {
    proc.stdin.emit('data', Buffer.from('\u0003'));
    assert.equal(await done, 0);
  }
  const from = proc.stderr.text.indexOf(INSTALLED);
  const line = proc.stderr.text.slice(from, proc.stderr.text.indexOf('ksproxy-icons.ttf', from));
  assert.ok(from !== -1 && line.includes('da\\u001b[31m\\u000ata'), line);
  assert.ok(!line.includes('\u001b') && !line.includes('\n'), line);
});
