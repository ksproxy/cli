import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli/cli.js';
import { reconnectCommand } from '../src/cli/reconnect-cli.js';
import { startControlServer } from '../src/server/control.js';
import {
  controlSocketPath, ensureDir, sessionDir, socketDir, withProject,
} from '../src/inventory/paths.js';
import { writeSession } from '../src/server/session.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';

const TIMEOUT = { timeout: 15000 };
const BIN = fileURLToPath(new URL('../bin/ksproxy.js', import.meta.url));
const USAGE = 'usage: ksproxy reconnect [--project NAME] TARGET';
const NO_SOCKET = 'the running session does not take reconnect requests; stop it and run ksproxy start again';
const STOPPED = 'the session stopped before the reconnect was done';

function world(state = tempDir('ksp-rc-')) {
  const env = {
    PATH: process.env.PATH,
    [['KSPROXY', 'STATE', 'DIR'].join('_')]: state,
    [['KSPROXY', 'CONFIG', 'DIR'].join('_')]: tempDir('ksp-rc-cfg-'),
  };
  return { env };
}

async function cli(args, env, host = {}) {
  const proc = fakeProcess();
  const code = await main(args, env, { process: proc, ...host });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

// A session file of a live process (this one), for a project (null for the default one). selected is left out when null.
function live(w, project, selected, extra = {}) {
  const own = withProject(w.env, project);
  writeSession(sessionDir(own), {
    version: 1, pid: process.pid, startedAt: '2026-12-05T00:00:00.000Z', targets: [], ...(selected === null ? {} : { selected }), ...extra,
  });
  return own;
}

// A control server of Task 1 at the project's socket, whose handle records each name and calls answer(send).
async function serve(t, w, project, answer) {
  const own = withProject(w.env, project);
  ensureDir(socketDir(own));
  const names = [];
  const control = await startControlServer({
    socket: controlSocketPath(own),
    handle: async (name, send, signal) => {
      names.push(name);
      return answer(send, signal);
    },
  });
  t.after(() => control.close());
  return names;
}

const sel = (...names) => names.map((name) => ({ kind: 'ssh', name }));
const upLine = (send) => { send({ line: 'ssh web1 UP' }); send({ end: 0 }); };

test('a wrong line of arguments is a usage error and sends nothing', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('web1'));
  const names = await serve(t, w, null, upLine);
  const cases = [
    ['reconnect'], ['reconnect', 'a', 'b'], ['reconnect', '--all', 'web1'], ['reconnect', 'web 1'], ['reconnect', '--all'],
    ['reconnect', 'Web1'], ['reconnect', 'a'.repeat(32)], ['reconnect', '--project', 'shop'],
  ];
  for (const args of cases) {
    const r = await cli(args, w.env);
    assert.equal(r.code, 2, args.join(' '));
    assert.equal(r.stdout, '', args.join(' '));
    assert.ok(r.stderr.startsWith(`${USAGE}\nUsage: ksproxy <command>\n`), args.join(' '));
  }
  assert.deepEqual(names, []);
});

test('the errors of --project are the ones the other commands give', TIMEOUT, async () => {
  const w = world();
  for (const [args, text] of [
    [['reconnect', '--project', 'shop,ops', 'web1'], 'a list of projects works only with start, doctor, portforward and expose'],
    [['reconnect', '--project'], '--project needs a project name'],
    [['reconnect', '--project=shop', '--project', 'ops', 'web1'], '--project given twice'],
  ]) {
    const r = await cli(args, w.env);
    assert.equal(r.code, 2);
    assert.ok(r.stderr.startsWith(`${text}\nUsage:`), r.stderr);
  }
});

test('no live session gives the text of status, for the project asked', TIMEOUT, async () => {
  const w = world();
  let r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', 'no session is running; run ksproxy start to open one\n']);
  r = await cli(['reconnect', '--project', 'shop', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', 'no session is running; run ksproxy start --project shop to open one\n']);
  // a session of the default project, and one that is not live, are no session of shop
  live(w, null, sel('web1'));
  live(w, 'ops', sel('web1'), { pid: 2 ** 22 + 12345 });
  r = await cli(['reconnect', '--project', 'shop', 'web1'], w.env);
  assert.equal(r.stderr, 'no session is running; run ksproxy start --project shop to open one\n');
  r = await cli(['reconnect', '--project', 'ops', 'web1'], w.env);
  assert.equal(r.stderr, 'no session is running; run ksproxy start --project ops to open one\n');
  assert.equal(r.code, 1);
  // only shop is live: the default project is named, and has none
  const v = world();
  live(v, 'shop', sel('web1'));
  r = await cli(['reconnect', '--project', 'default', 'web1'], v.env);
  assert.equal(r.stderr, 'no session is running; run ksproxy start to open one\n');
});

test('one session that selects the target gets one request and its lines are the output', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('web1'));
  const names = await serve(t, w, null, upLine);
  const r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual(names, ['web1']);
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'ssh web1 UP\n', '']);
});

test('a target that is selected but not among the targets is still asked for', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('web1', 'web2'), { targets: [{ kind: 'ssh', name: 'web2' }] });
  const names = await serve(t, w, null, upLine);
  const r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual(names, ['web1']);
  assert.equal(r.code, 0);
});

test('the exit code is the end the running start gives', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('web1'));
  let answer = (send) => { send({ line: 'ssh web1 SKIPPED web1.example.com is not reachable' }); send({ end: 1 }); };
  await serve(t, w, null, (send) => answer(send));
  let r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, 'ssh web1 SKIPPED web1.example.com is not reachable\n', '']);
  answer = (send) => { send({ line: 'ssh web1 WARN review is off: the review service is not running' }); send({ end: 0 }); };
  r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout], [0, 'ssh web1 WARN review is off: the review service is not running\n']);
  answer = (send) => { send({ error: '"web1" is already being connected again' }); send({ end: 1 }); };
  r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', '"web1" is already being connected again\n']);
});

test('two WARN lines of one reconnect: the earlier one, an error, goes to stderr; the result goes to stdout; exit 0', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('web1'));
  await serve(t, w, null, (send) => {
    send({ error: 'ssh web1 WARN review is off: the review service is not running' });
    send({ line: 'ssh web1 WARN calls are off: could not start the call service' });
    send({ end: 0 });
  });
  const r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [
    0, 'ssh web1 WARN calls are off: could not start the call service\n', 'ssh web1 WARN review is off: the review service is not running\n',
  ]);
});

test('the wait for the passphrase is said on stderr, before the result', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('web1'));
  await serve(t, w, null, (send) => { send({ wait: 'passphrase' }); upLine(send); });
  const r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'ssh web1 UP\n', 'waiting for the passphrase of the store in the terminal of the session\n']);
});

test('two projects that select the name: nothing is asked, with the projects in the order of status', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('web1'));
  live(w, 'shop', sel('web1'));
  live(w, 'abc', sel('web1'));
  live(w, 'ops', sel('web2'));
  const names = [];
  for (const project of [null, 'shop', 'abc', 'ops']) names.push(await serve(t, w, project, upLine));
  const r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', '"web1" is in more than one running project (default, abc, shop); add --project NAME\n']);
  assert.deepEqual(names, [[], [], [], []]);
  // --project shop asks shop only; --project default asks the default one only
  let r2 = await cli(['reconnect', '--project', 'shop', 'web1'], w.env);
  assert.deepEqual([r2.code, r2.stdout], [0, 'ssh web1 UP\n']);
  assert.deepEqual(names, [[], ['web1'], [], []]);
  r2 = await cli(['reconnect', '--project', 'default', 'web1'], w.env);
  assert.equal(r2.code, 0);
  assert.deepEqual(names, [['web1'], ['web1'], [], []]);
  // a name that only one project selects is asked of that project without the flag
  r2 = await cli(['reconnect', 'web2'], w.env);
  assert.equal(r2.code, 0);
  assert.deepEqual(names, [['web1'], ['web1'], [], ['web2']]);
});

test('no running session selects the name', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('web1'));
  live(w, 'shop', sel('web2'));
  const names = [await serve(t, w, null, upLine), await serve(t, w, 'shop', upLine)];
  let r = await cli(['reconnect', 'db9'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', 'no running session has a target named "db9"\n']);
  // with --project: the session is there, the target is not part of it
  r = await cli(['reconnect', '--project', 'shop', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', '"web1" is not part of the running session\n']);
  r = await cli(['reconnect', '--project', 'default', 'web2'], w.env);
  assert.equal(r.stderr, '"web2" is not part of the running session\n');
  assert.deepEqual(names, [[], []]);
});

test('a session file without selected cannot be asked', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, null, { targets: [{ kind: 'ssh', name: 'web1' }] });
  const names = await serve(t, w, null, upLine);
  // the only session found: the running start does not take requests
  let r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', `${NO_SOCKET}\n`]);
  r = await cli(['reconnect', '--project', 'default', 'web1'], w.env);
  assert.deepEqual([r.code, r.stderr], [1, `${NO_SOCKET}\n`]);
  // a selected that is not a list is no better
  live(w, null, 'web1');
  r = await cli(['reconnect', 'web1'], w.env);
  assert.equal(r.stderr, `${NO_SOCKET}\n`);
  assert.deepEqual(names, []);
  // with a second session, the one without selected holds nothing: the other one is asked or the name is unknown
  const v = world();
  live(v, null, null);
  live(v, 'shop', sel('web1'));
  const asked = await serve(t, v, 'shop', upLine);
  r = await cli(['reconnect', 'web1'], v.env);
  assert.equal(r.code, 0);
  assert.deepEqual(asked, ['web1']);
  r = await cli(['reconnect', 'web9'], v.env);
  assert.equal(r.stderr, 'no running session has a target named "web9"\n');
});

test('entries of selected that are not named are passed over', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, [null, 'web1', { kind: 'ssh' }, { kind: 'ssh', name: 'web1' }]);
  const names = await serve(t, w, null, upLine);
  const r = await cli(['reconnect', 'web1'], w.env);
  assert.equal(r.code, 0);
  assert.deepEqual(names, ['web1']);
  const v = world();
  live(v, null, [null, 'web1', { kind: 'ssh' }]);
  assert.equal((await cli(['reconnect', 'web1'], v.env)).stderr, 'no running session has a target named "web1"\n');
});

test('no control socket is the text for a start that takes no requests', TIMEOUT, async () => {
  const w = world();
  live(w, null, sel('web1'));
  const r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', `${NO_SOCKET}\n`]);
});

test('a socket path that is too long is the same text', TIMEOUT, async () => {
  const w = world(path.join(tempDir('ksp-rc-'), 'x'.repeat(100)));
  live(w, null, sel('web1'));
  const r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', `${NO_SOCKET}\n`]);
});

test('a start that closes the connection before the end is the text of a start that stopped', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('web1'));
  await serve(t, w, null, (send) => { send({ line: 'ssh web1 UP' }); });
  const r = await cli(['reconnect', 'web1'], w.env);
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, 'ssh web1 UP\n', `${STOPPED}\n`]);
  // a handle that throws ends with 1 and no text
  const v = world();
  live(v, null, sel('web1'));
  await serve(t, v, null, () => { throw new Error('boom'); });
  const r2 = await cli(['reconnect', 'web1'], v.env);
  assert.deepEqual([r2.code, r2.stdout, r2.stderr], [1, '', '']);
});

const ADDRESS = 'https://auth.example.com/authorize?x=1';
const L8 = 'open this address in a browser to log in:';
const L9 = 'waiting for the login in the browser';

// An opener of the browser that keeps each address and the options it came with, and opens nothing.
function recorder({ throws = false } = {}) {
  const r = { opened: [], options: [] };
  r.open = (address, options) => {
    r.opened.push(address);
    r.options.push(options);
    if (throws) throw new Error('no browser here');
  };
  return r;
}
// Lets the opener of a test run: it is started after the message handler returns.
const settle = () => new Promise((resolve) => { setImmediate(resolve); });

test('a login address is printed and opened, then the request goes on to its end', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('cloudflare'));
  const opener = recorder();
  await serve(t, w, null, async (send) => {
    send({ login: ADDRESS });
    await settle();
    send({ line: 'mcp cloudflare UP' });
    send({ end: 0 });
  });
  const r = await cli(['reconnect', 'cloudflare'], w.env, { openBrowser: opener.open });
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'mcp cloudflare UP\n', `${L8}\n${ADDRESS}\n${L9}\n`]);
  assert.deepEqual(opener.opened, [ADDRESS]);
});

test('a login address and then a closed connection gives the text of a stopped start once', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('cloudflare'));
  const opener = recorder();
  await serve(t, w, null, (send) => { send({ login: ADDRESS }); });
  const r = await cli(['reconnect', 'cloudflare'], w.env, { openBrowser: opener.open });
  assert.deepEqual([r.code, r.stdout, r.stderr], [1, '', `${L8}\n${ADDRESS}\n${L9}\n${STOPPED}\n`]);
});

test('only the href of an http or https address is printed and opened: TLS is never required', TIMEOUT, async (t) => {
  for (const [given, shown] of [
    ['HTTPS://Auth.Example.com/authorize?x=1', 'https://auth.example.com/authorize?x=1'],
    ['http://auth.example.com:8080/authorize?state=s1', 'http://auth.example.com:8080/authorize?state=s1'],
    ['https://auth.example.com/a b', null],
  ]) {
    const w = world();
    live(w, null, sel('cloudflare'));
    const opener = recorder();
    await serve(t, w, null, async (send) => {
      send({ login: given });
      await settle();
      send({ line: 'mcp cloudflare UP' });
      send({ end: 0 });
    });
    const r = await cli(['reconnect', 'cloudflare'], w.env, { openBrowser: opener.open });
    if (shown === null) {
      assert.deepEqual([r.code, r.stdout, r.stderr, opener.opened], [1, '', `${STOPPED}\n`, []], given);
    } else {
      assert.deepEqual([r.code, r.stdout, r.stderr, opener.opened], [0, 'mcp cloudflare UP\n', `${L8}\n${shown}\n${L9}\n`, [shown]], given);
    }
  }
});

test('an address that is not an http or https address is neither printed nor opened, and the command ends with C8', TIMEOUT, async (t) => {
  for (const given of ['file:///x', 'javascript:1', 'not a url', 'https://user:pw@auth.example.com/a', 'https://auth.example.com/a#f', 'https://auth.example.com/\u001b[31m']) {
    const w = world();
    live(w, null, sel('cloudflare'));
    const opener = recorder();
    await serve(t, w, null, async (send, signal) => {
      send({ line: 'mcp cloudflare said before' });
      send({ login: given });
      // start would wait for the login: only the command can end this request. A command that goes on waiting gets
      // the end 0 after 2 seconds, so that it fails the test at once instead of waiting.
      await new Promise((resolve) => {
        const timer = setTimeout(resolve, 2000);
        signal.addEventListener('abort', () => { clearTimeout(timer); resolve(); });
      });
      send({ end: 0 });
    });
    const r = await cli(['reconnect', 'cloudflare'], w.env, { openBrowser: opener.open });
    assert.deepEqual([r.code, r.stdout, r.stderr], [1, 'mcp cloudflare said before\n', `${STOPPED}\n`], given);
    await settle();
    assert.deepEqual(opener.opened, [], given);
  }
});

test('the opener gets the address alone, an environment without any credential variable, and its throw is dropped', TIMEOUT, async (t) => {
  const w = world();
  const config = w.env[['KSPROXY', 'CONFIG', 'DIR'].join('_')];
  fs.mkdirSync(path.join(config, 'projects'), { recursive: true });
  fs.writeFileSync(path.join(config, 'inventory.json'), JSON.stringify({ mcp: [{ name: 'api', url: 'https://mcp.example.com/mcp', login: 'token', tokenEnv: 'CLOUDFLARE_API_TOKEN', allow: ['get_issue'] }] }));
  fs.writeFileSync(path.join(config, 'projects', 'ops.json'), JSON.stringify({ mcp: [{ name: 'opsapi', url: 'https://mcp.example.com/mcp', login: 'token', tokenEnv: 'OPS_API_TOKEN', allow: ['get_issue'] }] }));
  Object.assign(w.env, { CLOUDFLARE_API_TOKEN: 'good-value', OPS_API_TOKEN: 'good-value', DISPLAY: ':0' });
  live(w, null, sel('cloudflare'));
  const opener = recorder({ throws: true });
  await serve(t, w, null, async (send) => {
    send({ login: ADDRESS });
    await settle();
    send({ line: 'mcp cloudflare UP' });
    send({ end: 0 });
  });
  const r = await cli(['reconnect', 'cloudflare'], w.env, { openBrowser: opener.open });
  assert.equal(r.code, 0);
  assert.deepEqual(opener.opened, [ADDRESS]);
  const { env } = opener.options[0];
  assert.equal(env.DISPLAY, ':0');
  assert.equal(env.PATH, w.env.PATH);
  assert.equal(env.CLOUDFLARE_API_TOKEN, undefined);
  assert.equal(env.OPS_API_TOKEN, undefined);
  assert.ok(!JSON.stringify(env).includes('good-value'));
});

// The real entry point as a child process, against a server that keeps its side open after the end. The child is
// killed when the test ends, and by spawn itself after 10 seconds, also when the test runner is cut short, so that a
// command that does not end by itself fails the test and is not left running.
function child(t, w, args) {
  return new Promise((resolve, reject) => {
    const run = spawn(process.execPath, [BIN, ...args], {
      env: w.env, stdio: ['ignore', 'pipe', 'pipe'], timeout: 10000, killSignal: 'SIGKILL',
    });
    t.after(() => {
      if (run.exitCode === null && run.signalCode === null) run.kill('SIGKILL');
    });
    let stdout = '';
    let stderr = '';
    run.stdout.on('data', (chunk) => { stdout += chunk; });
    run.stderr.on('data', (chunk) => { stderr += chunk; });
    run.on('error', reject);
    run.on('close', (code) => resolve({ code, stdout, stderr }));
  });
}

test('the real command ends by itself after the end, with the connection of the server still open', TIMEOUT, async (t) => {
  for (const [end, code] of [[0, 0], [1, 1]]) {
    const w = world();
    live(w, null, sel('web1'));
    await serve(t, w, null, async (send, signal) => {
      send({ line: 'ssh web1 UP' });
      send({ end });
      await new Promise((resolve) => { signal.addEventListener('abort', resolve); });
    });
    const r = await child(t, w, ['reconnect', 'web1']);
    assert.deepEqual([r.code, r.stdout, r.stderr], [code, 'ssh web1 UP\n', '']);
  }
});

// The real command has no opener of a test: it opens the browser with the opener of the browser login, open on macOS
// and xdg-open on a Linux desktop. Both are stand-ins here, in the only folder of PATH: each writes its arguments and
// the names of its environment to a file, and opens nothing.
test('the real command opens the address with the opener of the browser login, without the credential variables, and ends by itself', TIMEOUT, async (t) => {
  const w = world();
  const bin = tempDir('ksp-rc-bin-');
  const seen = path.join(bin, 'seen.json');
  for (const name of ['open', 'xdg-open']) {
    const file = path.join(bin, name);
    fs.writeFileSync(file, `#!${process.execPath}\nrequire('node:fs').writeFileSync(${JSON.stringify(seen)}, JSON.stringify({ argv: process.argv.slice(2), env: process.env }));\n`, { mode: 0o755 });
  }
  const config = w.env[['KSPROXY', 'CONFIG', 'DIR'].join('_')];
  fs.writeFileSync(path.join(config, 'inventory.json'), JSON.stringify({ mcp: [{ name: 'api', url: 'https://mcp.example.com/mcp', login: 'token', tokenEnv: 'CLOUDFLARE_API_TOKEN', allow: ['get_issue'] }] }));
  Object.assign(w.env, { PATH: bin, DISPLAY: ':0', CLOUDFLARE_API_TOKEN: 'good-value' });
  live(w, null, sel('cloudflare'));
  await serve(t, w, null, async (send, signal) => {
    send({ login: ADDRESS });
    const deadline = Date.now() + 10000;
    while (!fs.existsSync(seen) && Date.now() < deadline && !signal.aborted) await new Promise((resolve) => { setTimeout(resolve, 25); });
    send({ line: 'mcp cloudflare UP' });
    send({ end: 0 });
    await new Promise((resolve) => { signal.addEventListener('abort', resolve); });
  });
  const r = await child(t, w, ['reconnect', 'cloudflare']);
  assert.deepEqual([r.code, r.stdout, r.stderr], [0, 'mcp cloudflare UP\n', `${L8}\n${ADDRESS}\n${L9}\n`]);
  const opened = JSON.parse(fs.readFileSync(seen, 'utf8'));
  assert.deepEqual(opened.argv, [ADDRESS]);
  assert.equal(opened.env.DISPLAY, ':0');
  assert.equal(opened.env.CLOUDFLARE_API_TOKEN, undefined);
  assert.ok(!JSON.stringify(opened.env).includes('good-value'));
});

test('a text from the socket never changes the terminal', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('web1'));
  await serve(t, w, null, (send) => {
    send({ line: 'ssh web1 UP\u001b[31m\nx\r\u0007\u009b' });
    send({ error: '\u001b]0;title\u0007bad‎' });
    send({ end: 1 });
  });
  const r = await cli(['reconnect', 'web1'], w.env);
  assert.equal(r.stdout, 'ssh web1 UP\\u001b[31m\\u000ax\\u000d\\u0007\\u009b\n');
  assert.equal(r.stderr, '\\u001b]0;title\\u0007bad\\u200e\n');
  assert.doesNotMatch(r.stdout + r.stderr, /[\u0000-\u0009\u000b-\u001f\u007f-\u009f‎]/);
});

test('the command can be called without the host options', TIMEOUT, async (t) => {
  const w = world();
  live(w, null, sel('web1'));
  const names = await serve(t, w, null, upLine);
  const proc = fakeProcess();
  const ctx = { proc, out: (text) => proc.stdout.write(`${text}\n`), err: (text) => proc.stderr.write(`${text}\n`) };
  const code = await reconnectCommand({ project: null, named: false, rest: ['web1'] }, w.env, ctx);
  assert.equal(code, 0);
  assert.deepEqual(names, ['web1']);
  assert.equal(proc.stdout.text, 'ssh web1 UP\n');
});

test('the usage lists the command after the list line', TIMEOUT, async () => {
  const r = await cli(['--help'], {});
  const lines = r.stdout.split('\n');
  const at = lines.findIndex((line) => line.startsWith('  list '));
  assert.equal(lines[at + 1], `  reconnect [--project NAME] TARGET${' '.repeat(44 - '  reconnect [--project NAME] TARGET'.length)}connect one target of the running session again`);
});
