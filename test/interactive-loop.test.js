import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { interactive } from '../src/interactive/index.js';
import {
  auditLogPath, controlSocketPath, sessionDir, socketDir, withProject,
} from '../src/paths.js';
import { callTool } from '../src/tools.js';
import { DRAW_PACE_MS } from '../src/interactive/screen.js';
import { startService } from './fixtures/kind-tunnelled.js';
import { cameBack, fakeClock, listeners } from './screen-grid.js';
import {
  alive, cleanupAll, fakeProcess, freePorts, launch, makeWorld, ready, stillRuns, stopWith, waitFor,
} from './start-helpers.js';
import {
  CTRL_C, GO_BACK, choose, closeScreens, goBack, later, onNormal, openScreen, pickAll, screenProcess, showing, shown, timesOnNormal, type,
  writeProject,
} from './interactive-run.js';
import { caOf, fakeTls } from './trust-helpers.js';

// The main loop of ksproxy --interactive, in this process, on the model terminal of test/screen-grid.js: real starts of
// made-up projects with the stand-ins of test/fixtures/ (fake ssh, fake kubectl, the MCP stand-in), and doctor with a
// spawn of the test. Every wait is for a condition, with a deadline.

after(async () => {
  await closeScreens();
  cleanupAll();
});

const LIMIT = { timeout: 120000 };
const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const SHOP = {
  ssh: [{
    name: 'web1', host: 'web1.example.com', description: 'web box', allow: ['uptime'],
  }],
};
const rowOf = (t, name) => t.grid.screenRows('alternate').find((line) => line.slice(1).trimStart().startsWith(`${name} `)) ?? '';
const rowShows = (t, name, text, ms = 20000) => waitFor(() => rowOf(t, name).includes(text), ms, later(() => `the row of ${name} to show ${text}:\n${shown(t)}`));
const count = (text, part) => text.split(part).length - 1;
const finished = (t) => t.done.then((code) => code);

// A world with shop (one ssh target) next to the default project of makeWorld.
async function shopWorld(more = {}) {
  const world = await makeWorld();
  writeProject(world.env, 'shop', SHOP);
  for (const [name, inventory] of Object.entries(more)) writeProject(world.env, name, inventory);
  return world;
}

// A project started on the screen (shop by default): s on its row, every target in the picker, ready, and the full
// screen again. Each wait counts from what the normal screen showed before.
async function startShop(t, name = 'shop') {
  const pickers = timesOnNormal(t, 'targets?');
  const readies = timesOnNormal(t, `[${name}] Leave this running`);
  const backs = timesOnNormal(t, GO_BACK);
  await choose(t, name);
  type(t, 's');
  await pickAll(t, pickers + 1);
  await onNormal(t, `[${name}] Leave this running`, 30000, readies + 1);
  await goBack(t, backs + 1);
  await rowShows(t, name, 'running here');
}

const back = (t) => cameBack({
  output: t.grid, input: t.input, proc: t.proc, clock: { pending: 0 }, before: t.before,
});

test('the life of a project: start with the questions of today, a call while the screen draws, stop after a question, start again, quit', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  await startShop(t);
  // The agent's call is answered while the screen runs and draws; its row shows the call.
  const shopEnv = withProject(world.env, 'shop');
  assert.equal((await callTool('ssh_exec', { server: 'web1', command: 'uptime' }, shopEnv)).isError, false);
  await waitFor(() => /running here.* 1 +\d\d:\d\d:\d\d/.test(rowOf(t, 'shop')), 20000, later(() => `the call on the row of shop:\n${shown(t)}`));
  // x asks first: n, any other key and a Ctrl-C keep it; y stops it.
  type(t, 'x');
  await showing(t, 'Stop shop? y/n');
  type(t, 'n');
  await waitFor(() => !shown(t).includes('Stop shop?'), 10000, 'the question to go');
  type(t, 'x');
  await showing(t, 'Stop shop? y/n');
  type(t, CTRL_C);
  await waitFor(() => !shown(t).includes('Stop shop?'), 10000, 'the question to go');
  assert.equal(t.code, null, 'a Ctrl-C at the question of a stop does not quit');
  assert.match(rowOf(t, 'shop'), /running here/);
  type(t, 'x');
  await showing(t, 'Stop shop? y/n');
  type(t, 'Y');
  await rowShows(t, 'shop', 'stopped');
  assert.equal(t.grid.alternate, true, 'a stop does not step aside');
  // Started again: the same questions, ready again.
  await startShop(t);
  assert.equal(count(t.grid.normalText(), '[shop] Leave this running'), 2);
  type(t, 'q');
  await showing(t, 'This stops shop. Quit? y/n');
  type(t, 'y');
  assert.equal(await finished(t), 0);
  assert.match(t.grid.normalText(), /CLOSING/);
  assert.match(t.grid.normalText(), /CLOSED/);
  back(t);
});

test('a project with a port of the owner: the picker of its start offers it apart; it opens only when picked, is no target, and its lines are on the Log screen', LIMIT, async () => {
  const [port] = await freePorts(1);
  const service = await startService();
  const world = await shopWorld({
    shop: {
      ...SHOP,
      portforwards: {
        ssh: [{
          name: 'admin-ui', to: 'admin.example.com:8080', host: 'bastion1', localPort: port, description: 'the admin page',
        }],
      },
    },
  });
  world.env[['KSPROXY', 'FAKE_SSH_STREAM_PORT'].join('_')] = String(service.port);
  const answers = () => new Promise((resolve) => {
    const socket = net.connect(port, '127.0.0.1');
    socket.once('error', () => resolve(false));
    socket.once('connect', () => {
      socket.destroy();
      resolve(true);
    });
  });
  const upLine = new RegExp(`fwd +(?:shop/)?admin-ui +UP +the admin page, 127\\.0\\.0\\.1:${port}`);
  const t = openScreen(world.env);
  // One picker after the other, each with the keys given, then the full screen again; times counts the pickers of the
  // same title so far.
  const startWith = async (nth, pickers) => {
    await choose(t, 'shop');
    type(t, 's');
    for (const [title, keys, times] of pickers) {
      await onNormal(t, title, 30000, times);
      await waitFor(() => t.input.isRaw && !t.input.isPaused(), 10000, 'the picker to read');
      type(t, `${keys}\r`);
    }
    await onNormal(t, '[shop] Leave this running', 30000, nth);
    await goBack(t, nth);
    await rowShows(t, 'shop', 'running here');
  };
  try {
    // Only the first group, the targets: no port is asked for, and none opens.
    await startWith(1, [['Which kinds of proxy?', ' ', 1], ['Which ssh targets?', 'a', 1]]);
    assert.equal(timesOnNormal(t, 'Which ports for yourself?'), 0);
    assert.equal(await answers(), false);
    type(t, 'x');
    await showing(t, 'Stop shop? y/n');
    type(t, 'y');
    await rowShows(t, 'shop', 'stopped');
    const kinds = timesOnNormal(t, 'Which kinds of proxy?');
    const ssh = timesOnNormal(t, 'Which ssh targets?');
    await startWith(2, [['Which kinds of proxy?', 'a', kinds + 1], ['Which ssh targets?', 'a', ssh + 1], ['Which ports for yourself?', 'a', 1]]);
    assert.equal(await answers(), true);
    const normal = t.grid.normalText();
    assert.match(normal, upLine);
    assert.ok(!/admin\.example\.com|8080/.test(normal), normal);
    // One target in the row of the project and in its list; the port is on the Log screen.
    await rowShows(t, 'shop', '1 up');
    type(t, '\r');
    await showing(t, 'DESCRIPTION');
    assert.ok(shown(t).includes('web1') && !shown(t).includes('admin-ui'), shown(t));
    type(t, 'l');
    await showing(t, 'log of shop');
    await waitFor(() => upLine.test(shown(t)), 20000, later(() => `the port on the Log screen:\n${shown(t)}`));
    assert.ok(!shown(t).includes('admin.example.com'), shown(t));
    type(t, 'q');
    await showing(t, 'This stops shop. Quit? y/n');
    type(t, 'y');
    assert.equal(await finished(t), 0);
    assert.equal(await answers(), false);
  } finally {
    await service.close();
  }
  back(t);
});

test('quit: q and Ctrl-C ask while a project of the screen runs; n keeps it, and a second Ctrl-C counts as yes', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  await startShop(t);
  type(t, 'q');
  await showing(t, 'This stops shop. Quit? y/n');
  type(t, 'n');
  await waitFor(() => !shown(t).includes('Quit?'), 10000, 'the question to go');
  type(t, CTRL_C);
  await showing(t, 'This stops shop. Quit? y/n');
  type(t, CTRL_C);
  assert.equal(await finished(t), 0);
  assert.match(t.grid.normalText(), /CLOSING +Ctrl-C/);
  assert.match(t.grid.normalText(), /CLOSED/);
  back(t);
});

test('quit without a project of the screen asks nothing: a SIGINT on the full screen is a Ctrl-C', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  await showing(t, 'PROJECT');
  t.proc.emit('SIGINT');
  assert.equal(await finished(t), 0);
  back(t);
});

test('a closed terminal, the end of the input or a kill stops the projects of the screen without a question', LIMIT, async () => {
  for (const end of ['input', 'SIGHUP', 'SIGTERM']) {
    // eslint-disable-next-line no-await-in-loop
    const world = await shopWorld();
    const t = openScreen(world.env);
    // eslint-disable-next-line no-await-in-loop
    await startShop(t);
    if (end === 'input') t.input.end();
    else t.proc.emit(end);
    // eslint-disable-next-line no-await-in-loop
    assert.equal(await finished(t), 0, end);
    assert.doesNotMatch(t.grid.text, /Quit\?/, end);
    assert.match(t.grid.normalText(), /CLOSED/, end);
    assert.equal(fs.existsSync(path.join(world.env.KSPROXY_STATE_DIR, 'p', 'shop', 'session', 'session.json')), false, end);
    back(t);
  }
});

test('an error of the screen stops every project of the screen cleanly, says why and gives 1', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  await startShop(t);
  await startShop(t, 'default');
  t.grid.failNext(new Error('EIO: the terminal is gone'));
  type(t, 'j');
  assert.equal(await finished(t), 1);
  const text = t.grid.normalText();
  assert.match(text, /shop +CLOSING +error: EIO: the terminal is gone/);
  assert.match(text, /default +CLOSING +error: EIO: the terminal is gone/);
  assert.equal(count(text, 'CLOSED'), 2);
  assert.ok(text.endsWith('ksproxy: EIO: the terminal is gone'), text);
  back(t);
});

test('a crash in the process of the screen reaches every start, and the screen ends with 1; a stream error too', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  await startShop(t);
  t.proc.emit('uncaughtException', new Error('a made-up crash'));
  t.proc.emit('unhandledRejection', new Error('a second one'));
  assert.equal(await finished(t), 1);
  assert.match(t.grid.normalText(), /CLOSING +error: a made-up crash/);
  assert.ok(t.grid.normalText().endsWith('ksproxy: a made-up crash'), t.grid.normalText());
  back(t);

  const again = openScreen(world.env);
  await startShop(again);
  again.grid.emit('error', new Error('EPIPE'));
  assert.equal(await finished(again), 1);
  // The output that failed gets nothing more from the start: its end is in its log.
  assert.ok(again.grid.normalText().endsWith('Press Enter to go back\nksproxy: EPIPE'), again.grid.normalText());
  const log = fs.readFileSync(path.join(world.env.KSPROXY_STATE_DIR, 'p', 'shop', 'logs', 'audit.log'), 'utf8');
  assert.match(log.split('\n').filter((line) => line.includes('session_closing')).at(-1), /output closed/);
});

test('a rejection that is no Error ends the screen with 1 and says its value, as start does', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  await startShop(t);
  t.proc.emit('unhandledRejection', 'a made-up rejection');
  assert.equal(await finished(t), 1);
  assert.match(t.grid.normalText(), /shop +CLOSING +error: a made-up rejection/);
  assert.ok(t.grid.normalText().endsWith('ksproxy: a made-up rejection'), t.grid.normalText());
  back(t);
});

test('a screen that cannot open says why and gives 1, also when the terminal is gone for the message too', LIMIT, async () => {
  const world = await shopWorld();
  const env = { ...world.env, TERM: 'xterm' };
  const gone = screenProcess();
  gone.grid.failNext(new Error('EIO: no terminal'), 3);
  assert.equal(await interactive(env, { process: gone.proc }), 1);
  assert.equal(gone.grid.text, '');
  assert.deepEqual(listeners(gone.input, gone.grid, gone.proc), gone.before);
  const raw = screenProcess();
  raw.input.rawFail = new Error('raw mode refused');
  raw.input.rawFailWhen = true;
  assert.equal(await interactive(env, { process: raw.proc }), 1);
  assert.ok(raw.grid.normalText().endsWith('ksproxy: raw mode refused'), raw.grid.normalText());
  assert.deepEqual(listeners(raw.input, raw.grid, raw.proc), raw.before);
});

test('a terminal that is gone at the first paint: 1, and no timer of the screen is left to keep the process alive', LIMIT, async () => {
  const world = await shopWorld();
  const env = { ...world.env, TERM: 'xterm' };
  const timers = () => process.getActiveResourcesInfo().filter((kind) => kind === 'Timeout').length;
  const before = timers();
  const gone = screenProcess();
  const write = gone.grid.write;
  let writes = 0;
  // The first write, of the full screen, goes; the second, the first paint, finds the terminal gone.
  gone.grid.write = (chunk) => {
    writes += 1;
    if (writes === 2) throw new Error('EIO: gone at the first paint');
    return write(chunk);
  };
  assert.equal(await interactive(env, { process: gone.proc, refreshMs: 100, followMs: 50 }), 1);
  assert.ok(gone.grid.normalText().endsWith('ksproxy: EIO: gone at the first paint'), gone.grid.normalText());
  assert.equal(timers(), before);
  assert.deepEqual(listeners(gone.input, gone.grid, gone.proc), gone.before);
});

test('a project of another terminal is not stopped but is reconnected after a question; the texts of x and s', LIMIT, async () => {
  const world = await shopWorld({ billing: SHOP });
  const elsewhere = launch({ env: withProject(world.env, 'billing') }, { all: true });
  await ready(elsewhere);
  const t = openScreen(world.env);
  await rowShows(t, 'billing', 'running elsewhere');
  await choose(t, 'billing');
  type(t, 'x');
  await showing(t, 'Stop it with Ctrl-C in its terminal.');
  await choose(t, 'default');
  type(t, 'x');
  await showing(t, 'default is not running.');
  await startShop(t);
  type(t, 's');
  await showing(t, 'shop runs here already.');
  // r on a target of billing: the question, then ksproxy reconnect on the normal screen.
  await choose(t, 'billing');
  type(t, '\r');
  await showing(t, 'web1');
  type(t, 'r');
  await showing(t, 'Reconnect web1 of billing? This ends its running calls. y/n');
  type(t, 'y');
  await onNormal(t, 'ssh web1 UP');
  await goBack(t, 2);
  assert.equal(await stopWith(elsewhere), 0);
  type(t, 'q');
  await showing(t, 'This stops shop. Quit? y/n');
  type(t, 'y');
  assert.equal(await finished(t), 0);
  back(t);
});

// A spawn for doctor: a child that ends at a signal, as doctor ends at Ctrl-C.
function fakeDoctor() {
  const runs = [];
  const spawn = (command, args) => {
    const child = new EventEmitter();
    child.kills = [];
    child.kill = (signal) => {
      child.kills.push(signal);
      setImmediate(() => child.emit('exit', null, signal));
      return true;
    };
    runs.push({ command, args, child });
    return child;
  };
  return { runs, spawn };
}

test('Ctrl-C during doctor goes to doctor only: the cluster of a project of the screen stays up; a kill ends doctor too', LIMIT, async () => {
  const world = await makeWorld({ kubernetes: [{}] });
  writeProject(world.env, null, SHOP);
  writeProject(world.env, 'shop', SHOP);
  writeProject(world.env, 'billing', { kubernetes: world.kube });
  const doctor = fakeDoctor();
  const t = openScreen(world.env, { host: { spawn: doctor.spawn } });
  await startShop(t, 'billing');
  const record = JSON.parse(fs.readFileSync(path.join(world.env.KSPROXY_STATE_DIR, 'p', 'billing', 's', 'kube-lab.pid'), 'utf8'));
  assert.equal(alive(record.pid), true);
  await choose(t, 'shop');
  type(t, 'd');
  await waitFor(() => doctor.runs.length === 1 && !t.grid.alternate, 10000, 'doctor aside');
  assert.deepEqual(doctor.runs[0].args.slice(0, 1), ['--disable-sigusr1']);
  assert.deepEqual(doctor.runs[0].args.slice(2), ['doctor', '--project', 'shop']);
  t.proc.emit('SIGINT');
  await goBack(t, 2);
  assert.deepEqual(doctor.runs[0].child.kills, ['SIGINT']);
  await rowShows(t, 'billing', 'running here');
  assert.equal(alive(record.pid), true, 'the proxy of billing is up');
  // A kill while doctor runs ends doctor and stops billing.
  await choose(t, 'default');
  type(t, 'd');
  await waitFor(() => doctor.runs.length === 2 && !t.grid.alternate, 10000, 'doctor aside');
  assert.deepEqual(doctor.runs[1].args.slice(2), ['doctor']);
  t.proc.emit('SIGTERM');
  assert.equal(await finished(t), 0);
  assert.deepEqual(doctor.runs[1].child.kills, ['SIGINT']);
  await waitFor(() => !alive(record.pid), 10000, 'the proxy of billing to end');
  back(t);
});

test('a reconnect of a cluster in the screen ends its proxy alone: a browser that a login of it opened lives on', LIMIT, async () => {
  const world = await makeWorld({ kubernetes: [{}] });
  const browsers = path.join(world.base, 'browsers');
  const browsersNow = () => (fs.existsSync(browsers) ? fs.readFileSync(browsers, 'utf8').split('\n').filter(Boolean).map(Number) : []);
  const recordOf = () => JSON.parse(fs.readFileSync(path.join(world.env.KSPROXY_STATE_DIR, 'p', 'billing', 's', 'kube-lab.pid'), 'utf8'));
  const env = { ...world.env, KSPROXY_FAKE_KUBECTL_BROWSER: browsers };
  writeProject(env, null, SHOP);
  writeProject(env, 'billing', { kubernetes: world.kube });
  const t = openScreen(env);
  try {
    await startShop(t, 'billing');
    const first = recordOf();
    assert.equal(first.group, true);
    await waitFor(() => browsersNow().length === 1, 10000, 'the browser of the proxy');
    const [browser] = browsersNow();
    await choose(t, 'billing');
    type(t, '\r');
    await showing(t, 'lab');
    type(t, 'r');
    await showing(t, 'Reconnect lab of billing? This ends its running calls. y/n');
    type(t, 'y');
    await onNormal(t, 'kube lab UP');
    await goBack(t, 2);
    await waitFor(() => !alive(first.pid), 10000, 'the first proxy to end');
    assert.notEqual(recordOf().pid, first.pid);
    assert.ok(stillRuns(browser), 'the browser of the first proxy lives on');
    type(t, 'q');
    await showing(t, 'This stops billing. Quit? y/n');
    type(t, 'y');
    assert.equal(await finished(t), 0);
    back(t);
  } finally {
    for (const pid of browsersNow()) {
      try {
        process.kill(pid, 'SIGKILL');
      } catch {
        // gone already
      }
    }
  }
});

test('a doctor that cannot run and a reconnect of a project that is not running say why on the normal screen', LIMIT, async () => {
  const world = await shopWorld();
  const spawn = () => {
    const child = new EventEmitter();
    setImmediate(() => child.emit('error', new Error('spawn EACCES')));
    return child;
  };
  const t = openScreen(world.env, { host: { spawn } });
  await choose(t, 'shop');
  type(t, 'd');
  await onNormal(t, 'cannot run ksproxy doctor: spawn EACCES');
  await goBack(t, 1);
  type(t, '\r');
  await showing(t, 'web1');
  type(t, 'r');
  await showing(t, 'Reconnect web1 of shop? This ends its running calls. y/n');
  type(t, 'y');
  await onNormal(t, 'no session — run: ksproxy start --project shop');
  await goBack(t, 2);
  type(t, 'q');
  assert.equal(await finished(t), 0);
  back(t);
});

test('a kill before the first round of the data is read: the round ends without drawing, 0', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  t.proc.emit('SIGTERM');
  assert.equal(await finished(t), 0);
  back(t);
});

test('without a process in the host the screen is that of this process, which has no terminal here', LIMIT, async () => {
  const write = process.stderr.write;
  const written = [];
  process.stderr.write = (chunk) => {
    written.push(String(chunk));
    return true;
  };
  try {
    assert.equal(await interactive({ TERM: 'xterm' }), 1);
  } finally {
    process.stderr.write = write;
  }
  assert.deepEqual(written, ['--interactive needs a terminal\n']);
});

test('a project that may be opening in another terminal: s asks first, and only y starts it here', LIMIT, async () => {
  const world = await shopWorld();
  // An OPENING line of another start of shop, and no READY: that start may still be opening.
  const log = auditLogPath(withProject(world.env, 'shop'));
  fs.mkdirSync(path.dirname(log), { recursive: true });
  fs.appendFileSync(log, `${JSON.stringify({
    ts: new Date().toISOString(), event: 'target_opening', kind: 'ssh', target: 'web1', message: 'web1.example.com',
  })}\n`);
  const t = openScreen(world.env);
  await rowShows(t, 'shop', 'opening elsewhere');
  const question = 'shop may be opening in another terminal. Start it here too? y/n';
  for (const answer of ['n', 'x', CTRL_C]) {
    await choose(t, 'shop');
    type(t, 's');
    await showing(t, question);
    type(t, answer);
    await waitFor(() => !shown(t).includes(question), 10000, later(() => `the question to go:\n${shown(t)}`));
    assert.equal(t.grid.alternate, true, `${JSON.stringify(answer)} starts nothing`);
    assert.equal(timesOnNormal(t, 'targets?'), 0);
  }
  await choose(t, 'shop');
  type(t, 's');
  await showing(t, question);
  type(t, 'y');
  await pickAll(t);
  await onNormal(t, '[shop] Leave this running', 30000);
  await goBack(t);
  await rowShows(t, 'shop', 'running here');
  type(t, 'q');
  await showing(t, 'This stops shop. Quit? y/n');
  type(t, 'y');
  assert.equal(await finished(t), 0);
  back(t);
});

test('the quit question names only the projects still running: not one that stops after x', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  await startShop(t);
  await startShop(t, 'default');
  await choose(t, 'shop');
  type(t, 'x');
  await showing(t, 'Stop shop? y/n');
  // y and q in one chunk: shop has begun to stop, and has not ended, when q is read.
  type(t, 'yq');
  await showing(t, 'This stops default. Quit? y/n');
  type(t, 'y');
  assert.equal(await finished(t), 0);
  back(t);
});

test('extra CA files in two projects of the screen: the second adds its CAs to the first, and says that they count for both', LIMIT, async () => {
  const world = await makeWorld();
  const certs = path.join(world.base, 'certs');
  fs.mkdirSync(certs);
  const files = {};
  for (const name of ['shop', 'billing']) {
    files[name] = path.join(certs, `${name}-root.pem`);
    fs.writeFileSync(files[name], caOf(`${name} CA`));
    const cwd = path.join(world.base, `proj-${name}`);
    fs.mkdirSync(cwd);
    writeProject(world.env, name, { local: [{ name: 'infra', cwd, allow: ['cat *'] }], extraCaFiles: [files[name]] });
  }
  const tls = fakeTls();
  const t = openScreen(world.env, { host: { tlsModule: tls } });
  await startShop(t);
  await startShop(t, 'billing');
  const text = t.grid.normalText();
  assert.match(text, /\[shop\] \[trust\] these CAs count for every project that runs in this screen/);
  assert.match(text, /\[billing\] \[trust\] these CAs count for every project that runs in this screen/);
  assert.equal(tls.sets.length, 2);
  assert.deepEqual(tls.sets[1], ['DEFAULT CA', ...[files.shop, files.billing].map((file) => fs.readFileSync(file, 'utf8'))]);
  type(t, 'q');
  await showing(t, 'This stops billing and shop. Quit? y/n');
  type(t, 'y');
  assert.equal(await finished(t), 0);
  back(t);
});

test('a start that fails or is stopped before it is ready: shown on the normal screen; the screen still quits with 0', LIMIT, async () => {
  const world = await shopWorld({ broken: { ssh: 5 } });
  const record = path.join(world.base, 'notes.record');
  writeProject(world.env, 'slow', {
    mcp: [{
      name: 'notes', command: [process.execPath, STAND_IN, JSON.stringify({ tools: 1, slowListMs: 60000, record })], allow: ['tool_1'],
    }],
  });
  const t = openScreen(world.env);
  await choose(t, 'broken');
  type(t, 's');
  await onNormal(t, '[broken] ');
  // A Ctrl-C at the wait for Enter, when nothing runs aside, does nothing.
  await onNormal(t, GO_BACK);
  t.proc.emit('SIGINT');
  await goBack(t);
  assert.equal(t.code, null);
  // A Ctrl-C while the start opens stops that start.
  await choose(t, 'slow');
  type(t, 's');
  await pickAll(t);
  await waitFor(() => fs.existsSync(record) && fs.readFileSync(record, 'utf8').includes('tools/list'), 20000, 'the list of tools to be asked');
  t.proc.emit('SIGINT');
  await onNormal(t, 'CLOSING');
  await goBack(t, 2);
  await rowShows(t, 'slow', 'stopped');
  type(t, 'q');
  assert.equal(await finished(t), 0);
  assert.match(t.grid.normalText(), /slow +CLOSING +Ctrl-C/);
  back(t);
});

test('a kill while the picker of a start is open ends the picker, and that start gives 1', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  await choose(t, 'shop');
  type(t, 's');
  await onNormal(t, 'targets?');
  t.proc.emit('SIGTERM');
  assert.equal(await finished(t), 1);
  assert.match(t.grid.normalText(), /\[shop\] nothing selected/);
  back(t);
});

test('what a session says and does not log is kept for the Log screen, the last ones of each project; a new size draws again', LIMIT, async () => {
  const world = await makeWorld();
  const server = (name, options) => ({ name, command: [process.execPath, STAND_IN, JSON.stringify(options)], allow: ['tool_1'] });
  // Two MCP servers that end at their first request: the open of each says why, then the last line of its stderr.
  const ended = { stderrText: 'a made-up line\n', exitAt: 1 };
  writeProject(world.env, 'shop', { mcp: [server('live', { tools: 1 }), server('notes', ended), server('wiki', ended)] });
  const t = openScreen(world.env, { host: { keptSaid: 1 } });
  await startShop(t);
  assert.equal(timesOnNormal(t, 'stderr: a made-up line'), 2);
  type(t, 'l');
  await showing(t, '* ');
  const marked = t.grid.screenRows('alternate').filter((line) => line.startsWith('* '));
  assert.equal(marked.length, 1, shown(t));
  assert.match(marked[0], /mcp +wiki +stderr: a made-up line/);
  t.grid.resize(70, 12);
  await waitFor(() => t.grid.screenRows('alternate')[0].length > 0 && t.grid.screenRows('alternate').length === 12, 10000, 'the new size');
  type(t, 'q');
  await showing(t, 'This stops shop. Quit? y/n');
  type(t, 'y');
  assert.equal(await finished(t), 0);
  back(t);
});

test('a paste at the wait for Enter, with a new line in the middle and q and y after it, quits nothing and stops nothing', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  await choose(t, 'shop');
  type(t, 's');
  await pickAll(t);
  await onNormal(t, '[shop] Leave this running', 30000);
  await onNormal(t, GO_BACK, 30000);
  await waitFor(() => !t.input.isPaused() && t.input.isRaw, 10000, 'the wait for Enter to read');
  assert.equal(t.grid.paste, true, 'bracketed paste on at the wait');
  // In one chunk, then in several: a quit and its yes, and an x and its yes, after a new line.
  const chunks = [`\u001b[200~one\rqy\nxy\u001b[201~`, '\u001b[200~two\r', 'q', 'y\r', 'x', 'y\u001b[201~'];
  for (const chunk of chunks) {
    type(t, chunk);
    // eslint-disable-next-line no-await-in-loop
    await waitFor(() => t.input.readableLength === 0, 10000, `the chunk ${JSON.stringify(chunk)} read`);
  }
  assert.equal(t.grid.alternate, false, 'still at the wait for Enter');
  await goBack(t);
  await rowShows(t, 'shop', 'running here');
  assert.doesNotMatch(shown(t), /Quit\?|Stop shop\?/);
  assert.doesNotMatch(t.grid.normalText(), /CLOSING/);
  type(t, 'q');
  await showing(t, 'This stops shop. Quit? y/n');
  type(t, 'y');
  assert.equal(await finished(t), 0);
  back(t);
});

test('an end of the screen with a value that is no Error and no reason of its own is an error: each project stops with it, 1', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  await startShop(t);
  // The next write of the screen, of the row that k moves to, throws a value that is no Error.
  t.grid.failNext('a made-up failure');
  type(t, 'k');
  assert.equal(await finished(t), 1);
  const text = t.grid.normalText();
  assert.match(text, /shop +CLOSING +error: a made-up failure/);
  assert.ok(text.endsWith('ksproxy: a made-up failure'), text);
  back(t);
});

test('s reads the session of the project afresh: an OPENING line that came after the last round is asked about', LIMIT, async () => {
  const world = await shopWorld();
  // No round of the data comes after the first one, as long as no action asks for one.
  const t = openScreen(world.env, { host: { refreshMs: 3600000 } });
  await rowShows(t, 'shop', 'stopped');
  // Another start of shop writes its OPENING line now, and no READY.
  const log = auditLogPath(withProject(world.env, 'shop'));
  fs.mkdirSync(path.dirname(log), { recursive: true });
  fs.appendFileSync(log, `${JSON.stringify({
    ts: new Date().toISOString(), event: 'target_opening', kind: 'ssh', target: 'web1', message: 'web1.example.com',
  })}\n`);
  await choose(t, 'shop');
  type(t, 's');
  const question = 'shop may be opening in another terminal. Start it here too? y/n';
  await showing(t, question);
  type(t, 'n');
  await waitFor(() => !shown(t).includes(question), 10000, later(() => `the question to go:\n${shown(t)}`));
  assert.equal(t.grid.alternate, true);
  assert.equal(timesOnNormal(t, 'targets?'), 0);
  type(t, 'q');
  assert.equal(await finished(t), 0);
  back(t);
});

test('the keys after s in its chunk are dropped while s reads the session, as when the screen steps aside: sq starts, no quit', LIMIT, async () => {
  const world = await shopWorld();
  const t = openScreen(world.env);
  await choose(t, 'shop');
  type(t, 'sq');
  await pickAll(t);
  await onNormal(t, '[shop] Leave this running', 30000);
  await goBack(t);
  await rowShows(t, 'shop', 'running here');
  type(t, 'q');
  await showing(t, 'This stops shop. Quit? y/n');
  type(t, 'y');
  assert.equal(await finished(t), 0);
  back(t);
});

test('a kill while s reads the session of a project that answers late starts nothing', LIMIT, async () => {
  const world = await shopWorld();
  const own = withProject(world.env, 'shop');
  // A session of shop that runs, by the pid of this process, and a control socket that takes a connection and never
  // answers: each read of its word waits up to controlWaitMs.
  fs.mkdirSync(sessionDir(own), { recursive: true });
  fs.writeFileSync(path.join(sessionDir(own), 'session.json'), JSON.stringify({
    version: 1, project: 'shop', pid: process.pid, startedAt: new Date().toISOString(), targets: [],
  }));
  fs.mkdirSync(socketDir(own), { recursive: true });
  const conns = new Set();
  const silent = net.createServer((conn) => {
    conns.add(conn);
    conn.on('close', () => conns.delete(conn));
    // Read and drop, so that the end of a connection is seen.
    conn.resume();
  });
  await new Promise((resolve) => { silent.listen(controlSocketPath(own), resolve); });
  try {
    // start reads the limits of the host as soon as it is called: so they count the starts.
    let starts = 0;
    const limits = {
      get counted() {
        starts += 1;
        return starts;
      },
    };
    const t = openScreen(world.env, { host: { refreshMs: 3600000, controlWaitMs: 2000, limits } });
    await rowShows(t, 'shop', 'running, takes no requests', 20000);
    await waitFor(() => conns.size === 0, 10000, 'the read of the round to end');
    await choose(t, 'shop');
    type(t, 's');
    await waitFor(() => conns.size === 1, 10000, 'the read of s');
    t.proc.emit('SIGTERM');
    assert.equal(await finished(t), 0);
    assert.equal(starts, 0);
    back(t);
  } finally {
    await new Promise((resolve) => {
      for (const conn of conns) conn.destroy();
      silent.close(resolve);
    });
  }
});

// A clock whose time stands still for the screen: after the first paint, each draw waits for its timer. While the clock
// pumps, each timer runs at the next turn of the event loop; held, the timers wait until it pumps again.
function stillClock() {
  const clock = fakeClock();
  let pumping = true;
  return {
    now: () => 0,
    setTimeout(fn, ms) {
      const id = clock.setTimeout(fn, ms);
      if (pumping) setImmediate(() => clock.advance(ms));
      return id;
    },
    clearTimeout: (id) => clock.clearTimeout(id),
    get pending() {
      return clock.pending;
    },
    hold() {
      pumping = false;
      clock.advance(DRAW_PACE_MS);
    },
    pump() {
      pumping = true;
      clock.advance(DRAW_PACE_MS);
    },
  };
}

// Reads of keys that come before the paint of the question that the first read asks: the clock is held, each read is
// read whole and drawn, the draw of the first one waits, and nothing shows the question yet. Then the clock pumps again.
async function beforePaint(t, clock, question, reads) {
  clock.hold();
  for (const [i, keys] of reads.entries()) {
    type(t, keys);
    // eslint-disable-next-line no-await-in-loop
    await waitFor(() => t.input.readableLength === 0, 10000, `the read of ${JSON.stringify(keys)}`);
    // The render that the keys asked for, at the next turn of the event loop.
    // eslint-disable-next-line no-await-in-loop
    await new Promise((resolve) => { setImmediate(resolve); });
    if (i === 0) assert.equal(clock.pending, 1, 'the draw of the question waits');
  }
  assert.ok(!shown(t).includes(question), shown(t));
  clock.pump();
}

const gone = (t, question) => waitFor(() => !shown(t).includes(question), 10000, later(() => `the question to go:\n${shown(t)}`));

test('a key typed before its question is painted does not answer it: x and q, in one read and in two', LIMIT, async () => {
  const world = await shopWorld();
  const clock = stillClock();
  const t = openScreen(world.env, { host: { clock } });
  await startShop(t);
  const questions = [['Stop shop? y/n', ['xy'], ['x', 'y']], ['This stops shop. Quit? y/n', ['qy'], ['q', 'y'], [`${CTRL_C}${CTRL_C}`], [CTRL_C, 'Y']]];
  for (const [question, ...cases] of questions) {
    for (const reads of cases) {
      // eslint-disable-next-line no-await-in-loop
      await beforePaint(t, clock, question, reads);
      // eslint-disable-next-line no-await-in-loop
      await showing(t, question);
      type(t, 'n');
      // eslint-disable-next-line no-await-in-loop
      await gone(t, question);
      assert.equal(t.grid.alternate, true, `${JSON.stringify(reads)} answered nothing`);
      assert.match(rowOf(t, 'shop'), /running here/);
    }
  }
  // A window too small shows no question: no key answers it until the window is large enough and the question shows.
  t.grid.resize(50, 20);
  await showing(t, 'The window is too small.');
  for (const keys of ['q', 'y']) {
    type(t, keys);
    // eslint-disable-next-line no-await-in-loop
    await waitFor(() => t.input.readableLength === 0, 10000, `the read of ${keys}`);
    // eslint-disable-next-line no-await-in-loop
    await new Promise((resolve) => { setImmediate(resolve); });
  }
  t.grid.resize(100, 20);
  await showing(t, 'This stops shop. Quit? y/n');
  type(t, 'n');
  await gone(t, 'This stops shop. Quit? y/n');
  assert.match(rowOf(t, 'shop'), /running here/);
  // Two Ctrl-C before the paint: the second is dropped. Pressed again once the question shows, it counts as yes.
  await beforePaint(t, clock, 'This stops shop. Quit? y/n', [CTRL_C, CTRL_C]);
  await showing(t, 'This stops shop. Quit? y/n');
  assert.equal(t.code, null);
  type(t, CTRL_C);
  assert.equal(await finished(t), 0);
  assert.match(t.grid.normalText(), /CLOSING +Ctrl-C/);
  back(t);
});

test('a key typed before its question is painted does not answer it: r, and the question of s, in one read and in two', LIMIT, async () => {
  const world = await shopWorld();
  // An OPENING line of another start of shop, and no READY: s asks first.
  const log = auditLogPath(withProject(world.env, 'shop'));
  fs.mkdirSync(path.dirname(log), { recursive: true });
  fs.appendFileSync(log, `${JSON.stringify({
    ts: new Date().toISOString(), event: 'target_opening', kind: 'ssh', target: 'web1', message: 'web1.example.com',
  })}\n`);
  const clock = stillClock();
  const t = openScreen(world.env, { host: { clock } });
  await rowShows(t, 'shop', 'opening elsewhere');
  await choose(t, 'shop');
  const opening = 'shop may be opening in another terminal. Start it here too? y/n';
  for (const reads of [['sy'], ['s', 'y']]) {
    // eslint-disable-next-line no-await-in-loop
    await beforePaint(t, clock, opening, reads);
    // eslint-disable-next-line no-await-in-loop
    await showing(t, opening);
    type(t, 'n');
    // eslint-disable-next-line no-await-in-loop
    await gone(t, opening);
    assert.equal(t.grid.alternate, true);
    assert.equal(timesOnNormal(t, 'targets?'), 0, `${JSON.stringify(reads)} started nothing`);
  }
  type(t, '\r');
  await showing(t, 'web1');
  const reconnect = 'Reconnect web1 of shop? This ends its running calls. y/n';
  for (const reads of [['ry'], ['r', 'y']]) {
    // eslint-disable-next-line no-await-in-loop
    await beforePaint(t, clock, reconnect, reads);
    // eslint-disable-next-line no-await-in-loop
    await showing(t, reconnect);
    type(t, 'n');
    // eslint-disable-next-line no-await-in-loop
    await gone(t, reconnect);
    assert.equal(t.grid.alternate, true, `${JSON.stringify(reads)} reconnected nothing`);
  }
  assert.equal(t.grid.normalText(), '');
  type(t, 'q');
  assert.equal(await finished(t), 0);
  back(t);
});

// Keys typed, read whole, and the render they asked for done, at the next turn of the event loop.
async function typedAll(t, keys) {
  type(t, keys);
  await waitFor(() => t.input.readableLength === 0, 10000, `the read of ${JSON.stringify(keys)}`);
  await new Promise((resolve) => { setImmediate(resolve); });
}

test('a question counts as shown only at the size of the window: a window made too small hides it until it is painted again', LIMIT, async () => {
  const world = await shopWorld();
  const clock = stillClock();
  const t = openScreen(world.env, { host: { clock } });
  await startShop(t);
  const question = 'Stop shop? y/n';
  const tooSmall = 'The window is too small.';
  // The question shows, then the window is made too small: no key answers it, also one read before the new size is
  // drawn, until the window is large again and the question is painted again.
  type(t, 'x');
  await showing(t, question);
  t.grid.resize(50, 20);
  await typedAll(t, 'y');
  await showing(t, tooSmall);
  await typedAll(t, 'y');
  t.grid.resize(100, 20);
  await showing(t, question);
  type(t, 'n');
  await gone(t, question);
  assert.match(rowOf(t, 'shop'), /running here/);
  // The window is made too small before the question is painted: the too-small screen is painted, and then the window
  // is large again, but the question is not painted yet. No key answers it meanwhile.
  clock.hold();
  await typedAll(t, 'x');
  assert.equal(clock.pending, 1, 'the draw of the question waits');
  t.grid.resize(50, 20);
  await new Promise((resolve) => { setImmediate(resolve); });
  clock.pump();
  await showing(t, tooSmall);
  await typedAll(t, 'y');
  clock.hold();
  t.grid.resize(100, 20);
  // The draw of the new size, which waits.
  await new Promise((resolve) => { setImmediate(resolve); });
  await typedAll(t, 'y');
  assert.ok(!shown(t).includes(question), shown(t));
  clock.pump();
  await showing(t, question);
  type(t, 'n');
  await gone(t, question);
  assert.equal(t.grid.alternate, true);
  assert.match(rowOf(t, 'shop'), /running here/);
  type(t, 'q');
  await showing(t, 'This stops shop. Quit? y/n');
  type(t, 'y');
  assert.equal(await finished(t), 0);
  back(t);
});
