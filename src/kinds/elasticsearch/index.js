import { clip } from '../../cli/text.js';
import {
  firstRefusal, fixedItem, httpServiceKind, plainSegment,
} from '../engines/http-service.js';
import { METHOD_OVERRIDES } from '../engines/http.js';
import { ICONS } from '../icons.js';

const BANNED = ['_bulk', '_delete_by_query', '_update_by_query', '_reindex', '_scripts', '_snapshot', '_security', '_ingest', '_ilm', '_slm', '_license',
  '_xpack',
  // Elasticsearch 7: the older prefix of _transform, _data_frame/transforms, which 7.x still answers.
  '_data_frame',
  // The ranking evaluation runs search templates held as Mustache text, which the scan of the body cannot read.
  '_rank_eval',
  // OpenSearch: its older prefix _opendistro whole, as _xpack, and the plugins that change the cluster, run code, send data
  // out or start jobs, under _plugins and _opendistro alike: index state and snapshot management (the twins of _ilm and
  // _slm), ML Commons, SQL and PPL with their data sources, async queries and direct queries to a data source, alerting,
  // notifications, replication, rollup, transform, security analytics, anomaly detection, flow framework, k-NN, reports,
  // performance analyzer, learning to rank, search relevance, remote store restore (the twin of a snapshot restore) and
  // workload management.
  '_opendistro', '_ism', '_sm', '_ml', '_sql', '_ppl', '_async_query', '_datasources', '_directquery', '_alerting', '_notifications', '_replication',
  '_rollup', '_transform', '_security_analytics', '_anomaly_detection', '_flow_framework', '_knn', '_reports', '_performanceanalyzer',
  '_ltr', '_search_relevance', '_remotestore', '_wlm'];
// A segment with a later segment, refused with any method: [segment, later segment, what, short]. A search pipeline can
// run a script or a model, as an ingest pipeline does; a search template holds the search as Mustache text, so the scan
// of the body sees none of its keys; an IP2Geo data source fetches from an outside address.
const PAIRS = [
  ['_nodes', 'shutdown', 'shutting a node down', 'node shutdown refused'],
  ['_nodes', 'reload_secure_settings', 'reloading secure settings', 'secure settings reload refused'],
  ['_search', 'pipeline', 'search pipelines', 'search pipeline refused'],
  ['_search', 'template', 'a search template, which holds the search as text that is not checked,', 'search template refused'],
  ['_msearch', 'template', 'a multi search template, which holds the searches as text that is not checked,', 'search template refused'],
  ['_plugins', 'geospatial', 'IP2Geo data sources', 'ip2geo refused'],
];
// The same with any method but GET, which then also tests the method.
const WRITE_PAIRS = [
  ['_cluster', 'settings', 'changing cluster settings', 'cluster settings change refused'],
  ['_cluster', 'reroute', 'rerouting shards', 'cluster reroute refused'],
  ['_cluster', 'decommission', 'decommissioning a zone', 'cluster decommission refused'],
  ['_cluster', 'routing', 'changing the weights of shard routing', 'cluster routing change refused'],
  ['_query', 'settings', 'changing the settings of the query plugin', 'query settings change refused'],
];
// The read-only ends, where a search reads with GET, HEAD and POST.
const SEARCH_ENDS = ['_search', '_count', '_msearch'];
// Segments where only GET and HEAD read, wherever they stand in the path: any other method writes the mapping or the
// settings, and Elasticsearch 7 still routes typed and plural forms such as /logs/_mapping/_doc and /logs/_doc/_mappings.
const READ_ONLY_SEGMENTS = ['_mapping', '_mappings', '_settings'];
// A body key is refused when its lower-cased name holds "script", or is one of these: runtime fields run a script,
// remove_index in an _aliases action deletes an index, search_pipeline holds an OpenSearch pipeline for this one
// search, whose processors can call a model, as a stored one under _search/pipeline can, and wrapper holds a whole
// query as base64 text, a script query too, which the scan cannot read.
const BODY_KEYS = ['runtime_mappings', 'runtime', 'remove_index', 'search_pipeline', 'wrapper'];
// Query names that Elasticsearch reads as the request body and its type, which would skip the body scan and +body.
const BODY_PARAMS = ['source', 'source_content_type'];
const MAX_BODY_DEPTH = 32;
const code = (items) => items.map((item) => `\`${item}\``).join(', ');
// A list written with commas, its last two joined by or.
const and = (text) => text.replace(/, (?=[^,]*$)/, ' or ');
// The pairs of a list for the notes, each segment with its later ones: `_nodes` with `shutdown` or `reload_secure_settings`.
const pairsText = (pairs) => [...new Set(pairs.map(([first]) => first))]
  .map((first) => `\`${first}\` with ${and(code(pairs.filter(([one]) => one === first).map(([, action]) => action)))}`)
  .join(', ');

// Whether a body key is refused: its lower-cased name holds "script", or is one of BODY_KEYS.
function isRefusedKey(name) {
  const lower = name.toLowerCase();
  return lower.includes('script') || BODY_KEYS.includes(lower);
}

// The refused keys found at any depth of a parsed body, in the order of the scan, and deep when it nests more than
// MAX_BODY_DEPTH levels; the scan stops there. Scanned with a list of work to do, so that a deep body costs no stack.
function scanBody(root) {
  const keys = [];
  const pending = [[root, 1]];
  while (pending.length > 0) {
    const [value, depth] = pending.pop();
    if (value !== null && typeof value === 'object') {
      if (depth > MAX_BODY_DEPTH) return { keys, deep: true };
      if (Array.isArray(value)) {
        for (const item of value) pending.push([item, depth + 1]);
      } else {
        for (const [name, item] of Object.entries(value)) {
          if (isRefusedKey(name)) keys.push(name);
          pending.push([item, depth + 1]);
        }
      }
    }
  }
  return { keys, deep: false };
}

// The word indexes (into requestWords) of the segments after segment i that are action.
const laterAt = (plain, i, action) => plain.flatMap((word, j) => (j > i && word === action ? [j + 1] : []));

// The refusals of the segments, in the order of the path: a segment of BANNED; a segment of PAIRS with its later
// segment; with a method other than GET, a segment of WRITE_PAIRS with its later segment. Compared decoded and in lower
// case.
function segmentRefusals(method, plain) {
  return plain.flatMap((word, i) => {
    const found = [];
    if (BANNED.includes(word)) found.push(fixedItem(word, `${word} refused`, [i + 1]));
    for (const [first, action, what, short] of PAIRS) {
      if (word === first) found.push(...laterAt(plain, i, action).map((j) => fixedItem(what, short, [i + 1, j])));
    }
    for (const [first, action, what, short] of WRITE_PAIRS) {
      if (word === first && method !== 'GET') found.push(...laterAt(plain, i, action).map((j) => fixedItem(what, short, [0, i + 1, j])));
    }
    return found;
  });
}

// Every fixed refusal of an elasticsearch request, in the order they are checked, each with the words it tests
// (fixedItem). request is the result of readRequest: the method, the segments as written, the query as name and value
// strings and the body as JSON text.
export function fixedRefusals({
  method, segments, query, body,
}) {
  const plain = segments.map(plainSegment);
  const found = segmentRefusals(method, plain);
  for (const [name] of query) {
    const lower = name.toLowerCase();
    if (BODY_PARAMS.includes(lower)) found.push(fixedItem(`the query name "${lower}"`, 'body in query refused', [], { query: name }));
  }
  const atSegments = (test) => plain.flatMap((word, i) => (test(word) ? [[word, i + 1]] : []));
  if (method === 'DELETE') {
    if (plain[0] === '_all') found.push(fixedItem('DELETE on _all', 'delete of _all refused', [0, 1]));
    // The root has no segment to name, so no rule passes its DELETE.
    if (plain.length === 0) found.push(fixedItem('DELETE on an index', 'index delete refused', [], { closed: true }));
    if (plain.length === 1) found.push(fixedItem('DELETE on an index', 'index delete refused', [0, 1]));
    for (const [, at] of atSegments((word) => word === '_data_stream')) {
      found.push(fixedItem('DELETE on _data_stream', 'data stream delete refused', [0, at]));
    }
  }
  if (method !== 'GET' && method !== 'HEAD') {
    for (const [word, at] of atSegments((one) => READ_ONLY_SEGMENTS.includes(one))) {
      found.push(fixedItem(`${method} on a path with a ${word} segment`, 'read-only endpoint', [0, at]));
    }
  }
  const last = plain.at(-1);
  if (SEARCH_ENDS.includes(last) && !['GET', 'HEAD', 'POST'].includes(method)) {
    found.push(fixedItem(`${method} on a path that ends in ${last}`, 'read-only endpoint', [0, plain.length]));
  }
  if (body === undefined) return found;
  const scan = scanBody(JSON.parse(body));
  for (const key of scan.keys) {
    const lower = key.toLowerCase();
    if (lower === 'remove_index') found.push(fixedItem('a "remove_index" key in the body, which deletes an index,', 'index delete refused', [], { key }));
    else if (lower === 'search_pipeline') found.push(fixedItem(`a "${key}" key in the body, a search pipeline,`, 'search pipeline refused', [], { key }));
    else if (lower === 'wrapper') found.push(fixedItem(`a "${key}" key in the body, a query written as base64 text that is not checked,`, 'wrapper query refused', [], { key }));
    else found.push(fixedItem(`a "${clip(key, 64)}" key in the body`, 'script in body refused', [], { key }));
  }
  if (scan.deep) found.push(fixedItem(`a body nested more than ${MAX_BODY_DEPTH} levels`, 'body too deep', [], { closed: true }));
  return found;
}

// The first fixed refusal that the rule does not pass (firstRefusal): { reason, short }, or null. named and endings
// are those of the rule; without them nothing is named.
export function fixedRefusal(request, named, endings) {
  return firstRefusal(fixedRefusals(request), 'elasticsearch', named, endings);
}

export default httpServiceKind({
  key: 'elasticsearch',
  flag: 'es',
  label: 'es',
  glyph: ICONS.es,
  word: 'elasticsearch',
  noun: 'elasticsearch target',
  countNoun: 'elasticsearch target(s)',
  title: 'Elasticsearch target',
  apiKey: true,
  example: 'GET /_cat/indices',
  sample: [{
    name: 'es-logs',
    url: 'https://es.internal.example.com:9200',
    userEnv: 'ES_USER',
    passwordEnv: 'ES_PASSWORD',
    description: 'logs, read only',
    allow: ['GET /_cluster/health', 'GET /_cat/...', 'GET /logs-*/_search', 'POST /*/_search +body', 'GET /*/_mapping'],
  }],
  doctorPath: '/_cluster/health',
  doctorDescribe: (body) => (typeof body.status === 'string' && /^[a-z]{1,16}$/.test(body.status) ? `cluster ${body.status}` : null),
  toolName: 'elasticsearch_request',
  toolBullet: '- `elasticsearch_request { target, method, path, query?, body?, timeout_seconds? }` - send one request to an Elasticsearch target.',
  toolDescription: 'Send one request to an Elasticsearch target the user opened. The user fixed the host and the credential; give the method and the path, and optionally a query and a JSON body. Each request is checked against the target\'s allowlist and logged.',
  refusedNote: `Refused: any path with a ${and(code(BANNED))} segment, ${pairsText(PAIRS)}; with any method but GET: ${pairsText(WRITE_PAIRS)}; `
    + 'DELETE on an index, on `_all` or on a path with a `_data_stream` segment, any method but GET, HEAD or POST on a path that ends in `_search`, `_count` or `_msearch`, any method but GET or HEAD on a path with a `_mapping`, `_mappings` or `_settings` segment anywhere in it, a body with a key whose name holds `script` in any letter case, or a key `runtime_mappings`, `runtime`, `remove_index`, `search_pipeline` or `wrapper`, and the query names `source` and `source_content_type`, which carry a request body.',
  endings: {
    key: isRefusedKey,
    keysText: 'a rule may name a key of the body that holds script in any letter case, or remove_index, runtime, runtime_mappings, search_pipeline or wrapper',
    queryNames: [...BODY_PARAMS, ...METHOD_OVERRIDES],
    formText: ', +key:NAME to name a key of the body and +query:NAME to name a query name',
  },
  endingsNote: '`+key:NAME` names a key of the body that holds `script` in any letter case, or `remove_index`, `runtime`, `runtime_mappings`, `search_pipeline` or `wrapper`, and `+query:NAME` the query name `source`, `source_content_type` or a method override name, each refused otherwise. A rule with `+query:source` lets a whole request body through the query, and that body is not checked for those keys.',
  fixedRefusal,
});
