import { clip } from '../../text.js';
import {
  firstRefusal, fixedItem, httpServiceKind, plainSegment,
} from '../engines/http-service.js';
import { METHOD_OVERRIDES } from '../engines/http.js';

const BANNED = ['_bulk', '_delete_by_query', '_update_by_query', '_reindex', '_scripts', '_snapshot', '_security', '_ingest', '_ilm', '_slm', '_license',
  '_xpack'];
const NODE_ACTIONS = [
  ['shutdown', 'shutting a node down', 'node shutdown refused'],
  ['reload_secure_settings', 'reloading secure settings', 'secure settings reload refused'],
];
const CLUSTER_ACTIONS = [
  ['settings', 'changing cluster settings', 'cluster settings change refused'],
  ['reroute', 'rerouting shards', 'cluster reroute refused'],
];
// The read-only ends, where a search reads with GET, HEAD and POST.
const SEARCH_ENDS = ['_search', '_count', '_msearch'];
// Segments where only GET and HEAD read, wherever they stand in the path: any other method writes the mapping or the
// settings, and Elasticsearch 7 still routes typed and plural forms such as /logs/_mapping/_doc and /logs/_doc/_mappings.
const READ_ONLY_SEGMENTS = ['_mapping', '_mappings', '_settings'];
// A body key is refused when its lower-cased name holds "script", or is one of these: runtime fields run a script,
// and remove_index in an _aliases action deletes an index.
const BODY_KEYS = ['runtime_mappings', 'runtime', 'remove_index'];
// Query names that Elasticsearch reads as the request body and its type, which would skip the body scan and +body.
const BODY_PARAMS = ['source', 'source_content_type'];
const MAX_BODY_DEPTH = 32;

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

// The refusals of the segments, in the order of the path: a segment of BANNED; _nodes with a later NODE_ACTIONS
// segment; _cluster with a later CLUSTER_ACTIONS segment when the method is not GET. Compared decoded and in lower case.
function segmentRefusals(method, plain) {
  return plain.flatMap((word, i) => {
    const found = [];
    if (BANNED.includes(word)) found.push(fixedItem(word, `${word} refused`, [i + 1]));
    if (word === '_nodes') {
      for (const [action, what, short] of NODE_ACTIONS) {
        found.push(...laterAt(plain, i, action).map((j) => fixedItem(what, short, [i + 1, j])));
      }
    }
    if (word === '_cluster' && method !== 'GET') {
      for (const [action, what, short] of CLUSTER_ACTIONS) {
        found.push(...laterAt(plain, i, action).map((j) => fixedItem(what, short, [0, i + 1, j])));
      }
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
    found.push(key.toLowerCase() === 'remove_index'
      ? fixedItem('a "remove_index" key in the body, which deletes an index,', 'index delete refused', [], { key })
      : fixedItem(`a "${clip(key, 64)}" key in the body`, 'script in body refused', [], { key }));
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
  refusedNote: 'Refused: any path with a `_bulk`, `_delete_by_query`, `_update_by_query`, `_reindex`, `_scripts`, `_snapshot`, `_security`, `_ingest`, `_ilm`, `_slm`, `_license` or `_xpack` segment, `_nodes` with `shutdown` or `reload_secure_settings`, `_cluster` with `settings` or `reroute` when the method is not GET, DELETE on an index, on `_all` or on a path with a `_data_stream` segment, any method but GET, HEAD or POST on a path that ends in `_search`, `_count` or `_msearch`, any method but GET or HEAD on a path with a `_mapping`, `_mappings` or `_settings` segment anywhere in it, a body with a key whose name holds `script` in any letter case, or a key `runtime_mappings`, `runtime` or `remove_index`, and the query names `source` and `source_content_type`, which carry a request body.',
  endings: {
    key: isRefusedKey,
    keysText: 'a rule may name a key of the body that holds script in any letter case, or remove_index, runtime or runtime_mappings',
    queryNames: [...BODY_PARAMS, ...METHOD_OVERRIDES],
    formText: ', +key:NAME to name a key of the body and +query:NAME to name a query name',
  },
  endingsNote: '`+key:NAME` names a key of the body that holds `script` in any letter case, or `remove_index`, `runtime` or `runtime_mappings`, and `+query:NAME` the query name `source`, `source_content_type` or a method override name, each refused otherwise. A rule with `+query:source` lets a whole request body through the query, and that body is not checked for those keys.',
  fixedRefusal,
});
