// Random calls of `decide` of the kinds on the http engine, from raw JSON texts, with the answers of the Node version.
//
//   node make.mjs KIND OUT.jsonl SEED COUNT        KIND: http, elasticsearch or rabbitmq
//
// Every line is {"t": the text of the target, "i": the text of the request, "m": marked, "r": the answer as text} or
// "x", the message of a throw, in place of "r". A text that Node cannot read is left out.
import fs from 'node:fs';
import { marked } from '../../../../../src/rules/allowlist.js';

const [kindName, out, seedText = 'seed', countText = '4000'] = process.argv.slice(2);
const { default: kind } = await import(`../../../../../src/kinds/${kindName}/index.js`);

let state = [...`${kindName}-${seedText}`].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
const random = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = state;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const chance = (p) => random() < p;
const below = (n) => Math.floor(random() * n);
const pick = (list) => list[below(list.length)];
const some = (make, max) => Array.from({ length: below(max + 1) }, make);

const METHODS = ['GET', 'HEAD', 'POST', 'PUT', 'DELETE', 'PATCH'];
const ODD_METHODS = ['get', 'DeLeTe', 'OPTIONS', 'PROPFIND', 'CONNECT', 'connect', 'poſt', 'ﬀ', 'ıı', 'G E T', 'GET ', '', 'A'.repeat(20),
  'A'.repeat(21), 'GE1', 'GET\u0000', '*'];
const COMMON = ['api', 'v1', 'users', 'logs', 'logs-1', 'x', '_search', '_count', '_msearch', '_cat', 'indices', '_cluster', 'health',
  'settings', '_settings', '_mapping', '_mappings', '_doc', '1', 'queues', 'exchanges', 'get', 'publish', 'contents', 'definitions',
  'overview', 'nodes', 'vhosts', 'policies'];
const RISKY = ['_bulk', '_BULK', '%5Fbulk', '_%62ulk', '_reindex', '_scripts', '_security', '_snapshot', '_ingest', '_sql', '_ml', '_transform',
  '_data_frame', '_rank_eval', '_opendistro', '_nodes', 'shutdown', 'reload_secure_settings', 'pipeline', 'template', '_plugins',
  'geospatial', 'reroute', 'decommission', 'routing', '_query', '_all', '_data_stream', '_aliases', '%2F', '%2f', 'users', 'permissions',
  'parameters', 'auth', 'reset', 'topic-permissions', 'user-limits', 'global-parameters', 'operator-policies', 'API', '%61pi', 'ap%69'];
const ODD_SEGMENTS = ['.', '..', '...', '', '%2e', '%2E%2E', '%2e%2E', '.%2e', '%25', '%252e', '%00', '%0a', '%7f', '%c0%ae', '%ff',
  '%e2%82%ac', '%e2%82', '%', '%4', '%zz', 'a%20b', '%3b', '%5c', '%23', '%3f', '*', 'a*', '~', '!$&\'()+,=:', 'a b', 'é', '／', '．．',
  '𐐷', 'a\\b', 'a@b', 'a;b', 'a?b', 'a#b', '[1]', '{}', '"', '<', '|', '^', '`', '\t', '\u0085', '\u2028', ' ', '﻿', 'a%2Fb',
  'x'.repeat(300), '\\*', '..;', '%2F%2F'];
const segment = () => {
  const r = random();
  if (r < 0.5) return pick(COMMON);
  if (r < 0.72) return pick(RISKY);
  if (r < 0.82) return pick(ODD_SEGMENTS);
  if (r < 0.9) return pick([...COMMON, ...RISKY]).replace(/./, (c) => pick([c.toUpperCase(), `%${c.charCodeAt(0).toString(16).padStart(2, '0')}`, c + c, '']));
  return pick(COMMON);
};

// A path of the management API: api, an area, names and an end.
function apiPath() {
  const first = chance(0.9) ? 'api' : pick(['API', '%61pi', 'ap%69', 'apis', 'x', '%2F']);
  const area = chance(0.85) ? pick(['users', 'permissions', 'topic-permissions', 'user-limits', 'vhost-limits', 'parameters', 'global-parameters',
    'policies', 'operator-policies', 'vhosts', 'auth', 'reset', 'queues', 'exchanges', 'definitions', 'overview', 'nodes', 'Queues',
    'qu%65ues', 'DEFINITIONS']) : segment();
  const names = some(() => pick(['%2F', '%2f', 'vh', 'orders', '*', 'get', 'publish', 'contents', segment()]), 3);
  if (chance(0.4)) names.push(pick(['get', 'publish', 'contents', 'GET', 'g%65t']));
  return `/${[first, area, ...names].join('/')}`;
}

function path() {
  if (kindName === 'rabbitmq' && chance(0.75)) return apiPath();
  const r = random();
  if (r < 0.04) return pick(['', '/', '//', 'api', 'http://web1.example.com/x', '//web1.example.com/x', '/'.repeat(5), `/${'a'.repeat(2047)}`,
    `/${'a'.repeat(2048)}`, `/${'é'.repeat(1023)}`, '/x/', 5, null, ['/x'], {}]);
  const parts = [segment(), ...some(segment, 3)];
  let text = `/${parts.join(pick(['/', '/', '/', '/', '/', '/', '/', '//']))}`;
  if (chance(0.03)) text += '/';
  if (chance(0.03)) text += pick(['?a=1', '#f', ';x', '\n', ' ']);
  return text;
}

const QUERY_NAMES = ['q', 'size', 'format', 'pretty', '_method', '_METHOD', 'X-HTTP-Method-Override', 'x-method-override', 'x-http-method',
  'source', 'Source', 'source_content_type', 'ſource', '_Method', '__proto__', 'constructor', '1', '0', '10', 'a b', 'é', 'a&b=c', '', 'x'.repeat(256),
  'x'.repeat(257), 'a\u0000', '%5Fmethod'];
const QUERY_VALUES = ['1', 'a b', '', 'é&=+%', 5, -0, 1.5, 1e21, true, false, null, [], {}, 'x'.repeat(2048), 'x'.repeat(2049), '\n', 'DELETE'];
function query() {
  if (chance(0.03)) return pick([null, 5, 'q=1', ['q'], {}, true]);
  if (chance(0.01)) return Object.fromEntries(Array.from({ length: pick([50, 51]) }, (_, i) => [`n${i}`, i]));
  const object = {};
  for (let i = below(3); i >= 0; i -= 1) {
    Object.defineProperty(object, pick(chance(0.5) ? QUERY_NAMES.slice(0, 4) : QUERY_NAMES), {
      value: pick(chance(0.6) ? QUERY_VALUES.slice(0, 3) : QUERY_VALUES), enumerable: true, configurable: true, writable: true,
    });
  }
  return object;
}

const KEYS = ['query', 'match', 'size', 'aggs', 'terms', 'bool', 'field', 'script', 'Script', 'SCRIPT', 'script_fields', 'scripted_metric',
  'ſcript', 'SCRİPT', 'runtime', 'Runtime', 'runtime_mappings', 'remove_index', 'REMOVE_INDEX', 'search_pipeline', 'Search_Pipeline',
  'wrapper', 'WRAPPER', 'wrappers', 'my_runtime', '__proto__', '1', '0', 'x'.repeat(100), 'script'.repeat(20), 'é', 'actions'];
function value(depth) {
  const r = random();
  if (depth > 3 || r < 0.35) return pick(['a', 'script', 1, 1.5, true, null, '', 'é😀', 1e300]);
  if (r < 0.55) return some(() => value(depth + 1), 3);
  const object = {};
  for (let i = below(3); i > 0; i -= 1) {
    Object.defineProperty(object, pick(KEYS), {
      value: value(depth + 1), enumerable: true, configurable: true, writable: true,
    });
  }
  return object;
}
const nest = (levels, inner) => (levels <= 0 ? inner : (chance(0.5) ? [nest(levels - 1, inner)] : { a: nest(levels - 1, inner) }));
function body() {
  const r = random();
  if (r < 0.05) return pick([null, 5, 'text', true, '{}']);
  if (r < 0.08) return nest(pick([30, 31, 32, 33, 34, 63, 64, 65, 66, 100, 126]), chance(0.5) ? {} : { script: 1 });
  if (r < 0.085) return { a: 'x'.repeat(pick([65520, 65528, 65529, 65536])) };
  if (r < 0.3) return pick([{}, [], { size: 1 }, [{}], { query: { match_all: {} } }]);
  return chance(0.8) ? { [pick(KEYS)]: value(1) } : some(() => value(1), 3);
}

function input() {
  if (chance(0.01)) return pick([null, 5, 'GET /x', [], ['GET', '/x'], true, {}]);
  const request = {};
  if (!chance(0.01)) request.method = chance(0.9) ? pick(METHODS) : pick([...ODD_METHODS, 5, null, ['GET']]);
  if (!chance(0.01)) request.path = path();
  if (chance(0.25)) request.query = query();
  if (chance(0.3)) request.body = body();
  if (chance(0.015)) request[pick(['headers', 'url', 'host', '__proto__', 'Method', 'timeout_seconds', '1'])] = 'x';
  return request;
}

// The text of a value, now and then written another way: a key twice, a letter as \u, white space, a broken end.
function written(value_) {
  let text = JSON.stringify(value_);
  if (chance(0.03) && text.startsWith('{"')) {
    const extra = pick(['"method":"GET"', '"method":"DELETE"', '"path":"/_bulk"', '"path":"/x"', '"body":{"script":1}', '"query":{"_method":"PUT"}',
      '"allow":"any"', '"block":[]', '"body":{}']);
    text = chance(0.5) ? `{${extra},${text.slice(1)}` : `${text.slice(0, -1)},${extra}}`;
  }
  if (chance(0.04)) text = text.replace(/[a-zA-Z_]/g, (c) => (chance(0.1) ? `\\u${c.charCodeAt(0).toString(16).padStart(4, '0')}` : c));
  if (chance(0.01)) text = text.replace(/:/, ' :\n\t');
  if (chance(0.005)) text = text.replace(/\d+/, '1e400');
  if (chance(0.003)) text = text.replace(/"/g, (c, at) => (at > 10 && chance(0.05) ? '"\\ud800' : c));
  if (chance(0.005)) text = text.slice(0, below(text.length + 1));
  return text;
}

const RULE_SEGMENTS = ['api', 'v1', 'users', 'logs', 'logs-*', '_search', '_count', '_msearch', '_cat', '_cluster', 'health', 'settings',
  '_settings', '_mapping', '_doc', '_bulk', '_all', '_data_stream', '_nodes', 'shutdown', 'pipeline', 'queues', 'exchanges', 'get', 'publish',
  'contents', 'definitions', 'vhosts', 'policies', '%2F', '%5Fbulk', 'API', 'x', '1', 'indices', 'overview'];
const ruleSegment = () => (chance(0.3) ? pick(['*', '*', '...']) : pick(RULE_SEGMENTS));
const AREA_RULES = ['users', 'permissions', 'parameters', 'policies', 'vhosts', 'auth', 'reset', 'queues', 'exchanges', 'definitions'];
const apiRule = () => ['api', pick(AREA_RULES), ...some(() => pick(['%2F', '*', '...', 'vh', 'orders', 'get', 'publish', 'contents']), 3)];
const ENDINGS = ['+body', '+body', '+key:script', '+key:Script', '+key:runtime', '+key:wrapper', '+key:remove_index', '+key:search_pipeline',
  '+query:source', '+query:_method', '+query:_METHOD', '+query:source_content_type', '+query:x-http-method', '+key:x', '+nothing'];
const PATTERNS = ['GET .*', '.*', '(GET|POST) /logs.*', 'GET /api( /[a-z_]+)*', 'POST /[^ ]+ /_search \\+body', '[A-Z]+ /api /queues /%2F.*',
  'DELETE /api /[a-z]+ /x', 'GET /_cluster /(health|settings)', '\\S+ /_nodes .* /shutdown', 'PUT /logs /_settings( \\+body)?',
  '.* \\+body', 'GET /\\S+ /_search( \\+body)?', '(?!DELETE).*', 'GET .*%2F.*', 'PROPFIND /x', '.* /_bulk.*', 'POST /x /script.*',
  'GET (/api )?/users', '(?i)get /x', 'GET /x$', '^GET /api /v1', 'GET /_cat( /\\w+){0,2}', '[^/]+ /api/users', 'get  /x +body',
  'DELETE /_data_stream /\\S+', 'PUT /_cluster /settings \\+body', 'GET /api /queues (/\\S+ ){2}/get'];
function rule() {
  const r = random();
  if (r < 0.2) return `regex(${pick(PATTERNS)})`;
  if (r < 0.22) return pick(['', 'GET', '* /...', 'CONNECT /x', 'get /x', 'GET x', 'GET /a//b', 'GET /.../x', 'regex(', 'regex()', 'GET /x +body +body']);
  const method = chance(0.1) ? pick(['*', 'PROPFIND', 'OPTIONS']) : pick(METHODS);
  const parts = kindName === 'rabbitmq' && chance(0.6) ? apiRule() : some(ruleSegment, 4);
  const endings = chance(0.35) ? [pick(ENDINGS), ...some(() => pick(ENDINGS), 2)] : [];
  return [method, `/${parts.join('/')}`, ...endings].join(' ');
}

const JUNK = [null, 5, true, 'x', 'GET /x', {}, [5], [null], { a: 1 }, ['GET /x', 5], [['GET /x']], [], 'ANY'];
function target() {
  const t = { kind: kindName, name: 'one' };
  if (!chance(0.01)) t.allow = chance(0.15) ? 'any' : (chance(0.97) ? some(rule, 4) : pick(JUNK));
  if (chance(0.3)) t.block = chance(0.93) ? [rule(), ...some(rule, 1)] : pick(JUNK);
  return t;
}

// A target whose rules are about the request, so that many calls are near the edge of the list.
function near(t, request) {
  if (typeof request?.method !== 'string' || typeof request.path !== 'string' || !Array.isArray(t.allow) || !chance(0.5)) return t;
  const parts = request.path.split('/').slice(1).map((p) => (chance(0.15) ? pick(['*', '...', 'x']) : p));
  const endings = [];
  if (request.body !== undefined ? chance(0.85) : chance(0.1)) endings.push('+body');
  if (chance(0.25)) endings.push(pick(ENDINGS));
  if (chance(0.3) && request.query && typeof request.query === 'object') endings.push(...Object.keys(request.query).slice(0, 2).map((n) => `+query:${n}`));
  if (chance(0.3) && request.body && typeof request.body === 'object') endings.push(...Object.keys(request.body).slice(0, 2).map((n) => `+key:${n}`));
  const built = [chance(0.9) ? request.method.toUpperCase() : pick(METHODS), `/${parts.join('/')}`, ...endings].join(' ');
  if (chance(0.15) && t.block !== undefined) return { ...t, block: [built] };
  return { ...t, allow: [built, ...t.allow] };
}

const count = Number(countText);
const fd = fs.openSync(out, 'w');
let made = 0;
let lines = [];
while (made < count) {
  const request = input();
  const targetText = written(near(target(), request));
  const inputText = written(request);
  let t;
  let i;
  try {
    t = JSON.parse(targetText);
    i = JSON.parse(inputText);
  } catch {
    continue;
  }
  if (t === null || typeof t !== 'object' || Array.isArray(t)) continue;
  const m = chance(0.15);
  const line = { t: targetText, i: inputText, m };
  try {
    line.r = JSON.stringify(m ? marked(() => kind.decide(t, i)) : kind.decide(t, i));
  } catch (err) {
    line.x = String(err.message);
  }
  lines.push(JSON.stringify(line));
  made += 1;
  if (lines.length === 1000 || made === count) {
    fs.writeSync(fd, `${lines.join('\n')}\n`);
    lines = [];
  }
}
fs.closeSync(fd);
