import test from 'node:test';
import assert from 'node:assert/strict';
import { secretSources } from '../src/secrets/secret-sources.js';

const CF = 'CLOUDFLARE_API_TOKEN';
const JIRA = 'JIRA_TOKEN';
const LOCKED = 'the store is locked';
const DAMAGED = `${CF}: the remembered value cannot be read; replace it with ksproxy secrets set ${CF}`;
const notSet = (name) => ({ error: `${name} is not set` });
const unasked = (name) => ({ error: `${name} is not set`, unasked: true });
const VALUES = ['cf-from-env-1111', 'cf-from-cmd-2222', 'cf-from-store-3333', 'cf-typed-4444', 'jira-typed-5555'];

// A terminal whose answers are queued: a string is typed, null is a cancel. It records every question, and whether a
// question, a command or a store call happened inside exclusive. exclusive runs one fn at a time, as the real one does,
// so a use of the lock inside another would never end.
function fakeTerminal(answers = [], { canAsk = true } = {}) {
  let tail = Promise.resolve();
  const terminal = {
    canAsk,
    inside: false,
    entered: 0,
    asked: [],
    exclusive(fn) {
      const run = tail.then(async () => {
        terminal.inside = true;
        terminal.entered += 1;
        try {
          return await fn();
        } finally {
          terminal.inside = false;
        }
      });
      tail = run.then(() => {}, () => {});
      return run;
    },
    async ask(prompt) {
      assert.equal(terminal.inside, true, 'a question is asked inside exclusive');
      terminal.asked.push(prompt);
      const answer = answers.shift();
      return answer === null ? { cancelled: true } : { value: answer };
    },
    note() { throw new Error('note is not used'); },
  };
  return terminal;
}

// A store with these items of type secret. read gives readResult when it is given; write gives writeResult.
function fakeVault(terminal, items = {}, { readResult, writeResult = { ok: true } } = {}) {
  const vault = {
    calls: [],
    exists() {
      vault.calls.push(['exists']);
      return true;
    },
    async read(type, name) {
      assert.equal(terminal.inside, false, 'the store is never read inside exclusive');
      vault.calls.push(['read', type, name]);
      if (readResult) return readResult;
      return Object.hasOwn(items, name) ? { value: items[name], written: '2026-12-01' } : { missing: true };
    },
    async write(type, name, value) {
      assert.equal(terminal.inside, false, 'the store is never written inside exclusive');
      vault.calls.push(['write', type, name, value]);
      return typeof writeResult === 'function' ? writeResult(name) : writeResult;
    },
  };
  return vault;
}

// A runner that prints out with exitCode, recording each call and whether it ran inside exclusive.
function fakeRunner(terminal, { out = 'cf-from-cmd-2222\n', exitCode = 0, throws = null } = {}) {
  const runner = async (file, args, options) => {
    runner.calls.push({
      file, args, options, inside: terminal.inside,
    });
    if (throws) throw throws;
    return {
      spawnError: null,
      timedOut: false,
      truncated: false,
      signal: null,
      exitCode,
      cutOff: false,
      stdoutBuffer: Buffer.from(out),
    };
  };
  runner.calls = [];
  return runner;
}

const COMMAND_ENV = { PATH: '/usr/bin', HOME: '/home/shop' };

// The sources with every part made and recorded. Options: env (the held values), commands, items (of the store),
// answers, canAsk, ask, label, signal, out, exitCode, readResult, writeResult, commandsOnTerminal, beforeStore: the last
// two are given only when set, so that the other tests use the defaults.
function setup(o = {}) {
  const terminal = fakeTerminal(o.answers, { canAsk: o.canAsk ?? true });
  const vault = fakeVault(terminal, o.items, { readResult: o.readResult, writeResult: o.writeResult });
  const runner = fakeRunner(terminal, { out: o.out, exitCode: o.exitCode, throws: o.throws });
  const said = [];
  const sources = secretSources({
    held: new Map(Object.entries(o.env ?? {})),
    commands: o.commands ?? {},
    commandEnv: COMMAND_ENV,
    vault,
    terminal,
    ask: o.ask ?? true,
    ...(o.label === undefined ? {} : { label: o.label }),
    signal: o.signal,
    say: (text) => said.push(text),
    runner,
    ...(o.commandsOnTerminal === undefined ? {} : { commandsOnTerminal: o.commandsOnTerminal }),
    ...(o.beforeStore === undefined ? {} : { beforeStore: o.beforeStore }),
    ...(o.now === undefined ? {} : { now: o.now }),
  });
  return {
    sources, terminal, vault, runner, said,
  };
}

const cfCommand = { [CF]: { command: ['op', 'read', 'op://shop/cloudflare/credential'] } };

test('a set variable wins over a command, the store and a question', async () => {
  const s = setup({
    env: { [CF]: VALUES[0] }, commands: cfCommand, items: { [CF]: VALUES[2] }, answers: [VALUES[3]],
  });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { value: VALUES[0], from: 'env' });
  assert.equal(s.runner.calls.length, 0);
  assert.deepEqual(s.vault.calls, []);
  assert.deepEqual(s.terminal.asked, []);
  assert.equal(s.terminal.entered, 0);
});

test('an empty variable counts as not set', async () => {
  const s = setup({ env: { [CF]: '' }, commands: cfCommand });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { value: 'cf-from-cmd-2222', from: 'command' });
});

test('a command wins over the store and a question', async () => {
  const s = setup({ commands: cfCommand, items: { [CF]: VALUES[2] }, answers: [VALUES[3]] });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { value: VALUES[1], from: 'command' });
  assert.deepEqual(s.vault.calls, []);
  assert.deepEqual(s.terminal.asked, []);
});

test('the store wins over a question', async () => {
  const s = setup({ items: { [CF]: VALUES[2] }, answers: [VALUES[3]] });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { value: VALUES[2], from: 'store' });
  assert.deepEqual(s.vault.calls, [['read', 'secret', CF]]);
  assert.deepEqual(s.terminal.asked, []);
  assert.equal(s.terminal.entered, 0);
});

test('a failed command stops the lookup', async () => {
  const s = setup({
    commands: cfCommand, exitCode: 3, items: { [CF]: VALUES[2] }, answers: [VALUES[3]],
  });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { error: `${CF}: the command failed (exit code 3)` });
  assert.deepEqual(s.vault.calls, []);
  assert.deepEqual(s.terminal.asked, []);
});

test('variables and commands never open the store', async () => {
  const s = setup({
    env: { [JIRA]: 'jira-from-env-6666' }, commands: cfCommand, answers: [VALUES[3]],
  });
  assert.equal((await s.sources.lookup(CF, 'cloudflare')).from, 'command');
  assert.equal((await s.sources.lookup(JIRA, 'jira')).from, 'env');
  assert.deepEqual(s.vault.calls, []);
  assert.deepEqual(s.terminal.asked, []);
});

test('a command runs inside exclusive with commandEnv, and once per name', async () => {
  const s = setup({ commands: cfCommand });
  const [first, second] = await Promise.all([s.sources.lookup(CF, 'cloudflare'), s.sources.lookup(CF, 'cloudflare dns')]);
  assert.deepEqual(first, { value: VALUES[1], from: 'command' });
  assert.deepEqual(second, first);
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), first);
  assert.equal(s.runner.calls.length, 1);
  const [call] = s.runner.calls;
  assert.equal(call.inside, true);
  assert.equal(call.file, 'op');
  assert.deepEqual(call.args, ['read', 'op://shop/cloudflare/credential']);
  assert.equal(call.options.env, COMMAND_ENV);
  assert.equal(s.terminal.entered, 1);
});

test('a failed command runs once per name too', async () => {
  const s = setup({ commands: cfCommand, exitCode: 3 });
  await s.sources.lookup(CF, 'cloudflare');
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { error: `${CF}: the command failed (exit code 3)` });
  assert.equal(s.runner.calls.length, 1);
});

test('the signal reaches the command', async () => {
  const signal = new AbortController().signal;
  const s = setup({ commands: cfCommand, signal });
  await s.sources.lookup(CF, 'cloudflare');
  assert.equal(s.runner.calls[0].options.signal, signal);
});

test('a name the store does not hold goes on to the question', async () => {
  const s = setup({ answers: [VALUES[3]] });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { value: VALUES[3], from: 'typed' });
  assert.deepEqual(s.vault.calls, [['read', 'secret', CF]]);
  assert.deepEqual(s.terminal.asked, [`${CF} for cloudflare (hidden, Enter to skip): `]);
});

test('a locked store gives its text and asks nothing', async () => {
  const s = setup({ readResult: { error: LOCKED }, answers: [VALUES[3]] });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { error: LOCKED });
  assert.deepEqual(s.terminal.asked, []);
});

test('a damaged remembered value gives its text and asks nothing', async () => {
  const s = setup({ readResult: { error: DAMAGED }, answers: [VALUES[3]] });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { error: DAMAGED });
  assert.deepEqual(s.terminal.asked, []);
});

test('the question names the project and the target', async () => {
  const s = setup({ label: '[shop] ', answers: [VALUES[3]] });
  await s.sources.lookup(CF, 'cloudflare');
  assert.deepEqual(s.terminal.asked, [`[shop] ${CF} for cloudflare (hidden, Enter to skip): `]);
  const r = setup({ answers: ['review-key-7777'] });
  await r.sources.lookup('REVIEW_KEY', 'the reviewer strict');
  assert.deepEqual(r.terminal.asked, ['REVIEW_KEY for the reviewer strict (hidden, Enter to skip): ']);
});

test('only a name that could not be asked for is marked unasked: an answer, a stop and a failed source are not', async () => {
  const asked = setup({ answers: [''] });
  assert.equal('unasked' in await asked.sources.lookup(CF, 'cloudflare'), false);
  const none = setup({ canAsk: false, answers: [] });
  assert.deepEqual(await none.sources.lookup(CF, 'cloudflare'), unasked(CF));
  // A stop asked before the question: not set, never unasked, so no key alone is tried after a stop.
  const stop = new AbortController();
  stop.abort();
  const stopped = setup({ canAsk: false, signal: stop.signal });
  assert.deepEqual(await stopped.sources.lookup(CF, 'cloudflare'), notSet(CF));
  // A stop during the store read, as the store gives its answer.
  const during = new AbortController();
  const late = setup({ canAsk: false, signal: during.signal });
  const read = late.vault.read;
  late.vault.read = async (...args) => {
    during.abort();
    return read(...args);
  };
  assert.deepEqual(await late.sources.lookup(CF, 'cloudflare'), notSet(CF));
  const failing = setup({ commands: cfCommand, exitCode: 3, canAsk: false });
  assert.equal('unasked' in await failing.sources.lookup(CF, 'cloudflare'), false);
  const locked = setup({ readResult: { error: LOCKED }, canAsk: false });
  assert.equal('unasked' in await locked.sources.lookup(CF, 'cloudflare'), false);
});

test('an empty or cancelled answer is not set, and is not asked again', async () => {
  for (const answer of ['', null]) {
    const s = setup({ answers: [answer, VALUES[3]] });
    assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), notSet(CF));
    assert.deepEqual(await s.sources.lookup(CF, 'cloudflare dns'), notSet(CF));
    assert.equal(s.terminal.asked.length, 1);
  }
});

test('without a terminal, or for doctor, nothing is asked', async () => {
  const s = setup({ canAsk: false, answers: [VALUES[3]] });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), unasked(CF));
  assert.deepEqual(s.terminal.asked, []);
  assert.equal(s.terminal.entered, 0);
  const d = setup({ ask: false, answers: [VALUES[3]], items: { [JIRA]: 'jira-from-store-8888' } });
  assert.deepEqual(await d.sources.lookup(CF, 'cloudflare'), unasked(CF));
  assert.deepEqual(await d.sources.lookup(JIRA, 'jira'), { value: 'jira-from-store-8888', from: 'store' });
  assert.deepEqual(d.terminal.asked, []);
});

test('a stop asked while the question waited for the terminal asks nothing', async () => {
  const controller = new AbortController();
  const s = setup({ signal: controller.signal, answers: [VALUES[3]] });
  const exclusive = s.terminal.exclusive;
  s.terminal.exclusive = (fn) => {
    controller.abort();
    return exclusive(fn);
  };
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), notSet(CF));
  assert.deepEqual(s.terminal.asked, []);
  assert.equal(s.terminal.entered, 1);
});

test('the lock is taken for the command and for the question, never one inside the other', async () => {
  const s = setup({ commands: cfCommand, answers: [VALUES[4]] });
  await Promise.all([s.sources.lookup(CF, 'cloudflare'), s.sources.lookup(JIRA, 'jira')]);
  assert.equal(s.terminal.entered, 2);
  assert.equal(s.runner.calls.length, 1);
  assert.equal(s.terminal.asked.length, 1);
});

test('remember writes only the typed names, once, and says so', async () => {
  const s = setup({
    env: { GITHUB_TOKEN: 'gh-from-env-9999' },
    commands: { NPM_TOKEN: { command: ['pass', 'show', 'shop/npm'] } },
    items: { SENTRY_TOKEN: 'sentry-from-store-0000' },
    answers: [VALUES[3], VALUES[4]],
  });
  for (const name of [CF, JIRA, 'GITHUB_TOKEN', 'NPM_TOKEN', 'SENTRY_TOKEN']) await s.sources.lookup(name, 'shop');
  await s.sources.remember([CF, 'GITHUB_TOKEN', 'NPM_TOKEN', 'SENTRY_TOKEN', 'NEVER_LOOKED_UP']);
  await Promise.all([s.sources.remember([CF, JIRA]), s.sources.remember([CF, JIRA])]);
  await s.sources.remember([CF, JIRA]);
  const writes = s.vault.calls.filter((c) => c[0] === 'write');
  assert.deepEqual(writes, [['write', 'secret', CF, VALUES[3]], ['write', 'secret', JIRA, VALUES[4]]]);
  assert.deepEqual(s.said, [`remembered ${CF}`, `remembered ${JIRA}`]);
});

test('an empty answer is never remembered', async () => {
  const s = setup({ answers: [''] });
  await s.sources.lookup(CF, 'cloudflare');
  await s.sources.remember([CF]);
  assert.deepEqual(s.vault.calls.filter((c) => c[0] === 'write'), []);
  assert.deepEqual(s.said, []);
});

test('a write that fails says why the name was not remembered, once', async () => {
  const s = setup({
    answers: [VALUES[3]], writeResult: { error: LOCKED }, now: () => { throw new Error('the clock is read'); },
  });
  await s.sources.lookup(CF, 'cloudflare');
  await s.sources.remember([CF]);
  await s.sources.remember([CF]);
  assert.deepEqual(s.said, [`${CF} was not remembered: ${LOCKED}`]);
  assert.equal(s.vault.calls.filter((c) => c[0] === 'write').length, 1);
});

test('clear forgets every answer, so a typed name is asked again', async () => {
  const s = setup({ answers: [VALUES[3], VALUES[4]] });
  await s.sources.lookup(CF, 'cloudflare');
  await s.sources.remember([CF]);
  s.sources.clear();
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { value: VALUES[4], from: 'typed' });
  assert.equal(s.terminal.asked.length, 2);
  await s.sources.remember([CF]);
  assert.deepEqual(s.vault.calls.filter((c) => c[0] === 'write').map((c) => c[3]), [VALUES[3], VALUES[4]]);
});

test('the label is empty by default', async () => {
  const s = setup({ answers: [VALUES[3]] });
  await s.sources.lookup(CF, 'cloudflare');
  assert.ok(s.terminal.asked[0].startsWith(CF));
});

test('no say line and no error text holds a value', async () => {
  const texts = [];
  const cases = [
    { commands: cfCommand, exitCode: 3 },
    { commands: cfCommand, out: '' },
    { readResult: { error: DAMAGED } },
    { readResult: { error: LOCKED } },
    { answers: [VALUES[3]], writeResult: { error: LOCKED } },
    { answers: [VALUES[3]] },
    { answers: [''] },
    { canAsk: false },
  ];
  for (const o of cases) {
    const s = setup(o);
    const result = await s.sources.lookup(CF, 'cloudflare');
    if (result.error) texts.push(result.error);
    await s.sources.remember([CF]);
    texts.push(...s.said);
  }
  assert.ok(texts.length >= 8);
  for (const text of texts) {
    for (const value of VALUES) assert.ok(!text.includes(value), `a value is in: ${text}`);
  }
});

test('a stored value that is not a text, or is empty, cannot be read', async () => {
  for (const value of [42, { x: 1 }, '']) {
    const s = setup({ readResult: { value, written: '2026-12-01' }, answers: [VALUES[3]] });
    assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { error: DAMAGED });
    assert.deepEqual(s.terminal.asked, []);
  }
});

test('a stop asked while the command waited for the terminal runs nothing', async () => {
  const controller = new AbortController();
  controller.abort();
  const s = setup({
    signal: controller.signal, commands: cfCommand, items: { [CF]: VALUES[2] }, answers: [VALUES[3]],
  });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), notSet(CF));
  assert.equal(s.runner.calls.length, 0);
  assert.equal(s.terminal.entered, 1);
  assert.deepEqual(s.vault.calls, []);
  assert.deepEqual(s.terminal.asked, []);
});

test('a write that throws stops no other name, and the first error is thrown after the list', async () => {
  const failure = Object.assign(new Error('EACCES: permission denied'), { code: 'EACCES' });
  const s = setup({
    answers: [VALUES[3], VALUES[4]],
    writeResult: (name) => {
      if (name === CF) throw failure;
      return { ok: true };
    },
  });
  await s.sources.lookup(CF, 'cloudflare');
  await s.sources.lookup(JIRA, 'jira');
  await assert.rejects(s.sources.remember([CF, JIRA]), (err) => err === failure);
  assert.deepEqual(s.said, [`remembered ${JIRA}`]);
  await s.sources.remember([CF, JIRA]);
  assert.deepEqual(s.vault.calls.filter((c) => c[0] === 'write').map((c) => c[2]), [CF, JIRA]);
  assert.deepEqual(s.said, [`remembered ${JIRA}`]);
});

test('a lookup that threw stops no other name in remember, and its error is thrown after the list', async () => {
  const failure = new Error('the runner broke');
  const s = setup({ commands: cfCommand, throws: failure, answers: [VALUES[4]] });
  await assert.rejects(s.sources.lookup(CF, 'cloudflare'), (err) => err === failure);
  await s.sources.lookup(JIRA, 'jira');
  await assert.rejects(s.sources.remember([CF, JIRA]), (err) => err === failure);
  assert.deepEqual(s.said, [`remembered ${JIRA}`]);
  await s.sources.remember([CF, JIRA]);
  assert.deepEqual(s.vault.calls.filter((c) => c[0] === 'write'), [['write', 'secret', JIRA, VALUES[4]]]);
  assert.deepEqual(s.said, [`remembered ${JIRA}`]);
});

test('a stop asked before the lookup reads no store and asks nothing', async () => {
  const controller = new AbortController();
  controller.abort();
  const s = setup({ signal: controller.signal, items: { [CF]: VALUES[2] }, answers: [VALUES[3]] });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), notSet(CF));
  assert.deepEqual(await s.sources.lookup(JIRA, 'jira'), notSet(JIRA));
  assert.deepEqual(s.vault.calls, []);
  assert.deepEqual(s.terminal.asked, []);
});

test('remember writes nothing and says nothing once a stop was asked', async () => {
  const controller = new AbortController();
  const s = setup({ signal: controller.signal, answers: [VALUES[3]] });
  assert.equal((await s.sources.lookup(CF, 'cloudflare')).from, 'typed');
  controller.abort();
  await s.sources.remember([CF]);
  assert.deepEqual(s.vault.calls.filter((c) => c[0] === 'write'), []);
  assert.deepEqual(s.said, []);
});

// Waits until check gives true, for at most ms: then it throws with what it waited for, so that a broken rule makes
// a test fail and never keeps the process alive.
async function waitFor(check, what, ms = 3000) {
  const deadline = Date.now() + ms;
  while (!check()) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => setImmediate(resolve));
  }
}

// The two options of a reconnect: a command run without the terminal, and beforeStore.

test('commandsOnTerminal is true by default: the command runs on the terminal, inside exclusive, as before', { timeout: 10000 }, async () => {
  for (const commandsOnTerminal of [undefined, true]) {
    const s = setup({ commands: cfCommand, commandsOnTerminal });
    assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { value: VALUES[1], from: 'command' });
    assert.equal(s.runner.calls.length, 1);
    const [call] = s.runner.calls;
    assert.equal(call.inside, true);
    assert.equal(call.options.terminal, true);
    assert.equal('keepStdout' in call.options, false);
    assert.equal(s.terminal.entered, 1);
  }
});

test('commandsOnTerminal false: the command runs without the terminal and never enters exclusive', { timeout: 10000 }, async () => {
  const signal = new AbortController().signal;
  const s = setup({
    commands: cfCommand, commandsOnTerminal: false, signal, items: { [CF]: VALUES[2] }, answers: [VALUES[3]],
  });
  const entered = [];
  const exclusive = s.terminal.exclusive;
  s.terminal.exclusive = (fn) => {
    entered.push('exclusive');
    return exclusive(fn);
  };
  const [first, second] = await Promise.all([s.sources.lookup(CF, 'cloudflare'), s.sources.lookup(CF, 'cloudflare dns')]);
  assert.deepEqual(first, { value: VALUES[1], from: 'command' });
  assert.deepEqual(second, first);
  assert.equal(s.runner.calls.length, 1);
  const [call] = s.runner.calls;
  assert.equal(call.inside, false);
  assert.equal(call.file, 'op');
  assert.deepEqual(call.args, ['read', 'op://shop/cloudflare/credential']);
  assert.equal(call.options.env, COMMAND_ENV);
  assert.equal(call.options.signal, signal);
  assert.equal(call.options.terminal, false);
  assert.equal(call.options.keepStdout, true);
  assert.deepEqual(entered, []);
  assert.equal(s.terminal.entered, 0);
  assert.deepEqual(s.vault.calls, []);
  assert.deepEqual(s.terminal.asked, []);
});

test('commandsOnTerminal false: a command runs while another holds the terminal', { timeout: 10000 }, async () => {
  const s = setup({ commands: cfCommand, commandsOnTerminal: false });
  let release;
  const holder = s.terminal.exclusive(() => new Promise((resolve) => { release = resolve; }));
  await waitFor(() => s.terminal.inside, 'the holder inside exclusive');
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { value: VALUES[1], from: 'command' });
  assert.equal(s.runner.calls[0].inside, true, 'the holder is inside exclusive, the command did not wait for it');
  release();
  await holder;
});

test('commandsOnTerminal false: a failed command gives its text, and a stop runs nothing', { timeout: 10000 }, async () => {
  const s = setup({
    commands: cfCommand, commandsOnTerminal: false, exitCode: 3, items: { [CF]: VALUES[2] },
  });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { error: `${CF}: the command failed (exit code 3)` });
  assert.deepEqual(s.vault.calls, []);
  const controller = new AbortController();
  controller.abort();
  const stopped = setup({ commands: cfCommand, commandsOnTerminal: false, signal: controller.signal });
  assert.deepEqual(await stopped.sources.lookup(CF, 'cloudflare'), notSet(CF));
  assert.equal(stopped.runner.calls.length, 0);
  assert.equal(stopped.terminal.entered, 0);
});

test('beforeStore is called once, before the first read of the store, also when that read fails', { timeout: 10000 }, async () => {
  for (const readResult of [undefined, { error: LOCKED }]) {
    const order = [];
    const s = setup({
      items: { [CF]: VALUES[2] }, readResult, ask: false, beforeStore: () => order.push('beforeStore'),
    });
    const read = s.vault.read;
    s.vault.read = (type, name) => {
      order.push(`read ${name}`);
      return read(type, name);
    };
    await Promise.all([s.sources.lookup(CF, 'cloudflare'), s.sources.lookup(JIRA, 'jira')]);
    await s.sources.lookup('SENTRY_TOKEN', 'sentry');
    s.sources.clear();
    await s.sources.lookup(CF, 'cloudflare');
    assert.deepEqual(order, ['beforeStore', `read ${CF}`, `read ${JIRA}`, 'read SENTRY_TOKEN', `read ${CF}`]);
  }
});

test('beforeStore is never called when the store is not read', { timeout: 10000 }, async () => {
  const controller = new AbortController();
  controller.abort();
  const cases = [
    { env: { [CF]: VALUES[0] } },
    { commands: cfCommand },
    { commands: cfCommand, exitCode: 3 },
    { commands: cfCommand, commandsOnTerminal: false },
    { signal: controller.signal, items: { [CF]: VALUES[2] } },
  ];
  for (const o of cases) {
    let called = 0;
    const s = setup({ ...o, beforeStore: () => { called += 1; } });
    await s.sources.lookup(CF, 'cloudflare');
    assert.equal(called, 0, JSON.stringify(Object.keys(o)));
    assert.deepEqual(s.vault.calls, []);
  }
});

test('without beforeStore the store is read as before', { timeout: 10000 }, async () => {
  const s = setup({ items: { [CF]: VALUES[2] } });
  assert.deepEqual(await s.sources.lookup(CF, 'cloudflare'), { value: VALUES[2], from: 'store' });
  assert.deepEqual(s.vault.calls, [['read', 'secret', CF]]);
});

test('without the terminal no value is in an error text, and beforeStore is given nothing', { timeout: 10000 }, async () => {
  const texts = [];
  const given = [];
  for (const o of [{ exitCode: 3 }, { out: '' }, { out: 'cf-from-cmd-2222\u0000' }]) {
    const s = setup({
      commands: cfCommand, commandsOnTerminal: false, ...o, beforeStore: (...args) => given.push(args),
    });
    texts.push((await s.sources.lookup(CF, 'cloudflare')).error);
  }
  const r = setup({ readResult: { error: DAMAGED }, beforeStore: (...args) => given.push(args) });
  texts.push((await r.sources.lookup(CF, 'cloudflare')).error);
  assert.equal(texts.length, 4);
  for (const text of texts) {
    assert.equal(typeof text, 'string');
    for (const value of VALUES) assert.ok(!text.includes(value), `a value is in: ${text}`);
  }
  assert.deepEqual(given, [[]]);
});

test('a beforeStore that throws is called again before the next read: the store is never read before it ran to its end', { timeout: 10000 }, async () => {
  const order = [];
  let throws = true;
  const s = setup({
    items: { [CF]: VALUES[2], [JIRA]: 'jira-from-store-8888' },
    ask: false,
    beforeStore: () => {
      order.push('beforeStore');
      if (throws) throw new Error('the wait message could not be sent');
    },
  });
  const read = s.vault.read;
  s.vault.read = (type, name) => {
    order.push(`read ${name}`);
    return read(type, name);
  };
  await assert.rejects(s.sources.lookup(CF, 'cloudflare'), /could not be sent/);
  assert.deepEqual(order, ['beforeStore']);
  throws = false;
  assert.deepEqual(await s.sources.lookup(JIRA, 'jira'), { value: 'jira-from-store-8888', from: 'store' });
  await s.sources.lookup('SENTRY_TOKEN', 'sentry');
  assert.deepEqual(order, ['beforeStore', 'beforeStore', `read ${JIRA}`, 'read SENTRY_TOKEN']);
});

// origins: where each looked-up name has its value from, never the value.
const MARK = 'MARKER-value-9f3a';
const JIRA_USER = 'JIRA_USER_MARK';

test('origins: each source word, in the order of the first lookup, with a date only for the store', { timeout: 10000 }, async () => {
  const s = setup({
    env: { A_ENV: VALUES[0] },
    commands: { B_CMD: { command: ['op', 'read', 'x'] } },
    items: { C_STORE: VALUES[2] },
    answers: [VALUES[3]],
  });
  for (const name of ['A_ENV', 'B_CMD', 'C_STORE', 'D_TYPED']) await s.sources.lookup(name, 'shop');
  assert.deepEqual(await s.sources.origins(), [
    { name: 'A_ENV', source: 'env', since: null },
    { name: 'B_CMD', source: 'command', since: null },
    { name: 'C_STORE', source: 'store', since: '2026-12-01' },
    { name: 'D_TYPED', source: 'typed', since: null },
  ]);
});

test('origins: a typed value remembered afterwards has the date of the write, one not remembered has none', { timeout: 10000 }, async () => {
  const s = setup({ answers: [VALUES[3], VALUES[4]], now: () => new Date('2026-12-10T08:00:00Z') });
  await s.sources.lookup(CF, 'cloudflare');
  await s.sources.lookup(JIRA, 'jira');
  await s.sources.remember([CF]);
  assert.deepEqual(await s.sources.origins(), [
    { name: CF, source: 'typed', since: '2026-12-10T08:00:00.000Z' },
    { name: JIRA, source: 'typed', since: null },
  ]);
});

test('origins: a write that failed leaves a typed value without a date, and the clock is not read', { timeout: 10000 }, async () => {
  const s = setup({
    answers: [VALUES[3]], writeResult: { error: LOCKED }, now: () => { throw new Error('the clock is read'); },
  });
  await s.sources.lookup(CF, 'cloudflare');
  await s.sources.remember([CF]);
  assert.deepEqual(await s.sources.origins(), [{ name: CF, source: 'typed', since: null }]);
});

test('origins: the default clock gives a date of now for a remembered value', { timeout: 10000 }, async () => {
  const s = setup({ answers: [VALUES[3]] });
  await s.sources.lookup(CF, 'cloudflare');
  await s.sources.remember([CF]);
  const [one] = await s.sources.origins();
  assert.ok(Math.abs(Date.now() - Date.parse(one.since)) < 60000);
});

test('origins: a store item without a written text has no date; errors, empty answers and throws are left out', { timeout: 10000 }, async () => {
  const s = setup({ readResult: { value: VALUES[2] } });
  await s.sources.lookup(CF, 'cloudflare');
  assert.deepEqual(await s.sources.origins(), [{ name: CF, source: 'store', since: null }]);
  const e = setup({ ask: false });
  await e.sources.lookup(CF, 'cloudflare');
  assert.deepEqual(await e.sources.origins(), []);
  const t = setup();
  t.vault.read = async () => { throw new Error('boom'); };
  const failed = t.sources.lookup(CF, 'cloudflare').catch(() => 'threw');
  assert.equal(await failed, 'threw');
  assert.deepEqual(await t.sources.origins(), []);
});

test('origins: a reconnect that finds the name in the store now gives the store, and clear empties it', { timeout: 10000 }, async () => {
  const first = setup({ env: { [CF]: VALUES[0] } });
  await first.sources.lookup(CF, 'cloudflare');
  assert.deepEqual(await first.sources.origins(), [{ name: CF, source: 'env', since: null }]);
  const items = { [CF]: VALUES[2] };
  const terminal = fakeTerminal([], { canAsk: false });
  const fresh = secretSources({
    held: new Map(), commands: {}, commandEnv: COMMAND_ENV, vault: fakeVault(terminal, items), terminal, ask: false, say: () => {},
  });
  await fresh.lookup(CF, 'cloudflare');
  assert.deepEqual(await fresh.origins(), [{ name: CF, source: 'store', since: '2026-12-01' }]);
  fresh.clear();
  assert.deepEqual(await fresh.origins(), []);
});

test('origins: it starts nothing: no question, no command, no store read; and no value, file or user is in it', { timeout: 10000 }, async () => {
  const s = setup({
    env: { A_ENV: `${MARK}-env` },
    commands: { B_CMD: { command: ['op', 'read', 'x'] } },
    items: { C_STORE: `${MARK}-store` },
    answers: [`${MARK}-typed`],
    out: `${MARK}-cmd\n`,
  });
  for (const name of ['A_ENV', 'B_CMD', 'C_STORE', 'D_TYPED']) await s.sources.lookup(name, 'shop');
  await s.sources.remember(['D_TYPED']);
  const reads = s.vault.calls.length;
  const runs = s.runner.calls.length;
  const asked = s.terminal.asked.length;
  const out = await s.sources.origins();
  assert.equal(out.length, 4);
  assert.equal(JSON.stringify(out).includes(MARK), false);
  for (const one of out) assert.deepEqual(Object.keys(one), ['name', 'source', 'since']);
  assert.deepEqual([s.vault.calls.length, s.runner.calls.length, s.terminal.asked.length], [reads, runs, asked]);
  // A user name or a file that a kind names is never looked up, so it is never in the list.
  assert.equal(JSON.stringify(out).includes(JIRA_USER), false);
});

test('origins: a write that failed because a stop was asked says nothing and leaves the typed value without a date', { timeout: 10000 }, async () => {
  const controller = new AbortController();
  const s = setup({
    signal: controller.signal,
    answers: [VALUES[3]],
    writeResult: () => {
      controller.abort();
      return { error: LOCKED };
    },
  });
  await s.sources.lookup(CF, 'cloudflare');
  await s.sources.remember([CF]);
  assert.deepEqual(s.said, []);
  assert.deepEqual(await s.sources.origins(), [{ name: CF, source: 'typed', since: null }]);
});

test('origins: names in skip are left out (a users variable), and a lookup that still runs is not waited for', { timeout: 10000 }, async () => {
  const s = setup({ env: { [JIRA_USER]: 'someone', [CF]: VALUES[0] } });
  await s.sources.lookup(JIRA_USER, 'jira');
  await s.sources.lookup(CF, 'cloudflare');
  assert.deepEqual(s.sources.origins(), [
    { name: JIRA_USER, source: 'env', since: null },
    { name: CF, source: 'env', since: null },
  ]);
  assert.deepEqual(s.sources.origins([JIRA_USER]), [{ name: CF, source: 'env', since: null }]);
  assert.deepEqual(s.sources.origins(new Set([JIRA_USER, CF])), []);
  // A question that is not answered yet: not listed, and origins returns at once.
  const slow = setup({ answers: [VALUES[3]] });
  const pending = slow.sources.lookup('SLOW_TOKEN', 'shop');
  assert.deepEqual(slow.sources.origins(), []);
  await pending;
  assert.deepEqual(slow.sources.origins(), [{ name: 'SLOW_TOKEN', source: 'typed', since: null }]);
});
