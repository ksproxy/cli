import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import redisKind from '../src/kinds/redis/index.js';
import { matchRule, withCaseGroups } from '../src/rules/allowlist.js';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import { regexRuleCase, regexRuleWord } from '../src/kinds/redis/words.js';
import { reviewRoute } from '../src/server/tools.js';
import { agentMdText } from '../src/cli/agent-md.js';
import { respServer } from './fixtures/resp-server.js';
import { steady } from './steady.js';

const ALLOW = ['GET *', 'MGET ...', 'HGETALL *', 'DEL *', 'CONFIG GET maxmemory', 'INFO ...'];

const one = (entry) => validateInventory({ redis: [{ name: 'c', host: 'cache.example.com', ...entry }] }).redis[0];
const fails = (entry, message) => assert.throws(() => one(entry), (err) => {
  assert.ok(err instanceof InventoryError, err.message);
  assert.equal(err.message, message);
  return true;
});
const target = (extra = {}) => ({
  kind: 'redis', name: 'cache', host: 'cache.example.com', port: 6379, tls: false, db: 0, userEnv: null, passwordEnv: null, description: '', allow: ALLOW, ...extra,
});
const decideRaw = (command, extra = {}) => redisKind.decide(target(extra), command);
const decide = (command, extra = {}) => steady(() => decideRaw(command, extra));
const blockedText = (n, rule) => `refused for this target by the rule block[${n}]: ${rule}`;
const isBlocked = (decision, reason) => {
  assert.deepEqual(decision, { allowed: false, blocked: true, reason, short: 'blocked' });
};
const SLOW = 'regex(GET .*.*.*.*.*.*.*.*.*.*.*.*x)';
const SLOW_KEY = 'a'.repeat(250);
const WORD_WARNING = (n, word) => `block[${n}]: this pattern writes "${word}", a command name, in small letters: a regex rule sees the command name in capitals (${word.toUpperCase()}), so this matches ${word} only as another word, such as a key`;
const STAR_WARNING = (n, word) => `block[${n}]: the star in "${word}" is a plain character here, so this rule matches only the word ${word}; write a regex(...) rule for every word that starts with ${word.slice(0, -1)}`;
const CASE_WARNING = (n) => `block[${n}]: this pattern writes the command name or the subcommand in small letters, but a regex rule sees them in capitals, so it never matches`;

let server;
before(async () => {
  server = await respServer((words) => (words[0] === 'GET' ? '$2\r\nok\r\n' : '+OK\r\n'));
});
after(async () => {
  await server.close();
});

test('block is a key of the kind: a missing list and [] give [], a list is copied, anything else is an error', () => {
  assert.deepEqual(one({}).block, []);
  assert.deepEqual(one({ block: [] }).block, []);
  const rules = ['DEL ...', 'regex(.*secret.*)'];
  const checked = one({ block: rules });
  assert.deepEqual(checked.block, rules);
  assert.notEqual(checked.block, rules);
  fails({ block: 'any' }, 'redis "c": block: must be a list of rules');
  fails({ block: 'GET' }, 'redis "c": block: must be a list of rules');
  fails({ block: ['GET ... x'] }, 'redis "c": block[0]: "..." must be the last word of the rule: GET ... x');
  fails({ block: ['GET *', 'regex((a)'] }, 'redis "c": block[1]: regex does not compile: Invalid regular expression: /(a/: Unterminated group');
  fails({ block: [5] }, 'redis "c": block[0]: a rule must be a string');
});

test('block wins over a matching rule, a rule that names a closed command, "any" and review: blocked, with no unmatched', () => {
  isBlocked(decide('GET user:1', { block: ['GET *'] }), blockedText(0, 'GET *'));
  isBlocked(decide('GET user:1', { block: ['INFO', 'regex(GET .*)'] }), blockedText(1, 'regex(GET .*)'));
  isBlocked(decide('GET user:1', { allow: 'any', block: ['GET ...'] }), blockedText(0, 'GET ...'));
  isBlocked(decide('GET user:1', { allow: ['...'], block: ['GET ...'] }), blockedText(0, 'GET ...'));
  // A rule that names a closed command opens it; block still wins.
  const naming = { allow: ['FLUSHDB', 'EVAL ...', 'CONFIG SET ...'], block: ['FLUSHDB', 'regex(EVAL .*)', 'CONFIG SET maxmemory 1'] };
  isBlocked(decide('FLUSHDB', naming), blockedText(0, 'FLUSHDB'));
  isBlocked(decide('eval "x" 0', naming), blockedText(1, 'regex(EVAL .*)'));
  isBlocked(decide('config set maxmemory 1', naming), blockedText(2, 'CONFIG SET maxmemory 1'));
  // Review is on: a command no rule allows goes to the reviewer, a blocked one never.
  const reviewed = decide('GET secret', { review: true, allow: ['HGETALL *'] });
  assert.equal(reviewed.unmatched, true);
  const blocked = decide('GET secret', { review: true, allow: ['HGETALL *'], block: ['GET secret'] });
  isBlocked(blocked, blockedText(0, 'GET secret'));
  assert.equal(reviewRoute('redis', blocked, true), null);
  assert.equal(reviewRoute('redis', reviewed, true) === null, false);
});

test('block is tried after the reader and before the characters, the fixed refusals and the allow rules', () => {
  const all = { allow: ['...'], block: ['regex(.*)'] };
  assert.equal(decide('', all).short, 'empty command');
  assert.equal(decide('GET a\u0001b', all).short, 'character U+0001 refused');
  assert.equal(decide('x '.repeat(65), all).short, 'too many words');
  for (const command of ['GET "x"', 'FLUSHDB', 'SYNC', 'CONFIG GET *', 'XREAD BLOCK 0 STREAMS s $', 'CLIENT REPLY OFF', 'GET k', '1bad']) {
    isBlocked(decide(command, all), blockedText(0, 'regex(.*)'));
  }
  // Without the block, the same commands get the text of the refusal of today.
  assert.equal(decide('FLUSHDB', { allow: ['...'] }).short, 'server-wide command');
  assert.equal(decide('GET "x"', { allow: ['...'] }).short, 'character """ refused');
});

test('a block rule written in small letters blocks as an allow rule written in small letters allows', () => {
  for (const rule of ['get *', 'Get *', 'gEt ...', 'get user:1']) {
    for (const command of ['GET user:1', 'get user:1', 'gEt user:1']) {
      isBlocked(decide(command, { block: [rule] }), blockedText(0, rule));
      assert.equal(decide(command, { allow: [rule] }).allowed, true, `${rule} as allow`);
    }
  }
  isBlocked(decide('config get maxmemory', { block: ['config get maxmemory'] }), blockedText(0, 'config get maxmemory'));
  isBlocked(decide('CONFIG GET maxmemory', { block: ['config get maxmemory'] }), blockedText(0, 'config get maxmemory'));
  isBlocked(decide('Config Get maxmemory', { block: ['CONFIG gEt ...'] }), blockedText(0, 'CONFIG gEt ...'));
  // Only the command name and the subcommand: another word is compared as written.
  assert.equal(decide('GET user:1', { block: ['get USER:1'] }).allowed, true);
  assert.equal(decide('GET USER:1', { block: ['get user:1'] }).allowed, true);
  isBlocked(decide('HGET USER:1 f', { allow: ['HGET ...'], block: ['hget USER:1 f'] }), blockedText(0, 'hget USER:1 f'));
  // DEBUG has subcommands that redis names, but the kind compares only the words of its own list: the second word is as written.
  const debug = { allow: ['DEBUG ...'], block: ['DEBUG SLEEP ...'] };
  assert.equal(decide('DEBUG sleep 0', debug).allowed, true);
  isBlocked(decide('DEBUG SLEEP 0', debug), blockedText(0, 'DEBUG SLEEP ...'));
  // The plain matcher is the matchRule of the base on the rule with its two words in capitals.
  assert.equal(matchRule(['GET', 'k'], 'GET *'), true);
});

test('a regex block rule sees the command in capitals: small letters in its plain start never match and get a warning', () => {
  // What happens: a pattern that writes the command name in small letters matches nothing, as an allow rule does.
  const rule = 'regex(get .*)';
  assert.equal(decide('get user:1', { block: [rule] }).allowed, true);
  assert.equal(decide('GET user:1', { block: [rule] }).allowed, true);
  assert.equal(decide('get user:1', { allow: [rule] }).allowed, false);
  isBlocked(decide('get user:1', { block: ['regex(GET .*)'] }), blockedText(0, 'regex(GET .*)'));
  isBlocked(decide('GET user:1', { block: ['regex([Gg][Ee][Tt] .*)'] }), blockedText(0, 'regex([Gg][Ee][Tt] .*)'));
  // Node.js 24 refuses this rule (caseGroupProblem), so its match is tested with that check off.
  const anyCase = (command) => withCaseGroups(() => decide(command, { allow: 'any', block: ['regex((?i:get) .*)'] }));
  isBlocked(anyCase('GET user:1'), blockedText(0, 'regex((?i:get) .*)'));
  assert.equal(anyCase('TTL user:1').allowed, true);
  // A word after the command is as written, so small letters there are fine.
  isBlocked(decide('GET user:1', { block: ['regex(GET user:[0-9]+)'] }), blockedText(0, 'regex(GET user:[0-9]+)'));
  const warn = (block) => redisKind.ruleWarnings(target({ allow: ['GET *'], block }));
  // Warning A: every top-level alternative must begin with a literal small letter a to z that is not optional.
  const dead = ['get .*', 'get', 'Get x', 'foo', 'config get .*', 'CONFIG get .*', 'Config GET .*', 'eval.*', 'flushdb|flushall', '^flushdb$', 'get\\s+secret.*',
    '(get|mget) .*', 'get ', 'get[a-z]* .*', 'ge?t .*', '(?:get) x', '(?<n>get) x', '^(get|^mget) x', '((get)) x', '(g[)]|get) x', '(get\\)|mget) x', 'get[|(]|set\\|x', 'get{2} x', 'get+ x', '(get|(mget|set)) x'];
  for (const text of dead) assert.deepEqual(warn([`regex(${text})`]), [CASE_WARNING(0)], text);
  // Not sure, or alive: one alternative can begin otherwise, the first letter is optional, a group is optional, or (?i: covers it.
  const alive = ['GET .*', 'GET', 'get|GET .*', '(?i:get) .*', 'g?et .*', 'g*et x', 'g{0,2}et x', '(get)? x', '(get)* x', '(get){0,2} x', '(?=get) .*', '(?!get) .*', '(get|.*) x', '(get|) x',
    '[gG]et x', '\\x67et x', '.*|get', 'GET\\S* .*', 'GET set', 'CONFIG GET .*', 'HGET get x', '()get', '[|(]get', '\\(get|x', '(g[)]|X)', '(?i:flushdb)', 'GET get'];
  for (const text of alive) {
    assert.deepEqual(warn([`regex(${text})`]).filter((w) => w.startsWith('block[0]: this pattern writes the command name')), [], text);
  }
  assert.deepEqual(warn(['regex(CLIENT list)']), [CASE_WARNING(0)]);
  assert.deepEqual(warn(['regex(OBJECT freq .*)']), [CASE_WARNING(0)]);
  assert.deepEqual(warn(['regex(.*get.*)']), [WORD_WARNING(0, 'get')]);
  // Warning B: the pattern writes a command name of the kind in small letters as a whole word, and warning A did not fire.
  assert.deepEqual(warn(['regex(.*flushdb.*)']), [WORD_WARNING(0, 'flushdb')]);
  assert.deepEqual(warn(['regex(GET .*eval_ro.*)']), [WORD_WARNING(0, 'eval_ro')]);
  assert.deepEqual(warn(['regex(.*restore-asking.*)']), [WORD_WARNING(0, 'restore-asking')]);
  assert.deepEqual(warn(['regex(.*\\bconfig .*)']), [WORD_WARNING(0, 'config')]);
  assert.deepEqual(warn(['regex(X (a|sync))']), [WORD_WARNING(0, 'sync')]);
  // Not B: capitals, mixed case, covered by (?i:, a part of a longer word, a common key pattern.
  for (const text of ['.*FLUSHDB.*', '.*Flushdb.*', '(?i:.*flushdb.*)', '.*flushdbs.*', '.*myflushdb.*', 'DEL session:.*', 'GET user:[0-9]+', 'HGET user:[a-z]+ name', '.*secret.*', 'GET [FLUSHDB]+', 'GET [flushdb]+', 'GET [^flushdb]\\]x', '.*(?si:flushdb).*', '.*(?mi:flushdb).*', '.*(?is:flushdb).*', '.*(?im-s:flushdb).*', '.*(?i-s:flushdb).*']) {
    assert.deepEqual(warn([`regex(${text})`]), [], text);
  }
  // The words of the kind's own lists that are also everyday key words: config, auth, select, save, wait, reset, watch, command, memory, object, module, function, script, debug, client, cluster.
  for (const word of ['config', 'auth', 'select', 'save', 'wait', 'reset', 'watch', 'command', 'memory', 'object', 'module', 'function', 'script', 'debug', 'client', 'cluster']) {
    assert.deepEqual(warn([`regex(GET .*:${word}:.*)`]), [WORD_WARNING(0, word)], word);
  }
  // The everyday commands (a short constant, used only for this warning) warn too; a command outside both lists does not.
  const common = ['get', 'set', 'del', 'mget', 'mset', 'keys', 'scan', 'type', 'info', 'expire', 'ttl', 'incr', 'decr', 'hget', 'hset', 'hgetall', 'hdel', 'lpush', 'rpush', 'lpop', 'rpop', 'lrange', 'sadd', 'srem', 'smembers', 'zadd', 'zrange', 'zrem', 'publish', 'subscribe', 'flushdb', 'flushall', 'eval', 'unlink', 'rename', 'exists', 'append', 'getdel', 'ping', 'echo', 'sort', 'time', 'dbsize'];
  for (const word of common) assert.deepEqual(warn([`regex(.*${word}.*)`]), [WORD_WARNING(0, word)], word);
  for (const word of ['strlen', 'persist', 'lindex']) assert.deepEqual(warn([`regex(.*${word}.*)`]), [], word);
  // A flags group that turns on i covers the pattern, so the command name matches: no warning. (?-i: alone does not turn it on.
  isBlocked(withCaseGroups(() => decide('FLUSHDB', { allow: 'any', block: ['regex(.*(?si:flushdb).*)'] })), blockedText(0, 'regex(.*(?si:flushdb).*)'));
  assert.deepEqual(warn(['regex(.*(?-i:flushdb).*)']), [WORD_WARNING(0, 'flushdb')]);
  assert.deepEqual(warn(['regex(.*(?s-i:flushdb).*)']), [WORD_WARNING(0, 'flushdb')]);
  assert.equal(regexRuleWord('GET *'), null);
  assert.equal(regexRuleWord('regex(.*)'), null);
  assert.equal(regexRuleWord('regex(.*flushdb.*)'), 'flushdb');
  assert.equal(regexRuleWord('regex(.*FLUSHDB.*)'), null);
  // A pattern that also writes the name in capitals knows the case: no warning, and a small word that is another
  // command name still gets one.
  assert.equal(regexRuleWord('regex((DEL|del) .*)'), null);
  assert.equal(regexRuleWord('regex(.*(FLUSHDB|flushdb|flushall).*)'), 'flushall');
  // A group name and a reference to it are not words of the command.
  assert.equal(regexRuleWord('regex(GET (?<del>a+) \\k<del>)'), null);
  assert.equal(regexRuleWord('regex(GET (?<k>del) .*)'), 'del');
  // An escaped bracket is a plain character, so \(?i: turns on no flag and hides no word; an escaped backslash before k
  // is not a reference.
  assert.equal(regexRuleWord('regex(.*\\(?i:flushdb.*)'), 'flushdb');
  assert.equal(regexRuleWord('regex(.*[(]?i:flushdb.*)'), 'flushdb');
  assert.equal(regexRuleWord('regex(GET \\\\k<del>)'), 'del');
  assert.equal(regexRuleCase('GET *'), false);
  assert.equal(regexRuleCase('regex(get .*)'), true);
  assert.equal(regexRuleCase('regex(GET .*)'), false);
  // A pattern with both: only the first kind of warning, A before B; the order of the rules holds.
  assert.deepEqual(warn(['regex(flushdb .*)', 'regex(.*flushall.*)']), [CASE_WARNING(0), WORD_WARNING(1, 'flushall')]);
  assert.deepEqual(warn(['INFO', 'regex(del .*)', 'DEL x', 'regex(set .*)']), [CASE_WARNING(1), CASE_WARNING(3)]);
  assert.equal(regexRuleCase('GET *'), false);
  assert.equal(regexRuleCase('regex(get .*)'), true);
  assert.equal(regexRuleCase('regex(GET .*)'), false);
});

test('a slow regex block rule counts as matching, with the text that says why; a command over 1000 characters too', () => {
  const slow = decideRaw(`GET ${SLOW_KEY}`, { allow: ['GET ...'], block: [SLOW] });
  isBlocked(slow, `refused for this target: the rule block[0] "${SLOW}" timed out after 100 milliseconds on this command, so it counts as matching`);
  assert.equal(decide('GET k', { allow: ['GET ...'], block: [SLOW] }).allowed, true);
  // Up to 4096 bytes and 64 words are read, so a command can be longer than 1000 characters: every regex block rule then matches.
  const long = `GET ${'k'.repeat(1100)}`;
  const text = 'refused for this target: the command is longer than 1000 characters, so the rule block[1] "regex(SET .*)" counts as matching';
  isBlocked(decide(long, { allow: ['...'], block: ['GET nothing', 'regex(SET .*)'] }), text);
  assert.equal(decide(long, { allow: ['...'], block: ['GET nothing', 'SET *'] }).allowed, true);
  isBlocked(decide(long, { allow: ['...'], block: ['GET *'] }), blockedText(0, 'GET *'));
});

test('only narrower (a): no block, a missing block and [] decide the same, and every decision of the table is as without the field', () => {
  const commands = [
    'GET user:1', 'get user:1', 'MGET a b', 'HGETALL h', 'DEL k', 'INFO', 'INFO keyspace', 'CONFIG GET maxmemory', 'CONFIG GET *', 'CONFIG SET x 1', 'FLUSHDB', 'EVAL x 0',
    'SYNC', 'GET "x"', 'XREAD BLOCK 0 STREAMS s $', 'SET k v', '', 'GET a\u0001b', '9x', 'client reply off',
  ];
  for (const extra of [{}, { allow: 'any' }, { allow: [] }, { allow: ['...'] }, { allow: ['FLUSHDB', 'EVAL ...'] }, { review: true }, { review: true, allow: ['...'] }]) {
    for (const command of commands) {
      const base = steady(() => redisKind.decide(target(extra), command));
      assert.deepEqual(steady(() => redisKind.decide(target({ ...extra, block: [] }), command)), base, JSON.stringify([extra, command]));
      assert.deepEqual(steady(() => redisKind.decide({ ...target(extra), block: undefined }, command)), base);
    }
  }
});

test('only narrower (b): with block, a command is refused with the block text, or decided exactly as without the field', () => {
  const commands = [
    'GET user:1', 'get secret', 'MGET a b', 'HGETALL h', 'DEL k', 'INFO', 'CONFIG GET maxmemory', 'CONFIG GET *', 'CONFIG SET x 1', 'FLUSHDB', 'EVAL x 0',
    'SYNC', 'GET "x"', 'XREAD BLOCK 0 STREAMS s $', 'SET k v', 'client reply off', 'config get maxmemory',
  ];
  const lists = [
    ['GET *'], ['get ...'], ['regex(GET.*)'], ['regex(.*secret.*)'], ['DEL ...', 'INFO'], ['nothing'], ['regex(.*)'], ['...'], ['*'],
    ['FLUSHDB', 'regex(EVAL .*)', 'regex(.*secret.*)'], ['regex(get .*)'], ['config get ...'], ['regex(GET [a-z]+)'],
  ];
  let blockedCount = 0;
  let sameCount = 0;
  for (const extra of [{}, { allow: 'any' }, { allow: ['...'] }, { allow: ['...'], review: true }, { allow: ['FLUSHDB', 'EVAL ...', 'SYNC'] }]) {
    for (const block of lists) {
      for (const command of commands) {
        const base = steady(() => redisKind.decide(target(extra), command));
        const got = steady(() => redisKind.decide(target({ ...extra, block }), command));
        if (got.blocked === true) {
          blockedCount += 1;
          assert.equal(got.allowed, false);
          assert.equal(got.short, 'blocked');
          assert.equal(got.unmatched, undefined);
          assert.equal(got.argv, undefined);
          assert.match(got.reason, /^refused for this target( by the rule block\[\d+\]: |: )/);
        } else {
          sameCount += 1;
          assert.deepEqual(got, base, JSON.stringify([extra, block, command]));
        }
      }
    }
  }
  assert.ok(blockedCount > 100 && sameCount > 100, `${blockedCount} blocked, ${sameCount} the same`);
});

test('block opens nothing: a command that no rule allows is not allowed by a block rule, and the first matching rule is named', () => {
  assert.equal(decide('GET k', { allow: ['DEL *'], block: ['GET other'] }).allowed, false);
  assert.equal(decide('GET k', { allow: ['DEL *'], block: ['GET other'] }).unmatched, true);
  isBlocked(decide('GET k', { block: ['GET k', 'GET *', 'regex(GET.*)'] }), blockedText(0, 'GET k'));
  isBlocked(decide('GET k', { block: ['DEL *', 'regex(GET\\s.*)'] }), blockedText(1, 'regex(GET\\s.*)'));
});

test('a regex block rule sees the words joined by single spaces, and a dot also takes a line break', () => {
  isBlocked(decide('GET   user:1', { block: ['regex(GET user:1)'] }), blockedText(0, 'regex(GET user:1)'));
  isBlocked(decide('GET\tuser:1', { block: ['regex(GET user:1)'] }), blockedText(0, 'regex(GET user:1)'));
  assert.equal(decide('GET user:1', { block: ['regex(GET  user:1)'] }).allowed, true);
});

test('perform checks the block list again with the words it reads, so a stale approval or a reviewer cannot run a blocked command', async () => {
  const ctx = (input) => ({
    secrets: {}, timeoutMs: 5000, maxBytes: 262144, signal: new AbortController().signal, input,
  });
  const on = target({ host: '127.0.0.1', port: server.port, allow: ['GET *', 'review'], block: ['GET secret', 'regex(DEL .*)', 'config get ...'] });
  const sent = server.commands.length;
  // A decision of the rule, one of the reviewer (it holds the command), and one of "any".
  const byRule = { allowed: true, rule: 'GET *', argv: ['GET', 'secret'] };
  const byReviewer = { allowed: true, rule: 'review', argv: ['DEL', 'k'], command: 'DEL k' };
  await assert.rejects(redisKind.perform(on, byRule, ctx('get secret')), { message: blockedText(0, 'GET secret'), short: 'blocked' });
  await assert.rejects(redisKind.perform(on, byReviewer, ctx('del k')), { message: blockedText(1, 'regex(DEL .*)'), short: 'blocked' });
  await assert.rejects(redisKind.perform({ ...on, allow: 'any' }, { allowed: true, rule: 'any' }, ctx('CONFIG GET maxmemory')), { short: 'blocked' });
  assert.equal(server.commands.length, sent);
  // What the block list lets through runs as before.
  assert.equal((await redisKind.perform(on, byRule, ctx('get other'))).exitCode, 0);
  assert.equal((await redisKind.perform({ ...on, block: [] }, byRule, ctx('get secret'))).exitCode, 0);
  assert.equal(server.commands.length, sent + 2);
  // decide and perform read the same words, so they cannot disagree: whatever decide lets through, perform's check lets through.
  for (const command of ['get secret', 'GET other', 'del k', 'Config Get dir', 'INFO']) {
    const decision = steady(() => redisKind.decide({ ...on, allow: 'any' }, command));
    if (decision.blocked === true) {
      await assert.rejects(redisKind.perform({ ...on, allow: 'any' }, { allowed: true, rule: 'any' }, ctx(command)), { short: 'blocked' }, command);
    } else {
      assert.equal(decision.allowed, true, command);
      assert.equal((await redisKind.perform({ ...on, allow: 'any' }, decision, ctx(command))).exitCode, 0, command);
    }
  }
});

test('forms a block rule does not see: a command inside a script or MULTI, a key written another way, other commands that reach it', () => {
  const rw = { allow: ['...', 'EVAL ...', 'EVALSHA ...', 'FCALL ...', 'MULTI', 'EXEC', 'SORT ...', 'COPY ...', 'GETRANGE ...'] };
  const under = (block, command) => steady(() => redisKind.decide(target({ ...rw, block }), command));
  // A script: the words are EVAL and its arguments, so a rule on DEL or on the key does not see what the script runs.
  const script = 'EVAL redis.call(DEL,KEYS[1]) 1 secret';
  assert.equal(under(['DEL ...', 'DEL secret', 'regex(.*DEL .*)', 'regex(DEL.*)'], script).allowed, true);
  assert.equal(under(['DEL ...'], 'EVALSHA abc123 1 secret').allowed, true);
  assert.equal(under(['DEL ...'], 'FCALL myfunc 1 secret').allowed, true);
  isBlocked(under(['EVAL ...'], script), blockedText(0, 'EVAL ...'));
  isBlocked(under(['regex(EVAL.*)'], script), blockedText(0, 'regex(EVAL.*)'));
  // MULTI is a command of its own: a call is one command, and the words of what comes after MULTI are never seen with it.
  assert.equal(under(['DEL ...'], 'MULTI').allowed, true);
  isBlocked(under(['MULTI'], 'MULTI'), blockedText(0, 'MULTI'));
  isBlocked(under(['EXEC'], 'exec'), blockedText(0, 'EXEC'));
  // A key written another way: another command that reads or writes the same key has other words.
  assert.equal(under(['GET secret'], 'GETRANGE secret 0 -1').allowed, true);
  assert.equal(under(['GET secret'], 'MGET secret other').allowed, true);
  assert.equal(under(['GET secret'], 'SORT secret STORE copy').allowed, true);
  assert.equal(under(['GET secret'], 'COPY secret copy').allowed, true);
  isBlocked(under(['GETRANGE secret ...'], 'GETRANGE secret 0 -1'), blockedText(0, 'GETRANGE secret ...'));
  // The key as a pattern or in another case is another word: a word after the command is compared as written.
  assert.equal(under(['GET secret'], 'GET Secret').allowed, true);
  assert.equal(under(['GET secret'], 'GET secre*').allowed, true);
  assert.equal(under(['GET secret'], 'GET secret x').allowed, true);
  assert.equal(under(['regex(.*secret.*)'], 'GET SECRET').allowed, true);
  isBlocked(under(['regex(.*[Ss][Ee][Cc][Rr][Ee][Tt].*)'], 'GET SECRET'), blockedText(0, 'regex(.*[Ss][Ee][Cc][Rr][Ee][Tt].*)'));
  // A star is one word that does not start with a minus, as in allow: a flag-like value is not seen, ... sees it.
  assert.equal(under(['SET k *'], 'SET k -1').allowed, true);
  isBlocked(under(['SET k ...'], 'SET k -1'), blockedText(0, 'SET k ...'));
  isBlocked(under(['regex(SET k .*)'], 'SET k -1'), blockedText(0, 'regex(SET k .*)'));
  // The star of a word is literal: KEYS user:* names that one pattern only.
  assert.equal(under(['KEYS user:*'], 'KEYS user:1*').allowed, true);
  isBlocked(under(['KEYS user:*'], 'KEYS user:*'), blockedText(0, 'KEYS user:*'));
  // A value with a space cannot be sent: it is cut into two words, so a rule on the two words sees it.
  isBlocked(under(['GET a b'], 'GET a b'), blockedText(0, 'GET a b'));
  // An empty word cannot happen: the command is cut on spaces and tabs and empty pieces are dropped.
  isBlocked(under(['regex(GET secret)'], 'GET  secret'), blockedText(0, 'regex(GET secret)'));
  // A character outside the first plane counts for two units of a dot.
  assert.equal(under(['regex(GET .)'], 'GET \u{1F600}').short, 'character U+1F600 refused');
  isBlocked(under(['regex(GET ..)'], 'GET \u{1F600}'), blockedText(0, 'regex(GET ..)'));
  isBlocked(under(['GET *'], 'GET \u{1F600}'), blockedText(0, 'GET *'));
});

test('the warnings: a slow block rule, a small-letter pattern, then an allow rule that a block rule makes dead, each in order', () => {
  const warn = (extra) => redisKind.ruleWarnings(target(extra));
  assert.deepEqual(warn({ allow: ['GET *'], block: [] }), []);
  assert.deepEqual(warn({ allow: ['GET *'], block: ['GET ...'] }), ['allow[0]: this rule never allows anything: block[0] refuses every command it matches']);
  assert.deepEqual(warn({ allow: ['GET *', 'DEL *'], block: ['del *', 'GET *'] }), [
    'allow[0]: this rule never allows anything: block[1] refuses every command it matches',
    'allow[1]: this rule never allows anything: block[0] refuses every command it matches',
  ]);
  // The command name and the subcommand are the same in capitals, so a rule in small letters covers.
  assert.deepEqual(warn({ allow: ['config get maxmemory'], block: ['CONFIG GET *'] }), ['allow[0]: this rule never allows anything: block[0] refuses every command it matches']);
  assert.deepEqual(warn({ allow: ['GET *'], block: ['get ...'] }), ['allow[0]: this rule never allows anything: block[0] refuses every command it matches']);
  // A regex rule is judged only against a rule with the same text; no warning when it is not sure.
  assert.deepEqual(warn({ allow: ['regex(.*)'], block: ['*'] }), []);
  assert.deepEqual(warn({ allow: ['regex(GET.*)'], block: ['regex(GET.*)'] }), ['allow[0]: this rule never allows anything: block[0] refuses every command it matches']);
  assert.deepEqual(warn({ allow: ['GET orders'], block: ['regex(GET.*)'] }), []);
  assert.deepEqual(warn({ allow: ['GET ...'], block: ['GET k'] }), []);
  // Order: the block warnings (slow and small letters) by block rule, then those of allow by allow rule.
  const slow = redisKind.ruleWarnings(target({ allow: [SLOW] }))[0].replace(/^allow\[0\]: /, '');
  assert.deepEqual(warn({ allow: ['SYNC', 'GET k', 'regex(INFO.*.*.*.*.*.*.*.*.*.*.*.*x)'], block: ['regex(get .*)', SLOW, 'GET *'] }), [
    CASE_WARNING(0),
    `block[1]: ${slow}`,
    'allow[0]: this rule never allows anything: ksproxy could not read the answer to SYNC',
    'allow[1]: this rule never allows anything: block[2] refuses every command it matches',
    redisKind.ruleWarnings(target({ allow: ['regex(INFO.*.*.*.*.*.*.*.*.*.*.*.*x)'] }))[0].replace('allow[0]', 'allow[2]'),
  ]);
  // The warning of a field is the one of the rule alone, also when a block rule would refuse its sample.
  assert.deepEqual(warn({ allow: ['SYNC'], block: ['SYNC'] }), [
    'allow[0]: this rule never allows anything: ksproxy could not read the answer to SYNC',
    'allow[0]: this rule never allows anything: block[0] refuses every command it matches',
  ]);
});

test('the agent notes: one line after the allowed line for a target with a block list, none without', () => {
  const plain = redisKind.agentSection(target());
  assert.ok(!plain.includes('Block rules'));
  assert.equal(redisKind.agentSection(target({ block: [] })), plain);
  assert.equal(redisKind.agentSection({ ...target(), block: undefined }), plain);
  const notes = redisKind.agentSection(target({ block: ['DEL ...', 'regex(.*secret.*)'] }));
  const lines = notes.split('\n');
  const at = lines.findIndex((line) => line.startsWith('- Allowed commands: '));
  assert.equal(lines[at + 1], '- Block rules: DEL ...; regex(.*secret.*) (a command that matches one is refused whatever is allowed, and is never sent to a reviewer)');
  assert.equal(lines.filter((line) => line.includes('Block rules')).length, 1);
  assert.deepEqual(lines.filter((line) => !line.includes('Block rules')), plain.split('\n'));
  const any = redisKind.agentSection(target({ allow: 'any', block: ['DEL ...'] }));
  assert.ok(any.includes('- Block rules: DEL ... (a command that matches one is refused'));
});

test('the record carries block only when it is not empty, so a session and list_targets of a target without it are unchanged', () => {
  const record = (extra) => redisKind.record({ target: target(extra) }, { reviewed: false });
  assert.equal('block' in record({}), false);
  assert.equal('block' in record({ block: [] }), false);
  assert.deepEqual(record({ block: ['DEL ...'] }).block, ['DEL ...']);
  const text = agentMdText({ targets: [{ ...record({ block: ['DEL ...'] }), state: 'up' }] });
  assert.ok(text.includes('- Block rules: DEL ...'));
});

test('a block word rule with a star inside a longer word is warned about; an allow rule gets no such warning', () => {
  const warn = (extra) => redisKind.ruleWarnings(target(extra));
  assert.deepEqual(warn({ allow: ['GET *'], block: ['DEL session:*'] }), [STAR_WARNING(0, 'session:*')]);
  assert.deepEqual(warn({ allow: ['GET *'], block: ['INFO', 'KEYS user:* x'] }), [STAR_WARNING(1, 'user:*')]);
  // The star is not last: another text, with no promise about "starts with".
  assert.deepEqual(warn({ allow: ['GET *'], block: ['SET a*b ...'] }), ['block[0]: the star in "a*b" is a plain character here, so this rule matches only the word a*b; write a regex(...) rule for a pattern']);
  // The star as a whole word, the literal \* and the rest are not warned about; neither is a regex rule.
  assert.deepEqual(warn({ allow: ['GET *'], block: ['DEL *', 'SET \\* ...', 'regex(DEL session:.*)', 'regex(DEL a*)'] }), []);
  // Today an allow rule with a star in a word gets no warning, and none is added.
  assert.deepEqual(warn({ allow: ['KEYS user:*', 'DEL session:*'], block: [] }), []);
  // The star in the word is literal: the rule matches that word only.
  assert.equal(decide('DEL session:1', { block: ['DEL session:*'] }).allowed, true);
  isBlocked(decide('DEL session:*', { block: ['DEL session:*'] }), blockedText(0, 'DEL session:*'));
  // The order: slow, case or word, then star, for one rule; rules by index.
  assert.deepEqual(warn({ allow: ['GET *'], block: ['SET a* x', 'regex(.*flushdb.*)'] }), [STAR_WARNING(0, 'a*'), WORD_WARNING(1, 'flushdb')]);
});

test('the examples of the page decide as they say', () => {
  // The reference example.
  const reference = { allow: ['GET *', 'TTL *', 'HGETALL *', 'KEYS user:*', 'INFO ...'], block: ['regex(GET secret:.*)', 'regex(.*secret.*)'] };
  assert.deepEqual(redisKind.ruleWarnings(target(reference)), []);
  isBlocked(decide('GET secret:7', reference), blockedText(0, 'regex(GET secret:.*)'));
  isBlocked(decide('HGETALL my-secret', reference), blockedText(1, 'regex(.*secret.*)'));
  assert.equal(decide('GET user:42', reference).allowed, true);
  assert.equal(decide('INFO keyspace', reference).allowed, true);
  // The block rules section.
  const section = { allow: ['GET *', 'MGET ...', 'DEL *', 'INFO ...'], block: ['regex(DEL session:.*)', 'regex(.*secret.*)'] };
  assert.deepEqual(redisKind.ruleWarnings(target(section)), []);
  isBlocked(decide('DEL session:1', section), blockedText(0, 'regex(DEL session:.*)'));
  isBlocked(decide('del session:abc', section), blockedText(0, 'regex(DEL session:.*)'));
  isBlocked(decide('GET secret:1', section), blockedText(1, 'regex(.*secret.*)'));
  assert.equal(decide('DEL cache:1', section).allowed, true);
  assert.equal(decide('GET session:1', section).allowed, true);
  assert.equal(decide('MGET a b', section).allowed, true);
});

test('a command of 1000 characters is not refused by a regex rule, one of 1002 is: a character outside the basic set counts as two', () => {
  const rule = 'regex(SET .*)';
  const emoji = '\u{1F600}';
  const over = `GET ${emoji.repeat(499)}`;
  assert.equal(over.split(' ').join(' ').length, 1002);
  isBlocked(decide(over, { allow: ['...'], block: [rule] }), 'refused for this target: the command is longer than 1000 characters, so the rule block[0] "regex(SET .*)" counts as matching');
  const exact = `GET ${emoji.repeat(498)}`;
  assert.equal(exact.length, 1000);
  assert.equal(decide(exact, { allow: ['...'], block: [rule] }).blocked, undefined);
  assert.equal(decide(`GET ${'k'.repeat(996)}`, { allow: ['...'], block: [rule] }).allowed, true);
  assert.equal(decide(`GET ${'k'.repeat(997)}`, { allow: ['...'], block: [rule] }).blocked, true);
});

test('a rule that names a script command opens it, and block still wins: every script command of the kind', () => {
  const names = ['EVAL', 'EVALSHA', 'EVAL_RO', 'EVALSHA_RO', 'FCALL', 'FCALL_RO', 'FUNCTION', 'SCRIPT', 'TFCALL', 'TFCALLASYNC'];
  for (const name of names) {
    const command = `${name} x 0`;
    assert.equal(decide(command, { allow: [`${name} ...`], block: ['DEL ...', 'regex(.*secret.*)'] }).allowed, true, name);
    assert.equal(decide(command, { allow: ['...'], block: ['DEL ...'] }).short, 'runs server code', name);
    isBlocked(decide(command, { allow: [`${name} ...`], block: [`${name} ...`] }), blockedText(0, `${name} ...`));
    isBlocked(decide(command.toLowerCase(), { allow: [`${name} ...`], block: [`regex(${name} .*)`] }), blockedText(0, `regex(${name} .*)`));
  }
});

test('forms a block rule does not see: the option words, and the case of a key against a pattern, both ways', () => {
  const under = (block, command, allow = ['...', 'FLUSHALL ...']) => decide(command, { allow, block });
  // Only the command name and the subcommand are put in capitals: an option word is as written.
  assert.equal(under(['FLUSHALL ASYNC'], 'FLUSHALL async').allowed, true);
  isBlocked(under(['FLUSHALL ASYNC'], 'FLUSHALL ASYNC'), blockedText(0, 'FLUSHALL ASYNC'));
  assert.equal(under(['SORT * STORE ...'], 'SORT k store dst').allowed, true);
  isBlocked(under(['SORT * STORE ...'], 'SORT k STORE dst'), blockedText(0, 'SORT * STORE ...'));
  isBlocked(under(['SORT * STORE ...'], 'sort k STORE dst'), blockedText(0, 'SORT * STORE ...'));
  // Small letters in the pattern against capitals in the key, and the reverse.
  assert.equal(under(['regex(.*secret.*)'], 'GET SECRET').allowed, true);
  assert.equal(under(['regex(.*SECRET.*)'], 'GET secret').allowed, true);
  isBlocked(under(['regex(.*SECRET.*)'], 'GET SECRET'), blockedText(0, 'regex(.*SECRET.*)'));
  isBlocked(under(['regex(.*secret.*)'], 'GET secret'), blockedText(0, 'regex(.*secret.*)'));
});

test('the star warning quotes the word as it is matched: the command name and the subcommand in capitals', () => {
  const warn = (block) => redisKind.ruleWarnings(target({ allow: ['GET *'], block }));
  assert.deepEqual(warn(['ge* k']), [STAR_WARNING(0, 'GE*')]);
  assert.deepEqual(warn(['config ge* ...']), [STAR_WARNING(0, 'GE*')]);
  assert.deepEqual(warn(['get a:* ...']), [STAR_WARNING(0, 'a:*')]);
  isBlocked(decide('GE* k', { allow: ['...'], block: ['ge* k'] }), blockedText(0, 'ge* k'));
  assert.equal(decide('GET k', { allow: ['...'], block: ['ge* k'] }).allowed, true);
});
