import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import redisKind from '../src/kinds/redis/index.js';
import {
  commandRefusal, fixedRefusal, matchCommandNamed, normalizeWords, readCommand,
} from '../src/kinds/redis/words.js';
import { reviewRoute } from '../src/server/tools.js';
import { respServer } from './fixtures/resp-server.js';
import { steady } from './steady.js';

// A rule that names a word opens the fixed refusal of that word; a wildcard, a part of a regex that does not write the
// word, and "any" open nothing, so they decide exactly as before. perform reaches the decision of decide with the rule
// that allowed the command, and the time limit ends a blocking command and its connection.

const decideOf = (allow, command) => steady(() => redisKind.decide({ allow }, command));

// Every fixed refusal of the kind, with the short text it has whatever the rule form that leaves it unnamed.
const CLOSED = [
  ...['EVAL', 'EVALSHA', 'EVAL_RO', 'EVALSHA_RO', 'FCALL', 'FCALL_RO', 'FUNCTION', 'SCRIPT', 'MODULE', 'DEBUG', 'TFCALL', 'TFCALLASYNC', 'TFUNCTION',
    'PFDEBUG', 'PFSELFTEST'].map((name) => [`${name} x`, 'runs server code']),
  ...['SHUTDOWN', 'FLUSHALL', 'FLUSHDB', 'SWAPDB', 'REPLICAOF', 'SLAVEOF', 'FAILOVER', 'MIGRATE', 'RESTORE', 'RESTORE-ASKING', 'SAVE', 'BGSAVE',
    'BGREWRITEAOF', 'REPLCONF'].map((name) => [`${name} x`, 'server-wide command']),
  ...['MONITOR', 'SUBSCRIBE', 'PSUBSCRIBE', 'SSUBSCRIBE', 'WAIT', 'WAITAOF', 'BLPOP', 'BRPOP', 'BLMOVE', 'BRPOPLPUSH', 'BZPOPMIN', 'BZPOPMAX',
    'BLMPOP', 'BZMPOP'].map((name) => [`${name} x`, 'blocking command']),
  ...['AUTH', 'HELLO', 'RESET', 'QUIT', 'SELECT', 'MULTI', 'EXEC', 'WATCH', 'DISCARD'].map((name) => [`${name} x`, 'connection command']),
  ...['CONFIG SET maxmemory 1', 'CONFIG', 'ACL SETUSER x', 'ACL', 'CLIENT KILL ID 1', 'CLIENT', 'CLUSTER RESET', 'CLUSTER'].map((c) => [c, 'subcommand not allowed']),
  ...['CONFIG GET *', 'CONFIG GET requirepass', 'CONFIG GET maxmemory masterauth'].map((c) => [c, 'config pattern or credential refused']),
  ...['XREAD BLOCK 0 STREAMS s $', 'XREADGROUP GROUP g c BLOCK 10 STREAMS s >'].map((c) => [c, 'blocking command']),
  ...['SYNC', 'PSYNC ? -1', 'CLIENT REPLY OFF', 'CLIENT REPLY SKIP', 'REPLCONF ACK 0', 'REPLCONF GETACK *'].map((c) => [c, 'no single reply']),
  ['GET "x"', 'character """ not allowed'],
  ['GET a\\b', 'character "\\" not allowed'],
  ['SET k é', 'character U+00E9 not allowed'],
];

// The rule forms that name no word of these commands.
const UNNAMED = ['any', ['* ...'], ['...'], ['regex(.*)'], ['regex(\\S+( \\S+)*)'], ['regex([A-Z]+.*)'],
  ['regex(.*FLUSHDB.*)'], ['regex(.* .*)', '* ...']];

test('never wider: every fixed refusal under a rule that names none of its words is the refusal of today, never reviewed', () => {
  for (const [command, short] of CLOSED) {
    const today = commandRefusal(readCommand(command), normalizeWords(readCommand(command)));
    assert.equal(today.short, short, command);
    for (const allow of UNNAMED) {
      const decision = decideOf(allow, command);
      assert.deepEqual(decision, { allowed: false, ...today }, `${command} with ${JSON.stringify(allow)}`);
      assert.equal(reviewRoute('redis', { ...decision }, true), null);
    }
  }
});

test('never wider: a word that a wildcard matched is not named, even where the same word is written elsewhere in the rule', () => {
  const refused = (allow, command, short) => {
    const decision = decideOf(allow, command);
    assert.equal(decision.allowed, false, `${command} with ${JSON.stringify(allow)}`);
    assert.equal(decision.short, short, `${command} with ${JSON.stringify(allow)}`);
    assert.equal(decision.unmatched, undefined);
  };
  refused(['* FLUSHDB'], 'FLUSHDB FLUSHDB', 'server-wide command');
  refused(['* ...', '* x'], 'FLUSHDB x', 'server-wide command');
  refused(['CONFIG ...', 'CONFIG * ...', 'CONFIG *'], 'CONFIG SET maxmemory 1', 'subcommand not allowed');
  refused(['* SET ...'], 'CONFIG SET maxmemory 1', 'subcommand not allowed');
  refused(['* *'], 'CONFIG', 'subcommand not allowed');
  refused(['CONFIG GET *', 'CONFIG GET ...', 'CONFIG GET requirepass *'], 'CONFIG GET requirepass requirepass', 'config pattern or credential refused');
  refused(['CONFIG GET requirepass'], 'CONFIG GET *', 'config pattern or credential refused');
  refused(['* * requirepass', 'CONFIG * requirepass', '* GET requirepass'], 'CONFIG GET requirepass', 'config pattern or credential refused');
  refused(['XREAD ...', 'XREAD * ...'], 'XREAD BLOCK 0 STREAMS s $', 'blocking command');
  refused(['* BLOCK ...'], 'XREAD BLOCK 0 STREAMS s $', 'blocking command');
  refused(['XREAD BLOCK 0 STREAMS * 0'], 'XREAD BLOCK 0 STREAMS block 0', 'blocking command');
  refused(['SET k *', 'SET * *'], 'SET k "a"', 'character """ not allowed');
  refused(['regex(GET [a-z"]+)'], 'GET a"b', 'character """ not allowed');
  refused(['regex(EVAL? .*)', 'regex(E.AL .*)'], 'EVAL x 0', 'runs server code');
});

test('never wider: a word written in one alternative of a regex but matched by another is not named', () => {
  for (const rule of ['regex(FLUSHDB x|.*)', 'regex(.*|FLUSHDB x)']) {
    for (const command of ['FLUSHDB y', 'FLUSHDB x y']) {
      const decision = decideOf([rule], command);
      assert.equal(decision.allowed, false, `${command} with ${rule}`);
      assert.equal(decision.short, 'server-wide command', `${command} with ${rule}`);
    }
    assert.deepEqual(decideOf([rule], 'FLUSHDB x'), { allowed: true, rule, argv: ['FLUSHDB', 'x'] }, 'the alternative that writes FLUSHDB names it');
  }
});

test('the words that one check tests together must be written by one way of the pattern', () => {
  const pair = decideOf(['regex(\\S+ SET \\S+ \\S+|CONFIG \\S+ .*)'], 'CONFIG SET a b');
  assert.equal(pair.allowed, false, 'no alternative writes both CONFIG and SET');
  assert.equal(pair.short, 'subcommand not allowed');
  assert.deepEqual(decideOf(['regex(CONFIG SET \\S+ \\S+|\\S+ \\S+ .*)'], 'CONFIG SET a b'), {
    allowed: true, rule: 'regex(CONFIG SET \\S+ \\S+|\\S+ \\S+ .*)', argv: ['CONFIG', 'SET', 'a', 'b'],
  });
  assert.equal(decideOf(['regex(XREAD \\S+ .*|\\S+ BLOCK .*)'], 'XREAD BLOCK 0 STREAMS s $').allowed, false);
  // The first way names XREAD, COUNT and 1 but not BLOCK; the second names XREAD and BLOCK: decide tries it.
  const second = 'regex(XREAD COUNT 1 \\S+ .*|XREAD \\S+ \\S+ BLOCK .*)';
  assert.equal(decideOf([second], 'XREAD COUNT 1 BLOCK 0 STREAMS s $').rule, second);
  assert.equal(decideOf(['regex(CONFIG GET \\S+|\\S+ \\S+ requirepass)'], 'CONFIG GET requirepass').allowed, false);
});

test('a regex rule names a word that it writes standing alone, also in an optional group that the match used; never a word that touches an open part', () => {
  const allowed = (rule, command) => assert.deepEqual(decideOf([rule], command), { allowed: true, rule, argv: normalizeWords(readCommand(command)) }, `${command} with ${rule}`);
  const refused = (rule, command, short) => {
    const decision = decideOf([rule], command);
    assert.equal(decision.allowed, false, `${command} with ${rule}`);
    assert.equal(decision.short, short, `${command} with ${rule}`);
  };
  allowed('regex((?:FLUSHDB )?.*)', 'FLUSHDB x');
  allowed('regex((EVAL)? .*)', 'EVAL x 0');
  refused('regex(.*FLUSHDB.*)', 'FLUSHDB', 'server-wide command');
  refused('regex(.*FLUSHDB.*)', 'FLUSHDB x', 'server-wide command');
  refused('regex(FLUSHDB\\S*)', 'FLUSHDB', 'server-wide command');
  refused('regex(.*FLUSHDB)', 'FLUSHDB', 'server-wide command');
  refused('regex(EVAL\\S* .*)', 'EVAL x 0', 'runs server code');
  for (const rule of ['regex(CONFIG GET (requirepass)?.*)', 'regex(CONFIG GET requirepass.*)', 'regex(CONFIG GET (requirepass)\\S*)', 'regex(CONFIG GET .*requirepass)']) {
    refused(rule, 'CONFIG GET requirepass', 'config pattern or credential refused');
  }
});

test('the re-check at the call tells a reviewer\'s approval and "any" from a rule by the decision, never by the text of a rule', async () => {
  const allow = ['review', 'any', 'GET *'];
  const approved = (command) => ({
    allowed: true, rule: 'review', argv: normalizeWords(readCommand(command)), command: normalizeWords(readCommand(command)).join(' '),
  });
  const before = server.commands.length;
  assert.equal((await redisKind.perform(target(allow), approved('DBSIZE'), ctx('DBSIZE'))).exitCode, 0, 'a call that the reviewer approved runs');
  assert.deepEqual(server.commands.slice(before), [['DBSIZE']]);
  await assert.rejects(redisKind.perform(target(allow), approved('FLUSHDB'), ctx('FLUSHDB')), { short: 'server-wide command' }, 'a closed command that the reviewer approved');
  assert.equal((await redisKind.perform(target('any'), { allowed: true, rule: 'any' }, ctx('DBSIZE'))).exitCode, 0);
  await assert.rejects(redisKind.perform(target('any'), { allowed: true, rule: 'any' }, ctx('FLUSHDB')), { short: 'server-wide command' });
  // The word rules review and any allow the commands REVIEW and ANY, and are re-checked as rules.
  for (const word of ['review', 'any']) {
    const decision = decideOf(allow, word);
    assert.deepEqual(decision, { allowed: true, rule: word, argv: [word.toUpperCase()] });
    assert.equal((await redisKind.perform(target(allow), decision, ctx(word))).exitCode, 0, word);
    await assert.rejects(redisKind.perform(target(allow), decision, ctx('DBSIZE')), { short: 'not on allowlist' }, `${word} as a rule does not match DBSIZE`);
    await assert.rejects(redisKind.perform(target(allow), decision, ctx('FLUSHDB')), { short: 'server-wide command' }, `${word} as a rule does not name FLUSHDB`);
  }
  assert.equal(server.commands.length, before + 4);
});

test('only the ASCII letters a to z are put in capitals: a letter that another case maps to ASCII names no command word', () => {
  const refused = (allow, command, short) => {
    const decision = decideOf(allow, command);
    assert.equal(decision.allowed, false, `${command} with ${JSON.stringify(allow)}`);
    assert.equal(decision.short, short, `${command} with ${JSON.stringify(allow)}`);
  };
  assert.deepEqual(normalizeWords(['\ufb02ushdb']), ['\ufb02USHDB']);
  assert.deepEqual(normalizeWords(['config', '\u017fet', 'x']), ['CONFIG', '\u017fET', 'x']);
  assert.deepEqual(normalizeWords(['cl\u0131ent']), ['CL\u0131ENT']);
  refused(['\ufb02ushdb'], 'FLUSHDB', 'server-wide command');
  refused(['\u017fhutdown'], 'SHUTDOWN', 'server-wide command');
  refused(['cl\u0131ent kill ...'], 'CLIENT KILL ID 1', 'subcommand not allowed');
  refused(['CONFIG \u017fet ...'], 'CONFIG SET maxmemory 1', 'subcommand not allowed');
  refused(['CONFIG ...', 'CONFIG SET ...', '* ...'], 'CONFIG \u017fet maxmemory 1', 'character U+017F not allowed');
  refused(['CONFIG ...'], 'CLIENT \u0131nfo', 'character U+0131 not allowed');
  refused(['CLIENT ...'], 'CLIENT \u0131nfo', 'character U+0131 not allowed');
  refused(['XREAD ...'], 'XREAD \u0062lock 0 STREAMS s $', 'blocking command');
  // A rule that names the odd word allows it with only its ASCII letters in capitals, and redis knows no such subcommand.
  assert.deepEqual(decideOf(['CONFIG \u017fet ...'], 'config \u017fet maxmemory 1').argv, ['CONFIG', '\u017fET', 'maxmemory', '1']);
});

test('a word rule is cut on every space character, so it can never name a word that holds one; a regex rule can', () => {
  for (const ch of ['\u00a0', '\u2028', '\u2029', '\u3000', '\ufeff', '\u1680', '\u2000', '\u200a', '\u202f', '\u205f']) {
    const command = `SET k a${ch}b`;
    assert.equal(decideOf([command], command).allowed, false, JSON.stringify(ch));
  }
  assert.equal(decideOf(['regex(SET k a\u00a0b)'], 'SET k a\u00a0b').allowed, true);
  const notes = redisKind.agentSection({ name: 'c', description: '', allow: ['GET *'] });
  assert.ok(notes.includes('A word that a rule names as it is written may hold other characters too, but no control character; a word rule cannot write a space character other than the space (U+00A0, U+1680, U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F, U+3000, U+FEFF), so only a regex rule can name a word that holds one.'));
});

test('no silent dead rule: a word rule that names a command of the transport list gets a warning, a rule that works none', () => {
  assert.deepEqual(redisKind.ruleWarnings({
    allow: ['SYNC', 'GET *', 'psync ...', '...', 'CLIENT REPLY OFF', 'client reply skip', 'CLIENT REPLY ON', 'REPLCONF ACK *', 'replconf getack *', 'regex(SYNC)',
      'CLIENT REPLY *', 'FLUSHDB'],
  }), [
    'allow[0]: this rule never allows anything: ksproxy cannot read the answer to SYNC',
    'allow[2]: this rule never allows anything: ksproxy cannot read the answer to PSYNC',
    'allow[4]: this rule never allows anything: ksproxy cannot read the answer to CLIENT REPLY OFF',
    'allow[5]: this rule never allows anything: ksproxy cannot read the answer to CLIENT REPLY SKIP',
    'allow[7]: this rule never allows anything: ksproxy cannot read the answer to REPLCONF ACK',
    'allow[8]: this rule never allows anything: ksproxy cannot read the answer to REPLCONF GETACK',
    'allow[9]: this rule never allows anything: ksproxy cannot read the answer to SYNC',
  ]);
  assert.deepEqual(redisKind.ruleWarnings({ allow: 'any' }), []);
  assert.deepEqual(redisKind.ruleWarnings({ allow: ['regex(PSYNC .*)', 'GET *', 'SYNC', 'regex(GET (a+)+)', 'regex(SYNC)', 'CLIENT REPLY OFF', 'regex(GET .*)', 'replconf ack *'] }), [
    'allow[0]: this rule never allows anything: ksproxy cannot read the answer to PSYNC',
    'allow[2]: this rule never allows anything: ksproxy cannot read the answer to SYNC',
    'allow[3]: this pattern can be very slow on some inputs',
    'allow[4]: this rule never allows anything: ksproxy cannot read the answer to SYNC',
    'allow[5]: this rule never allows anything: ksproxy cannot read the answer to CLIENT REPLY OFF',
    'allow[7]: this rule never allows anything: ksproxy cannot read the answer to REPLCONF ACK',
  ], 'every warning in the order of the rules');
  assert.deepEqual(redisKind.ruleWarnings({ allow: ['regex(GET (a+)+)'] }), ['allow[0]: this pattern can be very slow on some inputs']);
  assert.equal(decideOf(['SYNC'], 'SYNC').needs, 'ksproxy cannot read the answer to SYNC');
});

test('no silent dead rule: a regex rule that starts with a command of the transport list written out gets the warning; no warning when unsure', () => {
  const dead = ['regex(SYNC)', 'regex(PSYNC .*)', 'regex(PSYNC \\? -1)', 'regex(CLIENT REPLY OFF)', 'regex(CLIENT REPLY off)', 'regex(CLIENT REPLY SKIP .*)',
    'regex(REPLCONF ACK [0-9]+)', 'regex(REPLCONF GETACK \\*)', 'regex(REPLCONF listening-port 1 ACK .*)'];
  const needs = ['SYNC', 'PSYNC', 'PSYNC', 'CLIENT REPLY OFF', 'CLIENT REPLY OFF', 'CLIENT REPLY SKIP', 'REPLCONF ACK', 'REPLCONF GETACK', 'REPLCONF ACK'];
  assert.deepEqual(redisKind.ruleWarnings({ allow: dead }), dead.map((_, i) => `allow[${i}]: this rule never allows anything: ksproxy cannot read the answer to ${needs[i]}`));
  for (const [i, rule] of dead.entries()) {
    for (const command of ['SYNC', 'PSYNC ? -1', 'CLIENT REPLY OFF', 'client reply off', 'CLIENT REPLY SKIP x', 'REPLCONF ACK 1', 'REPLCONF GETACK *', 'REPLCONF listening-port 1 ACK 0']) {
      assert.equal(decideOf([rule], command).allowed, false, `${command} with ${rule}: the warned rule allows nothing (${i})`);
    }
  }
  const unsure = ['regex(SYNC|GET .*)', 'regex(GET .*|SYNC)', 'regex(SYNCX?)', 'regex(SYNC\\S*)', 'regex(S?YNC)', 'regex((?:SYNC))', 'regex(^SYNC)', 'regex(sync)', 'regex(SYN[C])',
    'regex(CLIENT REPLY O.*)', 'regex(CLIENT REPLY ON)', 'regex(CLIENT REPLY OFFX)', 'regex(CLIENT REPLY OF+)', 'regex(REPLCONF listening-port [0-9]+)', 'regex(.*SYNC)', 'regex(PSYNCHRO .*)',
    'regex(client REPLY OFF)', 'regex(CLIENT REPLY OFF\\S+)', 'regex(SYNC{1})', 'regex(REPLCONF listening-port [0-9]+ ACK .*)',
    'regex( SYNC)', 'regex(CLIENT  REPLY OFF)', 'regex(CLIENT REPLY OFF?)', 'regex(SYNC .*|GET .*)', 'regex(CLIENT REPLY OFF .*|GET .*)', 'regex(SYNC ?X)',
    'regex(SYNC +X)'];
  assert.equal(decideOf(['regex(SYNC ?X)'], 'SYNCX').allowed, true, 'a quantifier on the space makes one word: no warning was right');
  assert.deepEqual(redisKind.ruleWarnings({ allow: unsure }), []);
});

test('the page and the code say what a rule takes on: requirepass, scripts, CONFIG SET pairs, and PSYNC with SYNC', () => {
  const page = fs.readFileSync(new URL('../docs/kinds/redis.md', import.meta.url), 'utf8');
  const words = fs.readFileSync(new URL('../src/kinds/redis/words.js', import.meta.url), 'utf8');
  for (const text of [page, words]) assert.ok(!text.includes('because ksproxy holds it'));
  assert.ok(page.includes('ksproxy hides only the values of the target\'s own secrets, so the reply to `CONFIG GET requirepass` is hidden only where it equals the password of the target. A target that logs in as another Redis user (`credentials.user`), or whose password differs, shows the password of the default user in clear once a rule names `CONFIG GET requirepass`'));
  assert.ok(page.includes('A rule that names `EVAL`, `EVALSHA`, `FCALL`, `FUNCTION` or `SCRIPT` lets a script run any command that the Redis user may run, on any key and in another database, so it goes around every other rule of the target.'));
  assert.ok(page.includes('`CONFIG SET` takes more than one pair of name and value in the same call, so a rule such as `CONFIG SET maxmemory *` allows only that one setting, while `CONFIG SET ...` allows every setting.'));
  assert.ok(page.includes('`SYNC` and `PSYNC` (the server sends a raw copy of its data, which a call cannot read: in place of a reply to `SYNC`, and after the first reply to `PSYNC`, where it can come in the same answer as that reply and then makes the whole call fail)'));
  assert.ok(!page.includes('it comes in the same answer and makes the whole call fail'));
  assert.ok(page.includes('A `regex(...)` rule whose pattern starts with one of these written out'));
  assert.ok(page.includes('a word that the pattern writes standing alone, in capitals for the command name and the subcommand. Standing alone means a plain space or an end of the pattern on each side'));
  assert.ok(page.includes('`regex(.*FLUSHDB.*)`, `regex(FLUSHDB\\S*)` and `regex(CONFIG GET requirepass.*)` name neither `FLUSHDB` nor `requirepass`'));
  assert.ok(page.includes('A word in an optional group counts when the match used the group: `regex((?:FLUSHDB )?.*)` names `FLUSHDB` in `FLUSHDB x`.'));
  assert.ok(!page.includes('one way of matching the pattern takes as written'));
  assert.ok(!page.includes('`PSYNC` is not among them'));
  assert.ok(page.includes('a word rule cannot write a space character other than the space'));
  const logic = fs.readFileSync(new URL('../docs/LOGIC.md', import.meta.url), 'utf8');
  const w2 = logic.split('\n').find((line) => line.includes('W1["wordsRefusal of words and named"]'));
  for (const name of ['dollar', 'number-sign', 'ampersand', 'braces', 'less-than', 'greater-than', 'the bar']) assert.ok(w2.includes(name), name);
});

test('a rule that names the word opens it: the command name, the subcommand, the CONFIG GET argument, BLOCK and other characters', () => {
  const allowed = (allow, command, rule = allow[0]) => {
    assert.deepEqual(decideOf(allow, command), { allowed: true, rule, argv: normalizeWords(readCommand(command)) }, `${command} with ${JSON.stringify(allow)}`);
  };
  const refused = (allow, command) => {
    const decision = decideOf(allow, command);
    assert.equal(decision.allowed, false, `${command} with ${JSON.stringify(allow)}`);
    assert.equal(decision.unmatched, undefined, 'a closed thing is never reviewed');
  };
  for (const rule of ['FLUSHDB', 'flushdb', 'FlushDB', 'regex(FLUSHDB)']) {
    allowed([rule], 'FLUSHDB');
    allowed([rule], 'flushdb');
  }
  for (const allow of [['*'], ['...'], ['regex(.*)'], 'any']) refused(allow, 'FLUSHDB');
  allowed(['* ...', 'FLUSHDB'], 'FLUSHDB', 'FLUSHDB');
  allowed(['CONFIG SET ...'], 'CONFIG SET maxmemory 1');
  allowed(['config set maxmemory *'], 'Config Set maxmemory 1');
  refused(['CONFIG ...'], 'CONFIG SET maxmemory 1');
  allowed(['CONFIG'], 'config');
  allowed(['client kill ...'], 'CLIENT KILL ID 1');
  allowed(['ACL SETUSER *'], 'acl setuser x');
  allowed(['CONFIG GET requirepass'], 'CONFIG GET requirepass');
  allowed(['config get requirepass'], 'config get requirepass');
  allowed(['regex(CONFIG GET requirepass)'], 'config get requirepass');
  allowed(['CONFIG GET \\*'], 'CONFIG GET *');
  allowed(['CONFIG GET maxmemory requirepass'], 'CONFIG GET maxmemory requirepass');
  refused(['CONFIG GET requirepass'], 'CONFIG GET REQUIREPASS');
  refused(['CONFIG GET requirepass ...'], 'CONFIG GET requirepass masterauth');
  allowed(['regex(EVAL .*)'], 'EVAL return 0');
  allowed(['regex(EVAL [a-z]+ 0)'], 'eval return 0');
  allowed(['XREAD BLOCK ...'], 'XREAD BLOCK 0 STREAMS s $');
  allowed(['regex(XREAD BLOCK [0-9]+ STREAMS .*)'], 'xread BLOCK 0 STREAMS s $');
  refused(['XREAD BLOCK ...'], 'XREAD block 0 STREAMS s $');
  refused(['XREAD COUNT * BLOCK ...'], 'XREAD COUNT 1 BLOCK 0 STREAMS block 0');
  allowed(['SET k "a"'], 'SET k "a"');
  allowed(['SET * "a"'], 'SET k "a"');
  allowed(['regex(SET k a\\\\b)'], 'SET k a\\b');
  allowed(['SET k é'], 'SET k é');
  refused(['SET k a\u0001b', '* ...'], 'SET k a\u0001b');
  refused(['regex(.*)'], 'GET a\nb');
  for (const command of ['AUTH appuser pw', 'SELECT 1', 'MULTI', 'HELLO 3', 'MONITOR', 'SUBSCRIBE news', 'BLPOP q 0', 'WAIT 1 0']) {
    allowed([`${command.split(' ')[0]} ...`], command);
  }
  allowed(['CLIENT REPLY ON'], 'CLIENT REPLY ON');
  allowed(['REPLCONF ...'], 'REPLCONF listening-port 1');
});

test('whatever the rules say: the commands after which a call cannot read one reply', () => {
  for (const command of ['SYNC', 'sync', 'PSYNC ? -1', 'psync replid 0', 'CLIENT REPLY OFF', 'client reply skip', 'REPLCONF ACK 0', 'replconf getack *', 'REPLCONF listening-port 1 ACK 0']) {
    for (const allow of [[command], ['regex(.*)'], [`regex(${command.toUpperCase().replaceAll('*', '\\*')})`], 'any']) {
      const decision = decideOf(allow, command);
      assert.equal(decision.allowed, false, `${command} with ${JSON.stringify(allow)}`);
      assert.equal(decision.short, 'no single reply');
      assert.match(decision.reason, /^[A-Z ]+ is never allowed on a redis target, whatever the rules say: ksproxy reads one reply to each command, and /);
    }
  }
  assert.equal(fixedRefusal(['CLIENT', 'REPLY', 'ON'], [true, true]), null);
});

test('the match tells which words a rule names, in capitals for the command name and the subcommand', () => {
  const named = (command, rule) => matchCommandNamed(normalizeWords(readCommand(command)), rule);
  assert.deepEqual(named('config set maxmemory 1', 'CONFIG SET ...'), [true, true, false, false]);
  assert.deepEqual(named('CONFIG SET maxmemory 1', 'config * maxmemory *'), [true, false, true, false]);
  assert.deepEqual(named('get Key', 'GET Key'), [true, true]);
  assert.equal(named('GET key', 'GET Key'), null);
  assert.deepEqual(named('KEYS *', 'KEYS \\*'), [true, true]);
  assert.deepEqual(named('eval x 0', 'regex(EVAL x [0-9])'), [true, true, false]);
  assert.equal(named('EVAL x 0', 'regex(eval .*)'), null);
});

// A stand-in server that answers every command at once, except the blocking pops, to which it never answers; it
// keeps each connection so a test can see that the call closed it.
let server;
const connections = [];
before(async () => {
  server = await respServer((words, socket) => {
    if (!connections.includes(socket)) connections.push(socket);
    if (['BLPOP', 'BRPOP'].includes(words[0])) return null;
    return words[0] === 'FLUSHDB' || words[0] === 'SELECT' || words[0] === 'SET' ? '+OK\r\n' : '$1\r\nv\r\n';
  });
});
after(async () => {
  await server.close();
});

const target = (allow) => ({
  kind: 'redis', name: 'c', host: '127.0.0.1', port: server.port, tls: false, db: 0, userEnv: null, passwordEnv: null, allow,
});
const ctx = (input, timeoutMs = 5000) => ({
  secrets: {}, timeoutMs, maxBytes: 65536, signal: new AbortController().signal, input,
});

test('perform reaches the decision of decide with the rule that allowed the command, and names nothing for a reviewer or "any"', async () => {
  const cases = [
    [['FLUSHDB'], 'flushdb'],
    [['* ...', 'FLUSHDB'], 'FLUSHDB'],
    [['SET k "a"'], 'SET k "a"'],
    [['regex(SELECT [0-9])'], 'select 3'],
    [['GET *'], 'GET k'],
    [['regex(\\S+ SET \\S+ \\S+|CONFIG SET \\S+ \\S+)'], 'CONFIG SET maxmemory 1'],
    [['regex(.*|FLUSHDB)'], 'FLUSHDB'],
    [['regex(XREAD COUNT 1 \\S+ .*|XREAD \\S+ \\S+ BLOCK .*)'], 'XREAD COUNT 1 BLOCK 0 STREAMS s $'],
  ];
  for (const [allow, command] of cases) {
    const decision = decideOf(allow, command);
    assert.equal(decision.allowed, true, command);
    const before = server.commands.length;
    assert.equal((await redisKind.perform(target(allow), decision, ctx(command))).exitCode, 0, command);
    assert.deepEqual(server.commands.slice(before), [decision.argv], command);
  }
  const before = server.commands.length;
  const closed = 'FLUSHDB is not allowed here: it changes the whole server or all of its data, and no rule of this target names it';
  for (const [allow, rule] of [[['FLUSHDB'], 'review'], ['any', 'any'], [['GET *'], 'FLUSHDB'], [['* ...', 'FLUSHDB'], '* ...'], [['FLUSHALL'], 'FLUSHALL']]) {
    await assert.rejects(redisKind.perform(target(allow), { allowed: true, rule }, ctx('FLUSHDB')), { message: closed, short: 'server-wide command' }, rule);
  }
  await assert.rejects(redisKind.perform(target(['* ...']), { allowed: true, rule: '* ...' }, ctx('SET k "a"')), { short: 'character """ not allowed' });
  await assert.rejects(redisKind.perform(target(['GET *']), { allowed: true, rule: 'GET *' }, ctx('DEL k')), { short: 'not on allowlist' });
  await assert.rejects(redisKind.perform(target(['SYNC']), { allowed: true, rule: 'SYNC' }, ctx('SYNC')), { short: 'no single reply' });
  await assert.rejects(redisKind.perform(target(['SET k *']), { allowed: true, rule: 'SET k *' }, ctx('SET k a\u0001')), { short: 'character U+0001 not allowed' });
  assert.equal(server.commands.length, before, 'nothing refused reached the server');
});

test('the time limit ends a blocking command that a rule names, and closes its connection', async () => {
  const allow = ['BLPOP ...'];
  const decision = decideOf(allow, 'BLPOP q 0');
  assert.equal(decision.allowed, true);
  const seen = connections.length;
  const started = Date.now();
  const result = await redisKind.perform(target(allow), decision, ctx('BLPOP q 0', 300));
  assert.deepEqual(result, {
    exitCode: null, stdout: '', stderr: '', timedOut: true,
  });
  assert.ok(Date.now() - started < 3000, 'the call ended at its time limit');
  assert.deepEqual(server.commands.at(-1), ['BLPOP', 'q', '0']);
  const socket = connections[seen];
  if (!socket.destroyed) await new Promise((resolve) => { socket.once('close', resolve); });
  assert.equal(socket.destroyed, true, 'the server side of the connection is closed, so the server frees the blocked client');
  const next = await redisKind.perform(target(['GET *']), decideOf(['GET *'], 'GET k'), ctx('GET k'));
  assert.equal(next.stdout, '"v"\n', 'the next call has its own connection');
  assert.notEqual(connections.at(-1), socket);
});

test('the warnings come in the order of the rules, also past allow[9]', () => {
  const allow = ['GET *', 'GET *', 'regex(SYNC)', 'GET *', 'GET *', 'GET *', 'GET *', 'GET *', 'GET *', 'GET *', 'SYNC', 'regex(GET (a+)+)', 'FLUSHDB',
    'regex(PSYNC .*)', 'CLIENT REPLY OFF'];
  assert.deepEqual(redisKind.ruleWarnings({ allow }), [
    'allow[2]: this rule never allows anything: ksproxy cannot read the answer to SYNC',
    'allow[10]: this rule never allows anything: ksproxy cannot read the answer to SYNC',
    'allow[11]: this pattern can be very slow on some inputs',
    'allow[13]: this rule never allows anything: ksproxy cannot read the answer to PSYNC',
    'allow[14]: this rule never allows anything: ksproxy cannot read the answer to CLIENT REPLY OFF',
  ]);
});

test('a space that may be missing after a word names nothing: the rule matches, and the closed word stays refused', () => {
  const refused = (rule, command, short) => {
    const decision = decideOf([rule], command);
    assert.equal(decision.allowed, false, `${command} with ${rule}`);
    assert.equal(decision.short, short, `${command} with ${rule}`);
    assert.equal(decision.unmatched, undefined, `${command} with ${rule}: never reviewed`);
  };
  refused('regex(FLUSHDB ?.*)', 'FLUSHDB', 'server-wide command');
  refused('regex(FLUSHDB ?.*)', 'FLUSHDB x', 'server-wide command');
  refused('regex(EVAL ?.*)', 'EVAL x 0', 'runs server code');
  refused('regex(CONFIG GET requirepass ?.*)', 'CONFIG GET requirepass', 'config pattern or credential refused');
  refused('regex(XREAD BLOCK ?.*)', 'XREAD BLOCK 0 STREAMS s $', 'blocking command');
  // With a plain space, or with nothing but the end after the space that may be missing, the word is named.
  assert.equal(decideOf(['regex(FLUSHDB +.*)'], 'FLUSHDB x').allowed, true);
  assert.equal(decideOf(['regex(CONFIG GET requirepass ?)'], 'CONFIG GET requirepass').allowed, true);
  assert.equal(decideOf(['regex(XREAD BLOCK .*)'], 'XREAD BLOCK 0 STREAMS s $').allowed, true);
});
