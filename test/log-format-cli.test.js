import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { clock } from '../src/log/audit.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';

const dirs = [];

after(() => {
  for (const dir of dirs) fs.rmSync(dir, { recursive: true, force: true });
});

function world(project) {
  const base = fs.realpathSync(tempDir('ks-lfc-'));
  dirs.push(base);
  const state = path.join(base, 'st');
  const logs = project === undefined ? path.join(state, 'logs') : path.join(state, 'p', project, 'logs');
  fs.mkdirSync(logs, { recursive: true });
  const args = project === undefined ? [] : ['--project', project];
  return { env: { ...process.env, KSPROXY_STATE_DIR: state, KSPROXY_CONFIG_DIR: path.join(base, 'cfg') }, logs, args };
}

async function cli(args, env) {
  const proc = fakeProcess();
  const code = await main(args, env, { process: proc });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

const TS = '2026-11-20T12:00:05.000Z';

function call(target, command, extra = {}) {
  return {
    ts: TS, event: 'call', tool: 'ssh_exec', kind: 'ssh', target, command, decision: 'allowed', rule: 'x', exitCode: 0, durationMs: 120, ...extra,
  };
}

function put(logs, name, entries) {
  fs.writeFileSync(path.join(logs, name), entries.map((e) => (typeof e === 'string' ? e : JSON.stringify(e))).map((l) => `${l}\n`).join(''));
}

const time = clock(TS);
const PATTERN_TIME = /^\d\d:\d\d:\d\d$/;

test('log prints the columns of start with the width of the longest shown target, at least 10', async () => {
  const { env, logs } = world();
  put(logs, 'audit.log', [
    call('web1', 'uptime'),
    call('warehouse-eu', 'df -h', { decision: 'refused', short: 'not on allowlist' }),
    { ts: TS, event: 'list' },
    { ts: TS, event: 'target_up', kind: 'ssh', target: 'web1' },
  ]);
  const r = await cli(['log'], env);
  assert.equal(r.code, 0);
  assert.match(time, PATTERN_TIME);
  assert.equal(r.stdout, [
    `${time}  ssh   web1          UP`,
    `${time}  --    agent         LIST              list_targets`,
    `${time}  ssh   warehouse-eu  DENIED            df -h  [not on allowlist]`,
    `${time}  ssh   web1          ok          0.1s  uptime  (rule: x)`,
    '',
  ].join('\n'));
});

test('log with one short target uses the name column of 10', async () => {
  const { env, logs } = world();
  put(logs, 'audit.log', [call('web1', 'uptime')]);
  const r = await cli(['log'], env);
  assert.equal(r.stdout, `${time}  ssh   web1        ok          0.1s  uptime  (rule: x)\n`);
});

test('log with a project names that project in the project field and gives the target as the name', async () => {
  const { env, logs, args } = world('shop');
  put(logs, 'audit.log', [call('web1', 'uptime')]);
  const r = await cli(['log', ...args, '--log-format', '{project} {target} {name} {command}'], env);
  assert.equal(r.code, 0);
  assert.equal(r.stdout, 'shop web1    web1       uptime  (rule: x)\n');
});

test('log with a pattern prints only the fields of the pattern', async () => {
  const { env, logs } = world();
  put(logs, 'audit.log', [call('web1', 'uptime'), call('web1', 'rm x', { decision: 'refused', short: 'nope' })]);
  let r = await cli(['log', '--log-format', '{status}|{kind}|{command}'], env);
  assert.equal(r.stdout, 'DENIED  |ssh |rm x  [nope]\nok      |ssh |uptime  (rule: x)\n');
  r = await cli(['log', '--log-format={date} {time} {duration}'], env);
  assert.equal(r.code, 0);
  assert.equal(r.stdout.trim().split('\n').length, 2);
  assert.match(r.stdout.split('\n')[1], /^2026-11-\d\d \d\d:\d\d:\d\d 0\.1s$/);
});

test('log --log-format json gives the same bytes as --json, with a control sign and no project added', async () => {
  const { env, logs } = world('shop');
  const args = ['--project', 'shop'];
  put(logs, 'audit-20261120-100000.log', [call('web1', 'old')]);
  put(logs, 'audit.log', [
    call('web1', 'uptime\u001b[31m'),
    '{"ts":"2026-11-20T12:00:06.000Z","event":"mystery","note":"a\\u0007b"}',
    { ts: TS, event: 'call_start', callId: 'c1', kind: 'ssh', target: 'web1', command: 'sleep 5' },
  ]);
  const flag = await cli(['log', ...args, '--json'], env);
  const pattern = await cli(['log', ...args, '--log-format', 'json'], env);
  const equals = await cli(['log', ...args, '--log-format=json'], env);
  assert.equal(flag.code, 0);
  assert.equal(flag.stdout.trim().split('\n').length, 4);
  assert.equal(pattern.stdout, flag.stdout);
  assert.equal(equals.stdout, flag.stdout);
  assert.ok(!flag.stdout.includes('"project"'));
  assert.ok(!flag.stdout.includes('\u001b'));
  for (const extra of [['--denied'], ['-n', '2'], ['--from', 'nobody']]) {
    assert.equal((await cli(['log', ...args, '--log-format', 'json', ...extra], env)).stdout, (await cli(['log', ...args, '--json', ...extra], env)).stdout);
  }
});

test('log: --json and --log-format together, a flag without a value, twice, or a wrong pattern: exit 2, usage, nothing on stdout', async () => {
  const { env, logs } = world();
  put(logs, 'audit.log', [call('web1', 'uptime')]);
  const cases = [
    [['log', '--json', '--log-format', 'json'], '--json and --log-format cannot be used together'],
    [['log', '--log-format', '{time}', '--json'], '--json and --log-format cannot be used together'],
    [['log', '--log-format=json', '--json'], '--json and --log-format cannot be used together'],
    [['log', '--log-format'], '--log-format needs a pattern or json'],
    [['log', '--log-format='], '--log-format needs a pattern or json'],
    [['log', '--log-format', '{time}', '--log-format', '{kind}'], '--log-format given twice'],
    [['log', '--log-format', 'json', '--log-format=json'], '--log-format given twice'],
    [['log', '--log-format', '{nope}'], '--log-format: unknown field {nope}; the fields are'],
    [['log', '--log-format', 'no field'], '--log-format: the pattern has no field;'],
    [['log', '--log-format', '{time'], '--log-format: the { at character 1 has no }'],
  ];
  for (const [args, message] of cases) {
    const r = await cli(args, env);
    assert.equal(r.code, 2, args.join(' '));
    assert.equal(r.stdout, '', args.join(' '));
    assert.ok(r.stderr.startsWith(`${message}`), r.stderr);
    assert.ok(r.stderr.includes('\nUsage: ksproxy <command>\n'), r.stderr);
  }
  const bad = await cli(['log', '--log-format', '{nope}'], world().env);
  assert.equal(bad.code, 2);
  assert.equal(bad.stdout, '', 'a wrong pattern is refused before the log is read, also when there is none');
});

test('log -n counts only the rows that give a line, over rotated files', async () => {
  const { env, logs } = world();
  put(logs, 'audit-20261120-100000.log', [call('web1', 'cmd-1'), call('web1', 'cmd-2'), { ts: TS, event: 'mystery' }]);
  put(logs, 'audit-20261120-110000.log', [call('web1', 'cmd-3'), { ts: TS, event: 'mystery' }, { ts: TS, event: 'mystery' }]);
  put(logs, 'audit.log', [call('web1', 'cmd-4'), { ts: TS, event: 'mystery' }]);
  const commands = (out) => out.trim().split('\n').map((l) => /cmd-(\d)/.exec(l)?.[1]);
  assert.deepEqual(commands((await cli(['log', '-n', '2'], env)).stdout), ['4', '3']);
  assert.deepEqual(commands((await cli(['log', '-n', '3'], env)).stdout), ['4', '3', '2']);
  assert.deepEqual(commands((await cli(['log', '-n', '4', '--log-format', '{command}'], env)).stdout), ['4', '3', '2', '1']);
  assert.equal((await cli(['log', '-n', '9', '--json'], env)).stdout.trim().split('\n').length, 8);
});

test('log: a refused call with a long made-up target does not widen the other lines', async () => {
  const { env, logs } = world();
  const made = `${'x'.repeat(60)} not a name`;
  put(logs, 'audit.log', [call('web1', 'uptime'), call(made, 'id', { decision: 'refused', short: 'unknown target' }), call('web1', 'df')]);
  const r = await cli(['log'], env);
  const lines = r.stdout.trim().split('\n');
  assert.equal(lines.length, 3);
  assert.ok(lines[0].startsWith(`${time}  ssh   web1        ok `), lines[0]);
  assert.ok(lines[2].startsWith(`${time}  ssh   web1        ok `), lines[2]);
  assert.equal(lines[1], `${time}  ssh   ${made.slice(0, 9)}…  DENIED            id  [unknown target]`);
});

test('log: an empty log file prints nothing, a row with odd values is skipped, and the width is read from the shown rows only', async () => {
  const { env, logs } = world();
  fs.writeFileSync(path.join(logs, 'audit.log'), '');
  let r = await cli(['log'], env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, '', '']);
  r = await cli(['log', '--json'], env);
  assert.deepEqual([r.code, r.stdout], [0, '']);
  r = await cli(['log', '--log-format', '{time}'], env);
  assert.deepEqual([r.code, r.stdout], [0, '']);
  put(logs, 'audit.log', [
    call('warehouse-eu', 'first', { decision: 'refused', short: 'x' }),
    '{"event":"call","target":{"toString":1,"valueOf":1}}',
    call('web1', 'second'),
  ]);
  r = await cli(['log', '--denied'], env);
  assert.ok(r.stdout.startsWith(`${time}  ssh   warehouse-eu  DENIED`), r.stdout);
  r = await cli(['log', '-n', '1'], env);
  assert.equal(r.stdout, `${time}  ssh   web1        ok          0.1s  second  (rule: x)\n`);
  r = await cli(['log'], env);
  assert.equal(r.stdout.trim().split('\n').length, 2);
});

test('log cuts the lines at the width of a terminal and colours the status, read from the stream', async () => {
  const { env, logs } = world();
  put(logs, 'audit.log', [call('web1', 'a-command-that-is-long-enough-to-be-cut-at-the-edge')]);
  const proc = fakeProcess();
  proc.stdout.isTTY = true;
  proc.stdout.columns = 50;
  const code = await main(['log'], { ...env, TERM: 'xterm' }, { process: proc });
  assert.equal(code, 0);
  const [line] = proc.stdout.text.split('\n');
  assert.equal([...line.replace(/\u001b\[\d+m/g, '')].length, 50);
  assert.ok(line.endsWith('…'), line);
  assert.ok(line.includes('\u001b[32mok\u001b[0m'), JSON.stringify(line));
});

test('log at 80 columns: a made-up target with a fake status inside keeps the real status at its place', async () => {
  const { env, logs } = world();
  const fake = 'web1        ok          0.1s  uptime  (rule: uptime)';
  put(logs, 'audit.log', [call(fake, 'reboot', { decision: 'refused', short: 'not on allowlist' })]);
  const proc = fakeProcess();
  proc.stdout.isTTY = true;
  proc.stdout.columns = 80;
  const code = await main(['log'], { ...env, TERM: 'dumb' }, { process: proc });
  assert.equal(code, 0);
  assert.equal(proc.stdout.text, `${time}  ssh   web1\\u002…  DENIED            reboot  [not on allowlist]\n`);
});

test('log on a terminal: the id of the call first (8 characters of its callId), blank for an entry without one; a pipe has no id column', async () => {
  const { env, logs } = world();
  put(logs, 'audit.log', [
    call('web1', 'uptime', { callId: '3f9a1c0b7d2e4a65' }),
    call('web1', 'reboot', { decision: 'refused', short: 'not on allowlist', callId: 'c51b8f3e00112233' }),
    call('web1', 'df -h'),
    { ts: TS, event: 'list' },
  ]);
  const proc = fakeProcess();
  proc.stdout.isTTY = true;
  proc.stdout.columns = 100;
  assert.equal(await main(['log'], { ...env, TERM: 'xterm', NO_COLOR: '1' }, { process: proc }), 0);
  assert.equal(proc.stdout.text, [
    `          ${time}  --    agent       LIST              list_targets`,
    `          ${time}  ssh   web1        ok          0.1s  df -h  (rule: x)`,
    `c51b8f3e  ${time}  ssh   web1        DENIED            reboot  [not on allowlist]`,
    `3f9a1c0b  ${time}  ssh   web1        ok          0.1s  uptime  (rule: x)`,
    '',
  ].join('\n'));
  const plain = await cli(['log'], env);
  assert.equal(plain.stdout.includes('3f9a1c0b'), false);
  assert.match(plain.stdout, new RegExp(`^${time}  `));
  const dumb = fakeProcess();
  dumb.stdout.isTTY = true;
  assert.equal(await main(['log'], { ...env, TERM: 'dumb' }, { process: dumb }), 0);
  assert.equal(dumb.stdout.text, plain.stdout);
  const piped = await cli(['log', '--log-format', '{id}|{status}', '-n', '4'], env);
  assert.equal(piped.stdout, '        |LIST\n        |ok\nc51b8f3e|DENIED\n3f9a1c0b|ok\n');
  const json = await cli(['log', '--log-format', 'json', '-n', '4'], env);
  for (const one of json.stdout.split('\n').filter(Boolean)) assert.equal('id' in JSON.parse(one), false);
});
