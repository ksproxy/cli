import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli.js';
import { CAN_CHANGE } from '../src/inventory-access.js';
import { cleanupAll, fakeProcess, makeWorld } from './start-helpers.js';

after(cleanupAll);

const REFUSED = 'the inventory can be changed by other users, so it is not used:';

const inventoryOf = (w) => path.join(w.env.KSPROXY_CONFIG_DIR, 'inventory.json');
const projectOf = (w, name) => path.join(w.env.KSPROXY_CONFIG_DIR, 'projects', `${name}.json`);
const stateText = (w) => (fs.existsSync(path.join(w.base, 'st')) ? fs.readdirSync(path.join(w.base, 'st')).join(',') : '');

// A project file that others can write, beside the default inventory, which is fine.
async function worldWithBadProject() {
  const w = await makeWorld();
  fs.mkdirSync(path.join(w.env.KSPROXY_CONFIG_DIR, 'projects'));
  fs.copyFileSync(inventoryOf(w), projectOf(w, 'shop'));
  fs.chmodSync(projectOf(w, 'shop'), 0o666);
  return w;
}

test('start refuses a config folder that others can write: the folder, why and the fix, code 1, nothing opened', async () => {
  const w = await makeWorld();
  fs.chmodSync(w.env.KSPROXY_CONFIG_DIR, 0o777);
  const proc = fakeProcess();
  const code = await main(['start', '--all'], w.env, { process: proc });
  assert.equal(code, 1);
  assert.deepEqual(proc.stderr.text.split('\n').filter(Boolean), [
    REFUSED,
    `  ${w.env.KSPROXY_CONFIG_DIR}: writable by its group and others; fix: chmod go-w ${w.env.KSPROXY_CONFIG_DIR}`,
  ]);
  assert.equal(proc.stdout.text, '');
  assert.equal(stateText(w), '');
});

test('a start that is not refused says the one WARN line, since the owner of the files can change them', async () => {
  const w = await makeWorld();
  const proc = fakeProcess();
  proc.stdin = { isTTY: true, setRawMode() {}, on() {}, off() {} };
  fs.chmodSync(inventoryOf(w), 0o600);
  const run = main(['start', '--all'], w.env, { process: proc });
  const deadline = Date.now() + 15000;
  while (!proc.stderr.text.includes('READY') && Date.now() < deadline) await new Promise((resolve) => { setTimeout(resolve, 25); });
  proc.emit('SIGINT');
  assert.equal(await run, 0);
  assert.equal(proc.stderr.text.split(`WARN ${CAN_CHANGE}`).length, 2);
});

test('--all-projects checks every project file first and refuses the whole start, naming each bad file once', async () => {
  const w = await worldWithBadProject();
  fs.chmodSync(inventoryOf(w), 0o664);
  const proc = fakeProcess();
  const code = await main(['start', '--all-projects'], w.env, { process: proc });
  assert.equal(code, 1);
  assert.deepEqual(proc.stderr.text.split('\n').filter(Boolean), [
    REFUSED,
    `  ${inventoryOf(w)}: writable by its group; fix: chmod go-w ${inventoryOf(w)}`,
    `  ${projectOf(w, 'shop')}: writable by its group and others; fix: chmod go-w ${projectOf(w, 'shop')}`,
  ]);
  assert.equal(stateText(w), '');
});

test('start with a list of projects and --listen refuse the same way', async () => {
  const w = await worldWithBadProject();
  const proc = fakeProcess();
  assert.equal(await main(['start', '--project', 'shop', '--listen', '127.0.0.1:0'], w.env, { process: proc }), 1);
  assert.match(proc.stderr.text, /shop\.json: writable by its group and others/);
  const other = fakeProcess();
  assert.equal(await main(['start', '--project', 'shop,default', '--all'], w.env, { process: other }), 1);
  assert.match(other.stderr.text, /shop\.json: writable by its group and others/);
  assert.equal(stateText(w), '');
});

test('start with one project refuses a project file that others can write', async () => {
  const w = await worldWithBadProject();
  const proc = fakeProcess();
  assert.equal(await main(['start', '--project', 'shop', '--all'], w.env, { process: proc }), 1);
  assert.equal(proc.stderr.text.split('\n').filter(Boolean)[0], REFUSED);
  assert.equal(stateText(w), '');
});

test('doctor says a FAIL line with the same text, opens no target, and gives 1', async () => {
  const w = await worldWithBadProject();
  const proc = fakeProcess();
  assert.equal(await main(['doctor', '--project', 'shop'], w.env, { process: proc }), 1);
  const lines = proc.stdout.text.split('\n').filter(Boolean);
  assert.equal(lines.length, 1);
  assert.match(lines[0], /FAIL +the inventory can be changed by other users, so it is not used: .*shop\.json: writable by its group and others; fix: chmod go-w .*shop\.json$/);
  assert.equal(proc.stderr.text, '');
  assert.equal(stateText(w), '');
});

test('doctor says the one WARN line when the owner can change the files, once for every project', async () => {
  const w = await makeWorld();
  fs.mkdirSync(path.join(w.env.KSPROXY_CONFIG_DIR, 'projects'));
  fs.copyFileSync(inventoryOf(w), projectOf(w, 'shop'));
  const proc = fakeProcess();
  const code = await main(['doctor', '--project', 'default,shop', '--all'], w.env, { process: proc });
  assert.equal(proc.stdout.text.split(CAN_CHANGE).length, 2);
  assert.match(proc.stdout.text, new RegExp(`WARN +${CAN_CHANGE.slice(0, 20)}`));
  assert.ok([0, 1].includes(code));
});

test('portforward refuses before it reads an inventory or asks anything', async () => {
  const w = await worldWithBadProject();
  const proc = fakeProcess();
  proc.stdin = { isTTY: true };
  assert.equal(await main(['portforward', '--project', 'shop', '--all'], w.env, { process: proc }), 1);
  assert.equal(proc.stderr.text.split('\n')[0], REFUSED);
  assert.equal(stateText(w), '');
});

test('--interactive refuses before the screen opens, naming every bad project file', async () => {
  const w = await worldWithBadProject();
  const proc = fakeProcess();
  const tty = (stream) => Object.assign(stream, { isTTY: true });
  proc.stdin = { isTTY: true, setRawMode() {}, on() {}, off() {} };
  tty(proc.stdout);
  tty(proc.stderr);
  const code = await main(['--interactive'], { ...w.env, TERM: 'xterm' }, { process: proc });
  assert.equal(code, 1);
  assert.equal(proc.stderr.text.split('\n')[0], REFUSED);
  assert.match(proc.stderr.text, /shop\.json: writable by its group and others/);
});

test('init makes a private folder and file, leaves a folder that is there as it is, and says which file it could not write', async () => {
  const w = await makeWorld();
  const base = path.join(w.base, 'fresh');
  const env = { ...w.env, KSPROXY_CONFIG_DIR: path.join(base, 'config') };
  const proc = fakeProcess();
  assert.equal(await main(['init'], env, { process: proc }), 0);
  assert.equal(fs.statSync(env.KSPROXY_CONFIG_DIR).mode & 0o777, 0o700);
  assert.equal(fs.statSync(path.join(env.KSPROXY_CONFIG_DIR, 'inventory.json')).mode & 0o777, 0o600);
  // A folder that is there keeps its mode.
  const there = path.join(base, 'there');
  fs.mkdirSync(there, { mode: 0o755 });
  assert.equal(await main(['init'], { ...w.env, KSPROXY_CONFIG_DIR: there }, { process: fakeProcess() }), 0);
  assert.equal(fs.statSync(there).mode & 0o777, 0o755);
  // A folder that cannot be written: no sudo advice for ksproxy itself.
  const locked = path.join(base, 'locked');
  fs.mkdirSync(locked, { mode: 0o500 });
  const refused = fakeProcess();
  assert.equal(await main(['init'], { ...w.env, KSPROXY_CONFIG_DIR: locked }, { process: refused }), 1);
  assert.equal(refused.stderr.text, `cannot write ${path.join(locked, 'inventory.json')}: no permission to write in ${locked} (EACCES)\n`);
  fs.chmodSync(locked, 0o700);
  // Any other error is not turned into a text.
  fs.writeFileSync(path.join(base, 'file'), '');
  await assert.rejects(main(['init'], { ...w.env, KSPROXY_CONFIG_DIR: path.join(base, 'file', 'x') }, { process: fakeProcess() }), { code: 'ENOTDIR' });
});

test('init in a folder of root says that it needs sudo, and never advises sudo ksproxy', async (t) => {
  const writable = (() => {
    try {
      fs.accessSync('/etc', fs.constants.W_OK);
      return true;
    } catch {
      return false;
    }
  })();
  if (process.getuid() === 0 || writable) {
    t.skip('needs /etc, a folder of root that this user cannot write');
    return;
  }
  const w = await makeWorld();
  const file = '/etc/ksproxy-test-init/inventory.json';
  const proc = fakeProcess();
  assert.equal(await main(['init'], { ...w.env, KSPROXY_CONFIG_DIR: '/etc/ksproxy-test-init' }, { process: proc }), 1);
  assert.match(proc.stderr.text, new RegExp(`^cannot write ${file}: /etc is owned by root and you cannot write there, so it needs sudo to change`));
  assert.ok(!/sudo ksproxy[^:]/.test(proc.stderr.text.replace('not sudo ksproxy', '')));
});
