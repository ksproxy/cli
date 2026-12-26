import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import httpKind from '../src/kinds/http/index.js';
import elasticsearch, { fixedRefusals as esRefusals } from '../src/kinds/elasticsearch/index.js';
import rabbitmq, { fixedRefusals as mqRefusals } from '../src/kinds/rabbitmq/index.js';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import {
  BODY_WORD, matchRequestNamed, readRequest, requestRefusal, requestWords, ruleEndings, ruleProblem, send, splitRule,
} from '../src/kinds/engines/http.js';
import { firstRefusal, fixedItem } from '../src/kinds/engines/http-service.js';
import { closeServer } from './http-service-helpers.js';
import { steady } from './steady.js';

// A rule names a word when it writes it: a literal method or segment of a word rule, +body, +key:KEY for a body key
// and +query:NAME for a query name. Every fixed refusal is passed only when each word it tests is named; a wildcard,
// a part of a regex that is not written out and "any" name nothing, so they decide as before.

const NOT_NAMED = 'no rule of this target matches this request and names it';
const UNDER = (rule) => `the rule ${rule} matches this request and does not name it`;
const input = (method, path, body, query) => ({
  method, path, ...(body === undefined ? {} : { body }), ...(query === undefined ? {} : { query }),
});
const decideWith = (kind) => (allow, method, path, body, query) => steady(() => kind.decide({ allow }, input(method, path, body, query)));
const httpDecide = decideWith(httpKind);
const esDecide = decideWith(elasticsearch);
const mqDecide = decideWith(rabbitmq);

// The rule forms that name nothing of a request: each must decide as the base did, which refused every case below.
const WIDE_FORMS = [
  ['* /...'], ['* /... +body'], ['regex(.*)'], ['regex(\\S+( \\S+)*)'], ['regex(\\S+ .*)'], ['* /*'], ['* /* +body'],
  ['* /*/*'], ['* /*/* +body'], ['* /*/*/*/*/*'], ['* /*/*/*/*/* +body'], 'any',
];

// Every built-in refusal of the three kinds, each as [kind decide, method, path, body, query, short].
const deep = (() => {
  let value = 1;
  for (let i = 0; i < 40; i += 1) value = { a: value };
  return value;
})();
const HTTP_CASES = [
  [httpDecide, 'OPTIONS', '/api', undefined, undefined, 'method not allowed'],
  [httpDecide, 'PROPFIND', '/api/x', undefined, undefined, 'method not allowed'],
  [httpDecide, 'GET', '/api/search', { q: 1 }, undefined, 'body not allowed'],
  [httpDecide, 'HEAD', '/api/search', { q: 1 }, undefined, 'body not allowed'],
  [httpDecide, 'POST', '/api/x', undefined, { _method: 'DELETE' }, 'method override refused'],
  [httpDecide, 'POST', '/api/x', undefined, { 'X-HTTP-Method-Override': 'DELETE' }, 'method override refused'],
];
const ES_CASES = [
  ...['_bulk', '_delete_by_query', '_update_by_query', '_reindex', '_scripts', '_snapshot', '_security', '_ingest', '_ilm', '_slm', '_license', '_xpack']
    .map((word) => [esDecide, 'POST', `/${word}`, { a: 1 }, undefined, `${word} refused`]),
  [esDecide, 'POST', '/_nodes/n1/shutdown', undefined, undefined, 'node shutdown refused'],
  [esDecide, 'POST', '/_nodes/reload_secure_settings', undefined, undefined, 'secure settings reload refused'],
  [esDecide, 'PUT', '/_cluster/settings', { a: 1 }, undefined, 'cluster settings change refused'],
  [esDecide, 'POST', '/_cluster/reroute', undefined, undefined, 'cluster reroute refused'],
  [esDecide, 'GET', '/orders/_search', undefined, { source: '{}' }, 'body in query refused'],
  [esDecide, 'DELETE', '/_all', undefined, undefined, 'delete of _all refused'],
  [esDecide, 'DELETE', '/logs-old', undefined, undefined, 'index delete refused'],
  [esDecide, 'DELETE', '/', undefined, undefined, 'index delete refused'],
  [esDecide, 'DELETE', '/_data_stream/logs-old', undefined, undefined, 'data stream delete refused'],
  [esDecide, 'PUT', '/orders/_mapping', { a: 1 }, undefined, 'read-only endpoint'],
  [esDecide, 'PUT', '/orders/_search', undefined, undefined, 'read-only endpoint'],
  [esDecide, 'POST', '/orders/_search', deep, undefined, 'body too deep'],
  [esDecide, 'POST', '/_aliases', { actions: [{ remove_index: { index: 'logs-old' } }] }, undefined, 'index delete refused'],
  [esDecide, 'POST', '/orders/_search', { query: { function_score: { script_score: { source: '1' } } } }, undefined, 'script in body refused'],
  [esDecide, 'OPTIONS', '/orders', undefined, undefined, 'method not allowed'],
  [esDecide, 'GET', '/orders/_search', { size: 1 }, undefined, 'body not allowed'],
];
const MQ_CASES = [
  [mqDecide, 'GET', '/healthz', undefined, undefined, 'not an api path'],
  [mqDecide, 'GET', '/', undefined, undefined, 'not an api path'],
  [mqDecide, 'POST', '/api/definitions', { a: 1 }, undefined, 'definitions write refused'],
  [mqDecide, 'PUT', '/api/users/deploy', { a: 1 }, undefined, 'admin write refused'],
  [mqDecide, 'POST', '/api/queues/%2F/orders/get', { count: 1 }, undefined, 'queue get refused'],
  [mqDecide, 'DELETE', '/api/queues/%2F/orders/contents', undefined, undefined, 'queue purge refused'],
  [mqDecide, 'POST', '/api/exchanges/%2F/amq.default/publish', { payload: 'x' }, undefined, 'publish refused'],
];
const ALL_CASES = [...HTTP_CASES, ...ES_CASES, ...MQ_CASES];

test('never wider: every built-in refusal stays under every rule form that names nothing, with no reviewer', () => {
  for (const [decide, method, path, body, query, short] of ALL_CASES) {
    for (const allow of WIDE_FORMS) {
      const decision = decide(allow, method, path, body, query);
      const what = `${method} ${path} under ${JSON.stringify(allow)}`;
      assert.equal(decision.allowed, false, what);
      assert.equal(decision.short, short, what);
      assert.equal(decision.unmatched, undefined, `${what}: never sent to a reviewer`);
      assert.equal(decision.argv, undefined, what);
    }
  }
});

test('never wider: a regex that writes a word elsewhere, a wildcard next to a literal, or a near name names nothing', () => {
  const refused = (decide, allow, method, path, body, query) => assert.equal(decide(allow, method, path, body, query).allowed, false, `${allow} on ${method} ${path}`);
  refused(esDecide, ['regex(POST /\\S+ \\+body)', 'POST /orders +body'], 'POST', '/_bulk', { a: 1 });
  refused(esDecide, ['regex(.* /_bulk-x \\+body)'], 'POST', '/_bulk', { a: 1 });
  refused(esDecide, ['* /_bulk +body'], 'POST', '/_reindex', { a: 1 });
  refused(esDecide, ['POST /_reindex/*/* +body'], 'POST', '/_reindex/x/_bulk', { a: 1 });
  refused(esDecide, ['regex(DELETE /\\S+)'], 'DELETE', '/logs-old');
  refused(esDecide, ['regex(\\S+ /logs-old)'], 'DELETE', '/logs-old');
  refused(esDecide, ['DELETE /_ALL'], 'DELETE', '/_all');
  // The root has no segment to name: no rule passes its DELETE, `DELETE /...` and `DELETE /` included.
  refused(esDecide, ['DELETE /...', 'DELETE /', 'regex(DELETE)'], 'DELETE', '/');
  refused(esDecide, ['POST /_b%75lk +body'], 'POST', '/_bulk', { a: 1 });
  refused(esDecide, ['POST /orders/_search +body +key:script'], 'POST', '/orders/_search', { script_score: 1 });
  refused(esDecide, ['POST /orders/_search +body +key:Script_score'], 'POST', '/orders/_search', { script_score: 1 });
  refused(esDecide, ['POST /orders/_search +body +key:script_score'], 'POST', '/orders/_search', { script_score: 1, script: 2 });
  refused(esDecide, ['regex(POST /orders /_search \\+body)'], 'POST', '/orders/_search', { script_score: 1 });
  refused(esDecide, ['GET /orders/_search +query:Source'], 'GET', '/orders/_search', undefined, { source: '{}' });
  refused(esDecide, ['regex(GET /orders /_search)'], 'GET', '/orders/_search', undefined, { source: '{}' });
  refused(httpDecide, ['regex(\\S+ /api)'], 'OPTIONS', '/api');
  refused(httpDecide, ['GET /api/search +body'], 'HEAD', '/api/search', { q: 1 });
  refused(httpDecide, ['regex(GET /api /search.*)'], 'GET', '/api/search', { q: 1 });
  refused(httpDecide, ['POST /api/x +query:_METHOD'], 'POST', '/api/x', undefined, { _method: 'DELETE' });
  refused(httpDecide, ['regex(POST /api /x)'], 'POST', '/api/x', undefined, { _method: 'DELETE' });
  refused(mqDecide, ['GET /*'], 'GET', '/healthz');
  refused(mqDecide, ['GET /', 'GET /...'], 'GET', '/');
  refused(mqDecide, ['POST /api/queues/%2F/*/* +body'], 'POST', '/api/queues/%2F/orders/get', { count: 1 });
  refused(mqDecide, ['* /api/queues/%2F/orders/contents'], 'DELETE', '/api/queues/%2F/orders/contents');
  refused(mqDecide, ['PUT /*/users/* +body'], 'PUT', '/api/users/deploy', { a: 1 });
});

test('elasticsearch: a rule that names every word a fixed refusal tests passes it, and only that refusal', () => {
  const allowed = (allow, method, path, body, query) => {
    const decision = esDecide(allow, method, path, body, query);
    assert.equal(decision.allowed, true, `${allow} on ${method} ${path}: ${decision.reason}`);
    assert.equal(decision.rule, allow.at(-1));
  };
  allowed(['POST /_bulk +body'], 'POST', '/_bulk', { a: 1 });
  allowed(['POST /*/_bulk +body'], 'POST', '/orders/_bulk', { a: 1 });
  allowed(['regex(POST /_bulk \\+body)'], 'POST', '/_bulk', { a: 1 });
  allowed(['DELETE /logs-old'], 'DELETE', '/logs-old');
  allowed(['* /...', 'DELETE /logs-old'], 'DELETE', '/logs-old');
  allowed(['regex(DELETE /logs-old)'], 'DELETE', '/logs-old');
  allowed(['DELETE /_all'], 'DELETE', '/_all');
  allowed(['DELETE /_data_stream/*'], 'DELETE', '/_data_stream/logs-old');
  allowed(['POST /_nodes/*/shutdown'], 'POST', '/_nodes/n1/shutdown');
  allowed(['PUT /_cluster/settings +body'], 'PUT', '/_cluster/settings', { a: 1 });
  allowed(['PUT /*/_mapping +body'], 'PUT', '/orders/_mapping', { a: 1 });
  allowed(['PUT /orders/_search'], 'PUT', '/orders/_search');
  allowed(['POST /orders/_search +body +key:script_score'], 'POST', '/orders/_search', { query: { function_score: { script_score: { source: '1' } } } });
  allowed(['POST /orders/_search +key:script_score +key:script +body'], 'POST', '/orders/_search', { script_score: { script: 1 } });
  allowed(['POST /_aliases +body +key:remove_index'], 'POST', '/_aliases', { actions: [{ remove_index: { index: 'logs-old' } }] });
  allowed(['GET /orders/_search +query:source'], 'GET', '/orders/_search', undefined, { source: '{}' });
  allowed(['GET /orders/_search +body'], 'GET', '/orders/_search', { size: 1 });
  allowed(['OPTIONS /orders'], 'OPTIONS', '/orders');
  // A named method still meets the refusals of the words it does not name.
  assert.equal(esDecide(['OPTIONS /orders/*'], 'OPTIONS', '/orders/_mapping').short, 'read-only endpoint');
  assert.equal(esDecide(['OPTIONS /*/_mapping'], 'OPTIONS', '/orders/_mapping').allowed, true);
  assert.equal(esDecide(['POST /_bulk +body'], 'POST', '/_bulk', { script: 1 }).short, 'script in body refused');
  assert.equal(esDecide(['DELETE /*'], 'DELETE', '/logs-old').short, 'index delete refused');
  assert.equal(esDecide(['* /logs-old'], 'DELETE', '/logs-old').short, 'index delete refused');
  assert.equal(esDecide(['POST /_bulk/*/_reindex +body'], 'POST', '/_bulk/x/_reindex', { a: 1 }).allowed, true);
  // The deep body is a limit: no rule passes it.
  assert.equal(esDecide(['POST /orders/_search +body +key:a'], 'POST', '/orders/_search', deep).short, 'body too deep');
  // The refusal names what is refused and the rule that matched without naming it; the deep body keeps its sentence.
  assert.deepEqual(esDecide(['POST /* +body'], 'POST', '/_bulk', { a: 1 }), {
    allowed: false, reason: `_bulk is not allowed here: ${UNDER('POST /* +body')}`, short: '_bulk refused',
  });
  assert.equal(esDecide('any', 'POST', '/orders/_search', deep).reason, 'a body nested more than 32 levels is refused for every elasticsearch target, whatever the rules say.');
  assert.equal(esDecide('any', 'GET', '/orders/_search', undefined, { Source: 'x' }).reason, `the query name "source" is not allowed here: ${NOT_NAMED}`);
});

test('elasticsearch: the words each fixed refusal tests', () => {
  const tests = (method, path, body, query) => esRefusals(readRequest(input(method, path, body, query)))
    .map(({ short, words, key, query: name, closed }) => ({
      short, words, ...(key === undefined ? {} : { key }), ...(name === undefined ? {} : { query: name }), ...(closed ? { closed } : {}),
    }));
  assert.deepEqual(tests('POST', '/_bulk/x/_bulk'), [{ short: '_bulk refused', words: [1] }, { short: '_bulk refused', words: [3] }]);
  assert.deepEqual(tests('GET', '/_nodes/shutdown/reload_secure_settings/shutdown'), [
    { short: 'node shutdown refused', words: [1, 2] }, { short: 'node shutdown refused', words: [1, 4] },
    { short: 'secure settings reload refused', words: [1, 3] },
  ]);
  assert.deepEqual(tests('PUT', '/_cluster/reroute'), [{ short: 'cluster reroute refused', words: [0, 1, 2] }]);
  assert.deepEqual(tests('GET', '/_cluster/settings'), []);
  assert.deepEqual(tests('GET', '/x', undefined, { a: 1, Source: 'x', source_content_type: 'y' }), [
    { short: 'body in query refused', words: [], query: 'Source' }, { short: 'body in query refused', words: [], query: 'source_content_type' },
  ]);
  assert.deepEqual(tests('DELETE', '/_all'), [{ short: 'delete of _all refused', words: [0, 1] }, { short: 'index delete refused', words: [0, 1] }]);
  assert.deepEqual(tests('DELETE', '/'), [{ short: 'index delete refused', words: [], closed: true }]);
  assert.deepEqual(tests('DELETE', '/_data_stream/_data_stream'), [
    { short: 'data stream delete refused', words: [0, 1] }, { short: 'data stream delete refused', words: [0, 2] },
  ]);
  assert.deepEqual(tests('PATCH', '/_mapping/_settings/_search'), [
    { short: 'read-only endpoint', words: [0, 1] }, { short: 'read-only endpoint', words: [0, 2] }, { short: 'read-only endpoint', words: [0, 3] },
  ]);
  // Every refused key of the body, each tested on its own by its exact name.
  const found = tests('POST', '/x', { script: { remove_index: 1 }, b: [{ Runtime: 1 }] });
  assert.deepEqual(found.map((one) => [one.key, one.short, one.words]).sort(), [
    ['Runtime', 'script in body refused', []], ['remove_index', 'index delete refused', []], ['script', 'script in body refused', []],
  ]);
  assert.deepEqual(tests('POST', '/x', deep), [{ short: 'body too deep', words: [], closed: true }]);
});

test('rabbitmq: publish, get, purge, a write on users and a path outside /api pass when the rule names their words', () => {
  const allowed = (allow, method, path, body) => assert.equal(mqDecide(allow, method, path, body).allowed, true, `${allow} on ${method} ${path}`);
  allowed(['POST /api/exchanges/%2F/amq.default/publish +body'], 'POST', '/api/exchanges/%2F/amq.default/publish', { payload: 'x' });
  allowed(['POST /api/exchanges/*/*/publish +body'], 'POST', '/api/exchanges/%2F/orders/publish', { payload: 'x' });
  allowed(['POST /api/queues/%2F/orders/get +body'], 'POST', '/api/queues/%2F/orders/get', { count: 1 });
  allowed(['DELETE /api/queues/%2F/orders/contents'], 'DELETE', '/api/queues/%2F/orders/contents');
  allowed(['PUT /api/users/deploy +body'], 'PUT', '/api/users/deploy', { a: 1 });
  allowed(['PUT /api/users/* +body'], 'PUT', '/api/users/appuser', { a: 1 });
  allowed(['POST /api/definitions +body'], 'POST', '/api/definitions', { a: 1 });
  allowed(['GET /healthz'], 'GET', '/healthz');
  allowed(['regex(GET /healthz)'], 'GET', '/healthz');
  allowed(['GET /healthz/...'], 'GET', '/healthz/x');
  assert.equal(mqDecide(['POST /api/*/%2F/orders/publish +body'], 'POST', '/api/exchanges/%2F/orders/publish', {}).short, 'publish refused');
  assert.equal(mqDecide(['* /api/users/deploy +body'], 'PUT', '/api/users/deploy', {}).short, 'admin write refused');
  assert.deepEqual(mqDecide(['GET /*'], 'GET', '/healthz'), {
    allowed: false, reason: `a path that does not start with /api is not allowed here: ${UNDER('GET /*')}`, short: 'not an api path',
  });
  assert.equal(mqDecide(['GET /'], 'GET', '/').reason, 'a path that does not start with /api is refused for every rabbitmq target, whatever the rules say.');
  const words = (method, path) => mqRefusals(readRequest(input(method, path), { vhostSegment: true })).map((one) => one.words);
  assert.deepEqual(words('DELETE', '/api/queues/%2F/q/contents'), [[0, 1, 2, 5]]);
  assert.deepEqual(words('GET', '/api/queues/%2F/q/get'), [[1, 2, 5]]);
  assert.deepEqual(words('GET', '/api/exchanges/%2F/e/publish'), [[1, 2, 5]]);
  assert.deepEqual(words('HEAD', '/api/definitions'), [[0, 1, 2]]);
  assert.deepEqual(words('PATCH', '/api/vhosts'), [[0, 1, 2]]);
  assert.deepEqual(words('GET', '/metrics'), [[1]]);
});

test('http: a method, a body on GET and a method override pass when the rule names them', () => {
  const allowed = (allow, method, path, body, query) => {
    const decision = httpDecide(allow, method, path, body, query);
    assert.equal(decision.allowed, true, `${allow} on ${method} ${path}: ${decision.reason}`);
    return decision;
  };
  assert.deepEqual(allowed(['OPTIONS /api'], 'OPTIONS', '/api'), { allowed: true, rule: 'OPTIONS /api', argv: ['OPTIONS', '/api'] });
  allowed(['OPTIONS /api'], 'options', '/api');
  allowed(['PROPFIND /dav/...'], 'PROPFIND', '/dav/a/b');
  allowed(['regex(OPTIONS /api)'], 'OPTIONS', '/api');
  allowed(['regex((GET|OPTIONS) /api)'], 'OPTIONS', '/api');
  allowed(['TRACE /api'], 'TRACE', '/api');
  allowed(['GET /api/search +body'], 'GET', '/api/search', { q: 1 });
  allowed(['HEAD /* +body'], 'HEAD', '/x', { q: 1 });
  allowed(['regex(GET /api /search \\+body)'], 'GET', '/api/search', { q: 1 });
  allowed(['POST /api/x +query:_method'], 'POST', '/api/x', undefined, { _method: 'DELETE' });
  allowed(['POST /api/x +query:_METHOD'], 'POST', '/api/x', undefined, { _METHOD: 'DELETE' });
  assert.deepEqual(httpDecide(['* /api'], 'OPTIONS', '/api'), {
    allowed: false, reason: `method OPTIONS is not allowed: ${UNDER('* /api')}`, short: 'method not allowed',
  });
  assert.deepEqual(httpDecide(['* /api/search +body'], 'GET', '/api/search', { q: 1 }), {
    allowed: false, reason: `a GET or HEAD request with a body is not allowed: ${UNDER('* /api/search +body')}`, short: 'body not allowed',
  });
  assert.deepEqual(httpDecide(['POST /api/x'], 'POST', '/api/x', undefined, { 'x-method-override': 'GET' }), {
    allowed: false,
    reason: `the query name x-method-override is refused, as a server may read it as another method: ${UNDER('POST /api/x')}`,
    short: 'method override refused',
  });
  // A later rule may name what an earlier one leaves refused; with none, the first refusal stands.
  assert.equal(httpDecide(['* /api', 'OPTIONS /api'], 'OPTIONS', '/api').rule, 'OPTIONS /api');
  assert.equal(httpDecide(['OPTIONS /other'], 'OPTIONS', '/api').short, 'method not allowed');
  // A request that no rule matches and no check refuses is unmatched, so a reviewer may see it.
  assert.equal(httpDecide(['OPTIONS /other'], 'GET', '/api').unmatched, true);
});

test('the reader keeps every form check; a method is 1 to 20 letters and never CONNECT', () => {
  assert.equal(readRequest(input('options', '/x')).method, 'OPTIONS');
  assert.equal(readRequest(input('ABCDEFGHIJKLMNOPQRST', '/x')).method, 'ABCDEFGHIJKLMNOPQRST');
  for (const method of ['CONNECT', 'connect', 'M-SEARCH', 'ABCDEFGHIJKLMNOPQRSTU', 'GET1', '']) {
    assert.throws(() => readRequest(input(method, '/x')), { short: 'method not allowed' }, method);
    assert.equal(httpDecide(['regex(CONNECT /x)', 'regex(.*)'], method, '/x').short, 'method not allowed');
  }
  assert.deepEqual(readRequest(input('GET', '/x', { a: 1 }, { _method: 'PUT' })), {
    method: 'GET', segments: ['x'], query: [['_method', 'PUT']], body: '{"a":1}',
  });
  assert.equal(httpDecide(['regex(.*)'], 'OPTIONS', '/a/../b').short, 'dot segment');
});

test('rules: the endings +body, +key:NAME and +query:NAME in any order, and every wrong form an inventory error', () => {
  assert.deepEqual(splitRule('POST /orders/_search +key:script_score +body +query:source +key:a'), {
    words: ['POST', '/orders', '/_search'], body: true, keys: ['script_score', 'a'], queries: ['source'],
  });
  assert.deepEqual(splitRule('OPTIONS /api'), {
    words: ['OPTIONS', '/api'], body: false, keys: [], queries: [],
  });
  assert.deepEqual(splitRule(`GET /x +query:${'q'.repeat(256)}`).queries, ['q'.repeat(256)]);
  assert.deepEqual(ruleEndings(null), { keys: [], queries: [] });
  assert.deepEqual(ruleEndings('regex(GET /x)'), { keys: [], queries: [] });
  assert.deepEqual(ruleEndings('GET /x +query:a'), splitRule('GET /x +query:a'));
  const form = 'FORM';
  const problems = [
    ['GET /x', null],
    ['ABCDEFGHIJKLMNOPQRST /x', null],
    ['ABCDEFGHIJKLMNOPQRSTU /x', form],
    ['options /x', form],
    ['M-SEARCH /x', form],
    ['GET', form],
    ['GET x', form],
    ['GET /x +body +body', '+body is given twice'],
    ['GET /x extra', '"extra" is not an ending of a rule: a rule may end in +body, +key:NAME and +query:NAME, NAME without a space and at most 256 characters'],
    ['GET /x +key:', '"+key:" is not an ending of a rule: a rule may end in +body, +key:NAME and +query:NAME, NAME without a space and at most 256 characters'],
    ['GET /x +Query:a', '"+Query:a" is not an ending of a rule: a rule may end in +body, +key:NAME and +query:NAME, NAME without a space and at most 256 characters'],
    ['POST /x +key:a', 'a rule with +key:NAME must also end in +body, as the key is in the body'],
    ['CONNECT /x', 'the method CONNECT cannot be sent: it asks for a tunnel, and ksproxy sends one request and reads its reply'],
  ];
  for (const [rule, problem] of problems) assert.equal(ruleProblem(rule, form), problem, rule);
  assert.match(ruleProblem(`GET /x +query:${'q'.repeat(257)}`, form), /^"\+query:q+…" is not an ending of a rule/);
  const fails = (key, rule, message) => assert.throws(() => validateInventory({ [key]: [{ name: 'e', [key === 'http' ? 'baseUrl' : 'url']: 'https://web1.example.com', allow: ['GET /ok', rule] }] }), (err) => {
    assert.ok(err instanceof InventoryError);
    assert.equal(err.message, message);
    return true;
  });
  fails('http', 'POST /x +key:a', 'http "e": allow[1]: a rule with +key:NAME must also end in +body, as the key is in the body');
  fails('http', 'get /x', 'http "e": allow[1]: an http rule is a method and a path, for example GET /api/search, and may end in +body to allow a JSON body and +query:NAME to name a query name');
  fails('elasticsearch', 'CONNECT /x', 'elasticsearch "e": allow[1]: the method CONNECT cannot be sent: it asks for a tunnel, and ksproxy sends one request and reads its reply');
  fails('rabbitmq', 'GET /x +bogus', 'rabbitmq "e": allow[1]: "+bogus" is not an ending of a rule: a rule may end in +body, +key:NAME and +query:NAME, NAME without a space and at most 256 characters');
  fails('rabbitmq', 'GET x', 'rabbitmq "e": allow[1]: a rule is a method and a path, for example GET /api/queues, and may end in +body to allow a JSON body and +query:NAME to name a query name');
});

test('matchRequestNamed: the literal words and +body of a word rule, the written words of a regex rule', () => {
  const words = requestWords(readRequest(input('POST', '/orders/_search', {})));
  assert.deepEqual(words, ['POST', '/orders', '/_search', BODY_WORD]);
  assert.deepEqual(matchRequestNamed(words, 'POST /*/_search +body'), [true, false, true, true]);
  assert.deepEqual(matchRequestNamed(words, '* /... +body'), [false, false, false, true]);
  assert.deepEqual(matchRequestNamed(words, 'POST /\\*/_search +body'), null);
  assert.deepEqual(matchRequestNamed(words, 'POST /*/_search'), null);
  assert.deepEqual(matchRequestNamed(words, 'GET /*/_search +body'), null);
  assert.deepEqual(matchRequestNamed(words, 'GET x'), null);
  assert.deepEqual(matchRequestNamed(words, 'regex(.*)'), [false, false, false, false]);
  assert.deepEqual(matchRequestNamed(words, 'regex(POST /orders /_search \\+body)'), [true, true, true, true]);
  assert.deepEqual(matchRequestNamed(['GET', '/*'], 'GET /\\*'), [true, true]);
  assert.deepEqual(matchRequestNamed(['GET', '/x'], 'GET /x +query:a'), [true, true]);
  assert.equal(requestRefusal({ method: 'GET', query: [], body: undefined }, [], { keys: [], queries: [] }), null);
});

test('firstRefusal: a refusal that tests nothing is never passed', () => {
  const item = fixedItem('a thing', 'thing refused', []);
  assert.deepEqual(firstRefusal([item], 'rabbitmq', [true], { keys: [], queries: [] }), {
    reason: `a thing is not allowed here: ${NOT_NAMED}`, short: 'thing refused', what: 'a thing is not allowed here',
  });
  assert.equal(firstRefusal([], 'rabbitmq'), null);
});

let server;
let seen;
let base;
before(async () => {
  seen = [];
  server = http.createServer((req, res) => {
    seen.push(req.method);
    res.writeHead(200, { 'content-type': 'text/plain' });
    res.end(`got ${req.method}`);
  });
  await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
  base = `http://127.0.0.1:${server.address().port}/`;
});
after(() => closeServer(server));

test('a method a rule names is sent as it is, and the reply comes back', async () => {
  for (const method of ['OPTIONS', 'PROPFIND', 'TRACE', 'PURGE']) {
    const request = readRequest(input(method, '/api'));
    const result = await send({
      baseUrl: base, headers: {}, ...request, timeoutMs: 5000, maxBytes: 1024,
    });
    assert.equal(result.exitCode, 0, method);
    assert.match(result.stdout, new RegExp(`got ${method}$`));
  }
  const withBody = readRequest(input('GET', '/api/search', { q: 1 }));
  assert.equal((await send({
    baseUrl: base, headers: {}, ...withBody, timeoutMs: 5000, maxBytes: 1024,
  })).exitCode, 0);
  assert.deepEqual(seen, ['OPTIONS', 'PROPFIND', 'TRACE', 'PURGE', 'GET']);
});

test('a rule that names everything but has the other body form: the refusal says the body keeps the request out', () => {
  assert.deepEqual(httpDecide(['PROPFIND /x'], 'PROPFIND', '/x', {}), {
    allowed: false,
    reason: 'a body is not allowed: the rule PROPFIND /x allows this request only without one, as it does not end in +body',
    short: 'body not allowed',
  });
  assert.deepEqual(httpDecide(['GET /*', 'OPTIONS /x +body'], 'OPTIONS', '/x'), {
    allowed: false,
    reason: 'a JSON body is needed: the rule OPTIONS /x +body ends in +body, so it allows this request only with one',
    short: 'body needed',
  });
  assert.equal(httpDecide(['POST /api/x +query:_method'], 'POST', '/api/x', {}, { _method: 'PUT' }).short, 'body not allowed');
  assert.equal(esDecide(['POST /_bulk'], 'POST', '/_bulk', { a: 1 }).short, 'body not allowed');
  assert.equal(mqDecide(['DELETE /api/queues/%2F/q/contents +body'], 'DELETE', '/api/queues/%2F/q/contents').short, 'body needed');
  // A rule that names only some of what is tested keeps the refusal of the check, under every rule form.
  assert.equal(httpDecide(['* /x'], 'PROPFIND', '/x', {}).short, 'method not allowed');
  assert.equal(esDecide(['* /...'], 'POST', '/orders/_search', deep).short, 'body too deep');
  assert.equal(esDecide(['POST /*'], 'POST', '/_bulk', { a: 1 }).short, '_bulk refused');
  assert.equal(esDecide(['POST /_bulk'], 'POST', '/_bulk', { script: 1 }).short, 'script in body refused');
  assert.equal(esDecide(['POST /x'], 'POST', '/_bulk', { script: 1 }).short, '_bulk refused');
  assert.equal(httpDecide('any', 'PROPFIND', '/x', {}).short, 'method not allowed');
});

test('an ending that names nothing a kind refuses is an inventory error that says what can be named', () => {
  const fails = (key, rule, message) => assert.throws(() => validateInventory({ [key]: [{ name: 'e', [key === 'http' ? 'baseUrl' : 'url']: 'https://web1.example.com', allow: [rule] }] }), (err) => {
    assert.ok(err instanceof InventoryError);
    assert.equal(err.message, message);
    return true;
  });
  const loads = (key, rule) => assert.deepEqual(validateInventory({ [key]: [{ name: 'e', [key === 'http' ? 'baseUrl' : 'url']: 'https://web1.example.com', allow: [rule] }] })[key][0].allow, [rule]);
  const overrides = 'a rule may name the query names _method, x-http-method-override, x-method-override and x-http-method, in any letter case';
  fails('http', 'POST /x +body +key:a', 'http "e": allow[0]: +key:a names nothing that is refused here: an http target refuses no key of the body, so a rule takes no +key:');
  fails('rabbitmq', 'POST /api/x +body +key:script', 'rabbitmq "e": allow[0]: +key:script names nothing that is refused here: a rabbitmq target refuses no key of the body, so a rule takes no +key:');
  fails('http', 'GET /x +query:source', `http "e": allow[0]: +query:source names nothing that is refused here: ${overrides}`);
  fails('rabbitmq', 'GET /api/x +query:page', `rabbitmq "e": allow[0]: +query:page names nothing that is refused here: ${overrides}`);
  fails('elasticsearch', 'POST /x +body +key:query', 'elasticsearch "e": allow[0]: +key:query names nothing that is refused here: a rule may name a key of the body that holds script in any letter case, or remove_index, runtime, runtime_mappings, search_pipeline or wrapper');
  fails('elasticsearch', 'GET /x +query:size', 'elasticsearch "e": allow[0]: +query:size names nothing that is refused here: a rule may name the query names source, source_content_type, _method, x-http-method-override, x-method-override and x-http-method, in any letter case');
  loads('http', 'POST /x +query:X-HTTP-Method');
  loads('rabbitmq', 'POST /api/x +query:_method');
  for (const rule of ['POST /x +body +key:script_score', 'POST /x +body +key:Bucket_Script', 'POST /x +body +key:remove_index', 'POST /x +body +key:runtime', 'POST /x +body +key:Runtime_Mappings', 'GET /x +query:Source', 'GET /x +query:source_content_type', 'GET /x +query:_method']) {
    loads('elasticsearch', rule);
  }
});

test('a real script_score search holds a script key too, so its rule names both', () => {
  const search = { query: { function_score: { query: { match_all: {} }, script_score: { script: { source: '1' } } } } };
  assert.equal(esDecide(['POST /orders/_search +body +key:script_score'], 'POST', '/orders/_search', search).short, 'script in body refused');
  assert.equal(esDecide(['POST /orders/_search +body +key:script_score +key:script'], 'POST', '/orders/_search', search).allowed, true);
});

test('+query:source lets a whole body through the query, unchecked for the keys of the body', () => {
  const query = { source: JSON.stringify({ query: { script_score: { script: { source: '1' } } } }), source_content_type: 'application/json' };
  assert.equal(esDecide(['GET /orders/_search +query:source +query:source_content_type'], 'GET', '/orders/_search', undefined, query).allowed, true);
  assert.equal(esDecide(['GET /orders/_search +query:source'], 'GET', '/orders/_search', undefined, query).short, 'body in query refused');
});

test('a regex rule names two words only when one way of matching writes both', () => {
  assert.equal(esDecide(['regex(\\S+ /logs-old|DELETE \\S+)'], 'DELETE', '/logs-old').allowed, false);
  assert.equal(esDecide(['regex(DELETE /logs-old|\\S+ \\S+)'], 'DELETE', '/logs-old').allowed, true);
  // The way that names both words may be a later one: every way is tried.
  assert.equal(esDecide(['regex(PUT /orders \\S+|PUT \\S+ /_search)'], 'PUT', '/orders/_search').allowed, true);
  assert.equal(mqDecide(['regex(PUT /api /\\S+ /\\S+ \\+body|\\S+ /api /users /\\S+ \\+body)'], 'PUT', '/api/users/deploy', { a: 1 }).allowed, false);
  assert.equal(mqDecide(['regex(PUT /api /users /\\S+ \\+body)'], 'PUT', '/api/users/deploy', { a: 1 }).allowed, true);
  assert.equal(httpDecide(['regex(GET /x|\\S+ /x \\+body)'], 'GET', '/x', { a: 1 }).allowed, false);
  assert.equal(httpDecide(['regex(GET /x \\+body)'], 'GET', '/x', { a: 1 }).allowed, true);
});

test('the body reason comes whenever no rule allowed the request, and only when it is true', () => {
  const needed = 'a JSON body is needed: the rule OPTIONS /x +body ends in +body, so it allows this request only with one';
  assert.deepEqual(httpDecide(['* /x', 'OPTIONS /x +body'], 'OPTIONS', '/x'), { allowed: false, reason: needed, short: 'body needed' });
  // The toggled request must pass its own check: GET with a body under * is refused, so no body text.
  assert.notEqual(httpDecide(['* /x +body +query:_method'], 'GET', '/x', undefined, { _method: 'D' }).short, 'body needed');
  // The request as sent must pass with +body named: a GET with a body under GET /x.
  assert.deepEqual(httpDecide(['GET /x'], 'GET', '/x', { a: 1 }), {
    allowed: false, reason: 'a body is not allowed: the rule GET /x allows this request only without one, as it does not end in +body', short: 'body not allowed',
  });
  // A request that no check refuses and no rule matches is still unmatched, for the reviewer.
  assert.equal(httpDecide(['POST /x +body'], 'POST', '/x').unmatched, true);
});

test('a refusal names the rule that matched the request and does not name what it tests', () => {
  const under = (rule) => `the rule ${rule} matches this request and does not name it`;
  const refusal = (reason, short) => ({ allowed: false, reason, short });
  // The six cases of the plain text of round 2: each now gives the reason of the check, with the rule that matched.
  assert.deepEqual(
    esDecide(['POST /*/_search +body', 'POST /orders/_search +body +key:script'], 'POST', '/logs/_search', { script: 1 }),
    refusal(`a "script" key in the body is not allowed here: ${under('POST /*/_search +body')}`, 'script in body refused'),
  );
  assert.deepEqual(
    esDecide(['GET /orders/_search +query:source', 'GET /*/_search'], 'GET', '/logs/_search', undefined, { source: '{}' }),
    refusal(`the query name "source" is not allowed here: ${under('GET /*/_search')}`, 'body in query refused'),
  );
  assert.deepEqual(
    httpDecide(['POST /y +query:_method', 'POST /x'], 'POST', '/x', undefined, { _method: 'D' }),
    refusal(`the query name _method is refused, as a server may read it as another method: ${under('POST /x')}`, 'method override refused'),
  );
  assert.deepEqual(httpDecide(['* /x', 'OPTIONS /y'], 'OPTIONS', '/x'), refusal(`method OPTIONS is not allowed: ${under('* /x')}`, 'method not allowed'));
  const pair = 'regex(PUT /api /\\S+ /\\S+ \\+body|\\S+ /api /users /\\S+ \\+body)';
  const user = mqDecide([pair], 'PUT', '/api/users/bob', { a: 1 });
  assert.equal(user.reason.endsWith(`the rule ${pair} matches this request, but not in a way that names it`), true);
  assert.equal(user.allowed, false);
  // No rule matches: the reason is the one that stops the request under the rule that matches it with the body
  // toggled. The rule names _method, so the body on GET is what keeps the request out.
  assert.deepEqual(
    httpDecide(['* /x +query:_method'], 'GET', '/x', { a: 1 }, { _method: 'D' }),
    refusal(`a GET or HEAD request with a body is not allowed: ${NOT_NAMED}`, 'body not allowed'),
  );
  // A rule with the other body form that does not name all: the reason says what is still not named.
  assert.deepEqual(esDecide(['POST /_bulk'], 'POST', '/_bulk', { script: 1 }), refusal(`a "script" key in the body is not allowed here: ${NOT_NAMED}`, 'script in body refused'));
  // A rule that is long is clipped in the reason as elsewhere.
  const long = `* /${'a'.repeat(80)}`;
  assert.equal(httpDecide([long], 'OPTIONS', `/${'a'.repeat(80)}`).reason, `method OPTIONS is not allowed: the rule ${long.slice(0, 63)}… matches this request and does not name it`);
  // No rule matches in any way, or "any": a text that is true there, and the refusal stays a check refusal.
  assert.deepEqual(httpDecide(['OPTIONS /other'], 'OPTIONS', '/api'), refusal(`method OPTIONS is not allowed: ${NOT_NAMED}`, 'method not allowed'));
  assert.deepEqual(httpDecide('any', 'OPTIONS', '/api'), refusal(`method OPTIONS is not allowed: ${NOT_NAMED}`, 'method not allowed'));
  assert.deepEqual(esDecide(['DELETE /logs-old/x'], 'DELETE', '/logs-old'), refusal(`DELETE on an index is not allowed here: ${NOT_NAMED}`, 'index delete refused'));
  assert.equal(httpDecide(['regex(GET /y \\+body)'], 'GET', '/x', { a: 1 }, { _method: 'D' }).short, 'method override refused');
  assert.equal(mqDecide(['GET /api/queues/%2F/*'], 'GET', '/%2F').short, 'not an api path');
  assert.equal(esDecide(['* /...', '* /... +body'], 'GET', '/orders/_search', { a: 1 }).reason, `a GET or HEAD request with a body is not allowed: ${under('* /... +body')}`);
  // A request that no check refuses and no rule matches is still unmatched, with the plain text.
  assert.equal(httpDecide(['POST /x +body'], 'POST', '/x').unmatched, true);
});

test('a regex rule that matched says it matched, but not in a way that names what is refused', () => {
  // One alternative matches, the other writes /_bulk: the rule writes the word, but no way that matches names it.
  assert.deepEqual(esDecide(['regex(PROPFIND \\S+|\\S+ /_bulk)'], 'PROPFIND', '/_bulk'), {
    allowed: false,
    reason: '_bulk is not allowed here: the rule regex(PROPFIND \\S+|\\S+ /_bulk) matches this request, but not in a way that names it',
    short: '_bulk refused',
  });
  // A word rule keeps its ending.
  assert.equal(esDecide(['POST /*'], 'POST', '/_bulk').reason, `_bulk is not allowed here: ${UNDER('POST /*')}`);
});

test('a written word that touches an open part of a regex is not named', () => {
  assert.equal(esDecide(['regex(POST /_bulk.* \\+body)'], 'POST', '/_bulk', { a: 1 }).short, '_bulk refused');
  assert.equal(esDecide(['regex(DELETE /logs-old.*)'], 'DELETE', '/logs-old').short, 'index delete refused');
  assert.equal(esDecide(['regex(DELETE /logs-old\\S*)'], 'DELETE', '/logs-old').short, 'index delete refused');
  assert.equal(httpDecide(['regex(OPTIONS\\S* /x)'], 'OPTIONS', '/x').short, 'method not allowed');
  assert.equal(httpDecide(['regex(OPTIONS.* /x)'], 'OPTIONS', '/x').short, 'method not allowed');
  // A word in a group, or before one, counts when it stands alone.
  assert.equal(esDecide(['regex(DELETE /logs-old( /logs-old)?)'], 'DELETE', '/logs-old').allowed, true);
  assert.equal(esDecide(['regex(DELETE( /logs-old)+)'], 'DELETE', '/logs-old').allowed, true);
  assert.equal(httpDecide(['regex(GET( /x)? \\+body)'], 'GET', '/x', { a: 1 }).allowed, true);
});

test('the body step tries every way of a regex rule', () => {
  assert.deepEqual(httpDecide(['regex(\\S+ /x \\+body|OPTIONS \\S+ \\+body)'], 'OPTIONS', '/x'), {
    allowed: false,
    reason: 'a JSON body is needed: the rule regex(\\S+ /x \\+body|OPTIONS \\S+ \\+body) ends in +body, so it allows this request only with one',
    short: 'body needed',
  });
  // Here only the second way names /_nodes and /shutdown, which the node shutdown refusal tests: the body step finds
  // it, so the reason is the body, and the request with a body is allowed.
  const rule = 'regex(POST /\\S+ /\\S+ /\\S+ \\+body|\\S+ /_nodes /\\S+ /shutdown \\+body)';
  assert.equal(esDecide([rule], 'POST', '/_nodes/n1/shutdown').short, 'body needed');
  assert.equal(esDecide([rule], 'POST', '/_nodes/n1/shutdown', {}).allowed, true);
});

test('http: a regex names the method only where it stands alone, and +body only where it writes \\+body', () => {
  assert.deepEqual(httpDecide(['regex(OPTIONS ?.* /x)'], 'OPTIONS', '/x'), {
    allowed: false,
    reason: 'method OPTIONS is not allowed: the rule regex(OPTIONS ?.* /x) matches this request, but not in a way that names it',
    short: 'method not allowed',
  });
  // A body on GET needs the method and +body named by one way of the pattern: \\+body written out.
  assert.equal(httpDecide(['regex(GET /x \\+body)'], 'GET', '/x', { a: 1 }).allowed, true);
  for (const rule of ['regex(GET /x .*)', 'regex(GET /x \\S+)', 'regex(\\S+ /x \\+body)']) {
    assert.equal(httpDecide([rule], 'GET', '/x', { a: 1 }).short, 'body not allowed', rule);
  }
});
