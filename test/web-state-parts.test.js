import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {
  CELL_MAX, countsLine, listenerLine, logLine, projectLine, recordLine, rememberedLine, secretsLine, targetLine,
} from '../src/web/lines.js';
import { spawnSync } from 'node:child_process';
import { readProjects } from '../src/interactive/data.js';
import { listenDir } from '../src/paths.js';
import { newToken, tokenPath } from '../src/token.js';
import { itemsOf, secretsLineOf } from '../src/web/project-lines.js';
import { sessionForwards, tokenDates } from '../src/web/read.js';
import {
  MAX_NAMES, MAX_RUNNING, NO_RULE_SHORTS, countCall, countsOf, feedTally, newCounts, newTally, ruleOf,
} from '../src/web/tally.js';
import { tempDir } from './temp.js';

// The parts of the state of the web page that its own tests do not reach with real files.

test('the command of a log line is whole up to 3,500 characters; a longer one is cut at a character and says so', () => {
  assert.equal(CELL_MAX, 3500);
  const cells = (command) => ({
    time: '14:00:00', date: '2026-12-15', kind: 'ssh', name: 'web1', target: 'web1', status: 'ok', duration: '0.1s', command,
  });
  const line = (command) => logLine({
    project: 'p', at: '1:1:1', ms: 1, cells: cells(command),
  });
  for (const command of ['', 'uptime', 'x'.repeat(300), 'x'.repeat(301), 'x'.repeat(CELL_MAX)]) {
    assert.equal(line(command).command, command);
    assert.equal(line(command).cut, false);
  }
  const over = line('x'.repeat(CELL_MAX + 1));
  assert.equal(over.command, `${'x'.repeat(CELL_MAX - 1)}…`);
  assert.equal(over.cut, true);
  // A character of two code units that would be split by the cut is left out whole; one that ends before it stays.
  const split = line(`${'x'.repeat(CELL_MAX - 2)}😀tail`);
  assert.equal(split.command, `${'x'.repeat(CELL_MAX - 2)}…`);
  assert.equal(split.cut, true);
  const before = line(`${'x'.repeat(CELL_MAX - 3)}😀tail`);
  assert.equal(before.command, `${'x'.repeat(CELL_MAX - 3)}😀…`);
  assert.equal(before.command.length, CELL_MAX);
  for (const one of [over, split, before]) assert.ok(!/[\ud800-\udbff]…$/.test(one.command) && !/[\ud800-\udbff]$/.test(one.command));
  // The whole record holds up to 32 KiB, and cuts there as before.
  const record = recordLine({
    project: 'p', at: '1:1:1', cells: cells('y'.repeat(40000)), entry: {},
  });
  assert.equal(record.command.length, 32 * 1024);
  assert.equal(record.cut, true);
  assert.equal(recordLine({
    project: 'p', at: '1:1:1', cells: cells('y'.repeat(27000)), entry: {},
  }).command.length, 27000);
});

test('the json of a target line: a tree built value by value, texts, numbers, booleans and lists of texts, anything else [hidden], and capped', () => {
  const json = (tree) => targetLine({ project: 'p', kind: 'ssh', name: 'n', fields: [], rules: null, json: tree }).json;
  assert.equal(json(undefined), null);
  assert.equal(json('text'), null);
  assert.equal(json(['a']), null);
  assert.equal(json(null), null);
  const odd = {
    name: 'web1', port: 5, ratio: 1.5, big: Infinity, off: false, none: null, undef: undefined, list: ['a', 5, 'b', null], fn: () => 1, nested: { deeper: { x: 'y' } }, [`k${'x'.repeat(300)}`]: 'long',
  };
  assert.deepEqual(json(odd), {
    name: 'web1', port: 5, ratio: 1.5, big: '[hidden]', off: false, none: '[hidden]', undef: '[hidden]', list: ['a', 'b'], fn: '[hidden]', nested: { deeper: { x: 'y' } }, [`k${'x'.repeat(198)}…`]: 'long',
  });
  // A key that is __proto__ is a key of the tree, not its prototype.
  const proto = json(JSON.parse('{"__proto__":{"host":"[hidden]"},"name":"n"}'));
  assert.deepEqual(Object.keys(proto), ['__proto__', 'name']);
  assert.equal(Object.getPrototypeOf(proto), Object.prototype);
  // Caps: the text of a rule or a value to 32 KiB, at most 1,000 items of a list, 1,000 keys in all, 6 levels.
  const huge = json({ a: 'x'.repeat(40000), rules: Array.from({ length: 1500 }, () => 'r') });
  assert.equal(huge.a.length, 32 * 1024);
  assert.ok(huge.a.endsWith('…'));
  assert.equal(huge.rules.length, 1000);
  assert.equal(Object.keys(json(Object.fromEntries(Array.from({ length: 3000 }, (_, i) => [`k${i}`, { a: { b: 1 } }])))).length, 1000);
  let deep = 'end';
  for (let i = 0; i < 20; i += 1) deep = { a: deep };
  assert.ok(!JSON.stringify(json({ deep })).includes('end'));
  assert.ok(JSON.stringify(json({ deep })).includes('[hidden]'));
});

test('the lines take only values of the right type, by name', () => {
  assert.deepEqual(projectLine({
    project: 'shop', word: 5, own: 'yes', error: null, startedAt: {}, calls: -1, lastCall: null, more: 1.5, targets: [{ kind: 'ssh', name: 'web1', host: 'x' }], forwards: ['a', 7, null], extra: 'x',
  }), {
    t: 'project', project: 'shop', word: null, own: false, error: null, startedAt: null, calls: 0, lastCall: null, more: 0, targets: [{ kind: 'ssh', name: 'web1' }], forwards: ['a'],
  });
  assert.deepEqual(projectLine({ project: 'p', targets: [], forwards: 'none' }).forwards, []);
  assert.deepEqual(targetLine({
    project: 'p', kind: 'ssh', name: 'n', fields: [{ name: 'a', value: 'b', host: 'x' }], rules: { allow: ['x', 5], block: [], extra: 1 },
  }), {
    t: 'target', project: 'p', kind: 'ssh', name: 'n', description: null, state: null, since: null, otherRules: false, running: 0, fields: [{ name: 'a', value: 'b' }], rules: { allow: ['x'], block: [] }, json: null,
  });
  assert.deepEqual(countsLine({
    project: 'p', kind: 'ssh', name: 'n', hours: [[1.5, 'a', 2]], minutes: [], rules: [['allow', 1, 0]],
  }), {
    t: 'counts', project: 'p', kind: 'ssh', name: 'n', hours: [{ at: null, allowed: 0, denied: 2 }], minutes: [], rules: [{ rule: 'allow', allowed: 1, denied: 0 }],
  });
  assert.deepEqual(secretsLine({ project: 'p', items: [{ name: 'A', usedBy: [{ kind: 'ssh', name: 'w', host: 'x' }], value: 'x' }] }).items, [{
    name: 'A', source: null, since: null, state: null, usedBy: [{ kind: 'ssh', name: 'w' }],
  }]);
  assert.deepEqual(rememberedLine({ items: [{ name: 'A', since: '2026-01-01', value: 'x' }] }), { t: 'remembered', items: [{ name: 'A', since: '2026-01-01' }] });
  assert.deepEqual(listenerLine({ record: null, token: null }), { t: 'listener', on: false });
});

test('the tally: a line without a ts, a running call of another start, and at most MAX_RUNNING calls', () => {
  const tally = newTally();
  feedTally(tally, { event: 'target_up', kind: 'ssh', target: 'web1' }, 'ssh');
  assert.deepEqual(tally.states.get('ssh:web1'), { state: 'up', at: null, reconnect: false });
  for (let i = 0; i < MAX_RUNNING + 5; i += 1) feedTally(tally, { event: 'call_start', target: 'web1', callId: `c${i}` }, 'ssh');
  assert.equal(tally.running.size, MAX_RUNNING);
  feedTally(tally, { event: 'call_start', callId: 'x' }, 'ssh');
  feedTally(tally, { event: 'list', callId: 'c1' }, null);
  assert.equal(tally.running.size, MAX_RUNNING);
  feedTally(tally, { event: 'call', callId: 'c1' }, 'ssh');
  assert.equal(tally.running.size, MAX_RUNNING - 1);
  feedTally(tally, { event: 'session_start' }, null);
  assert.equal(tally.running.size, 0);
});

test('ruleOf: the rule of each call', () => {
  const rules = { allow: ['uptime', 'jira_add_comment {"issue_key":"regex(SHOP-[0-9]+)"}'], block: ['rm *'] };
  assert.equal(ruleOf({ rule: 'uptime' }, rules, false), 'allow[0]');
  assert.equal(ruleOf({ rule: { tool: 'jira_add_comment', arguments: { issue_key: 'regex(SHOP-[0-9]+)' } } }, rules, false), 'allow[1]');
  assert.equal(ruleOf({ rule: 5 }, rules, false), 'allow');
  assert.equal(ruleOf({ rule: 'uptime' }, null, false), 'allow');
  assert.equal(ruleOf({ rule: 'uptime' }, rules, true), 'allow');
  assert.equal(ruleOf({ rule: 'review' }, rules, false), 'reviewer');
  const blocked = { decision: 'refused', short: 'blocked', reason: 'blocked by block[0]: rm *' };
  assert.equal(ruleOf(blocked, rules, false), 'block[0]');
  assert.equal(ruleOf(blocked, rules, true), 'block');
  assert.equal(ruleOf(blocked, null, false), 'block');
  assert.equal(ruleOf({ ...blocked, reason: 5 }, rules, false), 'block');
  assert.equal(ruleOf({ decision: 'refused', short: 'review limit reached' }, rules, false), 'reviewer');
  assert.equal(ruleOf({ decision: 'refused', short: 5 }, rules, false), 'built-in');
  assert.equal(ruleOf({ decision: 'refused', short: 'option set by ksproxy' }, rules, false), 'built-in');
  // No rule of the file allowed the call, or the list is empty: no-rule, whatever the rules of the file are.
  assert.equal(ruleOf({ decision: 'refused', short: 'not on allowlist' }, rules, false), 'no-rule');
  assert.equal(ruleOf({ decision: 'refused', short: 'allowlist is empty' }, null, true), 'no-rule');
});

test('ruleOf: a newer line by its ruleAt; at the index of the file when its version is that of the file, else by the text in the history', () => {
  const rules = { allow: ['uptime', 'ls *'], block: ['rm *', 'reboot'] };
  const version = 'aaaaaaaaaaaaaaaa';
  const older = 'bbbbbbbbbbbbbbbb';
  // The rules of the older version, as the history has them: ls * was allow[0] and reboot block[0] then.
  const history = { [older]: { allow: ['ls *', 'uptime', 'gone'], block: ['reboot'] } };
  const textOf = (entry) => {
    const place = /^(allow|block)\[(\d+)\]$/.exec(entry.ruleAt);
    return history[entry.rulesVersion]?.[place[1]][Number(place[2])] ?? null;
  };
  const options = { version, textOf };
  const allowed = (ruleAt, rulesVersion = version) => ({ decision: 'allowed', ruleAt, rulesVersion });
  assert.equal(ruleOf(allowed('allow[1]'), rules, false, options), 'allow[1]');
  // Another version: the rule of the file with the same text, or allow when the file has no such rule.
  assert.equal(ruleOf(allowed('allow[0]', older), rules, false, options), 'allow[1]');
  assert.equal(ruleOf(allowed('allow[2]', older), rules, false, options), 'allow');
  assert.equal(ruleOf(allowed('allow[0]', 'cccccccccccccccc'), rules, false, options), 'allow');
  // The session runs other rules than the file: the text is not looked for.
  assert.equal(ruleOf(allowed('allow[0]', older), rules, true, options), 'allow');
  // The same version but an index past the list of the file (a line that is not what it says): allow.
  assert.equal(ruleOf(allowed('allow[5]'), rules, false, options), 'allow');
  assert.equal(ruleOf(allowed('allow[1]'), null, false, options), 'allow');
  assert.equal(ruleOf(allowed('allow[1]'), rules, false), 'allow', 'no version and no history given');
  for (const form of ['any', 'programs']) assert.equal(ruleOf(allowed(form), rules, false, options), 'allow');
  assert.equal(ruleOf(allowed('review'), rules, false, options), 'reviewer');
  // A refusal of a block rule: by its ruleAt first.
  const blocked = (ruleAt, rulesVersion = version) => ({
    decision: 'refused', short: 'blocked', reason: 'blocked for this target by the rule block[0]: rm *', ruleAt, rulesVersion,
  });
  assert.equal(ruleOf(blocked('block[1]'), rules, false, options), 'block[1]');
  assert.equal(ruleOf(blocked('block[0]', older), rules, false, options), 'block[1]');
  assert.equal(ruleOf(blocked('block[0]'), null, false, options), 'block');
  // A blocked line without a block ruleAt is read by its reason, as a line of 0.19.1.
  assert.equal(ruleOf(blocked('none'), rules, false, options), 'block[0]');
  // Every other refusal by its short, as before: ruleAt does not change it.
  assert.equal(ruleOf({ decision: 'refused', short: 'not on allowlist', ruleAt: 'none' }, rules, false, options), 'no-rule');
  assert.equal(ruleOf({ decision: 'refused', short: 'review not available', ruleAt: 'none' }, rules, false, options), 'reviewer');
  assert.equal(ruleOf({ decision: 'refused', short: 'unsafe "=" word', ruleAt: 'check allow[0]' }, rules, false, options), 'built-in');
  assert.equal(ruleOf({ decision: 'refused', short: 'target down', ruleAt: 'allow[0]' }, rules, false, options), 'built-in');
});

test('sessionForwards: none, no file, the same stamp, a broken file, and a list', () => {
  const dir = tempDir('ks-web-parts-');
  const file = path.join(dir, 'session.json');
  assert.equal(sessionForwards(file, null), null);
  fs.mkdirSync(file);
  assert.equal(sessionForwards(file, null), null);
  fs.rmdirSync(file);
  fs.writeFileSync(file, '{ broken');
  const broken = sessionForwards(file, null);
  assert.deepEqual([...broken.states], []);
  assert.equal(sessionForwards(file, broken), broken);
  fs.writeFileSync(file, JSON.stringify({ forwards: [{ name: 'a', state: 'up' }, { name: 'b' }, 'c', { name: 'd', state: '<b>x' }] }));
  assert.deepEqual([...sessionForwards(file, broken).states], [['a', 'up'], ['b', 'down'], ['d', 'down']]);
  fs.writeFileSync(file, '[]');
  assert.deepEqual([...sessionForwards(file, null).states], []);
});

test('the hour of a call is its own local hour, also in the hour that the clock goes back', () => {
  const saved = process.env.TZ;
  process.env.TZ = 'America/New_York';
  try {
    const counts = newCounts();
    // 01:30 summer time, then 01:30 winter time, on the night the clock goes back.
    const first = Date.parse('2026-11-01T05:30:00Z');
    const second = Date.parse('2026-11-01T06:30:00Z');
    const now = Date.parse('2026-11-01T07:00:00Z');
    countCall(counts, { ms: first, allowed: true, rule: 'allow' }, now);
    countCall(counts, { ms: second, allowed: false, rule: 'allow' }, now);
    assert.deepEqual(countsOf(counts, now).hours, [
      [Date.parse('2026-11-01T05:00:00Z'), 1, 0],
      [Date.parse('2026-11-01T06:00:00Z'), 0, 1],
    ]);
  } finally {
    if (saved === undefined) delete process.env.TZ;
    else process.env.TZ = saved;
  }
});

test('the tally keeps at most MAX_NAMES targets, secrets and open ports, and a missing secret only from the exact text', () => {
  const tally = newTally();
  for (let i = 0; i < MAX_NAMES + 5; i += 1) {
    feedTally(tally, { event: 'target_skipped', kind: 'ssh', target: `t${i}`, message: 'PG_PASS is not set' }, null);
    feedTally(tally, { event: 'target_up', kind: 'fwd', target: `p${i}` }, null);
    feedTally(tally, { event: 'target_warn', kind: 'fwd', target: `p${i}`, message: 'port 1 is open to every program on this machine' }, null);
  }
  assert.equal(tally.states.size, MAX_NAMES);
  assert.equal(tally.missing.size, MAX_NAMES);
  assert.equal(tally.open.size, MAX_NAMES);
  feedTally(tally, { event: 'target_skipped', kind: 'ssh', target: 't0', message: 'PG_USER is not set' }, null);
  assert.equal(tally.missing.get('ssh:t0'), 'PG_USER');
  const other = newTally();
  feedTally(other, { event: 'target_skipped', kind: 'ssh', target: 'a', message: 'it said PG_PASS is not set here' }, null);
  feedTally(other, { event: 'target_skipped', kind: 'ssh', target: 'b', message: 'PG_PASS is not set, or so' }, null);
  feedTally(other, { event: 'target_warn', kind: 'ssh', target: 'c', message: 'note: review is off: KEY is not set' }, null);
  assert.equal(other.missing.size, 0);
});

test('a missing secret is also read from the ssh login that tried the key alone, and only from its exact end', () => {
  const tally = newTally();
  const skip = (target, message) => feedTally(tally, { event: 'target_skipped', kind: 'ssh', target, message }, null);
  skip('a', 'ssh exited with code 255; the key alone was tried: SSH_PASS is not set');
  skip('b', 'the key alone was tried: SSH_PASS is not set');
  skip('c', 'ssh exited with code 255; the key alone was tried: SSH_PASS is not set and so on');
  skip('d', 'ssh exited with code 255; the key alone was tried: SSH_PASS is not set\nNEXT is not set');
  skip('e', 'ssh exited with code 255\nlater; the key alone was tried: SSH_PASS is not set');
  skip('f', 'ssh exited; the key was tried: SSH_PASS is not set');
  skip('g', 'ssh exited; the key alone was tried: two words is not set');
  skip('h', 'PLAIN is not set');
  assert.deepEqual([...tally.missing], [['ssh:a', 'SSH_PASS'], ['ssh:h', 'PLAIN']]);
});

test('the secrets of a project name the saved passwords of service tunnels, routes of port forwards and new clusters, by kind and name only', () => {
  const root = tempDir('ks-web-routes-');
  const kubeconfig = path.join(root, 'HOSTFILE-kube.yaml');
  fs.writeFileSync(kubeconfig, 'apiVersion: v1\n');
  fs.writeFileSync(path.join(root, 'HOSTFILE-other.yaml'), 'apiVersion: v1\n');
  const configDir = path.join(root, 'config');
  fs.mkdirSync(configDir);
  fs.writeFileSync(path.join(configDir, 'inventory.json'), JSON.stringify({
    portforwards: {
      ssh: [
        { name: 'pg', to: 'db1.example.com:5432', host: 'bastion-host-1', passwordEnv: 'PF_PW' },
        {
          name: 'adm', to: 'adm.example.com:80', host: 'bastion-host-1', passwordEnv: 'PF_PW', localPort: 18461,
        },
      ],
      kubernetes: [{
        name: 'rep',
        kubeconfig,
        tunnel: {
          host: 'tunnel-host', localPort: 18462, remote: '127.0.0.1:6443', passwordEnv: 'CL_PW',
        },
        to: 'rep.rep.svc:8080',
        localPort: 18463,
      }, {
        name: 'plain', kubeconfig: path.join(root, 'HOSTFILE-other.yaml'), to: 'rep.rep.svc:8081',
      }],
    },
    postgres: [{
      name: 'bdb', portforward: 'pg', database: 'b', user: 'u', passwordEnv: 'DB_PW', allow: ['select ...'],
    }],
    elasticsearch: [{
      name: 'es', url: 'http://es.internal.example.com:9200', userEnv: 'ES_U', passwordEnv: 'ES_PW', allow: ['GET /_cat/...'], tunnel: { host: 'tunnel-host-3', passwordEnv: 'TUN_PW' },
    }],
  }));
  const { projects } = readProjects({ KSPROXY_CONFIG_DIR: configDir, KSPROXY_STATE_DIR: path.join(root, 'st') });
  assert.equal(projects[0].error, null);
  const watched = { name: null, project: projects[0], items: itemsOf(projects[0]), tally: newTally() };
  const line = secretsLineOf(watched, false, undefined);
  const byName = Object.fromEntries(line.items.map((item) => [item.name, item.usedBy]));
  assert.deepEqual(byName.TUN_PW, [{ kind: 'es', name: 'es' }]);
  assert.deepEqual(byName.PF_PW, [{ kind: 'pg', name: 'bdb' }, { kind: 'fwd', name: 'pg' }, { kind: 'fwd', name: 'adm' }]);
  assert.deepEqual(byName.CL_PW, [{ kind: 'fwd', name: 'rep' }]);
  assert.equal(byName.ES_U, undefined, 'a user name variable is no secret');
  assert.deepEqual(byName.DB_PW, [{ kind: 'pg', name: 'bdb' }]);
  assert.ok(!JSON.stringify(line).includes('bastion') && !JSON.stringify(line).includes('tunnel-host') && !JSON.stringify(line).includes('HOSTFILE'));
  // A project whose file is not valid has no inventory: no name from a route.
  const broken = { ...watched, project: { ...projects[0], error: 'x' } };
  assert.deepEqual(secretsLineOf(broken, false, undefined).items.map((item) => item.name), ['DB_PW', 'ES_PW']);
});

test('tokenDates: none, a token, and a named pipe or a large file in its place without a wait', () => {
  const root = tempDir('ks-web-token-');
  const env = { KSPROXY_STATE_DIR: root };
  assert.deepEqual(tokenDates(env), { state: 'none', created: null, expires: null });
  newToken(env);
  const { created, expires } = JSON.parse(fs.readFileSync(tokenPath(env), 'utf8'));
  assert.deepEqual(tokenDates(env), { state: 'ok', created, expires });
  fs.writeFileSync(tokenPath(env), 'x'.repeat(100000));
  assert.deepEqual(tokenDates(env), { state: 'unreadable', created: null, expires: null });
  fs.rmSync(tokenPath(env));
  fs.mkdirSync(listenDir(env), { recursive: true });
  if (spawnSync('mkfifo', [tokenPath(env)]).status !== 0) return;
  assert.deepEqual(tokenDates(env), { state: 'unreadable', created: null, expires: null });
});

test('pathsLine takes node and bin field by field, and clips or nulls what is no text', async () => {
  const { pathsLine } = await import('../src/web/lines.js');
  assert.deepEqual(pathsLine({ node: '/opt/node/bin/node', bin: '/opt/ksproxy/bin/ksproxy.js', host: 'x' }), { t: 'paths', node: '/opt/node/bin/node', bin: '/opt/ksproxy/bin/ksproxy.js' });
  assert.deepEqual(pathsLine({ node: 1, bin: null }), { t: 'paths', node: null, bin: null });
});

// The refusals that say "no rule allows it" are the two shorts of NO_RULE_SHORTS; every other refusal of a decision that no
// rule matched would be counted as a check of ksproxy. Read the sources: an unmatched refusal with another short has to be
// looked at (it is no rule either, or it is a check) before it is known here.
test('every unmatched refusal of the allowlist has a short that ruleOf knows', () => {
  const root = new URL('../src/', import.meta.url);
  const known = new Map([['TOO_SLOW_SHORT', 'regex rule too slow'], ...NO_RULE_SHORTS.map((s) => [`'${s}'`, s])]);
  const text = fs.readFileSync(new URL('allowlist.js', root), 'utf8');
  const seen = [];
  for (let at = text.indexOf('unmatched: true'); at !== -1; at = text.indexOf('unmatched: true', at + 1)) {
    const start = text.lastIndexOf('return {', at);
    const found = [...text.slice(start, at).matchAll(/short: ([^,\n]+),/g)];
    assert.ok(found.length > 0, `no short before the unmatched at ${at}`);
    seen.push(found.at(-1)[1]);
  }
  assert.ok(seen.length >= 4, String(seen.length));
  for (const short of seen) assert.ok(known.has(short), `an unmatched refusal with the short ${short}: is it a rule or a check?`);
  // A too slow rule is a check of ksproxy (a time limit), so it stays built-in; the two shorts of the lists are no-rule.
  assert.equal(ruleOf({ decision: 'refused', short: known.get('TOO_SLOW_SHORT') }, null, false), 'built-in');
  for (const short of NO_RULE_SHORTS) assert.ok(seen.includes(`'${short}'`), short);
  // The other two files give these two shorts and no unmatched refusal of their own.
  for (const file of ['kinds/local/index.js', 'kinds/mcp/rules.js']) {
    const body = fs.readFileSync(new URL(file, root), 'utf8');
    assert.ok(!body.includes('unmatched: true'), file);
    assert.ok(NO_RULE_SHORTS.some((short) => body.includes(`'${short}'`)), file);
  }
});
