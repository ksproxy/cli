import test from 'node:test';
import assert from 'node:assert/strict';
import httpKind from '../src/kinds/http/index.js';
import elasticsearch from '../src/kinds/elasticsearch/index.js';
import rabbitmq from '../src/kinds/rabbitmq/index.js';
import {
  BODY_WORD, matchRequestRule, readRequest, requestWords,
} from '../src/kinds/engines/http.js';
import { httpBlockRefusal, httpRuleWarnings } from '../src/kinds/engines/http-block.js';
import { matchRule } from '../src/allowlist.js';
import { InventoryError, validateInventory } from '../src/inventory.js';
import { reviewRoute } from '../src/tools.js';
import { steady } from './steady.js';

// The three kinds on the http engine, each with a made-up entry, its place in an error and its pathOptions.
const KINDS3 = {
  http: {
    kind: httpKind, entry: { name: 'g', baseUrl: 'https://web1.example.com' }, where: 'http "g"', example: 'GET /api/search', options: {},
  },
  elasticsearch: {
    kind: elasticsearch, entry: { name: 'e', url: 'https://web1.example.com:9200' }, where: 'elasticsearch "e"', example: 'GET /_cat/indices', options: {},
  },
  rabbitmq: {
    kind: rabbitmq, entry: { name: 'm', url: 'https://web1.example.com:15671' }, where: 'rabbitmq "m"', example: 'GET /api/queues', options: { vhostSegment: true },
  },
};
const KEYS = Object.keys(KINDS3);

const one = (key, extra = {}) => validateInventory({ [key]: [{ ...KINDS3[key].entry, ...extra }] })[key][0];
const fails = (key, extra, message) => assert.throws(() => one(key, extra), (err) => {
  assert.ok(err instanceof InventoryError, err.message);
  assert.equal(err.message, `${KINDS3[key].where}: ${message}`);
  return true;
});
const decideRaw = (key, extra, input) => KINDS3[key].kind.decide(one(key, extra), input);
const decideOf = (key, extra, input) => steady(() => decideRaw(key, extra, input));
const blockedText = (n, rule) => `blocked for this target by the rule block[${n}]: ${rule}`;
const isBlocked = (decision, reason) => {
  assert.deepEqual(decision, {
    allowed: false, blocked: true, reason, short: 'blocked',
  });
};
const NO_ENDING = 'a block rule takes no ending: it blocks the request whatever comes with it';
const SLOW = 'this pattern can be very slow on some inputs';
const SLOW_RULE = 'regex(GET .*.*.*.*.*.*.*.*.*.*.*.*x)';
const LONG_PATH = `/${'a'.repeat(250)}`;
const ENDING_WARNING = (n) => `block[${n}]: this pattern looks for +key: or +query:, which are part of a rule and never of the words of a request; it matches only a path segment that holds it`;
const START_WARNING = (n) => `block[${n}]: this pattern never matches: the words of a request are the method in capital letters, then each path segment with its leading "/"`;
const PATH_WARNING = (n, reason) => `block[${n}]: this rule never blocks anything: every request with this path is refused before any rule: ${reason}`;
const DEAD = (i, j) => `allow[${i}]: this rule never allows anything: block[${j}] blocks every command it matches`;

test('block is a key of every http kind: a missing list and [] give [], a list is copied, anything else is an error', () => {
  for (const key of KEYS) {
    assert.deepEqual(one(key).block, [], key);
    assert.deepEqual(one(key, { block: [] }).block, [], key);
    const rules = ['DELETE /...', 'regex(.*secret.*)'];
    const checked = one(key, { block: rules });
    assert.deepEqual(checked.block, rules);
    assert.notEqual(checked.block, rules);
    fails(key, { block: 'any' }, 'block: must be an array of rule strings');
    fails(key, { block: 'GET /x' }, 'block: must be an array of rule strings');
    fails(key, { block: { a: 1 } }, 'block: must be an array of rule strings');
    fails(key, { block: [5] }, 'block[0]: rule must be a string');
    fails(key, { block: ['GET /x', 'regex((a)'] }, 'block[1]: regex does not compile: Invalid regular expression: /(a/: Unterminated group');
    fails(key, { block: ['GET /x', 'GET ... /y'] }, 'block[1]: "..." is only allowed as the last token: GET ... /y');
  }
});

test('a block word rule with an ending is an inventory error, in any letter case and after any white space', () => {
  for (const key of KEYS) {
    for (const rule of [
      'POST /x +body', 'POST /x +body +key:script', 'POST /x +query:_method', 'GET /x +BODY', 'GET /x\t+body', 'GET /x  +query:source',
      'GET /x +', 'GET /x +nothing', 'get /x +body', 'POST /x y +body',
    ]) fails(key, { block: ['GET /a', rule] }, `block[1]: ${NO_ENDING}`);
  }
});

test('a block word rule that the allow check would refuse for its form is an inventory error, never a rule that matches nothing', () => {
  for (const key of KEYS) {
    const form = `block[0]: a block rule is a method and a path, for example ${KINDS3[key].example}, with no ending`;
    // A method in small letters, a path without its leading slash, no path, an extra word, an empty segment, dots not last.
    for (const rule of ['get /x', 'Get /x', 'DELETE x', 'DELETE', 'GET /x y', 'GET /a//b', 'GET /x/', 'GET /.../x', 'GET1 /x']) {
      fails(key, { block: [rule] }, form);
    }
    fails(key, { block: ['CONNECT /x'] }, 'block[0]: the method CONNECT cannot be sent: it asks for a tunnel, and ksproxy sends one request and reads its reply');
  }
  // A whole %2F segment is a form only on rabbitmq, as for allow.
  fails('http', { block: ['GET /api/%2F'] }, 'block[0]: a block rule is a method and a path, for example GET /api/search, with no ending');
  fails('elasticsearch', { block: ['GET /api/%2f'] }, 'block[0]: a block rule is a method and a path, for example GET /_cat/indices, with no ending');
  assert.deepEqual(one('rabbitmq', { block: ['GET /api/queues/%2f/...'] }).block, ['GET /api/queues/%2f/...']);
  // A regex rule is only compiled: its words are its own.
  for (const key of KEYS) assert.deepEqual(one(key, { block: ['regex(get /x \\+body)'] }).block, ['regex(get /x \\+body)']);
});

test('block wins over a matching rule, a rule that names a closed word, "any" and review: blocked, with no unmatched', () => {
  isBlocked(decideOf('http', { allow: ['GET /api/search'], block: ['GET /api/search'] }, { method: 'GET', path: '/api/search' }), blockedText(0, 'GET /api/search'));
  isBlocked(decideOf('http', { allow: 'any', block: ['GET /x', 'DELETE /...'] }, { method: 'DELETE', path: '/api/x' }), blockedText(1, 'DELETE /...'));
  // A rule that names a method outside the six, a body on GET and a method override: block still wins.
  const naming = { allow: ['OPTIONS /api', 'GET /api/search +body', 'POST /x +query:_method'], block: ['OPTIONS /api', '* /api/search', 'regex(POST /x)'] };
  isBlocked(decideOf('http', naming, { method: 'OPTIONS', path: '/api' }), blockedText(0, 'OPTIONS /api'));
  isBlocked(decideOf('http', naming, { method: 'GET', path: '/api/search', body: {} }), blockedText(1, '* /api/search'));
  isBlocked(decideOf('http', naming, { method: 'POST', path: '/x', query: { _method: 'DELETE' } }), blockedText(2, 'regex(POST /x)'));
  // A rule that names a fixed refusal of elasticsearch and rabbitmq: block wins, and the fixed refusal is not looked at.
  isBlocked(decideOf('elasticsearch', { allow: ['POST /_bulk +body'], block: ['POST /_bulk'] }, { method: 'POST', path: '/_bulk', body: [] }), blockedText(0, 'POST /_bulk'));
  isBlocked(decideOf('elasticsearch', { allow: ['DELETE /logs-old'], block: ['DELETE /*'] }, { method: 'DELETE', path: '/logs-old' }), blockedText(0, 'DELETE /*'));
  const publish = { allow: ['POST /api/exchanges/%2F/amq.default/publish +body'], block: ['* /api/exchanges/...'] };
  isBlocked(decideOf('rabbitmq', publish, { method: 'POST', path: '/api/exchanges/%2F/amq.default/publish', body: {} }), blockedText(0, '* /api/exchanges/...'));
  // review: the same request without the block field goes to the reviewer; with it, never.
  for (const key of KEYS) {
    const target = { ...one(key, { allow: ['GET /other'] }), review: true };
    const input = { method: 'GET', path: '/api/queues' };
    const open = steady(() => KINDS3[key].kind.decide(target, input));
    assert.equal(open.unmatched, true, key);
    assert.notEqual(reviewRoute(key, open, true), null, key);
    const blocked = steady(() => KINDS3[key].kind.decide({ ...target, block: ['GET /api/...'] }, input));
    isBlocked(blocked, blockedText(0, 'GET /api/...'));
    assert.equal(reviewRoute(key, blocked, true), null, key);
    const any = steady(() => KINDS3[key].kind.decide({ ...target, allow: 'any', block: ['regex(.*)'] }, input));
    isBlocked(any, blockedText(0, 'regex(.*)'));
  }
});

test('a block word rule blocks the request with a body and without one; the method is matched in capitals, as the reader gives it', () => {
  for (const key of KEYS) {
    const extra = { allow: 'any', block: ['POST /api/x'] };
    isBlocked(decideOf(key, extra, { method: 'POST', path: '/api/x' }), blockedText(0, 'POST /api/x'));
    isBlocked(decideOf(key, extra, { method: 'POST', path: '/api/x', body: { a: 1 } }), blockedText(0, 'POST /api/x'));
    isBlocked(decideOf(key, extra, { method: 'post', path: '/api/x', body: [] }), blockedText(0, 'POST /api/x'));
    isBlocked(decideOf(key, extra, { method: 'pOsT', path: '/api/x' }), blockedText(0, 'POST /api/x'));
    // * as the method matches every method, also one outside the six, which a rule of allow must name.
    const star = { allow: ['OPTIONS /api/x'], block: ['* /api/x'] };
    isBlocked(decideOf(key, star, { method: 'options', path: '/api/x' }), blockedText(0, '* /api/x'));
  }
});

test('a regex block rule sees +body as a word: \\+body blocks only a request with a body, and a pattern without it blocks both', () => {
  for (const key of KEYS) {
    const withBody = { allow: 'any', block: ['regex(POST /api /x \\+body)'] };
    isBlocked(decideOf(key, withBody, { method: 'POST', path: '/api/x', body: {} }), blockedText(0, 'regex(POST /api /x \\+body)'));
    assert.notEqual(decideOf(key, withBody, { method: 'POST', path: '/api/x' }).blocked, true);
    const both = { allow: 'any', block: ['regex(POST /api /x)'] };
    isBlocked(decideOf(key, both, { method: 'POST', path: '/api/x', body: {} }), blockedText(0, 'regex(POST /api /x)'));
    isBlocked(decideOf(key, both, { method: 'POST', path: '/api/x' }), blockedText(0, 'regex(POST /api /x)'));
    // A pattern that looks for +body anywhere: the body word, and a segment that holds +body.
    const anywhere = { allow: 'any', block: ['regex(.*\\+body.*)'] };
    isBlocked(decideOf(key, anywhere, { method: 'PUT', path: '/api/y', body: {} }), blockedText(0, 'regex(.*\\+body.*)'));
    isBlocked(decideOf(key, anywhere, { method: 'GET', path: '/api/a+body' }), blockedText(0, 'regex(.*\\+body.*)'));
    assert.notEqual(decideOf(key, anywhere, { method: 'GET', path: '/api/y' }).blocked, true);
    // No warning: the pattern matches where it is written.
    assert.deepEqual(httpRuleWarnings(one(key, { allow: ['GET /x'], block: ['regex(POST /api /x \\+body)', 'regex(.*[+]body.*)'] }), KINDS3[key].options), []);
  }
});

test('the refusal names the first rule of the list that matches, with the body word or without it', () => {
  const words = { method: 'POST', path: '/x', body: {} };
  isBlocked(decideOf('http', { allow: 'any', block: ['regex(POST /x)', 'regex(.*\\+body)'] }, words), blockedText(0, 'regex(POST /x)'));
  isBlocked(decideOf('http', { allow: 'any', block: ['regex(.*\\+body)', 'regex(POST /x)'] }, words), blockedText(0, 'regex(.*\\+body)'));
  isBlocked(decideOf('http', { allow: 'any', block: ['GET /y', 'regex(.*\\+body)', 'POST /x'] }, words), blockedText(1, 'regex(.*\\+body)'));
  isBlocked(decideOf('http', { allow: 'any', block: ['GET /y', 'POST /x', 'regex(.*\\+body)'] }, words), blockedText(1, 'POST /x'));
  // httpBlockRefusal on its own: null without a list, with [] and when no rule matches.
  const request = readRequest(words);
  assert.equal(httpBlockRefusal(request, undefined), null);
  assert.equal(httpBlockRefusal(request, []), null);
  assert.equal(steady(() => httpBlockRefusal(request, ['GET /x', 'regex(GET.*)'])), null);
});

test('block is tried after the reader and before every check, fixed refusal and rule', () => {
  const all = { allow: 'any', block: ['regex(.*)', '* /...'] };
  // The reader comes first: its text, never the block text.
  for (const key of KEYS) {
    for (const [input, short] of [
      [{ method: 'GET', path: 'x' }, 'path not absolute'],
      [{ method: 'GET', path: '/a/' }, 'empty segment'],
      [{ method: 'GET', path: '//a' }, 'empty segment'],
      [{ method: 'GET', path: '/a/../b' }, 'dot segment'],
      [{ method: 'GET', path: '/a%2Fb' }, 'encoded separator'],
      [{ method: 'GET', path: '/a?b=1' }, 'query in path'],
      [{ method: 'CONNECT', path: '/a' }, 'method not allowed'],
      [{ method: 'GET1', path: '/a' }, 'method not allowed'],
      [{ method: 'GET', path: '/a', extra: 1 }, 'unknown field'],
    ]) assert.equal(decideOf(key, all, input).short, short, `${key} ${JSON.stringify(input)}`);
  }
  // After it, the block text, not the text of a check or a fixed refusal.
  for (const [key, input] of [
    ['http', { method: 'OPTIONS', path: '/x' }],
    ['http', { method: 'GET', path: '/x', body: {} }],
    ['http', { method: 'POST', path: '/x', query: { _method: 'DELETE' } }],
    ['elasticsearch', { method: 'POST', path: '/_bulk', body: {} }],
    ['elasticsearch', { method: 'DELETE', path: '/_all' }],
    ['elasticsearch', { method: 'DELETE', path: '/' }],
    ['elasticsearch', { method: 'POST', path: '/x/_search', body: { script: 1 } }],
    ['elasticsearch', { method: 'GET', path: '/x/_search', query: { source: '{}' } }],
    ['rabbitmq', { method: 'GET', path: '/' }],
    ['rabbitmq', { method: 'DELETE', path: '/api/queues/%2F/q/contents' }],
  ]) isBlocked(decideOf(key, all, input), blockedText(0, 'regex(.*)'));
  // Without the block, the same requests are refused by the check or the fixed refusal.
  assert.equal(decideOf('elasticsearch', { allow: 'any' }, { method: 'POST', path: '/_bulk', body: {} }).short, '_bulk refused');
  assert.equal(decideOf('rabbitmq', { allow: 'any' }, { method: 'GET', path: '/' }).short, 'not an api path');
});

test('a slow regex block rule counts as matching, and a request longer than 1000 characters is refused by every regex block rule', () => {
  for (const key of KEYS) {
    const slow = decideRaw(key, { allow: 'any', block: ['GET /y', SLOW_RULE] }, { method: 'GET', path: LONG_PATH });
    isBlocked(slow, `blocked for this target: the rule block[1] ${SLOW_RULE} took longer than 100 ms on this command, so it counts as matching`);
    // What is counted: the method, each path segment with its slash, joined by single spaces, and " +body" with a body.
    const exactly = `/${'a'.repeat(1000 - 'GET /'.length)}`;
    // One segment of 995 characters, a path of 996, gives 1000 and passes; a segment of 996 gives 1001 and is refused.
    assert.equal(exactly.length, 996);
    assert.equal(requestWords(readRequest({ method: 'GET', path: exactly })).join(' ').length, 1000);
    assert.equal(requestWords(readRequest({ method: 'GET', path: `${exactly}a` })).join(' ').length, 1001);
    // A path holds only ASCII characters: an emoji is refused by the reader, and written as percent codes it counts 12.
    assert.equal(decideOf(key, { allow: 'any', block: ['regex(.*)'] }, { method: 'GET', path: '/\u{1F600}' }).short, 'character U+1F600 not allowed');
    assert.equal(requestWords(readRequest({ method: 'GET', path: '/%F0%9F%98%80' })).join(' ').length, 'GET /'.length + 12);
    const regex = { allow: 'any', block: ['GET /nothing', 'regex(nothing)'] };
    assert.deepEqual(decideOf(key, regex, { method: 'GET', path: exactly }), decideOf(key, { allow: 'any' }, { method: 'GET', path: exactly }));
    const long = 'blocked for this target: the command is longer than 1000 characters, so the rule block[1] regex(nothing) counts as matching';
    isBlocked(decideOf(key, regex, { method: 'GET', path: `${exactly}a` }), long);
    // Two segments are a space longer than one: /a/b is the words /a /b.
    isBlocked(decideOf(key, regex, { method: 'GET', path: `/${'a'.repeat(1000 - 'GET /'.length - 2)}/b` }), long);
    // A body adds " +body": 994 characters without it are 1000 with it, and 995 are 1001.
    const short = `/${'a'.repeat(994 - 'GET /'.length)}`;
    assert.deepEqual(decideOf(key, regex, { method: 'PUT', path: short, body: {} }), decideOf(key, { allow: 'any' }, { method: 'PUT', path: short, body: {} }));
    isBlocked(decideOf(key, regex, { method: 'PUT', path: `${short}a`, body: {} }), long);
    // A word rule has no length limit.
    const words = { allow: 'any', block: ['GET /nothing'] };
    assert.deepEqual(decideOf(key, words, { method: 'GET', path: `${exactly}a` }), decideOf(key, { allow: 'any' }, { method: 'GET', path: `${exactly}a` }));
  }
});

test('ruleWarnings: the slow block rules, the dead allow rules, and every block rule that can never match', () => {
  for (const key of KEYS) {
    const { kind, options } = KINDS3[key];
    const warn = (allow, block) => kind.ruleWarnings(one(key, { allow, block }));
    assert.deepEqual(warn(['GET /x'], [SLOW_RULE]), [`block[0]: ${SLOW}`]);
    assert.deepEqual(httpRuleWarnings(one(key, { allow: ['GET /x'], block: [SLOW_RULE] }), options), [`block[0]: ${SLOW}`]);
    // A rule that a block rule covers, judged without the endings of allow; a regex rule only against the same text.
    assert.deepEqual(warn(['GET /x', 'POST /x +body', 'GET /y/*', 'GET /y/...', '* /z', 'regex(GET /w)', 'GET /v'], ['POST /x', 'GET /x', '* /y/...', '* /z', 'regex(GET /w)', 'regex(GET /v)']), [
      DEAD(0, 1), DEAD(1, 0), DEAD(2, 2), DEAD(3, 2), DEAD(4, 3), DEAD(5, 4),
    ]);
    // Not covered: a narrower block rule, a method that differs, a star of allow under a literal of block.
    assert.deepEqual(warn(['GET /x/*', 'GET /x', '* /x', 'GET /...'], ['GET /x/a', 'DELETE /x', 'GET /y/...']), []);
    // The order: the block warnings first, in the order of the block rules, then the allow warnings in theirs.
    assert.deepEqual(warn([SLOW_RULE, 'GET /x', 'GET /y'], ['GET /y', 'regex(.*\\+key:a.*)', SLOW_RULE, 'regex(get /x)', 'GET /a;b']), [
      ENDING_WARNING(1), `block[2]: ${SLOW}`, START_WARNING(3), PATH_WARNING(4, 'path may not contain ";"'), `allow[0]: ${SLOW}`, DEAD(0, 2), DEAD(2, 0),
    ]);
    // The example of the pages.
    assert.deepEqual(warn(['POST /api/orders +body'], ['POST /api/...']), [DEAD(0, 0)]);
    // "any" gives no cover warning.
    assert.deepEqual(warn('any', ['* /...', 'regex(.*)']), []);
  }
  // The plain http warning comes after them.
  assert.deepEqual(httpKind.ruleWarnings(one('http', { baseUrl: 'http://web1.example.com', allow: ['GET /x'], block: ['GET /x'] })), [
    DEAD(0, 0), 'baseUrl: plain http: any credential, every request and every answer travel without TLS, and anyone on the way to the server can read them; use https when the server has it',
  ]);
  assert.deepEqual(rabbitmq.ruleWarnings(one('rabbitmq', { url: 'http://web1.example.com:15672', allow: ['GET /api/queues/%2f/x'], block: ['GET /api/queues/%2F/x'] })).length, 2);
});

test('a regex block rule that looks for +key: or +query: is accepted and warned about: those are never words of a request', () => {
  for (const key of KEYS) {
    const warn = (block) => httpRuleWarnings(one(key, { allow: ['GET /x'], block }), KINDS3[key].options);
    for (const text of ['.*\\+key:.*', '.*[+]key:x.*', '.*\\+query:_method.*', '.*[+]QUERY:.*', 'POST /x \\+Key:script']) {
      assert.deepEqual(warn([`regex(${text})`]), [ENDING_WARNING(0)], text);
    }
    for (const text of ['.*\\+key.*', '.*\\+body.*', '.*\\x2bkey:.*', '.*key:.*', 'GET /x']) assert.deepEqual(warn([`regex(${text})`]), [], text);
    // It can match only a segment that holds the text.
    const rule = 'regex(.*\\+query:_method.*)';
    isBlocked(decideOf(key, { allow: 'any', block: [rule] }, { method: 'GET', path: '/api/a+query:_method' }), blockedText(0, rule));
    const override = { method: 'POST', path: '/api/x', query: { _method: 'DELETE' } };
    assert.notEqual(decideOf(key, { allow: ['POST /api/x +query:_method'], block: [rule] }, override).blocked, true);
  }
});

test('a regex block rule that starts with a method in small letters, or a path word without its slash, is warned about only when that is sure', () => {
  for (const key of KEYS) {
    const warn = (rule) => httpRuleWarnings({ ...one(key, { allow: ['GET /x'] }), block: [rule] }, KINDS3[key].options);
    for (const rule of ['regex(get /x)', 'regex(delete /api .*)', 'regex(DELETE api.*)', 'regex(Get .*)', 'regex(DELETE x.*)', 'regex(DELETE logs .*)', 'regex(GET _all)', 'regex(GET a+ .*)', 'regex(GET -x)',
      'regex(get)', 'regex(delete.*)', 'regex(Delete.*)', 'regex(^get .*)', 'regex(get|post)', 'regex((?:delete|put) .*)', 'regex((get) .*)', 'regex(^(?<m>delete) .*)',
      'regex(get|DELETE x)', 'regex(Ge+T .*)', 'regex( x.*)', 'regex(^ _all)']) {
      assert.deepEqual(warn(rule), [START_WARNING(0)], rule);
      // It never matches: not with "any", whatever the request.
      for (const input of [{ method: 'get', path: '/x' }, { method: 'DELETE', path: '/x' }, { method: 'GET', path: '/_all' }, { method: 'GET', path: '/a' }]) {
        assert.notEqual(decideOf(key, { allow: 'any', block: [rule] }, input).blocked, true, `${rule} ${input.path}`);
      }
    }
    // Not sure, so no warning: an alternative, an optional letter, a class, a group, a pattern that does not start with a word and a space.
    for (const rule of ['regex(get /x|GET /y)', 'regex(GET a? .*)', 'regex(GET a* .*)', 'regex(GET a{0,1}/x)', 'regex(GET [a/]x)', 'regex(GET (/x))', 'regex(GET \\+body)',
      'regex(GET /x)', 'regex(.*get.*)', 'regex(GET)', 'regex(GET\\s/x)', 'regex(GET .*)', 'regex((?i:delete) .*)', 'regex((?:get)? .*)', 'regex(get|POST .*)',
      'regex(|get)', 'regex((?=G)GET .*)', 'regex(De?LETE .*)', 'regex([d]elete .*)', 'regex(\\x64elete .*)', 'regex(G?et .*)']) {
      assert.deepEqual(warn(rule), [], rule);
    }
  }
});

test('a block word rule whose path the reader always refuses is warned about; the rest of its form is an error', () => {
  const cases = [
    ['GET /a;b', 'path may not contain ";"'],
    ['GET /a@b', 'path may not contain "@"'],
    ['GET /a?b', 'path may not contain "?" or "#": give the query in query'],
    ['GET /x/../y', 'path may not contain a "." or ".." segment'],
    ['GET /x/./...', 'path may not contain a "." or ".." segment'],
    ['GET /a%2Fb', 'path may not encode "/", "\\", ".", ";", "%" or a control character'],
    ['GET /a%2fb', 'path may not encode "/", "\\", ".", ";", "%" or a control character'],
    ['GET /%2e', 'path may not encode "/", "\\", ".", ";", "%" or a control character'],
    ['* /a%zz/*', 'path has a "%" that is not followed by two hex digits'],
    ['DELETE /%C0%AE', 'path has a percent-encoding that is not valid UTF-8'],
    ['GET /café', 'path may not contain the character U+00E9'],
    ['GET /a"b', 'path may not contain the character """'],
    [`GET /${'a'.repeat(2048)}`, 'path is longer than 2048 bytes'],
  ];
  for (const key of KEYS) {
    for (const [rule, reason] of cases) {
      assert.deepEqual(httpRuleWarnings(one(key, { allow: ['GET /x'], block: [rule] }), KINDS3[key].options), [PATH_WARNING(0, reason)], `${key} ${rule}`);
    }
    // A path that a request can have: no warning. A star stands for one segment, dots for none.
    for (const rule of ['GET /', '* /...', 'GET /*', 'GET /\\*', 'GET /logs-*', 'GET /%C3%A9', `GET /${'a'.repeat(2047)}`, `GET /${'a'.repeat(2045)}/*`, 'GET /a+b:c']) {
      assert.deepEqual(httpRuleWarnings(one(key, { allow: 'any', block: [rule] }), KINDS3[key].options), [], `${key} ${rule}`);
    }
  }
  // A whole %2F segment is a path only on rabbitmq, where it is accepted in either letter case.
  assert.deepEqual(rabbitmq.ruleWarnings(one('rabbitmq', { block: ['GET /api/queues/%2F/*', 'GET /api/queues/%2f'] })), []);
});

test('the agent is told the block list, and list_targets and the record give it only when it is not empty', () => {
  for (const key of KEYS) {
    const { kind } = KINDS3[key];
    const target = one(key, { allow: ['GET /api/x'], block: ['DELETE /...', 'regex(.*secret.*)'] });
    const notes = kind.agentSection(target);
    assert.ok(notes.includes('- Allowed requests: GET /api/x\n- Blocked requests: DELETE /...; regex(.*secret.*) (refused whatever is allowed, and never sent to a reviewer)\n'), notes);
    const bare = one(key, { allow: ['GET /api/x'] });
    assert.ok(!kind.agentSection(bare).includes('Blocked'));
    assert.equal(kind.agentSection(bare), kind.agentSection({ ...bare, block: undefined }));
    assert.deepEqual(kind.record({ target }, { reviewed: false }).block, ['DELETE /...', 'regex(.*secret.*)']);
    const record = kind.record({ target: bare }, { reviewed: false });
    assert.equal('block' in record, false);
    assert.deepEqual(Object.keys(kind.record({ target }, { reviewed: false })).slice(3, 5), ['allow', 'block']);
  }
});

// The requests of the tables, for each kind.
const REQUESTS = {
  http: [
    { method: 'GET', path: '/api/search' }, { method: 'get', path: '/api/search' }, { method: 'DELETE', path: '/api/x' },
    { method: 'POST', path: '/api/ds/query', body: { a: 1 } }, { method: 'POST', path: '/api/ds/query' }, { method: 'OPTIONS', path: '/api' },
    { method: 'GET', path: '/api/search', body: {} }, { method: 'POST', path: '/x', query: { _method: 'DELETE' } }, { method: 'GET', path: '/a//b' },
    { method: 'GET', path: '/' }, { method: 'GET', path: '/%6Cogs' }, { method: 'GET', path: '/api/secret', query: { q: 'secret' } },
    { method: 'PATCH', path: '/api/x/-y' }, { method: 'GET', path: LONG_PATH }, { method: 'GET', path: '/*' },
  ],
  elasticsearch: [
    { method: 'GET', path: '/_cat/indices' }, { method: 'POST', path: '/_bulk', body: [] }, { method: 'DELETE', path: '/logs-old' },
    { method: 'DELETE', path: '/_all' }, { method: 'POST', path: '/logs/_search', body: { query: {} } }, { method: 'PUT', path: '/logs/_mapping', body: {} },
    { method: 'POST', path: '/logs/_update/1', body: { script: 'x' } }, { method: 'GET', path: '/logs/_search', query: { source: '{}' } },
    { method: 'DELETE', path: '/%6Cogs-old' }, { method: 'GET', path: '/' }, { method: 'POST', path: '/_msearch', body: [{ index: 'secret' }] },
  ],
  rabbitmq: [
    { method: 'GET', path: '/api/queues/%2F/orders' }, { method: 'GET', path: '/api/queues/%2f/orders' }, { method: 'DELETE', path: '/api/queues/%2F/orders/contents' },
    { method: 'POST', path: '/api/exchanges/%2F/amq.default/publish', body: {} }, { method: 'GET', path: '/healthz' }, { method: 'PUT', path: '/api/users/x', body: {} },
    { method: 'DELETE', path: '/api/queues/%2F/orders', query: { 'if-empty': 'true' } }, { method: 'GET', path: '/' }, { method: 'POST', path: '/api/definitions', body: {} },
  ],
};
const ALLOWS = {
  http: ['any', [], ['GET /api/search', 'POST /api/ds/query +body', 'OPTIONS /api', 'GET /api/search +body', 'POST /x +query:_method', 'regex(GET /api /v[12])'], ['* /...'], ['regex(.*)']],
  elasticsearch: ['any', ['GET /_cat/...', 'POST /_bulk +body', 'DELETE /logs-old', 'POST /*/_search +body', 'POST /*/_update/* +body +key:script'], ['* /...', '* /... +body']],
  rabbitmq: ['any', ['GET /api/queues/...', 'DELETE /api/queues/%2F/orders/contents', 'POST /api/exchanges/%2F/amq.default/publish +body', 'GET /healthz'], ['* /...']],
};
const BLOCKS = [
  ['DELETE /...'], ['* /api/...'], ['regex(.*secret.*)'], ['regex(POST .* \\+body)'], ['GET /api/search', 'regex(.*)'], ['* /*'], ['GET /'],
  ['POST /_bulk', 'DELETE /*'], ['* /api/queues/%2f/...'], ['regex(GET .*)', SLOW_RULE], ['regex(get /x)', 'GET /a;b', 'regex(.*\\+key:.*)'],
];

// Whether a block list matches the request, judged here on its own: a word rule against the words without the body word,
// a regex rule against the words with it and without it, a slow one and one on more than 1000 characters as matching.
function expectedBlocked(input, block, options) {
  let request;
  try {
    request = readRequest(input, options);
  } catch {
    return false;
  }
  const words = requestWords(request);
  const forms = words.at(-1) === BODY_WORD ? [words, words.slice(0, -1)] : [words];
  return block.some((rule) => {
    if (!rule.startsWith('regex(')) return matchRequestRule(forms.at(-1), rule, options);
    if (rule === SLOW_RULE && words.join(' ').length > 200) return true;
    return forms.some((form) => form.join(' ').length > 1000 || matchRule(form, rule));
  });
}

test('only narrower (a): without block, with [] and with undefined, every decision, warning, note and record is as on the base', () => {
  for (const key of KEYS) {
    const { kind } = KINDS3[key];
    for (const allow of ALLOWS[key]) {
      const base = one(key, { allow });
      const { block: _, ...without } = base;
      const forms = [without, base, { ...base, block: undefined }, { ...base, block: [] }];
      for (const input of REQUESTS[key]) {
        const decisions = forms.map((target) => steady(() => kind.decide(target, input)));
        for (const decision of decisions.slice(1)) assert.deepEqual(decision, decisions[0], `${key} ${JSON.stringify(allow)} ${JSON.stringify(input)}`);
        assert.equal('blocked' in decisions[0], false);
      }
      const warnings = forms.map((target) => kind.ruleWarnings(target));
      for (const warning of warnings.slice(1)) assert.deepEqual(warning, warnings[0]);
      const notes = forms.map((target) => kind.agentSection(target));
      for (const note of notes.slice(1)) assert.equal(note, notes[0]);
      const records = forms.map((target) => kind.record({ target }, { reviewed: false }));
      for (const record of records.slice(1)) assert.deepEqual(record, records[0]);
    }
  }
});

test('only narrower (b): with a block list, a request is refused with the block text when a rule matches, else decided as without it', () => {
  let blocked = 0;
  let same = 0;
  for (const key of KEYS) {
    const { kind, options } = KINDS3[key];
    for (const allow of ALLOWS[key]) {
      for (const block of BLOCKS) {
        const target = { ...one(key, { allow }), block };
        const without = { ...target, block: [] };
        for (const input of REQUESTS[key]) {
          const decision = steady(() => kind.decide(target, input));
          const at = `${key} ${JSON.stringify(allow)} ${JSON.stringify(block)} ${JSON.stringify(input)}`;
          if (expectedBlocked(input, block, options)) {
            assert.deepEqual(Object.keys(decision), ['allowed', 'blocked', 'reason', 'short'], at);
            assert.equal(decision.allowed, false, at);
            assert.equal(decision.short, 'blocked', at);
            assert.match(decision.reason, /^blocked for this target/, at);
            blocked += 1;
          } else {
            assert.deepEqual(decision, steady(() => kind.decide(without, input)), at);
            same += 1;
          }
        }
      }
    }
  }
  assert.ok(blocked > 100 && same > 100, `${blocked} ${same}`);
});

// The forms that a block rule does not see, each pinned as it really decides.
const DOES_NOT_BLOCK = (key, extra, input) => {
  const decision = decideOf(key, extra, input);
  assert.notEqual(decision.blocked, true, `${key} ${JSON.stringify(extra.block)} ${JSON.stringify(input)}`);
  return decision;
};

test('forms on every http kind: the query, letter case of the path and of a percent code, a percent form, and * on every segment', () => {
  for (const key of KEYS) {
    // The query is never in the words: a block rule, even regex(.*secret.*), does not see it.
    assert.equal(DOES_NOT_BLOCK(key, { allow: 'any', block: ['regex(.*secret.*)'] }, { method: 'GET', path: '/api/x', query: { q: 'secret' } }).allowed, true);
    // A method override in the query: the request is a POST, so DELETE /api/x does not see it. A rule of allow must name it.
    const override = { method: 'POST', path: '/api/x', query: { _method: 'DELETE' } };
    assert.equal(DOES_NOT_BLOCK(key, { allow: ['POST /api/x +query:_method'], block: ['DELETE /api/x'] }, override).allowed, true);
    assert.equal(DOES_NOT_BLOCK(key, { allow: 'any', block: ['DELETE /api/x'] }, override).short, 'method override refused');
    // Letter case of a path segment: compared as written.
    assert.equal(DOES_NOT_BLOCK(key, { allow: 'any', block: ['GET /api/secret'] }, { method: 'GET', path: '/api/SECRET' }).allowed, true);
    assert.equal(DOES_NOT_BLOCK(key, { allow: 'any', block: ['regex(.*secret.*)'] }, { method: 'GET', path: '/api/Secret' }).allowed, true);
    // A letter written as a percent code, and the letter case of a percent code: other words.
    assert.equal(DOES_NOT_BLOCK(key, { allow: 'any', block: ['GET /api/logs'] }, { method: 'GET', path: '/api/%6Cogs' }).allowed, true);
    assert.equal(DOES_NOT_BLOCK(key, { allow: 'any', block: ['GET /api/caf%C3%A9'] }, { method: 'GET', path: '/api/caf%c3%a9' }).allowed, true);
    isBlocked(decideOf(key, { allow: 'any', block: ['GET /api/caf%C3%A9'] }, { method: 'GET', path: '/api/caf%C3%A9' }), blockedText(0, 'GET /api/caf%C3%A9'));
    // A trailing slash, //, .., an encoded slash or dot: the reader refuses them before any rule, so nothing reaches the server.
    for (const path of ['/api/x/', '/api//x', '/api/../x', '/api%2Fx', '/api/%2E%2E/x', '/api/x;']) {
      const decision = decideOf(key, { allow: 'any', block: ['regex(.*)'] }, { method: 'GET', path });
      assert.equal(decision.allowed, false, path);
      assert.notEqual(decision.blocked, true, path);
    }
    // * is one segment, whatever it starts with: no word of a request starts with "-".
    isBlocked(decideOf(key, { allow: 'any', block: ['PATCH /api/*'] }, { method: 'PATCH', path: '/api/-x' }), blockedText(0, 'PATCH /api/*'));
    // A star rule does not see a longer path: write ... to block whatever follows.
    assert.equal(DOES_NOT_BLOCK(key, { allow: 'any', block: ['DELETE /api/*'] }, { method: 'DELETE', path: '/api/x/y' }).allowed, true);
    isBlocked(decideOf(key, { allow: 'any', block: ['DELETE /api/...'] }, { method: 'DELETE', path: '/api/x/y' }), blockedText(0, 'DELETE /api/...'));
    // The pattern sees each segment with its slash, separated by a space: regex(.*api/x.*) never matches.
    assert.equal(DOES_NOT_BLOCK(key, { allow: 'any', block: ['regex(.*api/x.*)'] }, { method: 'GET', path: '/api/x' }).allowed, true);
    isBlocked(decideOf(key, { allow: 'any', block: ['regex(.*/api /x.*)'] }, { method: 'GET', path: '/api/x' }), blockedText(0, 'regex(.*/api /x.*)'));
  }
});

test('forms on http: the body of a request is never in the words', () => {
  const extra = { allow: ['POST /api/graphql +body'], block: ['regex(.*delete.*)', 'DELETE /api/users/...'] };
  assert.equal(DOES_NOT_BLOCK('http', extra, { method: 'POST', path: '/api/graphql', body: { query: 'mutation { deleteUser(id: 1) }' } }).allowed, true);
});

test('forms on elasticsearch: actions in a body, index patterns, aliases, _all, comma lists and percent forms of an index', () => {
  const wide = (block) => ({ allow: ['* /...', '* /... +body', 'POST /_bulk +body', 'POST /_msearch +body', 'POST /*/_update/* +body +key:script'], block });
  // An action inside a _bulk body: DELETE /logs-old does not see a delete of logs-old in it.
  const bulk = { method: 'POST', path: '/_bulk', body: [{ delete: { _index: 'logs-old', _id: '1' } }] };
  assert.equal(DOES_NOT_BLOCK('elasticsearch', wide(['DELETE /logs-old', 'regex(.*logs-old.*)']), bulk).allowed, true);
  // A search body and _msearch: the index of a _msearch is in its body.
  const msearch = { method: 'POST', path: '/_msearch', body: [{ index: 'secret' }, { query: { match_all: {} } }] };
  assert.equal(DOES_NOT_BLOCK('elasticsearch', wide(['POST /secret/_search', 'regex(.*secret.*)']), msearch).allowed, true);
  // A search on every index: POST /_search reads secret too, and POST /secret/_search does not see it.
  assert.equal(DOES_NOT_BLOCK('elasticsearch', wide(['POST /secret/_search']), { method: 'POST', path: '/_search', body: {} }).allowed, true);
  // A script in a body that a rule names.
  const update = { method: 'POST', path: '/logs/_update/1', body: { script: { source: 'ctx.op = "delete"' } } };
  assert.equal(DOES_NOT_BLOCK('elasticsearch', wide(['regex(.*script.*)', 'regex(.*delete.*)']), update).allowed, true);
  // An index pattern, an alias, _all and a comma list reach logs-old by other words.
  for (const path of ['/logs-o*/_search', '/logs-alias/_search', '/_all/_search', '/logs-old,orders/_search', '/%6Cogs-old/_search', '/LOGS-OLD/_search']) {
    assert.equal(DOES_NOT_BLOCK('elasticsearch', wide(['POST /logs-old/...']), { method: 'POST', path, body: {} }).allowed, true, path);
  }
  // The fixed refusals compare a segment decoded and in lower case; a block rule compares it as written.
  isBlocked(decideOf('elasticsearch', wide(['POST /_bulk']), { method: 'POST', path: '/_bulk', body: [] }), blockedText(0, 'POST /_bulk'));
  assert.equal(DOES_NOT_BLOCK('elasticsearch', wide(['POST /_bulk']), { method: 'POST', path: '/_b%75lk', body: [] }).short, '_bulk refused');
  assert.equal(DOES_NOT_BLOCK('elasticsearch', { allow: 'any', block: ['DELETE /logs-old'] }, { method: 'DELETE', path: '/%6Cogs-old' }).short, 'index delete refused');
  // The query: source carries a whole body, which no block rule sees.
  const source = { method: 'GET', path: '/logs/_search', query: { source: '{"query":{"match_all":{}}}', source_content_type: 'application/json' } };
  assert.equal(DOES_NOT_BLOCK('elasticsearch', { allow: ['GET /logs/_search +query:source +query:source_content_type'], block: ['regex(.*match_all.*)', 'POST /logs/_search'] }, source).allowed, true);
});

test('forms on rabbitmq: the default virtual host in either letter case is one word; other virtual hosts, a body and the query are not seen', () => {
  const wide = (block) => ({ allow: ['* /...', '* /... +body'], block });
  isBlocked(decideOf('rabbitmq', wide(['DELETE /api/queues/%2F/...']), { method: 'DELETE', path: '/api/queues/%2f/orders' }), blockedText(0, 'DELETE /api/queues/%2F/...'));
  isBlocked(decideOf('rabbitmq', wide(['DELETE /api/queues/%2f/...']), { method: 'DELETE', path: '/api/queues/%2F/orders' }), blockedText(0, 'DELETE /api/queues/%2f/...'));
  // Another virtual host written with a percent code.
  assert.equal(DOES_NOT_BLOCK('rabbitmq', wide(['DELETE /api/queues/shop/...']), { method: 'DELETE', path: '/api/queues/sh%6Fp/orders' }).allowed, true);
  // A body that makes queues and users: POST /api/definitions is not PUT /api/users/...
  const definitions = { method: 'POST', path: '/api/definitions', body: { users: [{ name: 'x' }] } };
  assert.equal(DOES_NOT_BLOCK('rabbitmq', { allow: ['POST /api/definitions +body'], block: ['PUT /api/users/...'] }, definitions).allowed, true);
  // The query: DELETE of a queue with if-empty is the same words as without it.
  isBlocked(decideOf('rabbitmq', wide(['DELETE /api/queues/%2F/*']), { method: 'DELETE', path: '/api/queues/%2F/orders', query: { 'if-empty': 'true' } }), blockedText(0, 'DELETE /api/queues/%2F/*'));
});

test('perform reads the same request as decide, so the block list needs no second check there', () => {
  for (const key of KEYS) {
    const { options } = KINDS3[key];
    for (const input of REQUESTS[key]) {
      let request;
      try {
        request = readRequest(input, options);
      } catch {
        continue;
      }
      // perform calls readRequest of the same input and sends its method and segments, the words decide saw.
      assert.deepEqual(readRequest(input, options), request);
    }
  }
});

const SLASH_WARNING = (n, piece, write) => `block[${n}]: this pattern writes "${piece}": a path is matched one segment at a time, each with its "/", with a space between them; write "${write}"`;
const SPACES_WARNING = (n) => `block[${n}]: this pattern writes two spaces in a row, which never match: the words of a request are joined by single spaces`;
const VHOST_WARNING = (n, written) => `block[${n}]: this pattern writes "${written}", which never matches: the reader gives the default virtual host as the word "/%2F", in capitals, and refuses every other encoded "/"`;
const ENCODED_WARNING = (n, written) => `block[${n}]: this pattern writes "${written}", which never matches: the reader refuses an encoded "/" in a path`;
// The rule is put in after the inventory is read, which refuses a group such as (?i: on Node.js 24.
const warnOne = (key, rule) => httpRuleWarnings({ ...one(key, { allow: 'any' }), block: [rule] }, KINDS3[key].options);

// Every pattern that the tests below warn about, with its warning on each kind.
const WARNED = (key) => {
  const vhost = key === 'rabbitmq';
  return [
    ['regex(DELETE /api/users/.*)', [SLASH_WARNING(0, 'api/users', '/api /users')]],
    ['regex(.*/api/admin.*)', [SLASH_WARNING(0, 'api/admin', '/api /admin')]],
    ['regex(DELETE /api /queues/%2F/.*)', [SLASH_WARNING(0, 'queues/%2F', '/queues /%2F'), ...(vhost ? [] : [ENCODED_WARNING(0, '%2F')])]],
    ['regex(GET /a\\.b/c)', [SLASH_WARNING(0, 'a.b/c', '/a.b /c')]],
    ['regex(GET /x+/y.*)', [SLASH_WARNING(0, 'x/y', '/x /y')]],
    ['regex(GET /a/+b)', [SLASH_WARNING(0, 'a/b', '/a /b')]],
    ['regex((?i:.*/API/x.*))', [SLASH_WARNING(0, 'API/x', '/API /x')]],
    ['regex((?:.*/a/b))', [SLASH_WARNING(0, 'a/b', '/a /b')]],
    ['regex(DELETE  /x)', [SPACES_WARNING(0)]],
    ['regex(.*  .*)', [SPACES_WARNING(0)]],
    ['regex(GET (?:  )+.*)', [SPACES_WARNING(0)]],
    ['regex(.*?/a/b.*?)', [SLASH_WARNING(0, 'a/b', '/a /b')]],
    ['regex((?i:(?-i:.*%2f.*)))', [vhost ? VHOST_WARNING(0, '%2f') : ENCODED_WARNING(0, '%2f')]],
    ['regex(.*%2f.*)', [vhost ? VHOST_WARNING(0, '%2f') : ENCODED_WARNING(0, '%2f')]],
    ['regex(DELETE /api /queues /%2f /.*)', [vhost ? VHOST_WARNING(0, '%2f') : ENCODED_WARNING(0, '%2f')]],
    ...(vhost ? [] : [['regex(.*/%2F .*)', [ENCODED_WARNING(0, '%2F')]]]),
    ['regex(get /api/x  y)', [START_WARNING(0), SLASH_WARNING(0, 'api/x', '/api /x'), SPACES_WARNING(0)]],
  ];
};
// Patterns that do match a request, or are not judged: no warning.
const SILENT = (key) => [
  'regex(DELETE /api /users /.*)', 'regex(.*/admin.*)', 'regex(.* /_bulk)', 'regex((?i:delete) .*)', 'regex([Dd](?:elete|ELETE) .*)', 'regex(GET /a[/]b)', 'regex(.*/api/?.*)',
  'regex(GET /api/*x)', 'regex(.*/api/{0}x.*)', 'regex(.*a/?.*)', 'regex(GET /x|.*a/b.*)', 'regex((?:GET /a/b)?GET .*)', 'regex(.*(?!a/b).*)', 'regex(.*(?=a/b).*)',
  'regex(.* ?  ?.*)', 'regex(.*[ ] .*)', 'regex(.*\\x20 .*)', 'regex(.*%2[fF].*)', 'regex((?i:.*%2f.*))', 'regex(.* .*|.*  .*)', 'regex(.*%2f.*|GET .*)',
  'regex(GET /a\\/?b)', 'regex(GET /@/x)', 'regex(.*%C3.*)', 'regex((?i:(?s:.*%2f.*)))', 'regex(GET /[^\\]x]/b)', ...(key === 'rabbitmq' ? ['regex(.*/%2F .*)'] : []),
];

test('a regex block rule that writes a "/" inside a segment, two spaces, or an encoded "/" the reader never gives, is warned about', () => {
  for (const key of KEYS) {
    for (const [rule, warnings] of WARNED(key)) assert.deepEqual(warnOne(key, rule), warnings, `${key} ${rule}`);
    for (const rule of SILENT(key)) assert.deepEqual(warnOne(key, rule), [], `${key} ${rule}`);
    // The warning comes after the others of the rule, and keeps the order of the rules.
    assert.deepEqual(httpRuleWarnings(one(key, { allow: 'any', block: ['GET /x', 'regex(.*\\+key:a/b.*)', 'regex(.*a/b.*)'] }), KINDS3[key].options), [
      ENDING_WARNING(1), SLASH_WARNING(1, '+key:a/b', '/+key:a /b'), SLASH_WARNING(2, 'a/b', '/a /b'),
    ]);
  }
  // The matching patterns above do match.
  isBlocked(decideOf('http', { allow: 'any', block: ['regex(DELETE /api /users /.*)'] }, { method: 'DELETE', path: '/api/users/1' }), blockedText(0, 'regex(DELETE /api /users /.*)'));
  isBlocked(decideOf('http', { allow: 'any', block: ['regex([Dd](?:elete|ELETE) .*)'] }, { method: 'DELETE', path: '/x' }), blockedText(0, 'regex([Dd](?:elete|ELETE) .*)'));
  isBlocked(decideOf('elasticsearch', { allow: 'any', block: ['regex(.* /_bulk)'] }, { method: 'POST', path: '/_bulk' }), blockedText(0, 'regex(.* /_bulk)'));
  isBlocked(decideOf('rabbitmq', { allow: 'any', block: ['regex(.*%2[fF].*)'] }, { method: 'GET', path: '/api/queues/%2f' }), blockedText(0, 'regex(.*%2[fF].*)'));
});

// Requests of every form that the reader lets through, for the check that a warned pattern matches none.
const PROBES = (key) => [
  ...REQUESTS[key],
  ...['/api/users', '/api/users/1', '/api/admin/x', '/a.b/c', '/x/y', '/a/b', '/API/x', '/x', '/api/a+query:_method', '/api/queues/%2F/orders',
    '/api/queues/%2f/orders', '/a%2Fb', '/key:a/b', '/a/key:a/b'].flatMap((path) => ['GET', 'delete', 'Delete', 'POST'].flatMap((method) => [
    { method, path }, { method, path, body: {} }, { method, path, query: { q: 'api/users  x' } },
  ])),
];

test('no warned pattern blocks any request of the table, and the warned regex start patterns neither', () => {
  for (const key of KEYS) {
    const rules = [...WARNED(key).map(([rule]) => rule), 'regex(delete.*)', 'regex(Delete.*)', 'regex(get|post)', 'regex((get) .*)'];
    for (const rule of rules) {
      assert.notDeepEqual(warnOne(key, rule), [], rule);
      // Tried as blockRefusal tries it, on both forms, but with no time limit, so that a slow machine cannot make it match.
      const pattern = new RegExp(`^(?:(?s:${rule.slice('regex('.length, -1)}))$`);
      for (const input of PROBES(key)) {
        let words;
        try {
          words = requestWords(readRequest(input, KINDS3[key].options));
        } catch {
          continue;
        }
        for (const form of [words, words.filter((word) => word !== BODY_WORD)]) assert.equal(pattern.test(form.join(' ')), false, `${key} ${rule} ${form.join(' ')}`);
      }
    }
  }
});

test('rabbitmq: a word rule reads %2f as %2F, a regex rule must write %2F in capitals', () => {
  const path = '/api/queues/%2f/orders';
  isBlocked(decideOf('rabbitmq', { allow: 'any', block: ['DELETE /api/queues/%2f/*'] }, { method: 'DELETE', path }), blockedText(0, 'DELETE /api/queues/%2f/*'));
  isBlocked(decideOf('rabbitmq', { allow: 'any', block: ['regex(DELETE /api /queues /%2F /.*)'] }, { method: 'DELETE', path }), blockedText(0, 'regex(DELETE /api /queues /%2F /.*)'));
  for (const rule of ['regex(DELETE /api /queues /%2f /.*)', 'regex(.*%2f.*)']) {
    for (const written of [path, '/api/queues/%2F/orders']) {
      assert.notEqual(decideOf('rabbitmq', { allow: 'any', block: [rule] }, { method: 'DELETE', path: written }).blocked, true, `${rule} ${written}`);
    }
  }
});

test('forms: a dot at the end of a segment and a format suffix are other words', () => {
  for (const key of KEYS) {
    assert.equal(DOES_NOT_BLOCK(key, { allow: 'any', block: ['DELETE /api/x'] }, { method: 'DELETE', path: '/api/x.' }).allowed, true);
    assert.equal(DOES_NOT_BLOCK(key, { allow: 'any', block: ['GET /api/orders/1'] }, { method: 'GET', path: '/api/orders/1.json' }).allowed, true);
  }
});

const PLUS_BODY_WARNING = (n) => `block[${n}]: this pattern writes " +body" with a plain "+", which repeats the space: write " \\+body"`;
const NO_SLASH_WARNING = (n, piece) => `block[${n}]: this pattern writes " ${piece}" with no "/" after the space, which never matches: after the method, every word of a request starts with "/" or is +body`;
const SPACE_WARNED = [
  ['regex(POST /api /orders +body)', [PLUS_BODY_WARNING(0)]],
  ['regex(GET /x +body)', [PLUS_BODY_WARNING(0)]],
  ['regex(DELETE /api users)', [NO_SLASH_WARNING(0, 'users')]],
  ['regex(.* delete .*)', [NO_SLASH_WARNING(0, 'delete')]],
  ['regex(.* _all.*)', [NO_SLASH_WARNING(0, '_all')]],
  ['regex((?i:.* 9x))', [NO_SLASH_WARNING(0, '9x')]],
  ['regex(GET /a  -b)', [SPACES_WARNING(0), NO_SLASH_WARNING(0, '-b')]],
  // The piece is quoted as the pattern writes it, with the count of the space and of each character.
  ['regex(GET /x +bodyx)', [NO_SLASH_WARNING(0, '+bodyx')]],
  ['regex(GET /x +users)', [NO_SLASH_WARNING(0, '+users')]],
  ['regex(GET /x {2}us+ers)', [NO_SLASH_WARNING(0, '{2}us+ers')]],
  ['regex(GET /x body)', [NO_SLASH_WARNING(0, 'body')]],
  // The start is not judged here (a group), but the space before x is.
  ['regex((GET) x)', [NO_SLASH_WARNING(0, 'x')]],
];
const SPACE_SILENT = [
  'regex(POST /api /orders \\+body)', 'regex(.* /x)', 'regex(.* .*)', 'regex(.* (/x))', 'regex(.* [/]x)', 'regex(.* \\S+)', 'regex(.* a?/x)', 'regex(GET a*/x)',
  'regex(.* b|GET .*)', 'regex((?: x)?.*)', 'regex(.*(?= x).*)', 'regex(.* \\+.*)',
];

test('a regex block rule with a space before a letter, a digit, "_" or "-" is warned about: after the method, every word starts with "/" or is +body', () => {
  for (const key of KEYS) {
    for (const [rule, warnings] of SPACE_WARNED) assert.deepEqual(warnOne(key, rule), warnings, `${key} ${rule}`);
    for (const rule of SPACE_SILENT) assert.deepEqual(warnOne(key, rule), [], `${key} ${rule}`);
    // At the very start the start warning stays, alone.
    assert.deepEqual(warnOne(key, 'regex(DELETE x.*)'), [START_WARNING(0)]);
    // None of the warned patterns matches a request of the table; the escaped form does.
    for (const [rule] of SPACE_WARNED) {
      const pattern = new RegExp(`^(?:(?s:${rule.slice('regex('.length, -1)}))$`);
      for (const input of PROBES(key)) {
        let words;
        try {
          words = requestWords(readRequest(input, KINDS3[key].options));
        } catch {
          continue;
        }
        for (const form of [words, words.filter((word) => word !== BODY_WORD)]) assert.equal(pattern.test(form.join(' ')), false, `${key} ${rule} ${form.join(' ')}`);
      }
    }
    isBlocked(decideOf(key, { allow: 'any', block: ['regex(POST /api /orders \\+body)'] }, { method: 'POST', path: '/api/orders', body: {} }), blockedText(0, 'regex(POST /api /orders \\+body)'));
  }
});

test('regex(DELETE /api/*) blocks only DELETE /api: /* is any number of slashes; write regex(DELETE /api|DELETE /api /.*) or DELETE /api/...', () => {
  for (const key of KEYS) {
    const star = { allow: 'any', block: ['regex(DELETE /api/*)'] };
    assert.deepEqual(warnOne(key, 'regex(DELETE /api/*)'), []);
    // The same as an optional group gets the slow-pattern warning of the base.
    assert.deepEqual(warnOne(key, 'regex(DELETE /api( /.*)?)'), [`block[0]: ${SLOW}`]);
    isBlocked(decideOf(key, star, { method: 'DELETE', path: '/api' }), blockedText(0, 'regex(DELETE /api/*)'));
    assert.equal(DOES_NOT_BLOCK(key, star, { method: 'DELETE', path: '/api/x' }).allowed, true);
    for (const rule of ['regex(DELETE /api|DELETE /api /.*)', 'DELETE /api/...']) {
      for (const path of ['/api', '/api/x', '/api/x/y']) isBlocked(decideOf(key, { allow: 'any', block: [rule] }, { method: 'DELETE', path }), blockedText(0, rule));
      DOES_NOT_BLOCK(key, { allow: 'any', block: [rule] }, { method: 'DELETE', path: '/apix' });
      assert.deepEqual(warnOne(key, rule), []);
    }
  }
});
