import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  expandHome, configDir, inventoryPath, stateDir, sessionDir, logDir, auditLogPath, socketDir, socketPath,
  sshBin, kubectlBin, ensureDir, writeFileAtomic, reviewSocketPath, REVIEW_SOCKET_NAME,
  controlSocketPath, CONTROL_SOCKET_NAME, askSocketPath, ASK_SOCKET_NAME,
} from '../src/inventory/paths.js';
import { callTool } from '../src/server/tools.js';
import { tempDir } from './temp.js';

function tmp() {
  return tempDir('ks-paths-');
}

test('expandHome', () => {
  assert.equal(expandHome('~/a'), path.join(os.homedir(), 'a'));
  assert.equal(expandHome('/x'), '/x');
  assert.equal(expandHome('~'), os.homedir());
});

test('configDir and inventoryPath', () => {
  assert.equal(configDir({ KSPROXY_CONFIG_DIR: '/c' }), '/c');
  assert.equal(configDir({ XDG_CONFIG_HOME: '/x' }), '/x/ksproxy');
  assert.equal(configDir({}), path.join(os.homedir(), '.config', 'ksproxy'));
  assert.equal(inventoryPath({ KSPROXY_CONFIG_DIR: '/c' }), '/c/inventory.json');
});

test('state, session and socket dirs', () => {
  const env = { KSPROXY_STATE_DIR: '/s' };
  assert.equal(stateDir(env), '/s');
  assert.equal(sessionDir(env), '/s/session');
  assert.equal(socketDir(env), '/s/s');
  assert.equal(stateDir({}), path.join(os.homedir(), '.ksproxy'));
});

test('the logs folder and the audit log path sit in the state folder', () => {
  assert.equal(logDir({ KSPROXY_STATE_DIR: '/s' }), '/s/logs');
  assert.equal(auditLogPath({ KSPROXY_STATE_DIR: '/s' }), '/s/logs/audit.log');
  assert.equal(logDir({}), path.join(stateDir({}), 'logs'));
  assert.equal(auditLogPath({}), path.join(stateDir({}), 'logs', 'audit.log'));
});

test('socketPath', () => {
  assert.equal(socketPath('ssh', 'web1', { KSPROXY_STATE_DIR: '/s' }), '/s/s/ssh-web1');
  assert.throws(
    () => socketPath('ssh', 'web1', { KSPROXY_STATE_DIR: '/' + 'x'.repeat(120) }),
    /too long/,
  );
});

test('reviewSocketPath is inside the socket folder and has the fixed name', () => {
  const env = { KSPROXY_STATE_DIR: '/tmp/ks-state' };
  assert.equal(reviewSocketPath(env), '/tmp/ks-state/s/review-sock');
  assert.equal(path.basename(reviewSocketPath(env)), REVIEW_SOCKET_NAME);
  assert.equal(REVIEW_SOCKET_NAME, 'review-sock');
  assert.throws(() => reviewSocketPath({ KSPROXY_STATE_DIR: '/' + 'x'.repeat(120) }), /too long/);
});

test('sshBin and kubectlBin', () => {
  assert.equal(sshBin({}), 'ssh');
  assert.equal(sshBin({ KSPROXY_SSH: '/f' }), '/f');
  assert.equal(kubectlBin({}), 'kubectl');
  assert.equal(kubectlBin({ KSPROXY_KUBECTL: '/f' }), '/f');
});

test('ensureDir creates nested dir with mode 0700', () => {
  const dir = path.join(tmp(), 'a', 'b');
  ensureDir(dir);
  assert.equal(fs.statSync(dir).mode & 0o777, 0o700);
});

test('writeFileAtomic writes 0600 and leaves no tmp file', () => {
  const dir = tmp();
  const file = path.join(dir, 'f.txt');
  writeFileAtomic(file, 'hello');
  assert.equal(fs.readFileSync(file, 'utf8'), 'hello');
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  assert.deepEqual(fs.readdirSync(dir).filter((f) => f.endsWith('.tmp')), []);
});

test('writeFileAtomic succeeds twice in a row and leaves no temp file', () => {
  const dir = tmp();
  const file = path.join(dir, 'f.txt');
  writeFileAtomic(file, 'one');
  writeFileAtomic(file, 'two');
  assert.equal(fs.readFileSync(file, 'utf8'), 'two');
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  assert.deepEqual(fs.readdirSync(dir), ['f.txt']);
});

test('controlSocketPath is inside the socket folder and has the fixed name', () => {
  const env = { KSPROXY_STATE_DIR: '/tmp/ks-state' };
  assert.equal(controlSocketPath(env), '/tmp/ks-state/s/ctl-sock');
  assert.equal(path.basename(controlSocketPath(env)), CONTROL_SOCKET_NAME);
  assert.equal(CONTROL_SOCKET_NAME, 'ctl-sock');
  assert.throws(() => controlSocketPath({ KSPROXY_STATE_DIR: '/' + 'x'.repeat(120) }), /too long/);
  assert.equal(controlSocketPath({ KSPROXY_STATE_DIR: '/st', KSPROXY_PROJECT: 'shop' }), '/st/p/shop/s/ctl-sock');
});

test('askSocketPath is inside the socket folder and has the fixed name', () => {
  const env = { KSPROXY_STATE_DIR: '/tmp/ks-state' };
  assert.equal(askSocketPath(env), '/tmp/ks-state/s/ask-sock');
  assert.equal(path.basename(askSocketPath(env)), ASK_SOCKET_NAME);
  assert.equal(ASK_SOCKET_NAME, 'ask-sock');
  assert.throws(() => askSocketPath({ KSPROXY_STATE_DIR: '/' + 'x'.repeat(120) }), /too long/);
  assert.equal(askSocketPath({ KSPROXY_STATE_DIR: '/st', KSPROXY_PROJECT: 'shop' }), '/st/p/shop/s/ask-sock');
});

// Every file of src/ that the file reaches through relative imports: import ... from, export ... from, import('...').
function reachedFrom(starts) {
  const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
  const seen = new Set();
  const todo = starts.map((file) => path.join(root, file));
  while (todo.length > 0) {
    const file = todo.pop();
    if (seen.has(file)) continue;
    seen.add(file);
    const text = fs.readFileSync(file, 'utf8');
    for (const match of text.matchAll(/(?:\bfrom\s*|\bimport\s*\(\s*|^\s*import\s+)['"](\.[^'"]*)['"]/gm)) {
      todo.push(path.resolve(path.dirname(file), match[1]));
    }
  }
  return [...seen].map((file) => path.relative(root, file));
}

test("the agent's side cannot reach the control socket", async () => {
  const reached = reachedFrom(['server/mcp.js', 'server/tools.js', 'server/listen.js', 'server/listen-status.js', 'server/session-tools.js', 'server/broker.js'].map((f) => `src/${f}`));
  assert.ok(reached.length > 20, `the walk reached ${reached.length} files`);
  assert.ok(reached.includes('src/inventory/paths.js'));
  assert.ok(!reached.includes('src/server/control.js'), 'src/server/control.js is reached');
  const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
  const naming = reached.filter((file) => file !== 'src/inventory/paths.js' && fs.readFileSync(path.join(root, file), 'utf8').includes('controlSocketPath'));
  assert.deepEqual(naming, []);
  const env = { KSPROXY_STATE_DIR: tmp(), KSPROXY_CONFIG_DIR: tmp() };
  assert.deepEqual(await callTool('reconnect', { target: 'web1' }, env), { text: 'unknown tool: reconnect', isError: true });
});
