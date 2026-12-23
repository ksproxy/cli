// Writes random proxy variables and addresses with what a request of Node with NODE_USE_ENV_PROXY=1 does with them:
// [variables, https or not, host, port, verdict, login forms, whether `fetch` goes direct by NO_PROXY]. The verdict is null (direct), "error", or
// [TLS to the proxy, its host, its port, the authorization]. It takes the functions of src/kinds/engines/http.js and
// Node's own reading, so it needs the Node that ksproxy is built with and its internals:
//
//   node --expose-internals rust/crates/base/tests/data/make-http-proxy-cases.mjs [count] [seed] [file]
//
// Without arguments it writes the 4,000 cases of http-proxy-cases.json.gz, which the tests read. KSP_HTTP_PROXY_CASES
// names another file for them.
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const { parseProxyConfigFromEnv } = require('internal/http');
const here = path.dirname(fileURLToPath(import.meta.url));
const count = Number(process.argv[2] ?? 4000);
let seed = Number(process.argv[3] ?? 1);
const out = process.argv[4] ?? path.join(here, 'http-proxy-cases.json.gz');

// Two functions that http.js does not export, as they are written there, with what they use.
const source = fs.readFileSync(path.join(here, '../../../../../src/kinds/engines/http.js'), 'utf8');
const piece = (start, end) => {
  const from = source.indexOf(start);
  return source.slice(from, source.indexOf(end, from) + end.length);
};
const { widenNoProxy } = await import('../../../../../src/kinds/engines/http.js');
const constants = ['PROXY_VARIABLES', 'NO_PROXY_VARIABLES', 'VARIABLE_PAIRS', 'SHORT_PASSWORD']
  .map((name) => piece(`const ${name} = `, ';\n')).join('');
const { proxyEnvOf, proxyLoginForms } = new Function('widenNoProxy', `${constants}
${piece('function proxyEnvOf(', '\n}\n')}
${piece('function proxyLoginForms(', '\n}\n')}
return { proxyEnvOf, proxyLoginForms };`)(widenNoProxy);

const random = () => {
  seed = (seed * 48271) % 2147483647;
  return seed / 2147483647;
};
const pick = (list) => list[Math.floor(random() * list.length)];
const some = (least, most, make) => Array.from({ length: least + Math.floor(random() * (most - least + 1)) }, make);

const HOSTS = ['web1.example.com', 'db1.example.com', 'example.com', 'badexample.com', 'web1', 'localhost', '192.0.2.7',
  '192.0.2.200', '127.0.0.1', '2001:db8::1', '::1', 'a.b.web1.example.com', 'web1.example.com.'];
const ENTRIES = ['*', 'web1.example.com', 'WEB1.Example.Com', '.example.com', '*.example.com', 'example.com', 'com', '.com',
  'web1', 'localhost', '192.0.2.7', '192.0.2.1-192.0.2.100', '192.0.2.100-192.0.2.1', ' 192.0.2.7 - 192.0.2.7 ', 'a-b',
  '::1', '[::1]', '[::1]:80', '[2001:db8::1]:8080', '2001:db8::1', 'web1:80', 'web1.example.com:443', '.example.com:80',
  '*.example.com:8080', 'example.com:8080', 'web1:0', '.example.com:443', '', ' ', 'x y', '*.', '.', 'ample.com', '.ample.com'];
const PROXIES = ['http://proxy.example.com:3128', 'https://proxy.example.com', 'http://us%40er:p%3Assword1@192.0.2.9:80',
  'http://token-of-proxy@proxy.example.com', 'http://u:short@proxy.example.com/', 'http://u:%zz@proxy.example.com',
  'http://[2001:db8::2]:8080', 'socks5://u:password99@proxy.example.com:1', 'proxy.example.com:3128', 'HTTP://proxy.example.com',
  ' http://proxy.example.com', 'http://', 'http://proxy.example.com:99999', '', 'http://:onlypassword@proxy.example.com'];

// How `fetch` of Node reads NO_PROXY: the two private methods of undici's agent, as its own source has them.
const agent = String(require('internal/deps/undici/undici').EnvHttpProxyAgent);
const body = (from, to) => agent.slice(agent.indexOf(from) + from.length, agent.indexOf(to));
const parseBody = body('#parseNoProxy() {', 'get #noProxyChanged')
  .replace('this.#opts.noProxy ?? this.#noProxyEnv', 'value').replaceAll('this.#noProxy', 'kept.').trim().replace(/\}$/, '');
const shouldBody = body('#shouldProxy(hostname, port) {', '#parseNoProxy() {')
  .replace(/if \(this\.#noProxyChanged\) \{\s*this\.#parseNoProxy\(\);\s*\}/, '').replaceAll('this.#noProxy', 'kept.').trim().replace(/\}$/, '');
const parseNoProxy = new Function('value', 'kept', parseBody);
const shouldProxy = new Function('hostname', 'port', 'kept', shouldBody);

const cases = [];
while (cases.length < count) {
  const env = {};
  for (const name of ['http_proxy', 'HTTP_PROXY', 'https_proxy', 'HTTPS_PROXY']) {
    if (random() < 0.3) env[name] = pick(PROXIES);
  }
  for (const name of ['no_proxy', 'NO_PROXY']) {
    if (random() < 0.35) env[name] = some(0, 3, () => pick(ENTRIES)).join(pick([',', ',', ' ', ', ']));
  }
  const https = random() < 0.5;
  const host = pick(HOSTS);
  const port = pick([80, 443, 8080]);
  let verdict = null;
  try {
    const config = parseProxyConfigFromEnv(proxyEnvOf(env), https ? 'https:' : 'http:', false);
    if (config !== null && config.shouldUseProxy(host, port)) {
      const to = config.proxyConnectionOptions;
      verdict = [config.protocol === 'https:', to.host, to.port, config.auth ?? null];
    }
  } catch {
    verdict = 'error';
  }
  const kept = {};
  parseNoProxy(env.no_proxy ?? env.NO_PROXY ?? '', kept);
  const bracketed = host.includes(':') ? `[${host}]` : host;
  cases.push([env, https, host, port, verdict, proxyLoginForms(env), !shouldProxy(bracketed, port, kept)]);
}
fs.writeFileSync(out, zlib.gzipSync(JSON.stringify(cases), { level: 9 }));
const counted = (test) => cases.filter((c) => test(c[4])).length;
console.log(`${cases.length} cases: ${counted((v) => v === null)} direct, ${counted((v) => v === 'error')} errors, ${counted(Array.isArray)} proxied`);
