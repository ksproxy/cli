// Writes random requests and allow lists with what decideRequest of src/kinds/engines/http.js says of them, one case a
// line: the request as raw JSON text, the list, and the outcome. The same seed gives the same cases.
//
//   node rust/crates/base/tests/data/make-http-decide-cases.mjs [count] [seed] [file]
//
// Without arguments it writes the 4,000 cases of http-decide-cases.json.gz, which the tests read. To compare many more:
//
//   node rust/crates/base/tests/data/make-http-decide-cases.mjs 500000 7 /tmp/many.gz
//   KSP_HTTP_CASES=/tmp/many.gz cargo test --release -p ksp-base matching
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';
import { marked, markedWith, readerTrace } from '../../../../../src/rules/allowlist.js';
import {
  decideRequest, readRequest, requestRefusal, reviewWords, ruleEndings,
} from '../../../../../src/kinds/engines/http.js';

const here = path.dirname(fileURLToPath(import.meta.url));
const count = Number(process.argv[2] ?? 4000);
let seed = Number(process.argv[3] ?? 1);
const out = process.argv[4] ?? path.join(here, 'http-decide-cases.json.gz');

const random = () => {
  seed = (seed * 48271) % 2147483647;
  return seed / 2147483647;
};
const pick = (list) => list[Math.floor(random() * list.length)];
const chance = (p) => random() < p;
const some = (most, make) => Array.from({ length: Math.floor(random() * (most + 1)) }, make);

const METHODS = ['GET', 'HEAD', 'POST', 'PUT', 'DELETE', 'PATCH', 'OPTIONS', 'PROPFIND', 'get', 'Delete'];
const SEGMENTS = ['api', 'search', 'x', '_bulk', 'logs-a', '*', '%41', 'a+b'];
const NAMES = ['_method', '_METHOD', 'X-HTTP-Method-Override', 'x-method-override', 'a', 'q', 'source'];
const VALUES = ['"DELETE"', '"1"', '1', '1.0', '-0', '1e2', '1e21', '100000000000000000000', 'true', '"a b"', '"é=&"', 'null', '{}'];
const BODIES = ['{}', '{"a":1}', '[]', '[1.0]', '{"a":1,"a":2}', '"x"', '{"__proto__":{}}'];

function requestText() {
  const method = chance(0.02) ? pick(['CONNECT', '', 'M-SEARCH', 'x'.repeat(21)]) : pick(METHODS);
  const route = chance(0.03) ? pick(['/a%2F', '/a/../b', 'x', '//', '/a b']) : `/${some(3, () => pick(SEGMENTS)).join('/')}`;
  const fields = [`"method":${JSON.stringify(method)}`, `"path":${JSON.stringify(route)}`];
  if (chance(0.3)) {
    fields.push(`"query":{${some(3, () => `${JSON.stringify(pick(NAMES))}:${pick(VALUES)}`).join(',')}}`);
  }
  if (chance(0.45)) fields.push(`"body":${pick(BODIES)}`);
  if (chance(0.02)) fields.push(pick(['"headers":{}', '"__proto__":1', '"method":"GET"']));
  return `{${fields.join(',')}}`;
}

const REGEXES = [
  'GET /api /s.*', '\\S+( \\S+)*', '.*', 'POST /x \\+body', '(GET|HEAD) /api( /search)?( \\+body)?', 'OPTIONS /x',
  'GET /api/search', '\\S+ /api /x( \\+body)?', '.* \\+body', 'DELETE /logs-a|DELETE /x', '(GET /x|.*)( \\+body)?',
  '[A-Z]+ /api( /[a-z_]+)*( \\+body)?', 'PROPFIND .*|GET /api', 'GET( /x)*( \\+body)?', 'HEAD /api/.*', 'POST /_bulk( \\+body)?',
];

function ruleText() {
  if (chance(0.3)) return `regex(${pick(REGEXES)})`;
  const method = pick(['*', 'GET', 'HEAD', 'POST', 'PUT', 'DELETE', 'OPTIONS', 'PROPFIND']);
  const segments = some(3, () => pick([...SEGMENTS, '*', '\\*', '*']));
  if (chance(0.2)) segments.push('...');
  const endings = some(2, () => pick(['+body', '+body', `+query:${pick(NAMES)}`, '+key:a']));
  if (chance(0.03)) endings.push(pick(['extra', '+bogus']));
  return [method, `/${segments.join('/')}`, ...endings].join(' ');
}

function outcome(text, allow) {
  let request;
  try {
    request = readRequest(JSON.parse(text));
  } catch (error) {
    return markedWith({ allowed: false, reason: error.message, short: error.short }, () => readerTrace(error));
  }
  const checkOf = (one) => (words, named, rule) => requestRefusal(one, named, ruleEndings(rule));
  return { ...decideRequest(request, allow, checkOf), review: reviewWords(request) };
}

const lines = [];
for (let i = 0; i < count; i += 1) {
  const text = requestText();
  // Some lists are made of rules that are close to the request, so that many calls come near to being allowed.
  const allow = chance(0.08) ? 'any' : some(3, ruleText);
  if (allow !== 'any' && chance(0.6)) {
    try {
      const request = readRequest(JSON.parse(text));
      const words = [chance(0.2) ? '*' : request.method, `/${request.segments.map((s) => (chance(0.2) ? '*' : s)).join('/')}`];
      if (request.body === undefined ? chance(0.25) : chance(0.75)) words.push('+body');
      for (const [name] of request.query) if (chance(0.3)) words.push(`+query:${name}`);
      allow.splice(Math.floor(random() * (allow.length + 1)), 0, words.join(' '));
    } catch {
      // A request that the reader refuses has no words.
    }
  }
  const mark = chance(0.25);
  const want = mark ? marked(() => outcome(text, allow)) : outcome(text, allow);
  lines.push(JSON.stringify({ text, allow, mark, want }));
}
fs.writeFileSync(out, zlib.gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
const decided = lines.map((line) => JSON.parse(line).want);
console.log(`${count} cases, ${decided.filter((d) => d.allowed).length} allowed, to ${out}`);
