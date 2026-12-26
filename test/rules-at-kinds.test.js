// The ruleAt of a call entry (src/rules/rules-id.js ruleAtOf) from the marked decision of each kind, as tools.js makes it:
// allow[N] and block[N] are the index in the target's own lists, also for local, which decides on its usable rules only.
import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { marked } from '../src/rules/allowlist.js';
import { kindByKey } from '../src/kinds/index.js';
import { ruleAtOf } from '../src/rules/rules-id.js';
import { tempDir } from './temp.js';

let base;
let env;

before(() => {
  base = fs.realpathSync(tempDir('ks-rat-'));
  fs.mkdirSync(path.join(base, 'work'));
  fs.mkdirSync(path.join(base, 'st'));
  env = { KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg'), HOME: path.join(base, 'home') };
});

after(() => fs.rmSync(base, { recursive: true, force: true }));

// The ruleAt of a call on a target of a kind, and the decision, without its trace, the same as unmarked.
function ruleAt(kind, target, input) {
  const decide = () => kindByKey(kind).decide(target, input, env);
  const decision = marked(decide);
  const { trace, ...rest } = decision;
  assert.deepEqual(rest, decide(), 'marking changes no decision');
  return ruleAtOf(decision, target.allow);
}

test('ssh: allow[N], block[N], none, check allow[N], check, reader and any', () => {
  const target = { kind: 'ssh', name: 'web1', allow: ['uptime', 'ls *'], block: ['ls /root'] };
  assert.equal(ruleAt('ssh', target, 'ls x'), 'allow[1]');
  // A wildcard never takes a flag: no rule matches.
  assert.equal(ruleAt('ssh', target, 'ls -la'), 'none');
  assert.equal(ruleAt('ssh', target, 'ls /root'), 'block[0]');
  assert.equal(ruleAt('ssh', target, 'df -h'), 'none');
  assert.equal(ruleAt('ssh', target, 'ls a$b'), 'check allow[1]');
  assert.equal(ruleAt('ssh', target, 'uptime\u0001'), 'reader');
  assert.equal(ruleAt('ssh', { ...target, allow: 'any' }, 'whoami'), 'any');
  // A target that is not usable as it is: refused before the rules, with no trace.
  assert.equal(ruleAt('ssh', { ...target, allow: 'any', jumps: [{ host: 'b' }] }, 'whoami'), 'check');
});

test('local: the index in allow, not in the usable rules; programs; reader', () => {
  const target = {
    kind: 'local', name: 'infra', cwd: path.join(base, 'work'), allow: ['* --version', 'make plan', 'git status'], protected: [], paths: ['.'], listedPrograms: ['cat'],
  };
  assert.equal(ruleAt('local', target, 'git status'), 'allow[2]');
  assert.equal(ruleAt('local', target, 'cat x'), 'programs');
  assert.equal(ruleAt('local', target, 'make plan\u0001'), 'reader');
  assert.equal(ruleAt('local', target, 'make apply'), 'none');
});

test('mcp: reader, block[N], check for a fixed argument, none for an empty list or no rule, allow[N]', () => {
  const target = {
    kind: 'mcp',
    name: 'jm',
    allow: ['get_issue', { tool: 'add_comment', arguments: { issue_key: 'regex(SHOP-[0-9]+)' } }],
    block: [{ tool: 'add_comment', arguments: { issue_key: 'SHOP-9' } }],
    arguments: { project: 'SHOP' },
  };
  assert.equal(ruleAt('mcp', target, { tool: 'add_comment', arguments: { issue_key: 'SHOP-1' } }), 'allow[1]');
  assert.equal(ruleAt('mcp', target, { tool: 'add_comment', arguments: { issue_key: 'SHOP-9' } }), 'block[0]');
  assert.equal(ruleAt('mcp', target, { tool: 'get_issue', arguments: { project: 'OTHER' } }), 'check');
  assert.equal(ruleAt('mcp', target, { tool: 'delete_issue' }), 'none');
  assert.equal(ruleAt('mcp', { ...target, allow: [] }, { tool: 'get_issue' }), 'none');
  assert.equal(ruleAt('mcp', target, 'not an object'), 'reader');
});

test('the readers of kafka, mongodb, redis, kubernetes, http and the services on http: reader', () => {
  assert.equal(ruleAt('kafka', { kind: 'kafka', name: 'k', allow: ['topics --list'] }, 'topics\u0001'), 'reader');
  assert.equal(ruleAt('mongodb', { kind: 'mongodb', name: 'm', allow: ['find orders'] }, 'not a command'), 'reader');
  assert.equal(ruleAt('redis', { kind: 'redis', name: 'r', allow: ['GET *'] }, 'GET x\u0001'), 'reader');
  // A character that the reader takes and the check of the rule refuses.
  assert.equal(ruleAt('redis', { kind: 'redis', name: 'r', allow: ['GET *'] }, 'GET "x'), 'check allow[0]');
  assert.equal(ruleAt('kubernetes', { kind: 'kubernetes', name: 'c', allow: ['get ...'] }, 'get pods'), 'reader');
  assert.equal(ruleAt('kubernetes', { kind: 'kubernetes', name: 'c', allow: ['get ...'] }, ['get', 'pods']), 'allow[0]');
  for (const kind of ['http', 'elasticsearch', 'rabbitmq']) {
    assert.equal(ruleAt(kind, { kind, name: 'h', allow: ['GET /x'] }, { method: 'GET', path: 'no-slash' }), 'reader', kind);
  }
  assert.equal(ruleAt('postgres', { kind: 'postgres', name: 'p', allow: ['select 1'] }, 'select 1'), 'allow[0]');
});
