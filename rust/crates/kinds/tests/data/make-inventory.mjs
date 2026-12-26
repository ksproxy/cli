// Inventories with an entry of every kind, at random, with what the Node version answers: each entry through
// checkCommon and validate of its kind, with one set of names and ports for the whole inventory, then calls through
// decide of every target that validate gave. A line is one inventory. Run it from the folder rust:
//
//   node crates/kinds/tests/data/make-inventory.mjs SEED COUNT > OUT.jsonl
//
// A target goes through forCheck of its kind before decide, as ksproxy check does it: that gives local the protected
// files and kafka the client programs.
//
// "@B" stands for a folder that the test makes.
import { once } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { checkCommon } from '../../../../../src/inventory/checks.js';

// `~/` is read from the real home folder by the Rust program: no entry and no call here uses it.
process.env.HOME = '/nonexistent-ks/home';
const { KINDS } = await import('../../../../../src/kinds/index.js');

const [seedText = 'seed', countText = '200'] = process.argv.slice(2);
let state = [...seedText].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
const random = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = state;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const chance = (p) => random() < p;
const pick = (list) => list[Math.floor(random() * list.length)];
const some = (min, max, make) => Array.from({ length: min + Math.floor(random() * (max - min + 1)) }, make);

const FOLDER = {
  dirs: ['work/sub', 'st/run', 'cfg', 'bin', 'data'],
  files: ['work/a.txt', 'work/sub/b.txt', 'data/secret.txt', 'data/kube.yaml', 'st/key', 'data/shop.db', 'data/client.properties'],
  programs: ['bin/report', 'bin/usage', 'bin/cat', 'bin/ls', 'bin/df', 'bin/psql', 'bin/mysql', 'bin/sqlite3', 'bin/mongosh', 'bin/sqlplus', 'bin/cqlsh', 'bin/sqlcmd', 'bin/kafka-topics.sh',
    'bin/kafka-consumer-groups.sh', 'bin/kafka-configs.sh', 'bin/kafka-acls.sh', 'bin/kafka-console-consumer.sh'],
  links: [['work/to-st', '@B/st'], ['work/to-secret', '@B/data/secret.txt'], ['data/link.db', '@B/data/shop.db']],
};
const base = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'ksp-kinds-inventory-')));
for (const dir of FOLDER.dirs) fs.mkdirSync(path.join(base, dir), { recursive: true });
for (const file of FOLDER.files) fs.writeFileSync(path.join(base, file), 'x\n');
for (const file of FOLDER.programs) fs.writeFileSync(path.join(base, file), '#!/bin/sh\nexit 0\n', { mode: 0o755 });
for (const [at, to] of FOLDER.links) fs.symlinkSync(to.replace('@B', base), path.join(base, at));
const here = (text) => text.replaceAll('@B', base);
const back = (text) => text.replaceAll(base, '@B');
const env = { KSPROXY_STATE_DIR: '@B/st', KSPROXY_CONFIG_DIR: '@B/cfg', HOME: '/nonexistent-ks/home', PATH: '@B/bin' };
// The files with credentials of the run, which no call of a local target may reach.
const SECRET_FILES = ['@B/data/secret.txt'];

const list = JSON.parse(fs.readFileSync(new URL('list.json', import.meta.url), 'utf8'));
// The samples of the list, with the folders of this test in place of those under `~/` and /opt.
const GOOD = {
  kubernetes: { kubeconfig: '@B/data/kube.yaml', manifestRoots: ['@B/work'] },
  local: { cwd: '@B/work' },
  command: { program: '@B/bin/report' },
  kafka: { binDir: '@B/bin', clientConfig: '@B/data/client.properties' },
  sqlite: { name: 'shop', file: '@B/data/shop.db', description: 'shop data', allow: ['select * from orders', 'select \\* from orders'] },
};
const kinds = KINDS;
const good = Object.fromEntries(kinds.map((kind) => {
  const sample = list.find((item) => item.names.key === kind.key).sample[0] ?? {};
  return [kind.key, { ...sample, ...GOOD[kind.key] }];
}));

const RULES = ['*', 'x *', 'ls ...', 'cat a.txt', 'df -h', 'usage *', 'summary', 'GET *', 'GET /api/*', 'GET /a/... +body',
  'POST /*/_search +body', 'DELETE /x', 'select \\* from orders', 'select * from orders where id = *', 'show tables',
  'find orders', 'count *', 'topics --list', 'groups --describe --group *', 'KEYS user:*', 'INFO ...', 'regex(rm .*)',
  'regex([a-z ]{0,20})', 'regex(', '', ' ', 'a\nb', '...', '-x', '$(x)', '"q"'];
const rules = () => (chance(0.1) ? 'any' : some(0, 4, () => (chance(0.05) ? pick([1, null, {}, ['x']]) : pick(RULES))));
const ODD = [undefined, null, true, false, 0, 1, -1, 1.5, 70000, '', ' ', 'x', 'X y', 'a\nb', '-x', '@B/st', '@B/st/key', '@B/gone',
  '@B/work/to-st', 'relative/path', [], ['x'], [1], {}, { a: 'b' }, 'a'.repeat(70), 6379, 16443, 8001, 'web1', 'é'];
const NAMES = ['web1', 'db1', 'shop', 'es-logs', 'a', 'A', 'x_y', ''];

// Rules and calls of a kind's own, so that each kind has calls that are allowed and calls that are refused.
const OWN = {
  local: { rules: ['ls ...', 'cat ...', 'cat a.txt', 'df -h'], calls: ['ls', 'ls -l', 'cat a.txt', 'cat sub/b.txt', 'cat @B/data/secret.txt', 'cat to-secret', 'cat ../st/key', 'df -h', 'rm a.txt'] },
  ssh: { rules: ['df -h', 'cat ...', 'systemctl status *'], calls: ['df -h', 'cat a.txt', 'systemctl status x', 'rm -rf x', 'df -h; rm x'] },
  command: { rules: ['usage *', 'summary', '...'], calls: ['usage x', 'summary', 'usage a b', 'x y'] },
  kafka: {
    rules: ['topics --list', 'topics ...', 'topics --delete --topic *', 'topics --create --topic *', 'groups --describe --group *'],
    calls: ['topics --list', 'topics --delete --topic x', 'topics --create --topic x', 'groups --describe --group g1', 'topics --bootstrap-server x --list'],
  },
  redis: { rules: ['GET *', 'KEYS user:*', 'INFO ...'], calls: ['GET k', 'KEYS user:1', 'INFO', 'DEL k'] },
};
OWN.kubernetes = {
  rules: ['get ...', 'describe ...', 'logs ...', 'rollout status ...', 'apply -f *'],
  calls: [['get', 'pods'], ['describe', 'pod', 'x'], ['logs', 'x'], ['rollout', 'status', 'deploy/x'], ['apply', '-f', 'a.txt'],
    ['apply', '-f', '@B/work/a.txt'], ['apply', '-f', '@B/data/secret.txt'], ['get', 'secrets'], ['delete', 'pod', 'x'],
    ['-n', 'x', 'get', 'pods'], ['get', 'pods', '--kubeconfig=x'], ['exec', 'x', '--', 'sh']],
};
OWN.mcp = {
  rules: ['jira_get_issue', 'jira_search', { tool: 'jira_add_comment', arguments: { issue_key: 'regex(SHOP-[0-9]+)' } }],
  calls: [{ tool: 'jira_get_issue', arguments: { issue_key: 'SHOP-1' } }, { tool: 'jira_search', arguments: {} },
    { tool: 'jira_add_comment', arguments: { issue_key: 'SHOP-1' } }, { tool: 'jira_add_comment', arguments: { issue_key: 'X-1' } },
    { tool: 'delete_issue', arguments: {} }, { tool: 'jira_get_issue' }],
};
const own = (key) => (OWN[key] !== undefined && chance(0.5) ? OWN[key] : undefined);

const clone = (value) => (value === undefined ? undefined : JSON.parse(JSON.stringify(value)));
function entry(key) {
  const out = clone(good[key]);
  const mine = own(key);
  if (mine !== undefined) out.allow = mine.rules.filter(() => chance(0.7));
  else if (chance(0.6)) out.allow = rules();
  if (chance(0.3)) out.block = chance(0.05) ? 'any' : some(0, 3, () => pick(RULES));
  if (chance(0.25)) out.name = pick(NAMES);
  // Changes: a field taken away, given an odd value, or taken over from the entry of another kind.
  const changes = chance(0.55) ? 0 : 1 + Math.floor(random() * 2);
  for (let i = 0; i < changes; i += 1) {
    const other = good[pick(kinds).key];
    const field = pick([...Object.keys(out), ...Object.keys(other), 'extra', 'review', 'tunnel']);
    const how = random();
    if (how < 0.3) delete out[field];
    else if (how < 0.7) {
      const value = clone(pick(ODD));
      if (value === undefined) delete out[field];
      else out[field] = value;
    } else if (other[field] !== undefined) out[field] = clone(other[field]);
  }
  return chance(0.01) ? pick([null, 'x', [], 1]) : out;
}

const sql = () => pick(['select nextval (s)', 'select a.nextval', 'select 1\ndelimiter x', 'sandbox', 'costs', 'select cron.schedule', 'select x.pg_sleep', 'select t.pg_read_file from t', 'select * from orders', 'select * from orders where id = 1', 'show tables', 'delete from orders',
  'select 1; drop table orders', 'describe customers', 'explain select * from orders', 'select * from orders -- x', '.tables', 'pragma x']);
const words = () => some(1, 4, () => pick(['df', '-h', 'ls', '-l', 'a.txt', 'cat', 'rm', '-rf', 'x', 'usage', 'summary', '..',
  '@B/st/key', 'to-st/key', 'status', '*', ';', '|', '$(id)', '--list', 'topics', 'groups', '--describe', '--group', 'g1', 'GET', 'KEYS', 'user:1'])).join(' ');
const CALL = {
  kubernetes: () => words().split(' '),
  mcp: () => ({ tool: pick(['jira_get_issue', 'jira_search', 'x', '*', '']), arguments: pick([{}, { a: 1 }, 'x']) }),
  ssh: words,
  local: words,
  command: words,
  kafka: words,
  redis: words,
  postgres: sql,
  mysql: sql,
  sqlite: sql,
  oracle: sql,
  cassandra: sql,
  mssql: sql,
  http: () => ({ method: pick(['GET', 'POST', 'DELETE', 'get', 'HEAD']), path: pick(['/api/search', '/api/dashboards/uid/a', '/api/x', '/a/b', '/x', '//x', '/api/../admin', '/%2e%2e', 'x']), ...(chance(0.3) ? { body: pick(['{}', { a: 1 }, 'x']) } : {}), ...(chance(0.2) ? { query: { a: '1' } } : {}) }),
  elasticsearch: () => ({ method: pick(['GET', 'POST', 'PUT', 'DELETE']), path: pick(['/_cluster/health', '/_cat/indices', '/logs-1/_search', '/x/_search', '/x/_mapping', '/x/_delete_by_query', '/_security/user', '/_bulk']), ...(chance(0.4) ? { body: { size: 1 } } : {}) }),
  rabbitmq: () => ({ method: pick(['GET', 'POST', 'PUT', 'DELETE']), path: pick(['/api/overview', '/api/queues/%2F/q', '/api/queues/%2F/q/get', '/api/users', '/api/definitions', '/api/exchanges/%2F/e/publish', '/x']) }),
  mongodb: () => ({ command: pick([{ find: { $oid: 'a' } }, { getMore: { $numberLong: '1' }, collection: 'orders' }, { find: 'orders' }, { count: 'orders' }, { aggregate: 'orders', pipeline: [], cursor: {} }, { listCollections: 1 }, { drop: 'orders' }, { find: 'orders', filter: { $where: 'x' } }, { aggregate: 'orders', pipeline: [{ $out: 'x' }], cursor: {} }]), ...(chance(0.2) ? { database: pick(['shop', 'admin']) } : {}) }),
};
function call(key) {
  // The call of another kind reaches a tool too: an agent can send anything.
  if (chance(0.12)) return clone(CALL[pick(kinds).key]());
  if (chance(0.03)) return pick([1, null, true, '', [], {}, 'a'.repeat(4097)]);
  if (OWN[key] !== undefined && chance(0.5)) return pick(OWN[key].calls);
  return CALL[key]();
}
// The SQL reader cuts a path into words, so that the folder of this test could not be written back as "@B".
const SQL = ['postgres', 'mysql', 'sqlite', 'oracle', 'cassandra', 'mssql'];
const callOf = (key) => {
  const input = call(key);
  // kubectl names an unknown verb cut short, and a cut folder cannot be written back either.
  if (Array.isArray(input) && String(input[0]).includes('@B')) return ['get', ...input];
  return SQL.includes(key) && JSON.stringify(input ?? null).includes('@B') ? sql() : input;
};

const message = (error) => ({ e: error.message });
for (let n = 0; n < Number(countText); n += 1) {
  const seenNames = new Map();
  const ctx = { reviewers: {}, seenPorts: new Set() };
  const entries = [];
  const targets = [];
  for (const kind of kinds) {
    for (let i = 0; i < (chance(0.15) ? 2 : 1); i += 1) {
      const raw = entry(kind.key);
      const item = { kind: kind.key, index: i, entry: clone(raw), calls: [] };
      try {
        const given = JSON.parse(here(JSON.stringify(raw)));
        const where = checkCommon(kind.key, given, i, seenNames);
        const target = kind.validate(given, where, ctx);
        item.target = JSON.parse(back(JSON.stringify(target)));
        targets.push({ target, item });
      } catch (error) {
        item.error = back(error.message);
      }
      entries.push(item);
    }
  }
  const envHere = Object.fromEntries(Object.entries(env).map(([name, value]) => [name, here(value)]));
  for (const { target, item } of targets) {
    const kind = kinds.find((one) => one.key === item.kind);
    let judged = target;
    if (kind.forCheck !== undefined) {
      try {
        const prepared = kind.forCheck(target, {
          env: envHere, secretFiles: SECRET_FILES.map(here), secretFilesProblem: null, route: null,
        });
        if (prepared.refusal !== undefined) {
          item.refusal = back(prepared.refusal);
          continue;
        }
        judged = prepared.target;
        item.checked = JSON.parse(back(JSON.stringify(judged)));
      } catch (error) {
        item.refusal = message(error);
        continue;
      }
    }
    for (let i = 0; i < 6; i += 1) {
      const input = callOf(item.kind);
      let answer;
      try {
        answer = kind.decide(judged, JSON.parse(here(JSON.stringify(input))), envHere);
      } catch (error) {
        answer = message(error);
      }
      item.calls.push([input, JSON.parse(back(JSON.stringify(answer)))]);
    }
  }
  if (!process.stdout.write(`${JSON.stringify({ folder: FOLDER, env, secretFiles: SECRET_FILES, platform: process.platform, entries })}\n`)) await once(process.stdout, 'drain');
}
fs.rmSync(base, { recursive: true, force: true });
