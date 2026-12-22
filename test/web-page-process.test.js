import test from 'node:test';
import assert from 'node:assert/strict';
import childProcess from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { PassThrough } from 'node:stream';
import { fileURLToPath } from 'node:url';
import { PAGE_DIR, PAGE_TYPES, VENDOR_FILE, assetFiles, ownPageFiles, pageFiles, runPage } from '../src/web/page-process.js';
import { startPage } from '../src/web/server.js';
import { makeState } from '../src/web/state.js';
import { tempDir } from './temp.js';

// runPage inside the test process with a stand-in for process, so that its coverage counts; and src/web/main.js in a
// child without the permission switch, which may write its coverage.

const KEY = 'cd'.repeat(32);
const MAIN = fileURLToPath(new URL('../src/web/main.js', import.meta.url));

function fakeProc() {
  const proc = new EventEmitter();
  proc.env = { TZ: 'UTC' };
  proc.stdin = new PassThrough();
  proc.stdout = new PassThrough();
  proc.out = '';
  proc.stdout.on('data', (chunk) => { proc.out += chunk; });
  proc.exits = [];
  proc.exit = (code) => proc.exits.push(code);
  return proc;
}

function recordingState() {
  const state = makeState();
  state.lines = [];
  state.told = (line) => {
    if (line.boom) throw new Error('boom');
    state.lines.push(line);
  };
  return state;
}

const tick = () => new Promise((resolve) => { setImmediate(resolve); });

async function get(port, file = '/') {
  const res = await fetch(`http://127.0.0.1:${port}${file}`);
  return { status: res.status, text: await res.text() };
}

test('runPage: the server starts with the key, the ready line goes out once, lines go to state.told', async () => {
  const proc = fakeProc();
  const state = recordingState();
  let envSeen = null;
  await runPage(proc, {
    make: (env) => { envSeen = env; return state; },
    key: KEY,
    files: { 'index.html': { type: 'text/html', body: 'hello' } },
  });
  assert.equal(envSeen, proc.env);
  const ready = JSON.parse(proc.out);
  assert.equal(ready.ready.key, KEY);
  assert.deepEqual(await get(ready.ready.port), { status: 200, text: 'hello' });
  proc.stdin.write('{"project":"shop"}\nnot json\n[1]\n{"boom":true}\n{"secrets"');
  proc.stdin.write(':{"project":"shop","items":[]}}\n');
  proc.stdin.write(`${'x'.repeat(70 * 1024)}\n{"stopping":true}\n`);
  await tick();
  assert.deepEqual(state.lines, [{ project: 'shop' }, { secrets: { project: 'shop', items: [] } }, { stopping: true }]);
  proc.stdin.end();
  await tick();
  assert.deepEqual(proc.exits, [0]);
  await assert.rejects(get(ready.ready.port));
  proc.stdin.emit('close');
  proc.stdin.emit('error', new Error('again'));
  assert.deepEqual(proc.exits, [0], 'it ends once');
});

test('runPage: an error of standard input or of standard output ends it at once', async () => {
  for (const stream of ['stdin', 'stdout']) {
    const proc = fakeProc();
    let closed = 0;
    await runPage(proc, {
      start: async () => ({ port: 1, close: () => { closed += 1; } }),
      files: {},
      key: KEY,
    });
    proc[stream].emit('error', new Error('EPIPE'));
    assert.deepEqual(proc.exits, [0]);
    assert.equal(closed, 1);
  }
});

test('runPage: a server that cannot start ends it with code 1 and no ready line', async () => {
  const proc = fakeProc();
  await runPage(proc, { start: async () => { throw new Error('EADDRINUSE /x'); }, files: {}, key: KEY });
  assert.deepEqual(proc.exits, [1]);
  assert.equal(proc.out, '');
});

test('runPage: standard input ends while the server starts: the server is closed, no ready line', async () => {
  const proc = fakeProc();
  let release;
  let closed = 0;
  const running = runPage(proc, {
    start: () => new Promise((resolve) => { release = () => resolve({ port: 1, close: () => { closed += 1; } }); }),
    files: {},
    key: KEY,
  });
  proc.stdin.end();
  await tick();
  assert.deepEqual(proc.exits, [0]);
  release();
  await running;
  assert.equal(closed, 1);
  assert.equal(proc.out, '');
});

test('runPage with its defaults: a new random key and the files of the page', async () => {
  const proc = fakeProc();
  let page = null;
  await runPage(proc, { start: async (options) => { page = await startPage(options); return page; } });
  const { ready } = JSON.parse(proc.out);
  assert.match(ready.key, /^[0-9a-f]{64}$/);
  assert.notEqual(ready.key, KEY);
  assert.equal((await get(ready.port)).status, 200);
  proc.stdin.end();
  await tick();
  await page.close();
  assert.deepEqual(proc.exits, [0]);
});

test('pageFiles: the files of the folder with a known type; a placeholder without the folder', () => {
  const dir = tempDir('ks-web-files-');
  fs.writeFileSync(path.join(dir, 'index.html'), '<p>x</p>');
  fs.writeFileSync(path.join(dir, 'style.css'), 'p{}');
  fs.writeFileSync(path.join(dir, 'app.js'), '1;');
  fs.writeFileSync(path.join(dir, 'icon.svg'), '<svg/>');
  fs.writeFileSync(path.join(dir, 'notes.txt'), 'no');
  fs.mkdirSync(path.join(dir, 'sub.js'));
  const files = pageFiles(dir);
  assert.deepEqual(Object.keys(files).sort(), ['app.js', 'icon.svg', 'index.html', 'style.css']);
  assert.equal(files['style.css'].type, PAGE_TYPES['.css']);
  assert.equal(String(files['index.html'].body), '<p>x</p>');
  // The one file of vendor/ that is served, under its path; the others of that folder are not.
  fs.mkdirSync(path.join(dir, 'vendor'));
  fs.writeFileSync(path.join(dir, 'vendor', 'other.css'), 'p{}');
  fs.writeFileSync(path.join(dir, 'vendor', 'pico.min.css'), 'a{}');
  const withVendor = pageFiles(dir);
  assert.deepEqual(Object.keys(withVendor).sort(), ['app.js', 'icon.svg', 'index.html', 'style.css', VENDOR_FILE]);
  assert.equal(withVendor[VENDOR_FILE].type, PAGE_TYPES['.css']);
  assert.equal(String(withVendor[VENDOR_FILE].body), 'a{}');
  assert.equal(VENDOR_FILE, 'vendor/pico.min.css');
  assert.ok(pageFiles()[VENDOR_FILE].body.length > 10000);
  const none = pageFiles(path.join(dir, 'missing'));
  assert.deepEqual(Object.keys(none), ['index.html']);
  assert.equal(none['index.html'].type, 'text/html; charset=utf-8');
  assert.ok(pageFiles()['index.html']);
  assert.equal(PAGE_DIR, fileURLToPath(new URL('../src/web/page/', import.meta.url)));
});

test('the state that runPage makes has the methods the server uses; closed, it holds nothing', () => {
  const base = tempDir('ks-web-state-');
  const state = makeState({ KSPROXY_CONFIG_DIR: path.join(base, 'c'), KSPROXY_STATE_DIR: path.join(base, 's') });
  assert.deepEqual(state.picture(), []);
  assert.deepEqual(state.projects(), []);
  assert.equal(state.told({ project: 'shop' }), undefined);
  assert.deepEqual(state.projects(), ['shop']);
  assert.equal(state.older('shop', '1:2:3'), null);
  assert.equal(state.record('shop', '1:2:3'), null);
  assert.equal(state.open(() => {}), undefined);
  assert.deepEqual(state.picture().map((line) => line.t), ['hello', 'projects', 'listener', 'paths']);
  assert.equal(state.close(), undefined);
  assert.deepEqual(state.picture(), []);
});

test('main.js runs the page: the ready line, the page, and the end with its standard input', async () => {
  const base = tempDir('ks-web-main-');
  const child = childProcess.spawn(process.execPath, [MAIN], {
    stdio: ['pipe', 'pipe', 'ignore'],
    env: { ...process.env, KSPROXY_CONFIG_DIR: path.join(base, 'c'), KSPROXY_STATE_DIR: path.join(base, 's') },
  });
  const ended = new Promise((resolve) => { child.on('exit', (code) => resolve(code)); });
  let out = '';
  const ready = await new Promise((resolve) => {
    child.stdout.on('data', (chunk) => {
      out += chunk;
      if (out.includes('\n')) resolve(JSON.parse(out).ready);
    });
  });
  assert.match(ready.key, /^[0-9a-f]{64}$/);
  assert.equal((await get(ready.port)).status, 200);
  child.stdin.write('{"project":"shop"}\n');
  child.stdin.end();
  assert.equal(await ended, 0);
});

test('assetFiles: the page files of a program file, the same names and types as pageFiles', () => {
  const real = pageFiles();
  const assets = {
    getAssetKeys: () => [...Object.keys(real).map((name) => `page/${name}`), 'other/x.js'],
    getAsset: (key) => new Uint8Array(real[key.slice('page/'.length)].body).buffer,
  };
  const got = assetFiles(assets);
  assert.deepEqual(Object.keys(got).sort(), Object.keys(real).sort());
  for (const name of Object.keys(real)) {
    assert.equal(got[name].type, real[name].type, name);
    assert.ok(Buffer.from(got[name].body).equals(Buffer.from(real[name].body)), name);
  }
});

test('ownPageFiles: the folder from npm, the assets inside a program file', () => {
  assert.deepEqual(Object.keys(ownPageFiles()), Object.keys(pageFiles()));
  const assets = { getAssetKeys: () => ['page/index.html'], getAsset: () => new TextEncoder().encode('<p>').buffer };
  assert.deepEqual(ownPageFiles(true, assets), { 'index.html': { type: PAGE_TYPES['.html'], body: Buffer.from('<p>') } });
});
