// The corpus of the spans tests: targets of the kinds whose decisions carry marks, with rules from the docs, from the
// kinds' samples and written here for every form of a rule, and calls made from the samples of the rules and from
// changes of them. It uses only what the code of 0.19.1 already had, so that the decisions it gives can be compared with
// those of that code (test/fixtures/spans-corpus-decisions.json). Not a test file: test/spans-corpus.test.js and the
// bench of test/spans-bench.test.js read it.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { isRegexRule, ruleSample } from '../src/rules/allowlist.js';
import { splitRule as splitHttpRule } from '../src/kinds/engines/http.js';
import { ruleStatement, splitRule as splitSqlRule } from '../src/kinds/engines/sql.js';
import { kindByKey } from '../src/kinds/index.js';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

// The kinds of the corpus, each with the file of its docs.
export const CORPUS_KINDS = ['ssh', 'local', 'command', 'kubernetes', 'http', 'postgres', 'mysql', 'sqlite'];

// The allow and block lists that the docs of a kind write in JSON: each "allow": [...] and "block": [...] of strings.
// Lists of a JSON block are kept together: a block list goes with the allow list of the same example.
export function docsRules(kind) {
  const files = [path.join(ROOT, 'docs', 'kinds', `${kind}.md`)];
  if (['ssh', 'local', 'command'].includes(kind)) files.push(path.join(ROOT, 'docs', 'RULES.md'));
  const lists = [];
  for (const file of files) {
    const text = fs.readFileSync(file, 'utf8');
    for (const match of text.matchAll(/"(allow|block)":\s*(\[[^\]]*\])/g)) {
      let value;
      try {
        value = JSON.parse(match[2]);
      } catch {
        continue;
      }
      if (!Array.isArray(value) || !value.every((rule) => typeof rule === 'string')) continue;
      if (match[1] === 'allow') lists.push({ allow: value, block: [] });
      else if (lists.length > 0 && lists.at(-1).block.length === 0) lists.at(-1).block = value;
      else lists.push({ allow: [], block: value });
    }
  }
  return lists;
}

// Rules of every form, by the shape of their kind's calls: words, *, ..., \*, regex(...) with groups, a slow pattern.
const WORD_RULES = {
  allow: [
    'uptime', 'df -h', 'systemctl status *', 'journalctl -u app ...', 'echo \\*', 'cat *', 'ls ...', 'git log --oneline -n * ...',
    'regex(tail -n [0-9]+ (/var/log/[a-z]+\\.log))', 'regex((grep|egrep) -c ([a-z]+) /etc/hosts)', 'regex((a+)+b)',
    'regex(echo (?<word>[a-z]+)( [0-9]+)?)', 'regex(cat [^ ]+)',
  ],
  block: ['rm ...', 'echo secret', 'regex(.*passwd.*)', 'regex(ls (-[a-z]+ )*/root)'],
};
const KUBE_RULES = {
  allow: [
    'get ...', 'describe * *', 'logs * --tail *', 'rollout status *', 'apply -f *', 'create configmap ...', 'get pods -n *',
    'regex(get (pods|deploy) -n (web|shop))', 'regex(logs ([a-z/-]+)( --tail [0-9]+)?)', 'regex(top (nodes|pods))', 'auth can-i ...',
    'kustomize *', 'exec * -- ...',
  ],
  block: ['get secrets ...', 'regex(delete .*)', 'describe node *'],
};
const HTTP_RULES = {
  allow: [
    'GET /api/items', 'GET /api/items/*', 'GET /api/...', 'POST /api/items +body', '* /status', 'GET /files/\\*',
    'PURGE /cache/*', 'regex(GET /v1/(users|groups)/([0-9]+))', 'regex(DELETE /tmp/[a-z]+ \\+body)', 'POST /search +body +key:query',
    'GET /items +query:_method',
  ],
  block: ['GET /api/admin', 'regex(.* /secret( /.*)?)', 'DELETE /api/...'],
};
const SQL_RULES = {
  allow: [
    'select * from users where id = *', 'select count ( \\* ) from orders', 'select * from items ...', 'insert into logs values ( * )',
    'regex(select [a-z_]+ from (users|orders))', 'regex(delete from tmp_([a-z]+))', 'show tables', 'explain ...',
    'update users set name = * where id = *', 'regex((select 1 )+)',
  ],
  block: ['drop ...', 'regex(.*pg_sleep.*)', 'select * from secrets ...'],
};

// Calls made from the samples by hand, for the regex rules, whose samples ruleSample does not make.
const REGEX_CALLS = {
  string: [
    'tail -n 20 /var/log/syslog.log', 'grep -c root /etc/hosts', 'egrep -c x /etc/hosts', 'aaab',
    'echo hello 42', 'echo hello', 'cat /etc/passwd', 'ls -l -a /root', 'echo secret',
  ],
  kube: [['get', 'pods', '-n', 'web'], ['get', 'deploy', '-n', 'shop'], ['logs', 'pod/x', '--tail', '20'], ['logs', 'pod/x'], ['top', 'nodes'], ['delete', 'pod', 'x']],
  http: [
    { method: 'GET', path: '/v1/users/42' }, { method: 'GET', path: '/v1/groups/7' }, { method: 'DELETE', path: '/tmp/abc', body: {} },
    { method: 'GET', path: '/secret' }, { method: 'GET', path: '/secret/x/y' },
  ],
  sql: ['select name from users', 'select id from orders;', 'delete from tmp_abc', 'select 1 select 1', 'select pg_sleep(10)'],
};

// The changes that a list of the docs or of a sample gets: the call itself, an extra word, a flag or a second
// statement, and capitals.
const SHORT_MUTATIONS = [0, 1, 2, 6];

const STRING_KINDS = new Set(['ssh', 'local', 'command']);
const SQL_KINDS = new Set(['postgres', 'mysql', 'sqlite']);

// The simplest call of a rule for its kind, or null.
export function sampleOf(kind, rule) {
  if (typeof rule !== 'string' || isRegexRule(rule)) return null;
  if (STRING_KINDS.has(kind)) return ruleSample(rule)?.join(' ') ?? null;
  if (kind === 'kubernetes') return ruleSample(rule);
  if (kind === 'http') {
    const split = splitHttpRule(rule);
    if (split === null) return null;
    const [method, ...segments] = split.words;
    const parts = segments.filter((w) => w !== '...').map((w) => (w === '*' ? 'x' : w.slice(1)));
    return { method: method === '*' ? 'GET' : method, path: `/${parts.join('/')}`, ...(split.body ? { body: {} } : {}) };
  }
  try {
    return ruleStatement(splitSqlRule(rule, kind)).join(' ');
  } catch {
    return null;
  }
}

// The changes of a call: an extra word, a flag, shell syntax, a tab, a control character, capitals, a long call.
export function mutations(kind, input) {
  if (STRING_KINDS.has(kind)) {
    return [
      input, `${input} extra`, `${input} -x`, `${input};`, input.replace(' ', '\t'), `${input} a\u0001`, input.toUpperCase(), `-${input}`,
      `${input} ${'a'.repeat(2001)}`, `${input} $HOME`, `${input} é`, `${input} =x`, `${input} a==b`, `${input} 'q'`, `${input} \t `,
      `${input} ${'b '.repeat(70).trim()}`,
    ];
  }
  if (kind === 'kubernetes') {
    return [
      input, [...input, 'extra'], [...input, '-x'], [...input, '--kubeconfig=x'], [...input, 'secrets'], [...input, '--'],
      [...input, ...Array(55).fill('p')], [...input, 'a'.repeat(600)], [...input, '-ojson'], [...input, '-o', 'go-template=x'],
      ['create', 'token', ...input.slice(1)], [...input, './here'],
    ];
  }
  if (kind === 'http') {
    return [
      input, { ...input, body: {} }, { ...input, method: input.method.toLowerCase() }, { ...input, path: `${input.path}/..` },
      { ...input, path: `${input.path === '/' ? '' : input.path}/x` }, { ...input, query: { _method: 'DELETE' } }, { ...input, method: 'PURGE' },
      { ...input, method: 'GET', body: [1] }, { ...input, path: `${input.path}/%2F` }, { ...input, path: `${input.path} x` },
      { ...input, path: `/${'s'.repeat(600)}` }, { ...input, query: { q: 'v', n: 3 } },
    ];
  }
  return [
    input, `${input} ; drop table x`, input.toUpperCase(), `${input} -- c`, `${input} 'quoted'`, `${input} $1`, `${input};`,
    `${input} ${'and 1 = 1 '.repeat(250)}`, `${input}\nselect 1`, `${input} "Name"`, `${input} 3x`, `${input} [x]`, `${input} #c`,
  ];
}

// The folders of the local and kubernetes targets: a work folder with files and links, manifests and file roots.
export function corpusFolders(base) {
  const work = path.join(base, 'work');
  fs.mkdirSync(path.join(work, 'sub'), { recursive: true });
  fs.mkdirSync(path.join(work, 'vault'));
  for (const name of ['a.txt', 'private.txt', '.env', path.join('sub', 'b.txt')]) fs.writeFileSync(path.join(work, name), 'x\n');
  fs.writeFileSync(path.join(base, 'outside.txt'), 'o\n');
  fs.symlinkSync(path.join(base, 'outside.txt'), path.join(work, 'link'));
  const manifests = path.join(base, 'manifests');
  fs.mkdirSync(manifests);
  fs.writeFileSync(path.join(manifests, 'app.yaml'), 'kind: Pod\n');
  const files = path.join(base, 'files');
  fs.mkdirSync(files);
  fs.writeFileSync(path.join(files, 'app.properties'), 'color=blue\n');
  fs.mkdirSync(path.join(base, 'st'));
  return {
    work, manifests, files, env: { KSPROXY_STATE_DIR: path.join(base, 'st'), KSPROXY_CONFIG_DIR: path.join(base, 'cfg'), PATH: '/usr/bin:/bin' },
  };
}

// A target of the kind with these lists, and the variants that the kind's checks read (jumps, programs, read-only).
function targetsOf(kind, lists, folders) {
  const { allow, block } = lists;
  const common = { allow, block };
  switch (kind) {
    case 'ssh':
      return [
        { kind, name: 'web1', host: 'web1.example.com', ...common },
        { kind, name: 'web1', host: 'web1.example.com', jumps: ['ssh -i .ssh/key user@bastion1'], ...common },
      ];
    case 'local':
      return [
        { kind, name: 'infra', cwd: folders.work, protected: [], protect: ['vault', 'private.txt'], ...common },
        {
          kind, name: 'infra', cwd: folders.work, protected: [], programs: ['git', 'cat'], review: true, ...common,
        },
      ];
    case 'command':
      return [{
        kind, name: 'tool1', program: '/usr/bin/env', args: ['-x', '--fixed'], env: {}, ...common,
      }];
    case 'kubernetes':
      return [{
        kind, name: 'lab', manifestRoots: [folders.manifests], fileRoots: [folders.files], protected: [], ...common,
      }];
    case 'http':
      return [{ kind, name: 'api1', auth: null, ...common }];
    case 'sqlite':
      return [{ kind, name: 'db1', onServer: true, ...common }, { kind, name: 'db1', onServer: true, readOnly: false, ...common }];
    default:
      return [{ kind, name: 'db1', ...common }, { kind, name: 'db1', readOnly: false, ...common }];
  }
}

const shapeOf = (kind) => {
  if (STRING_KINDS.has(kind)) return 'string';
  if (kind === 'kubernetes') return 'kube';
  return kind === 'http' ? 'http' : 'sql';
};

// The rule lists of a kind: those of the docs, the sample of the kind, the lists written here, with and without the
// block list, and lists whose block list blocks the samples of their own allow rules.
function listsOf(kind) {
  const own = { string: WORD_RULES, kube: KUBE_RULES, http: HTTP_RULES, sql: SQL_RULES }[shapeOf(kind)];
  const samples = (kindByKey(kind).sample ?? []).filter((entry) => Array.isArray(entry.allow))
    .map((entry) => ({ allow: entry.allow, block: entry.block ?? [] }));
  const short = (lists) => ({ ...lists, full: false });
  const full = (lists) => ({ ...lists, full: true });
  return [
    ...docsRules(kind).map(short), ...samples.map(short), full(own), short({ allow: own.allow, block: [] }), short({ allow: [], block: [] }),
    full({ allow: own.allow, block: own.allow.slice(0, 3) }),
  ];
}

// The decision of one case as the test compares it: the decision, or the message of what decide threw.
export function outcome(decide) {
  try {
    return decide();
  } catch (err) {
    return { threw: String(err?.message ?? err) };
  }
}

// The cases: { kind, label, target, input, env }, each label unique and stable.
export function corpusCases(folders) {
  const cases = [];
  const seen = new Set();
  for (const kind of CORPUS_KINDS) {
    const shape = shapeOf(kind);
    for (const [l, lists] of listsOf(kind).entries()) {
      const rules = [...lists.allow, ...lists.block];
      const base = [...rules.map((rule) => sampleOf(kind, rule)).filter((s) => s !== null), ...REGEX_CALLS[shape]];
      const inputs = [];
      for (const one of base) {
        const key = JSON.stringify(one);
        if (seen.has(`${kind}/${l}/${key}`)) continue;
        seen.add(`${kind}/${l}/${key}`);
        // A list of the docs or a sample gets the call and three changes; the lists written here get every change.
        inputs.push(...mutations(kind, one).filter((_, m) => lists.full || SHORT_MUTATIONS.includes(m)));
      }
      inputs.push(shape === 'kube' ? [] : '', shape === 'http' ? { method: 'GET', path: '' } : 42);
      // A call on which the slow pattern of the lists written here runs out of time, once, without changes: each try
      // takes the 100 ms of the limit.
      if (lists.full && shape === 'string') inputs.push('a'.repeat(28));
      for (const [t, target] of targetsOf(kind, lists, folders).entries()) {
        inputs.forEach((input, n) => {
          cases.push({
            kind, label: `${kind} list ${l} target ${t} call ${n}`, target, input, env: folders.env,
          });
        });
      }
    }
  }
  return cases;
}

// The decision of a case, with decide of its kind.
export function decideCase(one) {
  return kindByKey(one.kind).decide(one.target, one.input, one.env);
}

// A decision as the snapshot keeps it: JSON with the folders of the run made <base>.
export function tidied(value, base) {
  return JSON.stringify(value).split(base).join('<base>');
}
