import test, { after, before } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import elasticsearch from '../src/kinds/elasticsearch/index.js';
import { KINDS, kindByFlag, kindByKey, kindByTool } from '../src/kinds/index.js';
import { checkKind } from './kind-contract.js';
import { InventoryError, validateInventory } from '../src/inventory.js';
import { callTool, toolDefinitions } from '../src/tools.js';
import { agentMdText } from '../src/agent-md.js';
import {
  auditOf, cli, closeServer, everythingOf, serviceWorld, startProvider, startService,
} from './http-service-helpers.js';
import { openingsOf, rowRe } from './start-rows.js';
import { steady } from './steady.js';
import {
  cleanupAll, launch, ready, stopWith,
} from './start-helpers.js';

const USER = 'es-user-S3CR3T-3f9a-unmistakable';
const PASSWORD = 'es-pw-S3CR3T-77c1-unmistakable';
const KEY = 'es-key-S3CR3T-a12b-unmistakable';
const b64 = (text) => Buffer.from(text).toString('base64');
const SECRETS = [USER, PASSWORD, KEY, b64(USER), b64(PASSWORD), b64(KEY), b64(`${USER}:${PASSWORD}`), b64(`ApiKey ${KEY}`)];
const EXAMPLE = ['GET /_cluster/health', 'GET /_cat/...', 'GET /logs-*/_search', 'POST /*/_search +body', 'GET /*/_mapping'];
const WIDE = ['* /...', '* /... +body', 'regex(.*)'];
const TOOL = 'elasticsearch_request';
const SLOW = 'this pattern can be very slow on some inputs';
const PLAIN = 'url: plain http: any credential, every request and every answer travel without TLS, and anyone on the way to the server can read them; use https when the server has it';
const escaped = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

let service;
let provider;
before(async () => {
  service = await startService();
  provider = await startProvider();
});
after(async () => {
  cleanupAll();
  await closeServer(service.server);
  await closeServer(provider.server);
});

const target = (allow = WIDE) => ({ allow });
const decideOf = (input, allow) => steady(() => elasticsearch.decide(target(allow), input));

// Every fixed refusal as [method, path, body, short, a word of the reason].
const deepBody = (() => {
  let value = { script: 1 };
  for (let i = 0; i < 40; i += 1) value = { a: value };
  return { query: value };
})();
const deeperBody = (() => {
  let value = 1;
  for (let i = 0; i < 40; i += 1) value = { a: value };
  return value;
})();
const BANNED = ['_bulk', '_delete_by_query', '_update_by_query', '_reindex', '_scripts', '_snapshot', '_security', '_ingest', '_ilm', '_slm', '_license', '_xpack', '_data_frame', '_rank_eval'];
// A script query written as base64 text, as a wrapper query holds it.
const WRAPPED = b64('{"script":{"script":{"source":"1"}}}');
// The OpenSearch plugins that change the cluster, run code, send data out or start jobs, and its older prefix.
const OPENSEARCH = [
  '_opendistro', '_ism', '_sm', '_ml', '_sql', '_ppl', '_async_query', '_datasources', '_directquery', '_alerting', '_notifications', '_replication',
  '_rollup', '_transform', '_security_analytics', '_anomaly_detection', '_flow_framework', '_knn', '_reports', '_performanceanalyzer',
  '_ltr', '_search_relevance', '_remotestore', '_wlm',
];
const REFUSALS = [
  ...[...BANNED, ...OPENSEARCH].flatMap((word) => [
    ['POST', `/${word}`, undefined, `${word} refused`],
    ['GET', `/logs/${word}/x`, undefined, `${word} refused`],
    ['PUT', `/_plugins/${word}/x`, { a: 1 }, `${word} refused`],
  ]),
  // The OpenSearch admin paths under "allow": "any", each in odd spellings: capitals, %5f for _, an index in front.
  ['PUT', '/_plugins/_ism/policies/p', { policy: {} }, '_ism refused'],
  ['POST', '/_plugins/_sm/policies/daily', { a: 1 }, '_sm refused'],
  ['POST', '/_plugins/_ml/models/_register', { a: 1 }, '_ml refused'],
  ['POST', '/_plugins/_sql', { query: 'DELETE FROM logs' }, '_sql refused'],
  ['POST', '/_PLUGINS/_ISM/add/logs', undefined, '_ism refused'],
  ['POST', '/_plugins/%5fml/connectors/_create', undefined, '_ml refused'],
  ['POST', '/_plugins/%5Fsql', undefined, '_sql refused'],
  ['POST', '/logs/_plugins/_sm/x', undefined, '_sm refused'],
  ['POST', '/_opendistro/_ism/add/logs', undefined, '_opendistro refused'],
  ['POST', '/_OpenDistro/_security/api/internalusers/eve', undefined, '_opendistro refused'],
  ['POST', '/_plugins/_query/_datasources', { name: 'x' }, '_datasources refused'],
  ['POST', '/_plugins/_directquery/_query/my_prometheus', { query: 'up' }, '_directquery refused'],
  ['POST', '/_plugins/_DirectQuery/_resources/my_prometheus/alertmanager/api/v2/silences', { matchers: [] }, '_directquery refused'],
  ['PUT', '/_search/pipeline/p', { request_processors: [] }, 'search pipeline refused'],
  ['GET', '/_search/pipeline', undefined, 'search pipeline refused'],
  ['PUT', '/_SEARCH/Pipeline/p', undefined, 'search pipeline refused'],
  ['PUT', '/_plugins/geospatial/ip2geo/datasource/d', { endpoint: 'https://example.com/x' }, 'ip2geo refused'],
  ['PUT', '/_plugins/%67eospatial/ip2geo/datasource/d', undefined, 'ip2geo refused'],
  ['PUT', '/_cluster/decommission/awareness/zone/zone-a', undefined, 'cluster decommission refused'],
  ['DELETE', '/_cluster/decommission/awareness', undefined, 'cluster decommission refused'],
  ['PUT', '/_cluster/routing/awareness/zone/weights', { weights: {} }, 'cluster routing change refused'],
  ['PUT', '/_plugins/_query/settings', { transient: {} }, 'query settings change refused'],
  ['POST', '/_Plugins/_Query/Settings', undefined, 'query settings change refused'],
  ['POST', '/logs/_search', { search_pipeline: { response_processors: [{ ml_inference: { model_id: 'm' } }] } }, 'search pipeline refused'],
  ['POST', '/logs/_msearch', [{}, { query: {}, Search_Pipeline: {} }], 'search pipeline refused'],
  // A search template and a wrapper query hold a search as text, which the scan of the body cannot read.
  ['POST', '/logs/_search/template', { source: '{"script_fields":{"f":{"script":{"source":"1"}}}}' }, 'search template refused'],
  ['POST', '/_Search/Template', { id: 'stored' }, 'search template refused'],
  ['GET', '/_search/template', undefined, 'search template refused'],
  ['POST', '/logs/_msearch/template', [{}, { source: '{"search_pipeline":{}}' }], 'search template refused'],
  ['POST', '/logs/_rank_eval', { templates: [{ id: 't', template: { source: '{"query":{"script":{"script":{"source":"1"}}}}' } }], requests: [{ id: 'r', template_id: 't', params: {}, ratings: [] }] }, '_rank_eval refused'],
  ['POST', '/logs/_search', { query: { wrapper: { query: WRAPPED } } }, 'wrapper query refused'],
  ['POST', '/logs/_count', { query: { bool: { filter: [{ Wrapper: { query: WRAPPED } }] } } }, 'wrapper query refused'],
  ['POST', '/_aliases', { actions: [{ add: { index: 'logs', alias: 'a', filter: { WRAPPER: { query: WRAPPED } } } }] }, 'wrapper query refused'],
  ['POST', '/_b%75lk', undefined, '_bulk refused'],
  ['POST', '/_BULK', undefined, '_bulk refused'],
  ['POST', '/_nodes/shutdown', undefined, 'node shutdown refused'],
  ['GET', '/_nodes/n1/shutdown', undefined, 'node shutdown refused'],
  ['POST', '/_nodes/reload_secure_settings', undefined, 'secure settings reload refused'],
  ['POST', '/_nodes/n1/reload_secure_settings', undefined, 'secure settings reload refused'],
  ['PUT', '/_cluster/settings', undefined, 'cluster settings change refused'],
  ['POST', '/_cluster/settings', undefined, 'cluster settings change refused'],
  ['HEAD', '/_cluster/settings', undefined, 'cluster settings change refused'],
  ['POST', '/_cluster/reroute', undefined, 'cluster reroute refused'],
  ['DELETE', '/_all', undefined, 'delete of _all refused'],
  ['DELETE', '/_all/_doc/1', undefined, 'delete of _all refused'],
  ['DELETE', '/_ALL', undefined, 'delete of _all refused'],
  ['DELETE', '/logs-2026', undefined, 'index delete refused'],
  ['DELETE', '/*', undefined, 'index delete refused'],
  ['DELETE', '/', undefined, 'index delete refused'],
  ['PUT', '/logs/_search', undefined, 'read-only endpoint'],
  ['DELETE', '/logs/_search', undefined, 'read-only endpoint'],
  ['PATCH', '/_search', undefined, 'read-only endpoint'],
  ['PUT', '/logs/_count', undefined, 'read-only endpoint'],
  ['DELETE', '/logs/_count', undefined, 'read-only endpoint'],
  ['PUT', '/_msearch', undefined, 'read-only endpoint'],
  ['PUT', '/logs/_mapping', undefined, 'read-only endpoint'],
  ['DELETE', '/logs/_mapping', undefined, 'read-only endpoint'],
  ['PUT', '/logs/_settings', undefined, 'read-only endpoint'],
  ['DELETE', '/logs/_settings', undefined, 'read-only endpoint'],
  ['POST', '/logs/_mapping', { properties: { f: { type: 'keyword' } } }, 'read-only endpoint'],
  ['POST', '/_mapping', undefined, 'read-only endpoint'],
  ['POST', '/logs/_settings', { index: { number_of_replicas: 0 } }, 'read-only endpoint'],
  ['PUT', '/logs/_mapping/_doc', undefined, 'read-only endpoint'],
  ['POST', '/logs/_mappings', undefined, 'read-only endpoint'],
  ['PUT', '/logs/_mappings/_doc', undefined, 'read-only endpoint'],
  ['POST', '/logs/_doc/_mappings', undefined, 'read-only endpoint'],
  ['PUT', '/logs/_settings/index.blocks.write', undefined, 'read-only endpoint'],
  ['DELETE', '/_MAPPING/x', undefined, 'read-only endpoint'],
  ['PUT', '/_xpack/security/user/eve', { password: 'x', roles: ['superuser'] }, '_xpack refused'],
  ['GET', '/_XPACK/license', undefined, '_xpack refused'],
  ['DELETE', '/_data_stream/logs-app', undefined, 'data stream delete refused'],
  ['DELETE', '/_Data_Stream/logs-*', undefined, 'data stream delete refused'],
  ['POST', '/_aliases', { actions: [{ add: { index: 'a', alias: 'b' } }, { remove_index: { index: 'logs' } }] }, 'index delete refused'],
  ['POST', '/_aliases', { actions: [{ Remove_Index: { index: 'logs' } }] }, 'index delete refused'],
  ['POST', '/logs/_search', { query: { terms_set: { f: { terms: [], minimum_should_match_script: { source: '1' } } } } }, 'script in body refused'],
  ['POST', '/logs/_search', { query: { function_score: { script_score: { source: '1' } } } }, 'script in body refused'],
  ['POST', '/logs/_search', { aggs: { a: { bucket_script: {} } } }, 'script in body refused'],
  ['POST', '/logs/_search', { aggs: { a: { significant_terms: { script_heuristic: {} } } } }, 'script in body refused'],
  ['POST', '/logs/_search', { query: { match: { Script: 1 } } }, 'script in body refused'],
  ['POST', '/logs/_search', { query: { match: { scripts: 'x' } } }, 'script in body refused'],
  ['POST', '/logs/_search', { runtime: { f: { type: 'keyword' } } }, 'script in body refused'],
  ['POST', '/logs/_search', { Runtime_Mappings: {} }, 'script in body refused'],
  ['POST', '/logs/_search', { query: { script: { source: 'x' } } }, 'script in body refused'],
  ['POST', '/logs/_search', { aggs: [{ ok: 1 }, { deep: { scripted_metric: { init_script: 'x' } } }] }, 'script in body refused'],
  ['POST', '/logs/_search', { runtime_mappings: { f: { type: 'keyword' } } }, 'script in body refused'],
  ['POST', '/logs/_search', { script_fields: { f: {} } }, 'script in body refused'],
  ['PUT', '/logs/_doc/1', { script: 1 }, 'script in body refused'],
  ['POST', '/logs/_search', deepBody, 'body too deep'],
  ['POST', '/logs/_search', deeperBody, 'body too deep'],
];

test('elasticsearch is a brokered kind after http and meets the contract', () => {
  assert.deepEqual(KINDS.map((kind) => kind.key).slice(0, 4), ['ssh', 'kubernetes', 'local', 'http']);
  assert.equal(kindByKey('elasticsearch'), elasticsearch);
  assert.equal(kindByFlag('es'), elasticsearch);
  assert.equal(kindByTool(TOOL), elasticsearch);
  checkKind(elasticsearch, KINDS);
  assert.equal(elasticsearch.brokered, true);
  assert.equal(elasticsearch.label, 'es');
  assert.equal(elasticsearch.tool.detailShape, 'object');
});

test('an elasticsearch entry is validated into a target, and every mistake is an inventory error that names the field', () => {
  const entry = (extra = {}) => ({ name: 'e', url: 'https://es.internal.example.com:9200', ...extra });
  const one = (extra) => validateInventory({ elasticsearch: [entry(extra)] }).elasticsearch[0];
  assert.deepEqual(validateInventory({
    elasticsearch: [entry({ userEnv: 'ES_USER', passwordEnv: 'ES_PASSWORD', allow: EXAMPLE })],
  }).elasticsearch[0], {
    kind: 'elasticsearch',
    name: 'e',
    baseUrl: 'https://es.internal.example.com:9200/',
    auth: { basicUserEnv: 'ES_USER', basicPasswordEnv: 'ES_PASSWORD' },
    description: '',
    allow: EXAMPLE,
    block: [],
  });
  assert.equal(one({}).auth, null);
  assert.deepEqual(one({}).allow, []);
  assert.equal(one({ allow: 'any' }).allow, 'any');
  assert.deepEqual(one({ apiKeyEnv: 'ES_KEY' }).auth, { apiKeyEnv: 'ES_KEY' });
  assert.equal(one({ description: 'logs' }).description, 'logs');
  assert.deepEqual(one({ allow: ['regex(GET /_cat /.*)', '* /...', 'POST /x +body'] }).allow, ['regex(GET /_cat /.*)', '* /...', 'POST /x +body']);
  const fails = (extra, message) => assert.throws(() => one(extra), (err) => {
    assert.ok(err instanceof InventoryError);
    assert.equal(err.message, message);
    return true;
  });
  fails({ baseUrl: 'https://x.example.com' }, 'elasticsearch "e": unknown key "baseUrl"');
  fails({ auth: {} }, 'elasticsearch "e": unknown key "auth"');
  fails({ url: undefined }, 'elasticsearch "e": url: must be a URL');
  // TLS is the owner's choice: plain http to another host is accepted (start and check warn of it).
  assert.equal(one({ url: 'http://es.example.com:9200' }).baseUrl, 'http://es.example.com:9200/');
  assert.equal(one({ url: 'http://192.0.2.10:9200/logs' }).baseUrl, 'http://192.0.2.10:9200/logs/');
  fails({ url: 'ftp://es.example.com' }, 'elasticsearch "e": url: must use http or https');
  fails({ url: 'https://u:p@es.example.com' }, 'elasticsearch "e": url: must not contain a user name, a password, a query or a fragment');
  fails({ userEnv: 'U' }, 'elasticsearch "e": userEnv and passwordEnv must be given together');
  fails({ passwordEnv: 'P' }, 'elasticsearch "e": userEnv and passwordEnv must be given together');
  const both = 'elasticsearch "e": give userEnv and passwordEnv, or apiKeyEnv, not both';
  fails({ userEnv: 'U', passwordEnv: 'P', apiKeyEnv: 'K' }, both);
  fails({ userEnv: 'U', apiKeyEnv: 'K' }, both);
  fails({ passwordEnv: 'P', apiKeyEnv: 'K' }, both);
  fails({ userEnv: 'lower', passwordEnv: 'P' }, 'elasticsearch "e": userEnv: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_');
  fails({ userEnv: 'HOME', passwordEnv: 'P' }, 'elasticsearch "e": userEnv: HOME is a variable the session needs; name a variable that must hold only the user name');
  fails({ userEnv: 'U', passwordEnv: 'SSH_X' }, 'elasticsearch "e": passwordEnv: SSH_X is a variable the session needs; name a variable that must hold only the password');
  fails({ userEnv: 'U', passwordEnv: 5 }, 'elasticsearch "e": passwordEnv: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_');
  fails({ apiKeyEnv: 'NODE_X' }, 'elasticsearch "e": apiKeyEnv: NODE_X is a variable the session needs; name a variable that must hold only the API key');
  fails({ apiKeyEnv: null }, 'elasticsearch "e": apiKeyEnv: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_');
  const rule = (i) => `elasticsearch "e": allow[${i}]: a rule is a method and a path, for example GET /_cat/indices, and may end in +body to allow a JSON body, +key:NAME to name a key of the body and +query:NAME to name a query name`;
  for (const bad of ['GET', 'get /x', 'GET x', 'GET //x', 'GET /.../x', '...']) fails({ allow: ['GET /ok', bad] }, rule(1));
  fails({ allow: ['GET /ok', 'GET /x extra'] }, 'elasticsearch "e": allow[1]: "extra" is not an ending of a rule: a rule may end in +body, +key:NAME and +query:NAME, NAME without a space and at most 256 characters');
  let compileError = '';
  try {
    RegExp('GET (/x');
  } catch (err) {
    compileError = err.message;
  }
  fails({ allow: ['regex(GET (/x)'] }, `elasticsearch "e": allow[0]: regex does not compile: ${compileError}`);
  fails({ review: { reviewer: 'r1', policy: 'p', programs: ['ls'] } }, 'elasticsearch "e": review.programs: is only for local targets');
});

test('every fixed refusal is refused under rules that do not name it, with its own text', () => {
  for (const [method, requestPath, body, short] of REFUSALS) {
    const input = body === undefined ? { method, path: requestPath } : { method, path: requestPath, body };
    for (const allow of [WIDE, 'any', ['regex(.*)']]) {
      const decision = decideOf(input, allow);
      assert.equal(decision.allowed, false, `${method} ${requestPath}`);
      assert.equal(decision.short, short, `${method} ${requestPath}`);
      assert.equal(decision.unmatched, undefined, 'a fixed refusal is never sent to the reviewer');
      assert.equal(decision.argv, undefined);
      const endings = { any: ': no rule of this target matches this request and names it', 'regex(.*)': ' matches this request, but not in a way that names it' };
      const ending = endings[allow] ?? ' matches this request and does not name it';
      assert.ok(decision.reason.length > 20 && (decision.reason.endsWith(ending) || decision.reason.endsWith(', whatever the rules say.')), decision.reason);
    }
  }
  const reasonOf = (method, requestPath, body) => decideOf({ method, path: requestPath, ...(body === undefined ? {} : { body }) }).reason;
  // The first rule of WIDE that matches: * /... without a body, * /... +body with one.
  const sentence = (what, rule = '* /...') => `${what} is not allowed here: the rule ${rule} matches this request and does not name it`;
  const closed = (what) => `${what} is refused for every elasticsearch target, whatever the rules say.`;
  assert.equal(reasonOf('POST', '/_nodes/shutdown'), sentence('shutting a node down'));
  assert.equal(reasonOf('POST', '/_nodes/reload_secure_settings'), sentence('reloading secure settings'));
  assert.equal(reasonOf('PUT', '/_cluster/settings'), sentence('changing cluster settings'));
  assert.equal(reasonOf('POST', '/_cluster/reroute'), sentence('rerouting shards'));
  assert.equal(reasonOf('DELETE', '/_all'), sentence('DELETE on _all'));
  assert.equal(reasonOf('PUT', '/logs/_search'), sentence('PUT on a path that ends in _search'));
  assert.equal(reasonOf('POST', '/logs/_search', { script: 1 }), sentence('a "script" key in the body', '* /... +body'));
  assert.equal(reasonOf('POST', '/logs/_search', { a: { script_fields: 1 } }), sentence('a "script_fields" key in the body', '* /... +body'));
  assert.equal(reasonOf('POST', '/logs/_search', { [`${'s'.repeat(100)}script`]: 1 }), sentence(`a "${'s'.repeat(63)}…" key in the body`, '* /... +body'));
  assert.equal(reasonOf('POST', '/_aliases', { actions: [{ remove_index: { index: 'l' } }] }), sentence('a "remove_index" key in the body, which deletes an index,', '* /... +body'));
  assert.equal(reasonOf('DELETE', '/_data_stream/x'), sentence('DELETE on _data_stream'));
  assert.equal(reasonOf('POST', '/logs/_mapping'), sentence('POST on a path with a _mapping segment'));
  assert.equal(reasonOf('PUT', '/logs/_mappings/_doc'), sentence('PUT on a path with a _mappings segment'));
  assert.equal(reasonOf('PUT', '/logs/_search'), sentence('PUT on a path that ends in _search'));
  assert.equal(reasonOf('POST', '/logs/_search', deeperBody), closed('a body nested more than 32 levels'));
  assert.equal(decideOf({ method: 'POST', path: '/_bulk' }).reason, sentence('_bulk'));
  assert.equal(decideOf({ method: 'DELETE', path: '/logs' }).reason, sentence('DELETE on an index'));
});

test('a double slash, an encoded slash or a slash at the end never reaches an OpenSearch admin path', () => {
  const cases = [
    ['//_plugins/_ism/add/logs', 'empty segment'],
    ['/_plugins//_ml/models/_register', 'empty segment'],
    ['/_plugins/_sql/', 'empty segment'],
    ['/_plugins%2F_ism/add/logs', 'encoded separator'],
    ['/_plugins%2f_sm/policies/p', 'encoded separator'],
    ['/_plugins/%2e%2e/_ml', 'encoded separator'],
    ['/_plugins/%255fml', 'encoded separator'],
  ];
  for (const [requestPath, short] of cases) {
    for (const allow of ['any', WIDE]) assert.equal(decideOf({ method: 'POST', path: requestPath }, allow).short, short, requestPath);
  }
});

test('an OpenSearch admin path opens only under a rule that names its segments, as its neighbours do', () => {
  const allowed = (input, allow) => decideOf(input, allow).allowed;
  assert.equal(allowed({ method: 'POST', path: '/_plugins/_sql', body: { query: 'select 1' } }, ['POST /_plugins/_sql +body']), true);
  assert.equal(allowed({ method: 'POST', path: '/_plugins/_sql', body: { query: 'select 1' } }, ['POST /_plugins/* +body']), false);
  assert.equal(allowed({ method: 'GET', path: '/_plugins/_ism/explain/logs' }, ['GET /_plugins/_ism/...']), true);
  assert.equal(allowed({ method: 'GET', path: '/_opendistro/_ism/explain/logs' }, ['GET /_opendistro/_ism/...']), true);
  assert.equal(allowed({ method: 'GET', path: '/_opendistro/_ism/explain/logs' }, ['GET /_opendistro/...']), false, '... names nothing');
  assert.equal(allowed({ method: 'GET', path: '/_search/pipeline/p' }, ['GET /_search/pipeline/*']), true);
  assert.equal(allowed({ method: 'GET', path: '/_search/pipeline/p' }, ['GET /_search/*/*']), false);
  assert.equal(allowed({ method: 'PUT', path: '/_cluster/decommission/awareness/zone/a' }, ['PUT /_cluster/decommission/...']), true);
  assert.equal(allowed({ method: 'PUT', path: '/_cluster/decommission/awareness/zone/a' }, ['* /_cluster/decommission/...']), false);
  assert.equal(allowed({ method: 'PUT', path: '/_plugins/_query/settings', body: {} }, ['PUT /_plugins/_query/settings +body']), true);
  assert.equal(allowed({ method: 'PUT', path: '/_plugins/geospatial/ip2geo/datasource/d' }, ['PUT /_plugins/geospatial/...']), true);
  assert.equal(allowed({ method: 'PUT', path: '/_plugins/geospatial/ip2geo/datasource/d' }, ['PUT /*/geospatial/...']), false);
  const reason = (method, requestPath) => decideOf({ method, path: requestPath }, 'any').reason;
  const sentence = (what) => `${what} is not allowed here: no rule of this target matches this request and names it`;
  assert.equal(reason('POST', '/_plugins/_ml/models/_register'), sentence('_ml'));
  assert.equal(reason('PUT', '/_search/pipeline/p'), sentence('search pipelines'));
  assert.equal(reason('PUT', '/_plugins/geospatial/ip2geo/datasource/d'), sentence('IP2Geo data sources'));
  assert.equal(reason('PUT', '/_cluster/decommission/awareness/zone/a'), sentence('decommissioning a zone'));
  assert.equal(reason('PUT', '/_cluster/routing/awareness/zone/weights'), sentence('changing the weights of shard routing'));
  assert.equal(reason('PUT', '/_plugins/_query/settings'), sentence('changing the settings of the query plugin'));
  const inline = { method: 'POST', path: '/logs/_search', body: { search_pipeline: {} } };
  assert.equal(decideOf(inline, 'any').reason, sentence('a "search_pipeline" key in the body, a search pipeline,'));
  assert.equal(allowed(inline, ['POST /logs/_search +body']), false);
  assert.equal(allowed(inline, ['POST /logs/_search +body +key:search_pipeline']), true);
});

test('a wrapper query and a search template hold a whole search as text that the scan of the body cannot read, and open only under a rule that names them', () => {
  // A narrow rule for a search lets its body through the scan of the keys; inside a wrapper query, the script query
  // is base64 text, so the scan saw only "query" and the request passed.
  assert.equal(Buffer.from(WRAPPED, 'base64').toString(), '{"script":{"script":{"source":"1"}}}');
  const search = { method: 'POST', path: '/logs-*/_search', body: { query: { wrapper: { query: WRAPPED } } } };
  assert.deepEqual(decideOf(search, ['POST /logs-*/_search +body']), {
    allowed: false,
    reason: 'a "wrapper" key in the body, a query written as base64 text that is not checked, is not allowed here: the rule POST /logs-*/_search +body matches this request and does not name it',
    short: 'wrapper query refused',
  });
  assert.equal(decideOf(search, ['POST /logs-*/_search +body +key:wrapper']).allowed, true);
  const capital = { ...search, body: { query: { Wrapper: { query: WRAPPED } } } };
  assert.equal(decideOf(capital, ['POST /logs-*/_search +body +key:wrapper']).short, 'wrapper query refused', 'the exact key');
  assert.equal(decideOf(capital, ['POST /logs-*/_search +body +key:Wrapper']).allowed, true);
  // A search template is a search written as Mustache text, with any key in it: a script, a runtime field, a search
  // pipeline. It is refused with any method, under the wide rules too, until a rule names _search and template.
  const template = { method: 'POST', path: '/logs-*/_search/template', body: { source: '{"script_fields":{"f":{"script":{"source":"1"}}}}' } };
  for (const allow of ['any', WIDE, ['POST /logs-*/... +body'], ['POST /logs-*/_search/* +body'], ['regex(.*)']]) {
    assert.equal(decideOf(template, allow).short, 'search template refused', JSON.stringify(allow));
  }
  assert.equal(decideOf(template, 'any').reason, 'a search template, which holds the search as text that is not checked, is not allowed here: no rule of this target matches this request and names it');
  assert.equal(decideOf(template, ['POST /logs-*/_search/template +body']).allowed, true);
  const many = { method: 'POST', path: '/_msearch/template', body: [{}, { id: 'stored' }] };
  assert.equal(decideOf(many, 'any').reason, 'a multi search template, which holds the searches as text that is not checked, is not allowed here: no rule of this target matches this request and names it');
  assert.equal(decideOf(many, ['POST /_msearch/template +body']).allowed, true);
});

test('a body sent in the query as source is refused, and so is a method override in the query', () => {
  for (const name of ['source', 'SOURCE', 'source_content_type', 'Source_Content_Type']) {
    for (const allow of [['GET /logs/_search'], 'any', WIDE]) {
      const decision = decideOf({ method: 'GET', path: '/logs/_search', query: { size: 1, [name]: '{"script_fields":{}}' } }, allow);
      assert.deepEqual(decision, {
        allowed: false,
        reason: `the query name "${name.toLowerCase()}" is not allowed here: ${allow === 'any' ? 'no rule of this target matches this request and names it' : `the rule ${allow[0]} matches this request and does not name it`}`,
        short: 'body in query refused',
      });
    }
  }
  assert.equal(decideOf({ method: 'POST', path: '/logs/_search', query: { _Method: 'DELETE' } }).short, 'method override refused');
  assert.equal(decideOf({ method: 'GET', path: '/logs/_search', query: { sources: 'x', _source: 'f' } }).allowed, true);
});

test('what is near a fixed refusal but is not one is decided by the rules', () => {
  const ok = (input) => assert.equal(decideOf(input).allowed, true, JSON.stringify(input));
  ok({ method: 'GET', path: '/_cluster/settings' });
  ok({ method: 'GET', path: '/_cluster/reroute' });
  ok({ method: 'POST', path: '/_cluster/allocation/explain', body: {} });
  ok({ method: 'GET', path: '/_nodes/stats' });
  ok({ method: 'GET', path: '/_nodes/n1/stats' });
  ok({ method: 'DELETE', path: '/logs/_doc/1' });
  ok({ method: 'DELETE', path: '/logs/_alias/a' });
  ok({ method: 'GET', path: '/logs/_search' });
  ok({ method: 'HEAD', path: '/logs/_mapping' });
  ok({ method: 'GET', path: '/logs/_mappings/_doc' });
  ok({ method: 'GET', path: '/logs/_settings/index.number_of_replicas' });
  ok({ method: 'POST', path: '/logs/_search', body: { query: { match: { message: 'script' } } } });
  ok({ method: 'POST', path: '/logs/_search', body: { query: { match: { runtimes: 'x', remove: 1 } } } });
  ok({ method: 'POST', path: '/logs/_count', body: {} });
  ok({ method: 'POST', path: '/logs/_msearch', body: [] });
  ok({ method: 'GET', path: '/_data_stream/logs-app' });
  ok({ method: 'PUT', path: '/_data_stream/logs-app' });
  ok({ method: 'POST', path: '/_aliases', body: { actions: [{ remove: { index: 'a', alias: 'b' } }] } });
  ok({ method: 'POST', path: '/logs/_search', body: [1, 'script', null, { a: [{ b: 2 }] }] });
  ok({ method: 'PUT', path: '/logs/_doc/1', body: { field: 1 } });
  ok({ method: 'GET', path: '/logs/_bulkx' });
  ok({ method: 'GET', path: '/_cat/indices', query: { v: true } });
  ok({ method: 'GET', path: '/_cluster/decommission/awareness/zone/_status' });
  ok({ method: 'GET', path: '/_cluster/routing/awareness/zone/weights' });
  ok({ method: 'GET', path: '/_plugins/_query/settings' });
  ok({ method: 'GET', path: '/_plugins/_list/indices' });
  ok({ method: 'POST', path: '/logs/_search', query: { search_pipeline: 'p' }, body: {} });
  ok({ method: 'GET', path: '/logs/_doc/pipeline' });
  ok({ method: 'GET', path: '/geospatial/_search' });
  ok({ method: 'GET', path: '/_plugins/_asynchronous_search/stats' });
  // Rendering a template runs no search; a field or an index named like a refused word is not one.
  ok({ method: 'POST', path: '/_render/template', body: { source: '{"query":{}}' } });
  ok({ method: 'GET', path: '/template/_search' });
  ok({ method: 'GET', path: '/logs/_doc/template' });
  ok({ method: 'POST', path: '/logs/_search', body: { query: { match: { wrappers: 'x', wrapped: 1 } } } });
  ok({ method: 'GET', path: '/logs/_doc/data_frame' });
  assert.deepEqual(decideOf({ method: 'GET', path: '/a/../b' }), {
    allowed: false, reason: 'path may not contain a "." or ".." segment', short: 'dot segment',
  });
});

test('decide: one allowed read for each rule of the example, a body that needs +body, and a body that is never reviewed', () => {
  const call = (input) => decideOf(input, EXAMPLE);
  assert.deepEqual(call({ method: 'GET', path: '/_cluster/health', query: { level: 'indices' } }), {
    allowed: true, rule: 'GET /_cluster/health', argv: ['GET', '/_cluster', '/health', '?level=indices'],
  });
  assert.equal(call({ method: 'GET', path: '/_cat/indices' }).rule, 'GET /_cat/...');
  assert.equal(call({ method: 'GET', path: '/_cat/shards/logs' }).rule, 'GET /_cat/...');
  assert.equal(call({ method: 'GET', path: '/logs-*/_search' }).rule, 'GET /logs-*/_search');
  assert.equal(call({ method: 'GET', path: '/logs-2026/_search' }).allowed, false, 'a star inside a word is literal');
  assert.equal(call({ method: 'POST', path: '/logs-2026/_search', body: { size: 1 } }).rule, 'POST /*/_search +body');
  assert.equal(call({ method: 'GET', path: '/logs-2026/_mapping' }).rule, 'GET /*/_mapping');
  const noBody = call({ method: 'POST', path: '/logs/_search' });
  assert.equal(noBody.allowed, false);
  assert.equal(noBody.notReviewed, undefined);
  const withBody = call({ method: 'POST', path: '/logs/_count', body: {} });
  assert.deepEqual(withBody, {
    allowed: false,
    reason: `not on the allowlist for this target. Allowed: ${EXAMPLE.join('; ')}`,
    short: 'not on allowlist',
    unmatched: true,
    argv: ['POST', '/logs', '/_count', '+body'],
    notReviewed: 'a request with a body is not sent to the reviewer, who cannot see the body',
  });
  assert.equal(decideOf({ method: 'GET', path: '/x' }, []).short, 'allowlist is empty');
  assert.equal(decideOf({ method: 'GET', path: '/x' }, 'any').rule, 'any');
});

test('the session pieces: opening line, secrets, open, record, messages and the agent notes', () => {
  const make = (auth, extra = {}) => ({
    kind: 'elasticsearch', name: 'e', baseUrl: 'https://es.internal.example.com:9200/', auth, description: 'logs', allow: ['GET /_cat/...'], ...extra,
  });
  const basic = { basicUserEnv: 'U', basicPasswordEnv: 'P' };
  assert.equal(elasticsearch.openingMessage(make(null)), 'https://es.internal.example.com:9200/, no auth');
  assert.equal(elasticsearch.openingMessage(make(basic)), 'https://es.internal.example.com:9200/, basic auth from U and P');
  assert.equal(elasticsearch.openingMessage(make({ apiKeyEnv: 'K' })), 'https://es.internal.example.com:9200/, API key from K');
  assert.deepEqual(elasticsearch.secrets(make(basic)), { env: ['U', 'P'], files: [], users: ['U'] });
  assert.deepEqual(elasticsearch.secrets(make({ apiKeyEnv: 'K' })), { env: ['K'], files: [] });
  assert.deepEqual(elasticsearch.secrets(make(null)), { env: [], files: [] });
  assert.deepEqual(elasticsearch.open(make({ apiKeyEnv: 'K' }), { secrets: { K: 'fine' } }), { ok: true, extras: {} });
  assert.deepEqual(elasticsearch.open(make({ apiKeyEnv: 'K' }), { secrets: { K: 'a\r\nb' } }), { ok: false, error: 'K holds a character that is not allowed' });
  assert.deepEqual(elasticsearch.open(make(basic), { secrets: { U: 'a:b', P: 'x' } }), { ok: false, error: 'U holds a character that is not allowed' });
  assert.deepEqual(elasticsearch.open(make(null), { secrets: {} }), { ok: true, extras: {} });
  assert.deepEqual(elasticsearch.record({ target: make(basic) }, { reviewed: true }), {
    kind: 'elasticsearch', name: 'e', description: 'logs', allow: ['GET /_cat/...'], baseUrl: 'https://es.internal.example.com:9200/', auth: basic, state: 'up', review: true,
  });
  assert.equal(elasticsearch.record({ target: make(null) }, { reviewed: false }).review, undefined);
  assert.equal(elasticsearch.downMessage(), 'the call service is not answering');
  assert.equal(elasticsearch.backMessage, 'the call service is back');
  assert.deepEqual(elasticsearch.checkInput(['GET', '/x']), { method: 'GET', path: '/x' });
  // The warnings of start and check: those of the rules, then plain http to a host that is not this machine.
  const slow = ['GET /_cat/...', 'regex(GET /(a+)+)'];
  assert.deepEqual(elasticsearch.ruleWarnings(make(null, { baseUrl: 'http://es.example.com:9200/', allow: slow })), [`allow[1]: ${SLOW}`, PLAIN]);
  assert.deepEqual(elasticsearch.ruleWarnings(make(null, { baseUrl: 'http://192.0.2.10:9200/' })), [PLAIN]);
  assert.deepEqual(elasticsearch.ruleWarnings(make(null, { allow: slow })), [`allow[1]: ${SLOW}`]);
  for (const baseUrl of ['https://es.example.com:9200/', 'http://localhost:9200/', 'http://127.0.0.1:9200/', 'http://[::1]:9200/']) {
    assert.deepEqual(elasticsearch.ruleWarnings(make(null, { baseUrl })), [], baseUrl);
  }
  assert.deepEqual(elasticsearch.ruleWarnings(make(null, { allow: 'any' })), []);
});

test('the agent notes say how a rule is written, that the query is not matched and what is refused', () => {
  const make = (extra = {}) => ({
    kind: 'elasticsearch', name: 'e', baseUrl: 'https://es.internal.example.com:9200/', auth: null, description: 'logs', allow: ['GET /_cat/...'], ...extra,
  });
  const notes = elasticsearch.agentSection(make({ review: true }));
  assert.match(notes, /^### Elasticsearch target `e` - logs\n\n- Tool: `elasticsearch_request` with `target: "e"`\. The user fixed the host/);
  assert.ok(notes.includes('- Allowed requests: GET /_cat/...\n'));
  assert.ok(notes.includes('A rule is the method, then one word per path segment: `GET /_cat/indices` is `GET`, `/_cat`, `/indices`.'));
  assert.ok(notes.includes('`*` matches one path segment and `...` the rest of the path. A rule that ends in `+body` allows, and needs, a JSON body. `+key:NAME` names a key of the body that holds `script` in any letter case, or `remove_index`, `runtime`, `runtime_mappings`, `search_pipeline` or `wrapper`, and `+query:NAME` the query name `source`, `source_content_type` or a method override name, each refused otherwise. A rule with `+query:source` lets a whole request body through the query, and that body is not checked for those keys.'));
  assert.ok(notes.includes('The query is not checked against the rules.'));
  assert.ok(notes.includes('`_bulk`, `_delete_by_query`, `_update_by_query`, `_reindex`, `_scripts`, `_snapshot`, `_security`, `_ingest`, `_ilm`, `_slm`, `_license`, `_xpack`, `_data_frame`, `_rank_eval`, `_opendistro`, `_ism`, `_sm`, `_ml`, `_sql`, `_ppl`, `_async_query`, `_datasources`, `_directquery`, `_alerting`, `_notifications`, `_replication`, `_rollup`, `_transform`, `_security_analytics`, `_anomaly_detection`, `_flow_framework`, `_knn`, `_reports`, `_performanceanalyzer`, `_ltr`, `_search_relevance`, `_remotestore` or `_wlm` segment'));
  assert.ok(notes.includes('`_nodes` with `shutdown` or `reload_secure_settings`, `_search` with `pipeline` or `template`, `_msearch` with `template`, `_plugins` with `geospatial`; with any method but GET: `_cluster` with `settings`, `reroute`, `decommission` or `routing`, `_query` with `settings`; DELETE on an index'));
  assert.ok(notes.includes('DELETE on an index, on `_all` or on a path with a `_data_stream` segment'));
  assert.ok(notes.includes('any method but GET, HEAD or POST on a path that ends in `_search`, `_count` or `_msearch`, any method but GET or HEAD on a path with a `_mapping`, `_mappings` or `_settings` segment anywhere in it'));
  assert.ok(notes.includes('a body with a key whose name holds `script` in any letter case, or a key `runtime_mappings`, `runtime`, `remove_index`, `search_pipeline` or `wrapper`'));
  assert.ok(notes.includes('These are refused unless a rule names each word that they test, and a reviewer cannot allow them.'));
  assert.ok(notes.includes('the query names `source` and `source_content_type`, which carry a request body'));
  assert.ok(notes.includes('You cannot set headers'));
  assert.ok(notes.includes('The query names `_method`, `x-http-method-override`, `x-method-override` and `x-http-method` are refused in any letter case, unless a rule names the exact name with `+query:NAME`. A reviewer and the log see the query.'));
  assert.ok(notes.endsWith('- A command that is not on this list is reviewed before it runs and may be refused.'));
  assert.ok(!notes.includes('es.internal.example.com'), 'the host is not in the notes');
  const any = elasticsearch.agentSection(make({ description: '', allow: 'any' }));
  assert.ok(any.startsWith('### Elasticsearch target `e`\n'));
  assert.ok(!any.includes('The query is not checked'));
  assert.ok(!any.includes('reviewed before'));
  assert.ok(any.includes('refused unless a rule names each word that they test'));
  assert.equal(elasticsearch.toolBullet, '- `elasticsearch_request { target, method, path, query?, body?, timeout_seconds? }` - send one request to an Elasticsearch target.');
  const def = elasticsearch.tool.definition;
  assert.equal(def.name, TOOL);
  assert.deepEqual(def.inputSchema.required, ['target', 'method', 'path']);
  const session = {
    targets: [{
      kind: 'elasticsearch', name: 'e', description: '', allow: ['GET /_cat/...'], baseUrl: 'https://x.example.com/', auth: null, state: 'up',
    }],
  };
  const text = agentMdText(session);
  assert.ok(text.includes(elasticsearch.toolBullet));
  assert.ok(text.includes('### Elasticsearch target `e`'));
  assert.ok(!agentMdText({ targets: [] }).includes(TOOL));
});

test('tools/list names the tool only when the inventory holds an elasticsearch target', () => {
  const names = (tools) => tools.map((t) => t.name);
  assert.ok(!names(toolDefinitions({ elasticsearch: [] })).includes(TOOL));
  assert.ok(names(toolDefinitions({ elasticsearch: [{}] })).includes(TOOL));
  assert.ok(names(toolDefinitions(null)).includes(TOOL));
});

test('ksproxy check elasticsearch runs the fixed refusals before the rules', async () => {
  const world = await serviceWorld('elasticsearch', {
    targets: [
      { name: 'es1', url: service.url, allow: ['* /...', 'GET /_cat/...'] },
      { name: 'far', url: 'http://es.example.com:9200', allow: ['GET /_cat/...', 'regex(GET /(a+)+)'] },
    ],
  });
  const check = (...words) => cli(['check', 'es', 'es1', ...words], world.env);
  assert.deepEqual(await cli(['check', 'es', 'far', 'GET', '/_cat/indices'], world.env), {
    code: 0, stdout: 'ALLOWED by rule: GET /_cat/...\n', stderr: `WARNING: elasticsearch "far": allow[1]: ${SLOW}\nWARNING: elasticsearch "far": ${PLAIN}\n`,
  });
  assert.deepEqual(await check('GET', '/_cat/indices'), { code: 0, stdout: 'ALLOWED by rule: * /...\n', stderr: '' });
  const bulk = await check('POST', '/_bulk');
  assert.equal(bulk.code, 1);
  assert.equal(bulk.stdout, 'DENIED: _bulk is not allowed here: the rule * /... matches this request and does not name it\n');
  assert.equal((await check('DELETE', '/logs')).stdout, 'DENIED: DELETE on an index is not allowed here: the rule * /... matches this request and does not name it\n');
  assert.equal((await check('GET', '//evil')).stdout, 'DENIED: path may not contain an empty segment: no "//" and no "/" at the end\n');
  const usage = await cli(['--help'], {});
  assert.ok(usage.stdout.includes('[--es x,y]'), usage.stdout);
});

test('a session: every fixed refusal stays away from the service, every audit once, both auth forms on the wire, no secret anywhere', async () => {
  const world = await serviceWorld('elasticsearch', {
    extraEnv: { ES_TEST_USER: USER, ES_TEST_PASSWORD: PASSWORD, ES_TEST_KEY: KEY },
    reviewer: provider,
    targets: [
      {
        name: 'es1', url: service.url, userEnv: 'ES_TEST_USER', passwordEnv: 'ES_TEST_PASSWORD', description: 'basic', allow: [...EXAMPLE, 'GET /echo-headers'],
      },
      { name: 'es2', url: `${service.url}/`, apiKeyEnv: 'ES_TEST_KEY', allow: [...WIDE, 'GET /echo-headers'] },
      {
        name: 'es3', url: service.url, allow: ['GET /echo-headers', 'GET /_cat/...'], review: { reviewer: 'r1', policy: 'read only' },
      },
    ],
  });
  const run = launch(world, { ssh: ['web1'], es: ['es1', 'es2', 'es3'] });
  await ready(run);
  assert.match(openingsOf(world.auditLog, 'es1')[0], /^http:\/\/127\.0\.0\.1:\d+\/prefix\/, basic auth from ES_TEST_USER and ES_TEST_PASSWORD$/);
  assert.match(openingsOf(world.auditLog, 'es2')[0], /API key from ES_TEST_KEY$/);
  assert.match(run.proc.stderr.text, rowRe('es', 'UP', 'es1', 'basic +6 rules'));
  assert.match(run.proc.stderr.text, rowRe('es', 'UP', 'es2', '4 rules'));
  assert.match(run.proc.stderr.text, rowRe('es', 'UP', 'es3', '2 rules'));
  assert.match(run.proc.stderr.text, rowRe('es', 'REVIEW', 'es3', 'reviewer r1, accepts sure'));
  const agentEnv = { ...world.env };
  for (const name of ['ES_TEST_USER', 'ES_TEST_PASSWORD', 'ES_TEST_KEY']) delete agentEnv[name];
  const replies = [];
  const ask = async (args) => {
    const reply = await callTool(TOOL, args, agentEnv);
    replies.push(reply.text);
    return reply;
  };

  const { seen } = service;
  const start = seen.length;
  const health = await ask({ target: 'es1', method: 'GET', path: '/_cluster/health', query: { level: 'QUERY-VALUE-5' } });
  assert.deepEqual(health, {
    text: `exit code: 0\n--- stdout ---\nHTTP 200\ncontent-type: application/json\n\n${JSON.stringify({ method: 'GET', url: '/prefix/_cluster/health?level=QUERY-VALUE-5', body: '' })}`,
    isError: false,
  });
  assert.equal(seen.at(-1).headers.authorization, `Basic ${b64(`${USER}:${PASSWORD}`)}`);
  for (const [path1, rule] of [['/_cat/indices', 'cat'], ['/logs-*/_search', 'star'], ['/logs-1/_mapping', 'mapping']]) {
    const reply = await ask({ target: 'es1', method: 'GET', path: path1 });
    assert.equal(reply.isError, false, `${rule}: ${reply.text}`);
  }
  const search = await ask({ target: 'es1', method: 'POST', path: '/logs-1/_search', body: { query: { match_all: {} } } });
  assert.equal(search.isError, false, search.text);
  assert.equal(seen.at(-1).body, '{"query":{"match_all":{}}}');
  assert.equal(seen.length, start + 5);

  for (const [method, requestPath, body, short] of REFUSALS) {
    const reply = await ask({
      target: 'es2', method, path: requestPath, ...(body === undefined ? {} : { body }),
    });
    assert.equal(reply.isError, true, `${method} ${requestPath}`);
    assert.match(reply.text, /^REFUSED \(elasticsearch es2\): /);
    assert.ok(/(the rule \* \/\.\.\.( \+body)? matches this request and does not name it|whatever the rules say\.)$/.test(reply.text), short);
  }
  assert.equal(seen.length, start + 5, 'no refused request reached the service');

  const withKey = await ask({ target: 'es2', method: 'GET', path: '/echo-headers' });
  assert.equal(withKey.isError, false, withKey.text);
  assert.equal(seen.at(-1).headers.authorization, `ApiKey ${KEY}`);
  assert.ok(withKey.text.includes('[hidden]'));
  const echoed = await ask({ target: 'es1', method: 'GET', path: '/echo-headers' });
  assert.ok(echoed.text.includes('[hidden]'));
  const plain = await ask({ target: 'es3', method: 'GET', path: '/echo-headers' });
  assert.equal(plain.isError, false, plain.text);
  assert.equal(seen.at(-1).headers.authorization, undefined);
  assert.equal(seen.at(-1).headers['x-api-key'], undefined);

  const before = seen.length;
  provider.asked.length = 0;
  const bulk = await ask({ target: 'es3', method: 'POST', path: '/_bulk', body: { index: {} } });
  assert.match(bulk.text, /^REFUSED \(elasticsearch es3\): _bulk is not allowed here: no rule of this target matches this request and names it$/);
  const gone = await ask({ target: 'es3', method: 'DELETE', path: '/logs' });
  assert.equal(gone.isError, true);
  assert.equal(provider.asked.length, 0, 'a fixed refusal is never sent to the reviewer');
  assert.equal(seen.length, before, 'a reviewer cannot get past a fixed refusal');
  const reviewed = await ask({ target: 'es3', method: 'GET', path: '/_cluster/stats' });
  assert.equal(reviewed.isError, false, reviewed.text);
  assert.equal(provider.asked.length, 1);
  assert.deepEqual(JSON.parse(provider.asked[0].messages[1].content).command, ['GET', '/_cluster', '/stats']);
  assert.equal(seen.length, before + 1);
  const recorded = JSON.parse(fs.readFileSync(path.join(world.sessionDir, 'session.json'), 'utf8')).targets;
  assert.deepEqual(recorded.filter((t) => t.kind === 'elasticsearch').map((t) => [t.name, t.auth]), [
    ['es1', { basicUserEnv: 'ES_TEST_USER', basicPasswordEnv: 'ES_TEST_PASSWORD' }],
    ['es2', { apiKeyEnv: 'ES_TEST_KEY' }],
    ['es3', null],
  ]);
  assert.equal(await stopWith(run), 0);

  const calls = auditOf(world).filter((e) => e.event === 'call' && e.tool === TOOL);
  assert.equal(calls.length, 5 + REFUSALS.length + 3 + 2 + 1);
  assert.deepEqual(calls[0].request, {
    method: 'GET', path: '/_cluster/health', query: 'level=QUERY-VALUE-5', body: false,
  });
  const refused = calls.filter((e) => e.decision === 'refused').map((e) => e.short);
  assert.deepEqual(refused.slice(0, REFUSALS.length), REFUSALS.map(([, , , short]) => short));
  assert.equal(calls.at(-1).ruleAt, 'review');
  // The answer's status goes into the entry of every call that reached the service; a refused call has none.
  assert.ok(calls.some((e) => e.decision === 'allowed' && e.httpStatus === 200));
  assert.ok(calls.filter((e) => e.decision === 'refused').every((e) => !('httpStatus' in e)));
  const audit = fs.readFileSync(world.auditLog, 'utf8');
  assert.ok(!audit.includes('"index"'), 'the body is not in the log');
  for (const text of everythingOf(world, run, replies)) {
    for (const secret of SECRETS) assert.ok(!text.includes(secret), `a secret in: ${text.slice(0, 200)}`);
  }
});

test('a key that could split a header skips the target at open', async () => {
  const world = await serviceWorld('elasticsearch', {
    extraEnv: { ES_TEST_BAD: 'line one\r\nX-Injected: 1' },
    targets: [
      { name: 'bad', url: service.url, apiKeyEnv: 'ES_TEST_BAD', allow: ['GET /_cat/...'] },
      { name: 'far', url: 'http://es.example.com:9200', allow: ['GET /_cat/...'] },
    ],
  });
  const run = launch(world, { ssh: ['web1'], es: ['bad', 'far'] });
  await ready(run);
  assert.match(run.proc.stderr.text, rowRe('es', 'SKIPPED', 'bad', 'ES_TEST_BAD holds a character that is not allowed'));
  // Plain http to another host opens, after a WARN line; plain http to this machine has no warning. Nothing is sent
  // to es.example.com: open does not call the service.
  assert.match(run.proc.stderr.text, rowRe('es', 'WARN', 'far', escaped(PLAIN)));
  assert.deepEqual(openingsOf(world.auditLog, 'far'), ['http://es.example.com:9200/, no auth']);
  assert.match(run.proc.stderr.text, rowRe('es', 'UP', 'far', '1 rule'));
  assert.equal(run.proc.stderr.text.match(/plain http/g).length, 1, 'only far has the warning');
  assert.equal(await stopWith(run), 0);
});
