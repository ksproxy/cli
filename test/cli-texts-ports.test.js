import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { PassThrough } from 'node:stream';
import { main } from '../src/cli/cli.js';
import * as ports from '../src/cli/portforward-cli.js';
import { validateInventory } from '../src/inventory/inventory.js';
import { checkbox, parseNumberSelection } from '../src/inventory/select.js';
import { KINDS } from '../src/kinds/index.js';
import * as store from '../src/secrets/vault-access.js';
import { secretsCommand } from '../src/secrets/secrets-cli.js';
import { chooseTargets } from '../src/start/start.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';

// The errors and outputs of ksproxy secrets, portforward and reconnect and of the pickers, as their exact texts: each
// line that docs/LANGUAGE.md changed, and the fixed lines that scripts wait for.

async function secrets(args, vault) {
  const out = [];
  const err = [];
  const ctx = {
    out: (line) => out.push(line), err: (line) => err.push(line), usage: (line) => { err.push(line); return 2; },
  };
  const code = await secretsCommand(args, ctx, { terminal: { canAsk: true }, vault });
  return { code, out, err };
}

test('ksproxy secrets leaves the name of a secret bare, and quotes a path of the store', async () => {
  const none = { remove: async () => ({ removed: false }) };
  assert.deepEqual(await secrets(['forget', 'API_KEY'], none), { code: 1, out: [], err: ['API_KEY is not remembered'] });
  const one = { remove: async () => ({ removed: true }) };
  assert.deepEqual(await secrets(['forget', 'API_KEY'], one), { code: 0, out: ['forgot API_KEY'], err: [] });
  const damaged = { list: async () => ({ items: [], damaged: ['ab12'] }) };
  assert.deepEqual(await secrets([], damaged), { code: 1, out: ['nothing is remembered'], err: ['a damaged file of the store: "vault/ab12"'] });
});

test('a remembered login and a file that could not be read say so', async () => {
  const vault = {
    read: async () => ({ error: 'x', damaged: true }),
    remove: async () => ({ removed: true }),
    itemPath: async () => ({ error: 'no place' }),
  };
  assert.deepEqual(await secrets(['forget', 'shop/jira'], vault), {
    code: 0, out: ['forgot shop/jira'], err: ['the server was not told that the login is over: the remembered login could not be read'],
  });
  const file = path.join(tempDir('ks-none-'), 'none');
  assert.deepEqual(await secrets(['set', 'API_KEY', '--from-file', file], {}), {
    code: 1, out: [], err: ['PATH: the file could not be read (ENOENT); nothing changed'],
  });
});

test('the texts of ksproxy portforward, and its fixed line', () => {
  assert.equal(ports.NEEDS_TERMINAL, 'ksproxy portforward needs a terminal; run it in one');
  assert.equal(ports.NOT_HERE('--ssh'), '--ssh is an option of start; ksproxy portforward takes only --project, --all-projects, --all and the names of port forwards');
  assert.equal(ports.PORT_GONE, 'its route does not answer; if it stays down, stop with Ctrl-C and run ksproxy portforward again');
  assert.equal(ports.LEAVE_RUNNING, 'Leave this running. Ctrl-C closes every port.');
  assert.deepEqual(ports.parsePortforwardArgs(['--nope'], 1), { error: 'unknown option for portforward: "--nope"' });
});

test('the questions for the passphrase of the store are fixed, as a script answers them', () => {
  assert.deepEqual([store.ASK_PASSPHRASE, store.ASK_NEW_PASSPHRASE, store.ASK_AGAIN], [
    'passphrase of the ksproxy store (hidden): ', 'new passphrase for the ksproxy store (hidden): ', 'the same passphrase again (hidden): ',
  ]);
});

test('each kind holds the singular of what it counts, and the picker adds the s', () => {
  assert.deepEqual(KINDS.map((kind) => kind.countNoun).filter((noun) => noun.includes('(s)') || noun.endsWith('s')), []);
});

async function pickerHints(count) {
  const names = (prefix) => Array.from({ length: count }, (_, i) => `${prefix}${i}`);
  // The kind "shop" is one that the user defines: its entry holds no noun.
  const inventory = validateInventory({
    kinds: { shop: { program: 'shopctl' } },
    targets: {
      ssh: names('web').map((name) => ({ name, host: 'web1.example.com', allow: ['df -h'] })),
      shop: names('shop').map((name) => ({ name, allow: ['list'] })),
    },
    portforwards: { ssh: names('port').map((name, i) => ({ name, host: 'db1.example.com', to: '192.0.2.5:5432', localPort: 15432 + i })) },
  });
  const asked = [];
  await chooseTargets(inventory, {}, { stdin: { isTTY: true } }, async (request) => { asked.push(request); return null; });
  return [asked[0].title, ...asked[0].items.map((item) => item.hint)];
}

test('the picker counts one and two, of a kind of the user too, and asks for kinds of target', async () => {
  assert.deepEqual(await pickerHints(1), ['Which kinds of target?', '1 server', '1 shop target', '1 port']);
  assert.deepEqual(await pickerHints(2), ['Which kinds of target?', '2 servers', '2 shop targets', '2 ports']);
});

test('reconnect with no session takes the line of status', async () => {
  const base = tempDir('ks-rc-');
  const env = { ...process.env, KSPROXY_CONFIG_DIR: path.join(base, 'config'), KSPROXY_STATE_DIR: path.join(base, 'state') };
  const proc = fakeProcess();
  assert.equal(await main(['reconnect', 'web1'], env, { process: proc }), 1);
  assert.equal(proc.stderr.text, 'no session is running; run ksproxy start to open one\n');
});

test('the other texts of ksproxy portforward', () => {
  assert.equal(ports.NAMES_OF_ONE, 'the names of port forwards belong to one project; use them with a single --project');
  assert.equal(ports.NOTHING_OPENED, 'nothing could be opened');
  assert.equal(ports.NONE_HERE, 'nothing to open: no port forward has a localPort');
});

test('each kind, and what the picker counts for it', () => {
  assert.deepEqual(Object.fromEntries(KINDS.map((kind) => [kind.key, kind.countNoun])), {
    ssh: 'server',
    kubernetes: 'cluster',
    local: 'folder',
    http: 'http target',
    command: 'command target',
    elasticsearch: 'elasticsearch target',
    rabbitmq: 'rabbitmq target',
    redis: 'redis target',
    postgres: 'postgres target',
    mysql: 'mysql target',
    sqlite: 'sqlite target',
    oracle: 'oracle target',
    mongodb: 'mongodb target',
    kafka: 'kafka target',
    cassandra: 'cassandra target',
    mcp: 'MCP server',
    mssql: 'mssql target',
  });
});

const KEYS = '(↑↓ or j/k move, Space toggles, a toggles all, Enter confirms, q cancels)';
const ITEM = { label: 'a', hint: 'h' };

// The raw picker on a terminal of this many columns: a key that moves, so that it draws twice, then Enter.
async function drawn(columns) {
  const input = new PassThrough();
  input.isTTY = true;
  input.setRawMode = () => {};
  const output = {
    columns, isTTY: true, text: '', write(text) { this.text += text; },
  };
  const done = checkbox({ title: 'T', items: [ITEM], input, output, signals: new PassThrough() });
  input.write('j');
  input.write('\r');
  await done;
  return output.text;
}

test('the hint of the keys is cut early enough for arrows that a terminal draws two columns wide', async () => {
  // columns, and how much of the hint is printed: two less than the other rows, one for each arrow.
  for (const [columns, length] of [[73, 70], [74, 71], [75, 72], [76, 73], [120, 73]]) {
    const text = await drawn(columns);
    const [, hint] = /\n(\(↑↓[^\n]*)\n/.exec(text);
    assert.equal(hint, KEYS.slice(0, length), String(columns));
    assert.ok(hint.length + 2 < columns, `${columns}: it would wrap with wide arrows`);
    // The next draw goes up as many lines as were printed: the title, the item and the hint.
    assert.ok(text.includes('\u001b[3A\r\u001b[J'), String(columns));
  }
});

test('the line form of the picker asks, and says which choice is none', async () => {
  const input = new PassThrough();
  const output = { text: '', write(text) { this.text += text; } };
  const done = checkbox({ title: 'T', items: [ITEM], input, output, signals: new PassThrough() });
  input.end('9\n1\n');
  assert.deepEqual(await done, [0]);
  assert.ok(output.text.includes('Choose (numbers like 1,3 or "all", empty for none): '), output.text);
  assert.throws(() => parseNumberSelection('9', 1), { message: 'invalid choice "9": enter numbers from 1 to 1, or "all"' });
});
