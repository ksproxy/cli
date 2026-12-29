import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { authProblem } from '../src/kinds/engines/http.js';
import { secretSources } from '../src/secrets/secret-sources.js';
import { sizeOf } from '../src/secrets/secrets-cli.js';
import { vaultAccess } from '../src/secrets/vault-access.js';
import { tempDir } from './temp.js';
import { fakeProcess } from './start-helpers.js';

const STATE_KEY = ['KSPROXY', 'STATE', 'DIR'].join('_');
const CONFIG_KEY = ['KSPROXY', 'CONFIG', 'DIR'].join('_');
const FAST = { N: 1024, r: 8, p: 1 };
const NOW = new Date('2026-12-04T10:00:00Z');
const two = (n) => String(n).padStart(2, '0');
const DAY = `${NOW.getFullYear()}-${two(NOW.getMonth() + 1)}-${two(NOW.getDate())}`;
const NAME = 'LAB_KUBECONFIG';
const USAGE = 'usage: ksproxy secrets [set NAME [VALUE | --from-file PATH] | forget NAME]; the store serves every project, so it takes no --project\nUsage: ksproxy <command>\n';
const MARK = 'made-up-content-7q';

function setup() {
  const dir = tempDir('ksp-from-file-');
  return { dir, env: { PATH: process.env.PATH, [STATE_KEY]: path.join(dir, 'state'), [CONFIG_KEY]: path.join(dir, 'config') } };
}

const terminalOf = (answers = [], canAsk = true) => ({
  canAsk,
  asked: [],
  notes: [],
  exclusive: (fn) => fn(),
  async ask(prompt) {
    this.asked.push(prompt);
    if (answers.length === 0) throw new Error(`no answer left for ${prompt}`);
    return { value: answers.shift() };
  },
  note(text) { this.notes.push(text); },
});

const vaultOf = (env, answers) => vaultAccess({
  env, terminal: terminalOf(answers), platform: 'linux', now: () => NOW, scrypt: FAST,
});

async function cli(args, env, host = {}, tty = true) {
  const proc = fakeProcess();
  proc.stdout.isTTY = tty;
  const code = await main(['secrets', ...args], env, { process: proc, terminal: terminalOf(), ...host });
  return { code, stdout: proc.stdout.text, stderr: proc.stderr.text };
}

// Stores the content of a file in a new store and gives the answer and the value read back.
async function store(content) {
  const { dir, env } = setup();
  const file = path.join(dir, 'in');
  fs.writeFileSync(file, content);
  const r = await cli(['set', NAME, '--from-file', file], env, { vault: vaultOf(env, ['pw', 'pw']) });
  const read = await vaultOf(env, ['pw']).read('secret', NAME);
  return {
    r, env, file, read,
  };
}

// The set of a path that must be refused: its exit code, its one error line, and no store made.
async function refused(file, text) {
  const { env } = setup();
  const r = await cli(['set', NAME, '--from-file', file], env, { vault: vaultOf(env, []) });
  assert.deepEqual(r, { code: 1, stdout: '', stderr: `${text}; nothing changed\n` });
  assert.equal(fs.existsSync(env[STATE_KEY]), false);
}

test('sizeOf is in B below 1 KiB, else in KiB with one decimal', () => {
  assert.equal(sizeOf('a'), '1 B');
  assert.equal(sizeOf('a'.repeat(1023)), '1023 B');
  assert.equal(sizeOf('a'.repeat(1024)), '1.0 KiB');
  assert.equal(sizeOf('a'.repeat(2150)), '2.1 KiB');
  assert.equal(sizeOf('é'), '2 B');
});

test('set --from-file keeps the content as it is, its last line end and a byte order mark too', async () => {
  const content = `﻿line one\r\n  ${MARK}\n\n`;
  const {
    r, read, file,
  } = await store(content);
  assert.deepEqual(r, { code: 0, stdout: '', stderr: `remembered ${NAME}, ${Buffer.byteLength(content)} B\n` });
  assert.equal(read.value, content);
  assert.equal(fs.readFileSync(file, 'utf8'), content);
});

test('set --from-file takes 1 byte and 64 KiB, also of characters that the store escapes', async () => {
  const one = await store('x');
  assert.equal(one.r.stderr, `remembered ${NAME}, 1 B\n`);
  const big = '\u0001'.repeat(65536);
  const full = await store(big);
  assert.equal(full.r.stderr, `remembered ${NAME}, 64.0 KiB\n`);
  assert.equal(full.read.value, big);
});

test('set --from-file follows a link', async () => {
  const { dir, env } = setup();
  const file = path.join(dir, 'in');
  const link = path.join(dir, 'link');
  fs.writeFileSync(file, `${MARK}\n`);
  fs.symlinkSync(file, link);
  const r = await cli(['set', NAME, '--from-file', link], env, { vault: vaultOf(env, ['pw', 'pw']) });
  assert.equal(r.code, 0);
  assert.equal((await vaultOf(env, ['pw']).read('secret', NAME)).value, `${MARK}\n`);
});

test('set --from-file refuses what is no file of 1 byte to 64 KiB of UTF-8 without NUL, and never shows its content', async () => {
  const { dir } = setup();
  const make = (name, content) => {
    const file = path.join(dir, name);
    fs.writeFileSync(file, content);
    return file;
  };
  const empty = make('empty', '');
  await refused(empty, `${empty}: the file is empty`);
  const large = make('large', 'x'.repeat(65537));
  await refused(large, `${large}: the file is larger than 64 KiB`);
  const nul = make('nul', `${MARK}\u0000`);
  await refused(nul, `${nul}: the file holds a NUL character or text that is not UTF-8`);
  const binary = make('binary', Buffer.from([0x61, 0xff, 0xfe]));
  await refused(binary, `${binary}: the file holds a NUL character or text that is not UTF-8`);
  await refused(dir, `${dir}: the file is not a regular file`);
  await refused('/dev/zero', '/dev/zero: the file is not a regular file');
  const missing = path.join(dir, 'none');
  await refused(missing, `PATH: the file could not be read (ENOENT)`);
});

test('set --from-file refuses a named pipe without waiting, and a socket', async () => {
  const { dir } = setup();
  const pipe = path.join(dir, 'pipe');
  assert.equal(spawnSync('mkfifo', [pipe]).status, 0);
  await refused(pipe, `${pipe}: the file is not a regular file`);
  const socket = path.join(dir, 's');
  const server = net.createServer();
  await new Promise((done) => { server.listen(socket, done); });
  try {
    const { env } = setup();
    const r = await cli(['set', NAME, '--from-file', socket], env);
    assert.equal(r.code, 1);
    assert.ok(r.stderr.startsWith('PATH: the file could not be read ('), r.stderr);
  } finally {
    server.close();
  }
});

test('set --from-file names no path that it could not open: a secret may stand there', async () => {
  // A content given where the path belongs, as --from-file "$TOKEN" or --from-file "$(cat key)" does.
  for (const given of [MARK, `-----BEGIN KEY-----\n${MARK}`, MARK.repeat(400)]) {
    const { env } = setup();
    const r = await cli(['set', NAME, '--from-file', given], env, { vault: vaultOf(env, []) });
    assert.equal(r.code, 1);
    assert.match(r.stderr, /^PATH: the file could not be read \(E[A-Z]+\); nothing changed\n$/);
    assert.equal(fs.existsSync(env[STATE_KEY]), false);
  }
});

test('set --from-file names the path of a file it opened, with control characters escaped', async () => {
  const { dir } = setup();
  const file = path.join(dir, 'a\u001b[2J\n');
  fs.writeFileSync(file, '');
  await refused(file, `${path.join(dir, 'a')}\\u001b[2J\\u000a: the file is empty`);
});

test('set --from-file without a terminal reads nothing and makes no store', async () => {
  const { env } = setup();
  const r = await cli(['set', NAME, '--from-file', '/nowhere'], env, { terminal: terminalOf([], false) });
  assert.deepEqual(r, { code: 1, stdout: '', stderr: 'ksproxy secrets set needs a terminal\n' });
  assert.equal(fs.existsSync(env[STATE_KEY]), false);
});

test('set --from-file shows the error text of a store that cannot take it', async () => {
  const { dir, env } = setup();
  const file = path.join(dir, 'in');
  fs.writeFileSync(file, MARK);
  const vault = { write: async () => ({ error: 'the store is locked' }) };
  const r = await cli(['set', NAME, '--from-file', file], env, { vault });
  assert.deepEqual(r, { code: 1, stdout: '', stderr: 'the store is locked\n' });
});

test('wrong forms of --from-file are usage errors: nothing is read, asked or stored', async () => {
  const forms = [
    ['set', NAME, '--from-file'],
    ['set', NAME, '--from-file', ''],
    ['set', NAME, '--from-file='],
    ['set', NAME, `--from-file=/x/${MARK}`],
    ['set', NAME, MARK, '--from-file', '/x'],
    ['set', NAME, '--from-file', '/x', MARK],
    ['set', NAME, '--from-file', '/x', '--help'],
    ['set', NAME, '--from-file', '--help'],
    ['set', NAME, '--from-file', '-h'],
    ['set', NAME, '--help', '--from-file'],
    ['set', '--from-file', '/x'],
    ['set', '--from-file', '/x', NAME],
    ['set', '--from-file'],
    ['set', '--from-file=/x', NAME],
    ['set', NAME, '/x', '--from-file'],
    ['forget', NAME, '--from-file', '/x'],
  ];
  for (const args of forms) {
    const { env } = setup();
    const r = await cli(args, env, { vault: {} });
    assert.equal(r.code, 2, args.join(' '));
    assert.equal(r.stdout, '', args.join(' '));
    assert.ok(r.stderr.startsWith(USAGE), r.stderr);
    assert.ok(!r.stderr.includes(MARK), args.join(' '));
  }
});

test('secrets shows a value with a line break by its size, a single line by its hint, and neither in a pipe', async () => {
  const items = [
    ['CR_ONLY', 'abcdefghijklm\rn'],
    ['KEY_FILE', `${MARK}\n${'x'.repeat(2131)}\n`],
    ['ONE_LINE', 'abcdefghijklmn'],
    ['SHORT', 'ab\n'],
  ].map(([name, value]) => ({
    type: 'secret', name, value, written: NOW.toISOString(),
  }));
  items.push({
    type: 'secret', name: 'ODD', value: 7, written: NOW.toISOString(),
  });
  const vault = { list: async () => ({ items, damaged: [] }) };
  const { env } = setup();
  const r = await cli([], env, { vault });
  assert.equal(r.stdout, [
    `secret CR_ONLY, 15 B, remembered ${DAY}`,
    `secret KEY_FILE, 2.1 KiB, remembered ${DAY}`,
    `secret ONE_LINE, ab***n, remembered ${DAY}`,
    `secret SHORT, 3 B, remembered ${DAY}`,
    `secret ODD, ***, remembered ${DAY}`,
    '',
  ].join('\n'));
  const piped = await cli([], env, { vault }, false);
  assert.equal(piped.stdout, ['CR_ONLY', 'KEY_FILE', 'ONE_LINE', 'SHORT', 'ODD'].map((name) => `secret ${name}, remembered ${DAY}\n`).join(''));
});

test('the usage text of ksproxy names --from-file', async () => {
  const proc = fakeProcess();
  assert.equal(await main(['--help'], {}, { process: proc }), 0);
  assert.match(proc.stdout.text, /\n {2}secrets set NAME --from-file PATH {9}remember the content of the file PATH for NAME\n/);
});

// What an old field, such as passwordEnv or bearerEnv, gets for a name that the store holds.
const oldField = (env, name) => secretSources({
  held: new Map(), commands: {}, commandEnv: {}, vault: vaultOf(env, ['pw']), terminal: terminalOf(), ask: false,
}).lookup(name, 'web1');

test('an old field gets a value stored by --from-file without one final line end, and the store keeps the file', async () => {
  for (const [content, value] of [['made-up-7q\n', 'made-up-7q'], ['made-up-7q\r\n', 'made-up-7q'], ['made-up-7q\n\n', 'made-up-7q\n'], ['made-up-7q', 'made-up-7q']]) {
    const { env, read } = await store(content);
    assert.equal(read.value, content);
    assert.deepEqual(await oldField(env, NAME), { value, from: 'store' }, JSON.stringify(content));
  }
});

test('a passwordEnv and a bearerEnv work with a token file that ends with a line end', async () => {
  const { dir, env } = setup();
  const file = path.join(dir, 'token');
  fs.writeFileSync(file, 'made-up-token-7q\n');
  for (const [name, answers] of [['WEB1_PASSWORD', ['pw', 'pw']], ['SHOP_TOKEN', ['pw']]]) {
    assert.equal((await cli(['set', name, '--from-file', file], env, { vault: vaultOf(env, answers) })).code, 0);
    assert.equal((await oldField(env, name)).value, 'made-up-token-7q');
  }
  const got = await oldField(env, 'SHOP_TOKEN');
  assert.equal(authProblem({ bearerEnv: 'SHOP_TOKEN' }, { SHOP_TOKEN: got.value }), null);
});

test('an old field says that a stored line end alone is empty', async () => {
  const { env } = await store('\n');
  assert.deepEqual(await oldField(env, NAME), { error: `${NAME} is empty; replace it with ksproxy secrets set ${NAME}` });
});
