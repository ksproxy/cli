import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { WEB_NEEDS_TERMINAL, main } from '../src/cli.js';
import { CAN_CHANGE } from '../src/inventory-access.js';
import { WEB_ENDED, openWebPage, webFailed, webLine } from '../src/start.js';
import {
  cleanupAll, fakeProcess, freePorts, launch, makeWorld, ready, stopWith, waitFor,
} from './start-helpers.js';

const ADDRESS = `http://127.0.0.1:52144/#k=${'ab'.repeat(32)}`;
const WARN = `WARN ${CAN_CHANGE}`;
const LINE = 'Web page: http://127.0.0.1:52144/#k=' + `${'ab'.repeat(32)}   (only on this machine, ends with this start)`;
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const HEALTH_KEY = ['KSPROXY', 'HEALTH', 'MS'].join('_');

const active = new Set();
const procs = new Set();
after(async () => {
  for (const proc of procs) proc.emit('SIGINT');
  for (const run of active) run.proc.emit('SIGINT');
  await Promise.allSettled([...active].map((run) => run.done));
  cleanupAll();
});

// A stand-in for openPage: it counts its calls, keeps the lines that start sends and the events in order. events is shared
// with the proc (what start writes) and the picker, so that the order of all of them can be read.
function fakePage({ failed, events = [], hold } = {}) {
  const page = {
    events, opened: 0, closed: 0, sent: [], onEnd: null, env: null,
  };
  page.openPage = (options) => {
    page.opened += 1;
    page.env = options.env;
    page.signal = options.signal;
    page.onEnd = options.onEnd;
    events.push('open');
    const result = failed === undefined
      ? {
        address: ADDRESS,
        send: (line) => {
          page.sent.push(line);
          events.push(`send ${JSON.stringify(line)}`);
        },
        close: () => {
          page.closed += 1;
          events.push('close');
        },
      }
      : { failed };
    return hold === undefined ? Promise.resolve(result) : hold.then(() => result);
  };
  return page;
}

// A process whose stderr is a terminal and whose writes land in events, as 'err TEXT'.
function terminalProcess(events, extra = {}) {
  const proc = fakeProcess({ stdin: { isTTY: true }, ...extra });
  proc.stderr.isTTY = true;
  proc.stderr.onWrite = (text) => events.push(`err ${text.trimEnd()}`);
  return proc;
}

const picker = (events, answers) => async (request) => {
  events.push(`pick ${request.title}`);
  return typeof answers === 'function' ? answers() : answers.shift();
};

const ownRuns = (run) => {
  active.add(run);
  run.done.then(() => active.delete(run), () => active.delete(run));
  return run;
};

// A wait that fails fast instead of hanging when the code under test is wrong.
const within = (promise, ms = 8000) => Promise.race([
  promise,
  new Promise((resolve, reject) => { setTimeout(() => reject(new Error(`no answer within ${ms} ms`)), ms).unref(); }),
]);

const NO_SECRETS = { secrets: { project: null, items: [] } };
const countOf = (list, wanted) => list.filter((item) => item === wanted).length;

test('the texts of the page', () => {
  assert.equal(webLine(ADDRESS), LINE);
  assert.equal(webFailed('no address within 5 s'), 'WARN the web page could not start: no address within 5 s');
  assert.equal(WEB_ENDED, 'WARN the web page has ended');
  assert.equal(WEB_NEEDS_TERMINAL, '--view needs a terminal');
});

test('start --view: the line is said before the picker and the first question, then the project, then the first target', async () => {
  const world = await makeWorld();
  const events = [];
  const page = fakePage({ events });
  const proc = terminalProcess(events);
  const run = ownRuns(launch(world, { web: true }, {
    process: proc, openPage: page.openPage, checkbox: picker(events, [[0]]),
  }));
  await ready(run);
  const at = (text) => events.findIndex((event) => event.includes(text));
  assert.equal(events[0], `err ${WARN}`);
  assert.equal(events[1], 'open');
  assert.equal(events[2], `err ${LINE}`);
  assert.ok(at('pick Which ssh targets?') > 1);
  assert.ok(at('send {"project":null}') > at('pick Which ssh targets?'));
  assert.ok(at('send {"project":null}') < at('UP'), events.join('\n'));
  // The secrets of the project (none here) and the store (none), told once, after the targets are open.
  assert.deepEqual(page.sent, [{ project: null }, NO_SECRETS, { remembered: [] }]);
  assert.equal(page.opened, 1);
  assert.equal(page.closed, 0);
  assert.equal(await stopWith(run), 0);
  assert.deepEqual(page.sent, [{ project: null }, NO_SECRETS, { remembered: [] }, { stopping: true }]);
  assert.equal(page.closed, 1);
  assert.equal(page.env[STATE_KEY], world.env[STATE_KEY]);
});

test('a second Ctrl-C does not tell the page again, and a stop before the end ends the page once', async () => {
  const world = await makeWorld();
  const page = fakePage();
  const run = ownRuns(launch(world, { all: true, web: true }, { openPage: page.openPage }));
  await ready(run);
  run.proc.emit('SIGINT');
  run.proc.emit('SIGINT');
  assert.equal(await run.done, 0);
  assert.equal(countOf(page.events.filter((e) => e.startsWith('send')), 'send {"stopping":true}'), 1);
  assert.equal(page.closed, 1);
});

test('each early end ends the page exactly once: nothing chosen, a name that is not there, nothing opened, an error', async () => {
  const world = await makeWorld();
  // Nothing chosen: the picker is cancelled.
  let events = [];
  let page = fakePage({ events });
  let proc = terminalProcess(events);
  let run = launch(world, { web: true }, { process: proc, openPage: page.openPage, checkbox: async () => null });
  assert.equal(await run.done, 1);
  assert.equal(proc.stderr.text, `${WARN}\n${LINE}\nnothing selected\n`);
  assert.deepEqual([page.opened, page.closed, page.sent], [1, 1, []]);

  // A name that the inventory does not have.
  page = fakePage();
  run = launch(world, { web: true, ssh: ['nope'] }, { openPage: page.openPage });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, /nope/);
  assert.deepEqual([page.opened, page.closed, page.sent], [1, 1, []]);

  // Nothing could be opened: the one server is down.
  const down = await makeWorld({ ssh: [{ name: 'web1', host: 'web1.example.com', allow: ['uptime'] }], extraEnv: { KSPROXY_SSH: '/nonexistent/ssh' } });
  page = fakePage();
  run = launch(down, { all: true, web: true }, { openPage: page.openPage });
  assert.equal(await run.done, 1);
  assert.match(run.proc.stderr.text, /nothing could be opened/);
  assert.deepEqual(page.sent.slice(0, 1), [{ project: null }]);
  assert.equal(page.closed, 1);

  // An error thrown after the page.
  page = fakePage();
  proc = terminalProcess([]);
  run = launch(world, { web: true }, {
    process: proc, openPage: page.openPage, checkbox: () => { throw new TypeError('boom'); },
  });
  await assert.rejects(run.done, TypeError);
  assert.equal(page.closed, 1);
});

test('the page cannot start: the WARN, and start goes on and works', async () => {
  const world = await makeWorld();
  const page = fakePage({ failed: 'no address within 5 s' });
  const run = ownRuns(launch(world, { all: true, web: true }, { openPage: page.openPage }));
  await ready(run);
  assert.ok(run.proc.stderr.text.startsWith(`${WARN}\nWARN the web page could not start: no address within 5 s\n`), run.proc.stderr.text);
  assert.ok(!run.proc.stderr.text.includes('Web page:'));
  assert.equal(await stopWith(run), 0);
  assert.deepEqual(page.sent, []);
  assert.equal(page.closed, 0);
});

test('the page ends by itself: the WARN once, start goes on, the page is not started again, and never after a stop', async () => {
  const world = await makeWorld();
  const page = fakePage();
  const run = ownRuns(launch(world, { all: true, web: true }, { openPage: page.openPage }));
  await ready(run);
  page.onEnd();
  assert.equal(countOf(run.proc.stderr.text.split('\n'), WEB_ENDED), 1);
  assert.equal(page.opened, 1);
  run.proc.emit('SIGINT');
  page.onEnd();
  assert.equal(await run.done, 0);
  assert.equal(countOf(run.proc.stderr.text.split('\n'), WEB_ENDED), 1);
});

test('without --view the page is never opened and start says nothing of it', async () => {
  const world = await makeWorld();
  const never = () => { throw new Error('openPage must not be called'); };
  for (const options of [{ all: true }, { all: true, web: false }]) {
    const run = launch(world, options, { openPage: never });
    await ready(run);
    assert.equal(await stopWith(run), 0);
    assert.ok(!/Web page|web page/.test(run.proc.stderr.text + run.proc.stdout.text));
  }
});

test('a stop during the wait for the address: no wait, no line, no question, and the page that comes is ended', async () => {
  const world = await makeWorld();
  let release;
  const hold = new Promise((resolve) => { release = resolve; });
  const page = fakePage({ hold });
  const asked = [];
  const run = ownRuns(launch(world, { web: true }, {
    process: terminalProcess([]),
    openPage: page.openPage,
    checkbox: async (request) => { asked.push(request); return [0]; },
  }));
  await waitFor(() => page.opened === 1, 5000, 'the page to be asked for');
  run.proc.emit('SIGINT');
  assert.equal(await within(run.done), 1);
  assert.deepEqual(asked, []);
  assert.equal(run.proc.stderr.text, `${WARN}\nnothing selected\n`);
  assert.equal(page.signal.aborted, true);
  release();
  await waitFor(() => page.closed === 1, 5000, 'the late page to be closed');
  assert.deepEqual(page.sent, []);
});

test('openWebPage never throws and leaves no rejection: a module that does not load, an opener that throws or rejects', async () => {
  const say = () => { const lines = []; return { lines, say: (l) => lines.push(l) }; };
  let got = say();
  assert.equal(await openWebPage({
    env: {}, say: got.say, stopped: () => false, load: async () => { throw new Error('/secret/path'); },
  }), null);
  assert.deepEqual(got.lines, ['WARN the web page could not start: the page module did not load']);
  const loaded = say();
  const page = { send() {}, close() {} };
  assert.equal(await openWebPage({
    env: {}, say: loaded.say, stopped: () => false, load: async () => ({ openPage: async () => ({ address: 'http://a', ...page }) }),
  }).then((p) => p.address), 'http://a');
  for (const open of [() => { throw new Error('/secret/path'); }, async () => { throw new Error('/secret/path'); }]) {
    got = say();
    assert.equal(await openWebPage({ env: {}, open, say: got.say, stopped: () => false }), null);
    assert.deepEqual(got.lines, ['WARN the web page could not start: the page did not start']);
  }
  // The opener rejects after a stop won: no line, and no unhandled rejection.
  got = say();
  let reject;
  const opening = new Promise((_, no) => { reject = no; });
  assert.equal(await openWebPage({
    env: {}, open: () => opening, say: got.say, stopped: () => true, stop: Promise.resolve(),
  }), null);
  reject(new Error('late'));
  await new Promise((resolve) => { setTimeout(resolve, 20); });
  assert.deepEqual(got.lines, []);
});

test('a stop during the wait, and the page that then says it failed', async () => {
  let release;
  const hold = new Promise((resolve) => { release = resolve; });
  const lines = [];
  const stop = Promise.resolve();
  const page = fakePage({ failed: 'late', hold });
  const result = await openWebPage({
    env: {}, open: page.openPage, say: (line) => lines.push(line), stopped: () => true, stop,
  });
  assert.equal(result, null);
  release();
  await new Promise((resolve) => { setImmediate(resolve); });
  assert.deepEqual(lines, []);
});

test('the real page: the line of a real address on standard error, and the page ends with start', async () => {
  const world = await makeWorld();
  const run = ownRuns(launch(world, { all: true, web: true }));
  await ready(run);
  assert.ok(run.proc.stderr.text.startsWith(`${WARN}\n`), run.proc.stderr.text);
  assert.match(run.proc.stderr.text.slice(WARN.length + 1), /^Web page: http:\/\/127\.0\.0\.1:\d+\/#k=[0-9a-f]{64} {3}\(only on this machine, ends with this start\)\n/);
  assert.equal(await stopWith(run), 0);
});

test('the page of start is made once: a start that is given one by startMany does not open its own', async () => {
  const world = await makeWorld();
  const page = fakePage();
  const given = { send: (line) => page.sent.push(line) };
  const run = ownRuns(launch(world, { all: true, web: true }, { webPage: given, openPage: page.openPage }));
  await ready(run);
  assert.equal(await stopWith(run), 0);
  assert.equal(page.opened, 0);
  // The page that startMany gives: the secrets of the project, but not the store, which startMany tells.
  assert.deepEqual(page.sent, [{ project: null }, NO_SECRETS, { stopping: true }]);
  const none = ownRuns(launch(world, { all: true, web: true }, { webPage: null, openPage: page.openPage }));
  await ready(none);
  assert.equal(await stopWith(none), 0);
  assert.equal(page.opened, 0);
});

// The command line, through main.
async function cli(args, env, host = {}) {
  const proc = host.process ?? fakeProcess();
  procs.add(proc);
  const code = await main(args, env, { ...host, process: proc });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

test('the command line: --view needs a terminal on standard error, and is an unknown option anywhere else', async () => {
  const world = await makeWorld();
  const page = fakePage();
  const host = { openPage: page.openPage };
  let r = await within(cli(['start', '--all', '--view'], world.env, host));
  assert.deepEqual(r, { code: 1, stdout: '', stderr: '--view needs a terminal\n' });
  const proc = fakeProcess();
  proc.stdout.isTTY = true;
  r = await within(cli(['start', '--all', '--view'], world.env, { ...host, process: proc }));
  assert.equal(r.code, 1);
  assert.equal(r.stderr, '--view needs a terminal\n');
  assert.equal(page.opened, 0);
  for (const [args, text] of [
    [['start', '--all', '--view=yes'], 'unknown option for start: --view=yes'],
    [['start', '--all', '--view='], 'unknown option for start: --view='],
    [['doctor', '--all', '--view'], 'unknown option for doctor: --view'],
    [['--interactive', '--view'], null],
  ]) {
    r = await cli(args, world.env, host);
    assert.equal(r.code, 2, args.join(' '));
    if (text !== null) assert.ok(r.stderr.startsWith(`${text}\nUsage: ksproxy <command>`), r.stderr);
  }
  r = await cli(['portforward', '--view'], world.env, host);
  assert.equal(r.code, 2);
  assert.ok(r.stderr.startsWith('--view is an option of start: ksproxy portforward takes only'), r.stderr);
  assert.equal(page.opened, 0);
});

test('through main: --view with one project, and with a log format of json, the line stays on standard error', async () => {
  const world = await makeWorld({ extraEnv: { NO_COLOR: '1' } });
  const events = [];
  const page = fakePage({ events });
  const proc = terminalProcess(events);
  const done = main(['start', '--all', '--view', '--log-format', 'json'], world.env, { process: proc, openPage: page.openPage, limits: { followMs: 50 } });
  await waitFor(() => proc.stdout.text.includes('Leave this running'), 20000, 'the session to be ready');
  assert.equal(events[0], `err ${WARN}`);
  assert.equal(events[1], 'open');
  assert.equal(events[2], `err ${LINE}`);
  assert.ok(!proc.stdout.text.includes('Web page'));
  assert.ok(proc.stdout.text.split('\n').filter((l) => l.startsWith('{')).every((l) => JSON.parse(l)));
  proc.emit('SIGINT');
  assert.equal(await done, 0);
  assert.equal(page.closed, 1);
});

// Projects.
function writeInventory(w, project, name) {
  const dir = path.join(w.env[CONFIG_KEY], 'projects');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(dir, `${project}.json`), JSON.stringify({
    ssh: [{
      name, host: `${name}.${project}.example`, description: `${project} box`, allow: ['uptime'],
    }],
  }));
}

async function projectsWorld() {
  const w = await makeWorld({ extraEnv: { [HEALTH_KEY]: '60000', NO_COLOR: '1' } });
  writeInventory(w, 'shop', 'web1');
  writeInventory(w, 'ops', 'web2');
  return w;
}

const manyReady = (proc, count) => waitFor(
  () => (proc.stdout.text.match(/Leave this running/g) ?? []).length >= count, 20000, 'every project to be ready',
);

test('--view with several projects: one page, one line before everything, each project told once in order, one stopping', async () => {
  const w = await projectsWorld();
  const events = [];
  const page = fakePage({ events });
  const proc = terminalProcess(events);
  const done = main(['start', '--project', 'shop,ops', '--all', '--view'], w.env, { process: proc, openPage: page.openPage, limits: { followMs: 50 } });
  await manyReady(proc, 2);
  assert.equal(page.opened, 1);
  assert.equal(events[0], `err ${WARN}`);
  assert.equal(events[1], 'open');
  assert.equal(events[2], `err ${LINE}`);
  assert.equal(countOf(proc.stderr.text.split('\n'), WARN), 1);
  assert.equal(countOf(proc.stderr.text.split('\n'), LINE), 1);
  assert.deepEqual(page.sent.filter((line) => 'project' in line).map((line) => line.project).sort(), ['ops', 'shop']);
  const firstUp = events.findIndex((event) => /\bUP\b/.test(event));
  assert.ok(events.indexOf('send {"project":"shop"}') < firstUp, events.join('\n'));
  assert.ok(events.indexOf('send {"project":"ops"}') < firstUp, events.join('\n'));
  proc.emit('SIGINT');
  assert.equal(await done, 0);
  assert.equal(countOf(events, 'send {"stopping":true}'), 1);
  assert.equal(page.closed, 1);
});

test('--view with --all-projects and --listen: the page is told every project, and the listener works', async () => {
  const w = await projectsWorld();
  const events = [];
  const page = fakePage({ events });
  const [port] = await freePorts(1);
  const proc = fakeProcess();
  proc.stderr.isTTY = true;
  proc.stderr.onWrite = (text) => events.push(`err ${text.trimEnd()}`);
  proc.stdout.isTTY = true;
  proc.stdout.columns = 240;
  const done = main(['start', '--all-projects', '--all', '--view', '--listen', `127.0.0.1:${port}`], w.env, {
    process: proc, openPage: page.openPage, limits: { followMs: 50 },
  });
  await waitFor(() => /\[listen\] listening/.test(proc.stdout.text), 20000, 'the listener');
  assert.deepEqual(page.sent.filter((line) => 'project' in line).map((line) => line.project).sort(), [null, 'ops', 'shop']);
  proc.emit('SIGINT');
  assert.equal(await done, 0);
  assert.equal(page.closed, 1);
  assert.equal(countOf(events, 'send {"stopping":true}'), 1);
});

test('startMany: the page fails, then ends by itself, and a failed page gives its WARN once while the projects run', async () => {
  const w = await projectsWorld();
  const failing = fakePage({ failed: 'the page process ended' });
  let proc = terminalProcess([]);
  let done = main(['start', '--project', 'shop,ops', '--all', '--view'], w.env, { process: proc, openPage: failing.openPage, limits: { followMs: 50 } });
  await manyReady(proc, 2);
  assert.equal(countOf(proc.stderr.text.split('\n'), 'WARN the web page could not start: the page process ended'), 1);
  proc.emit('SIGINT');
  assert.equal(await done, 0);
  assert.deepEqual(failing.sent, []);

  const page = fakePage();
  proc = terminalProcess([]);
  done = main(['start', '--project', 'shop,ops', '--all', '--view'], w.env, { process: proc, openPage: page.openPage, limits: { followMs: 50 } });
  await manyReady(proc, 2);
  page.onEnd();
  assert.equal(countOf(proc.stderr.text.split('\n'), WEB_ENDED), 1);
  proc.emit('SIGINT');
  page.onEnd();
  assert.equal(await done, 0);
  assert.equal(countOf(proc.stderr.text.split('\n'), WEB_ENDED), 1);
  assert.equal(page.opened, 1);
});

test('startMany: each early end ends the page exactly once', async () => {
  const w = await projectsWorld();
  // Several projects without --all and no terminal for the picker.
  let page = fakePage();
  let proc = fakeProcess();
  proc.stderr.isTTY = true;
  let code = await main(['start', '--project', 'shop,ops', '--view'], w.env, { process: proc, openPage: page.openPage });
  assert.equal(code, 1);
  assert.equal(proc.stderr.text, `${WARN}\n${LINE}\nseveral projects need --all when not running in a terminal\n`);
  assert.deepEqual([page.opened, page.closed, page.sent], [1, 1, []]);

  // The picker is cancelled.
  page = fakePage();
  proc = terminalProcess([]);
  code = await main(['start', '--project', 'shop,ops', '--view'], w.env, { process: proc, openPage: page.openPage, checkbox: async () => null });
  assert.equal(code, 1);
  assert.deepEqual([page.opened, page.closed], [1, 1]);

  // An error thrown by the picker.
  page = fakePage();
  proc = terminalProcess([]);
  await assert.rejects(main(['start', '--project', 'shop,ops', '--view'], w.env, {
    process: proc, openPage: page.openPage, checkbox: () => { throw new TypeError('boom'); },
  }), TypeError);
  assert.equal(page.closed, 1);

  // Every session ends at once: nothing could be opened anywhere.
  const down = await projectsWorld();
  page = fakePage();
  proc = terminalProcess([]);
  code = await main(['start', '--all-projects', '--all', '--view'], { ...down.env, KSPROXY_SSH: '/nonexistent/ssh' }, { process: proc, openPage: page.openPage, limits: { followMs: 50 } });
  assert.equal(code, 1);
  assert.equal(page.closed, 1);
});

test('startMany without --view never opens a page, and a start that checks fails before the page', async () => {
  const w = await projectsWorld();
  const never = () => { throw new Error('openPage must not be called'); };
  const proc = terminalProcess([]);
  const done = main(['start', '--project', 'shop,ops', '--all'], w.env, { process: proc, openPage: never, limits: { followMs: 50 } });
  await manyReady(proc, 2);
  assert.ok(!proc.stderr.text.includes('Web page'));
  proc.emit('SIGINT');
  assert.equal(await done, 0);

  // A check that fails before the moment: no page.
  const page = fakePage();
  const bad = fakeProcess();
  bad.stderr.isTTY = true;
  const code = await main(['start', '--project', 'shop,nothere', '--all', '--view'], w.env, { process: bad, openPage: page.openPage });
  assert.equal(code, 1);
  assert.equal(page.opened, 0);
});
