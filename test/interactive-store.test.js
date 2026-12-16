import test, { after, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { main } from '../src/cli.js';
import { keychainProgram } from '../src/keychain.js';
import { connectors } from '../src/kinds/mcp/index.js';
import { withProject } from '../src/paths.js';
import { callTool } from '../src/tools.js';
import { vaultAccess } from '../src/vault-access.js';
import {
  loopbackFetch, playUser, startAuthStandIn, startHttpStandIn,
} from './fixtures/mcp-server.js';
import { cameBack } from './screen-grid.js';
import { cleanupAll, fakeProcess, waitFor } from './start-helpers.js';
import { tempDir } from './temp.js';
import {
  CTRL_C, GO_BACK, choose, closeScreens, goBack, later, onNormal, openScreen, pickAll, showing, shown, timesOnNormal,
  type, writeProject,
} from './interactive-run.js';

// The questions of the starts of the screen: a secret asked at a start, the one store of the screen when two projects
// need its passphrase at once, and the login of a browser at a reconnect. The starts run in this process with the MCP
// stand-ins of test/fixtures/mcp-server.js on 127.0.0.1 (every request through loopbackFetch), the keychain stand-ins,
// and a store made by the test with the small scrypt numbers. No test starts a browser: an opener of the test plays
// the user.

const LIMIT = { timeout: 120000 };
const STAND_IN = fileURLToPath(new URL('./fixtures/mcp-server.js', import.meta.url));
const fakeSecurity = fileURLToPath(new URL('./fixtures/fake-security.js', import.meta.url));
const fakeSecretTool = fileURLToPath(new URL('./fixtures/fake-secret-tool.js', import.meta.url));
const BUS = 'unix:path=/run/user/1000/bus';
const FAST = { N: 1024, r: 8, p: 1 };
const PASS = 'pass-phrase-z4x8';
const TOKEN = 'jira-token-made-up-5531';
// The questions as the screen shows them: a row of the model terminal has no spaces at its end.
const ASK_PASS = 'passphrase of the ksproxy store (hidden):';
const WAITING = 'waiting for the passphrase of the store in the terminal of start';
const PASTE = 'or paste here the address the browser ended on (hidden):';
const SAY_OPEN = 'open this address in a browser to log in:';
const SAY_WAIT = 'waiting for the login in the browser';
const TOOLS = [{ name: 'get_issue', description: 'Get one issue', inputSchema: { type: 'object', properties: { issue_key: { type: 'string' } } } }];

const savedConnectors = { ...connectors };
const closers = [];
afterEach(async () => {
  await closeScreens();
  for (const close of closers.splice(0)) await close();
  Object.assign(connectors, savedConnectors);
});
after(cleanupAll);

// The folders and stand-ins of one test: an MCP server over HTTP (with a browser login when oauth is true), the
// keychain stand-ins, and a store that asks for a passphrase unless keychain is true.
async function world({ oauth = false, keychain = false } = {}) {
  connectors.fetch = loopbackFetch;
  const w = {};
  if (oauth) {
    w.auth = await startAuthStandIn({});
    closers.push(w.auth.close);
    w.refused = new Set();
    const accept = (token) => (w.auth.issued().includes(token) && !w.refused.has(token) ? 'ok' : 'refused');
    w.mcp = await startHttpStandIn({ tools: TOOLS, oauth: { authServer: w.auth.issuer, accept } });
  } else {
    w.mcp = await startHttpStandIn({ tools: TOOLS });
  }
  closers.push(w.mcp.close);
  const base = fs.realpathSync(tempDir('ksp-screen-store-'));
  fs.mkdirSync(path.join(base, 'home'));
  w.base = base;
  w.env = {
    PATH: process.env.PATH,
    HOME: path.join(base, 'home'),
    NO_COLOR: '1',
    KSPROXY_CONFIG_DIR: path.join(base, 'cfg'),
    KSPROXY_STATE_DIR: path.join(base, 'st'),
    KSPROXY_HEALTH_MS: '200',
    KSPROXY_SECURITY: fakeSecurity,
    KSPROXY_SECRET_TOOL: fakeSecretTool,
    FAKE_KEYCHAIN_FILE: path.join(base, 'items.json'),
    FAKE_KEYCHAIN_LOG: path.join(base, 'keychain.log'),
    ...(keychain ? { DBUS_SESSION_BUS_ADDRESS: BUS } : {}),
  };
  // A second object of the store, as ksproxy secrets uses one: it types PASS when it is asked. Without a keychain it
  // takes the platform linux, so that a store it makes asks for a passphrase on every machine; with keychain, the
  // platform of the machine. A test may give another platform.
  w.store = (platform = keychain ? process.platform : 'linux') => vaultAccess({
    env: w.env,
    terminal: {
      canAsk: true, exclusive: (fn) => fn(), ask: async () => ({ value: PASS }), note() {},
    },
    platform,
    scrypt: FAST,
  });
  return w;
}

// jira, whose token comes from the store or a question, and notes, a local MCP server that always opens.
const withToken = (w) => ({
  mcp: [
    {
      name: 'jira', url: w.mcp.url, login: 'token', tokenEnv: 'JIRA_TOKEN', allow: ['get_issue'],
    },
    { name: 'notes', command: [process.execPath, STAND_IN, JSON.stringify({ tools: TOOLS })], allow: ['get_issue'] },
  ],
});

const question = (project) => `[${project}] JIRA_TOKEN for jira (hidden, Enter to skip):`;
const reading = (t) => waitFor(() => t.input.isRaw && !t.input.isPaused(), 10000, 'the question to read');
const back = (t) => cameBack({
  output: t.grid, input: t.input, proc: t.proc, clock: { pending: 0 }, before: t.before,
});

// project started on the screen; its question for JIRA_TOKEN is skipped with Enter.
async function startAsked(t, project) {
  const asked = timesOnNormal(t, question(project));
  const backs = timesOnNormal(t, GO_BACK);
  await choose(t, project);
  type(t, 's');
  await pickAll(t, timesOnNormal(t, 'targets?') + 1);
  await onNormal(t, question(project), 30000, asked + 1);
  await reading(t);
  type(t, '\r');
  await onNormal(t, `[${project}] Leave this running`, 30000);
  await goBack(t, backs + 1);
}

// ksproxy reconnect --project project jira, from another terminal.
// ksproxy reconnect of one target of a project of the screen, as from another terminal; proc, its process, may be given
// by the test, to see what it said before it ends.
async function reconnect(w, project, target = 'jira', openBrowser = undefined, proc = fakeProcess()) {
  const code = await main(['reconnect', '--project', project, target], w.env, { process: proc, openBrowser });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

async function quit(t, names) {
  type(t, 'q');
  await showing(t, `This stops ${names}. Quit? y/n`);
  type(t, 'y');
  return t.done;
}

const NEW_PASS = 'new passphrase for the ksproxy store (hidden):';
const keychainItems = (w) => (fs.existsSync(w.env.FAKE_KEYCHAIN_FILE)
  ? Object.keys(JSON.parse(fs.readFileSync(w.env.FAKE_KEYCHAIN_FILE, 'utf8'))) : []);

// A start that asks a secret, when no store is there yet. The store of the screen is made at its first use, on the
// platform of the machine that runs the test, as for a user: with a keychain (macOS, or Linux with a session bus) its
// key goes to the keychain stand-in and nothing is asked; without one (Linux without a session bus) a new passphrase
// is typed twice. Either way the value is remembered in the store and the target opens with it.
async function startWithSecret(w) {
  const keychain = keychainProgram(w.env, process.platform) !== null;
  writeProject(w.env, 'shop', withToken(w));
  const t = openScreen(w.env);
  await choose(t, 'shop');
  type(t, 's');
  await pickAll(t);
  await onNormal(t, question('shop'));
  await reading(t);
  type(t, `${TOKEN}\r`);
  if (!keychain) {
    for (const prompt of [NEW_PASS, 'the same passphrase again (hidden):']) {
      // eslint-disable-next-line no-await-in-loop
      await onNormal(t, prompt);
      // eslint-disable-next-line no-await-in-loop
      await reading(t);
      type(t, `${PASS}\r`);
    }
  }
  await onNormal(t, '[shop] Leave this running', 30000);
  await goBack(t);
  assert.equal(timesOnNormal(t, NEW_PASS), keychain ? 0 : 1, 'a new passphrase is asked only without a keychain');
  assert.equal(keychainItems(w).length, keychain ? 1 : 0, 'the key of the store is in the keychain only with one');
  assert.ok(!t.grid.text.includes(TOKEN), 'the secret is never shown');
  assert.ok(!t.grid.text.includes(PASS), 'nor the passphrase');
  assert.equal((await w.store(process.platform).read('secret', 'JIRA_TOKEN')).value, TOKEN);
  const call = await callTool('mcp_call', { target: 'jira', tool: 'get_issue', arguments: { issue_key: 'SHOP-1' } }, withProject(w.env, 'shop'));
  assert.equal(call.isError, false);
  assert.equal(w.mcp.requests().filter((r) => r.message?.method === 'tools/call').at(-1).headers.authorization, `Bearer ${TOKEN}`);
  assert.equal(await quit(t, 'shop'), 0);
  back(t);
}

test('a start that asks a secret: the question on the normal screen with the label of the project, the store made to keep it as this machine makes it, and the target opens', LIMIT, async () => {
  await startWithSecret(await world());
});

test('a start that asks a secret with a keychain: the key of the new store goes to the keychain, no passphrase is asked, and the target opens', LIMIT, async () => {
  await startWithSecret(await world({ keychain: true }));
});

test('two projects of the screen that need the passphrase at once: one store, asked once, and both reconnects end UP', LIMIT, async () => {
  const w = await world();
  writeProject(w.env, 'shop', withToken(w));
  writeProject(w.env, 'billing', withToken(w));
  const t = openScreen(w.env);
  await startAsked(t, 'shop');
  await startAsked(t, 'billing');
  // The store is made after both began, with the token.
  assert.deepEqual(await w.store().write('secret', 'JIRA_TOKEN', TOKEN), { ok: true });
  const both = Promise.all([reconnect(w, 'shop'), reconnect(w, 'billing')]);
  await onNormal(t, ASK_PASS);
  await reading(t);
  type(t, `${PASS}\r`);
  const [shop, billing] = await both;
  assert.deepEqual(shop, { code: 0, stdout: 'mcp jira UP\n', stderr: `${WAITING}\n` });
  assert.equal(billing.code, 0);
  assert.equal(billing.stdout, 'mcp jira UP\n');
  assert.equal(timesOnNormal(t, ASK_PASS), 1, 'asked once');
  await goBack(t, 3);
  assert.equal(await quit(t, 'billing and shop'), 0);
  back(t);
});

test('a Ctrl-C at the passphrase question of one project ends only its question: the other project asks its own', LIMIT, async () => {
  const w = await world();
  writeProject(w.env, 'shop', withToken(w));
  writeProject(w.env, 'billing', withToken(w));
  const t = openScreen(w.env);
  await startAsked(t, 'shop');
  await startAsked(t, 'billing');
  assert.deepEqual(await w.store().write('secret', 'JIRA_TOKEN', TOKEN), { ok: true });
  const shopGoing = reconnect(w, 'shop');
  await onNormal(t, ASK_PASS);
  await reading(t);
  const billingProc = fakeProcess();
  const billingGoing = reconnect(w, 'billing', 'jira', undefined, billingProc);
  // billing waits for the same unlock: its command was told to wait.
  await waitFor(() => billingProc.stderr.text.includes(WAITING), 10000, 'billing to be told to wait for the passphrase');
  type(t, CTRL_C);
  const shop = await shopGoing;
  assert.equal(shop.code, 1);
  await onNormal(t, ASK_PASS, 20000, 2);
  await reading(t);
  type(t, `${PASS}\r`);
  const billing = await billingGoing;
  assert.equal(billing.code, 0);
  assert.equal(billing.stdout, 'mcp jira UP\n');
  await goBack(t, 3);
  assert.equal(t.code, null, 'the Ctrl-C did not quit the screen');
  t.proc.emit('SIGTERM');
  assert.equal(await t.done, 0);
});

test('a login during a reconnect: the address on the normal screen before the paste question, the browser opened, then UP', LIMIT, async () => {
  const w = await world({ oauth: true, keychain: true });
  writeProject(w.env, 'shop', { mcp: [{ name: 'cloudflare', url: w.mcp.url, login: 'oauth', allow: ['get_issue'] }] });
  const opened = [];
  const openBrowser = (address, options) => {
    opened.push({ address, options });
    return playUser(address);
  };
  const t = openScreen(w.env, { host: { openBrowser } });
  await choose(t, 'shop');
  type(t, 's');
  await pickAll(t);
  await onNormal(t, '[shop] Leave this running', 30000);
  await goBack(t);
  assert.equal(opened.length, 1, 'the login of the begin');
  // The login ends: the MCP server refuses its token, the authorization server its renewal; a call finds it.
  const item = (await w.store().read('login', 'shop/cloudflare')).value;
  w.refused.add(item.accessToken);
  const revoked = await loopbackFetch(`${w.auth.base}/revoke`, { method: 'POST', body: new URLSearchParams({ token: item.refreshToken }) });
  await revoked.arrayBuffer();
  const call = () => callTool('mcp_call', { target: 'cloudflare', tool: 'get_issue', arguments: { issue_key: 'SHOP-1' } }, withProject(w.env, 'shop'));
  assert.equal((await call()).isError, true);
  // r on cloudflare, in the targets of shop.
  type(t, '\r');
  await showing(t, 'cloudflare');
  type(t, 'r');
  await showing(t, 'Reconnect cloudflare of shop? This ends its running calls. y/n');
  type(t, 'y');
  await onNormal(t, 'mcp cloudflare UP');
  await goBack(t, 2);
  assert.equal(opened.length, 2);
  // The address is said by the start itself, before its paste question; ksproxy reconnect, which opened the browser,
  // prints no line of the login on the same terminal.
  const text = t.grid.normalText();
  const lines = text.split('\n');
  assert.ok(text.lastIndexOf(SAY_OPEN) < text.lastIndexOf(PASTE), text);
  assert.ok(text.lastIndexOf(opened[1].address.slice(0, 60)) < text.lastIndexOf(PASTE), text);
  assert.equal(lines.filter((line) => line === SAY_OPEN || line === SAY_WAIT).length, 0, text);
  assert.equal((await call()).isError, false);
  assert.equal(await quit(t, 'shop'), 0);
  back(t);
});
