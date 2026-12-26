// Random calls of the kind kubernetes, on targets that were edited by hand among them, with the answers of the Node
// version. As a user that may make /tmp/ksp-kube-world-*:
//
//   node make-calls.mjs OUT.jsonl.gz SEED COUNT
import fs from 'node:fs';
import path from 'node:path';
import kind from '../../../../../src/kinds/kubernetes/index.js';
import { lockWarnings, rejectPaths } from '../../../../../src/kinds/kubernetes/cluster.js';
import { marked, validateRule } from '../../../../../src/rules/allowlist.js';
import { random as seeded, write } from './seeded.mjs';
import { build } from './world.mjs';

// The committed calls.jsonl.gz is made with the seed and count given here: node make-calls.mjs calls.jsonl.gz
const [file, seed = '0.28.0-12', count = '15000'] = process.argv.slice(2);
const out = path.resolve(file);
const { next, chance, pick, some } = seeded(seed);

// As long on both sides, since some texts are cut at a length.
// Digits, so that no rule made from it starts with a capital letter.
const world = `/tmp/ksp-kube-world-${String(process.pid % 1e6).padStart(6, '0')}`;
fs.rmSync(world, { recursive: true, force: true });
build(world);
process.chdir(`${world}/cwd`);
const env = { PATH: '/usr/bin:/bin', HOME: '/nonexistent', KSPROXY_STATE_DIR: `${world}/state`, KSPROXY_CONFIG_DIR: `${world}/cfg` };
Object.assign(process.env, env);
const W = world;

const VERBS = ['get', 'describe', 'logs', 'top', 'explain', 'version', 'events', 'auth', 'cluster-info', 'apply', 'create', 'delete', 'patch',
  'replace', 'rollout', 'scale', 'label', 'set', 'wait', 'diff', 'drain', 'taint', 'expose', 'api-resources',
  'exec', 'attach', 'port-forward', 'cp', 'run', 'debug', 'config', 'proxy', 'kustomize', 'edit', 'GET', 'Get', 'kubectl', '-n', '--', 'get pods', ''];
const WORDS = ['pods', 'pod', 'web1', 'svc', 'deploy', 'deployment/web1', 'pods/web1', 'secrets', 'secret', 'Secrets', 'SECRET/db', 'secret.v1.', 'secrets,pods',
  'pods,secrets', 'pods, secret', 'x=secrets', 'a=secret/y', 'sa', 'serviceaccounts/web1', 'token', 'dump', 'can-i', 'whoami', 'edit-last-applied', 'configmap', 'cm',
  'all', 'nodes', 'db1', '*', 'x', '8080:80', 'web1:/a', '/tmp/a', './a', '../a', '~/a', 'https://example.com/a', 'HTTP://example.com', 'ssh://web1',
  '/api/v1/namespaces/default/pods/web1/exec', '/api/v1/namespaces/default/secrets', '/api/v1/namespaces/%2e%2e/secrets', '/api//v1/./secrets',
  '/api/v1/pods?watch=1', 'pods%2Fexec', 'pods/web1/exec', 'pods/web1/attach', '/api/v1/namespaces/a%2Fb/pods', 'ns/../secrets', 'default', 'kube-system',
  'a b', 'é', '😀', 'ſecret', 'secretſ', 'secrets\u2028', '\u00a0secrets', 'secretsx', 'xsecrets', 'name=web1', 'a,b', '"a"', '-', '.',
  '/proc/self/environ', '/proc/1/root', '/dev/fd/977', '/sys/x', `${W}/state`, `${W}/state/session/private/web1.identityFile`, 'st/session/private/web1.identityFile',
  '../state/session', `${W}/cfg/inventory.json`, `x=${W}/state/a`, 'file:///proc/self/environ', `a,${W}/state/b`, '../state', `${W}//state/./session`];
const PATHS = ['file.yaml', 'sub/inner.yaml', 'link', 'st/session/private/web1.identityFile', `${W}/roots/a.yaml`, `${W}/roots/dir`, `${W}/roots/dir/b.yaml`,
  `${W}/roots/out`, `${W}/roots/in`, `${W}/roots/.env`, `${W}/roots/missing`, `${W}/outside/o.yaml`, `${W}/roots/../outside/o.yaml`, `${W}/roots`, `${W}/roots//a.yaml`,
  `${W}/files/app.properties`, `${W}/files/dir`, `${W}/files/dir2`, `${W}/files/id_rsa`, `${W}/files/sub`, `${W}/files/out/o.yaml`, `${W}/files`,
  `${W}/state/session/private/web1.identityFile`, '/proc/self/environ', '-', 'http://example.com/a.yaml', 'HTTPS://example.com', '', '.', '..', 'a,b', '"q"',
  `key=${W}/files/app.properties`, `=${W}/files/app.properties`, `k=`, `a=b=${W}/files/dir`, `k=${W}/files/id_rsa`];
const FLAGS = ['-n', '--namespace', '-A', '--all-namespaces', '-l', '-o', '--output', '-w', '--all', '-f', '--filename', '-R', '--patch-file', '--follow',
  '--tail', '-c', '--previous', '--dry-run', '--force', '--from-file', '--from-literal', '--replicas', '--type', '-p', '--raw', '--kubeconfig', '--context',
  '--cluster', '--user', '--server', '-s', '--proxy-url', '--proxy_url', '--kube_context', '--all_namespaces', '--show-managed-fields', '--token',
  '--as', '--certificate-authority', '--insecure-skip-tls-verify', '--cache-dir', '-v', '--v', '--profile-output', '--log-file', '-k', '--kustomize',
  '-e', '--env', '--keys', '--port', '--field-selector', '--sort-by', '--subresource', '-L', '--quiet', '-q'];
const GLUED = ['-ojson', '-oyaml', '-nweb1', '-Af', '-fx', '-shttp://example.com', '-As', '-ws', '-lapp=a', '-n=web1', '-o=json', '-s=x', '-f=file.yaml',
  '-it', '-Rf', '-vvs', '-n😀', '-oa', '-😀s', '-wfile.yaml'];
const VALUES = ['json', 'yaml', 'wide', 'name', 'jsonpath={.items}', 'jsonpath=', 'custom-columns=A:.b', 'go-template={{.}}', 'jsonpath-as-json=x',
  'custom-columns-file=/tmp/a', 'jsonpath=a\u2028b', 'go-template-file=x', 'web1', 'default', 'app=a', 'kube-system', 'a/b', '10', 'x=y'];

const word = () => pick([...WORDS, ...WORDS, ...VALUES]);
function flag() {
  const roll = next();
  if (roll < 0.12) return [pick(GLUED)];
  const name = pick(FLAGS);
  const file = ['-f', '--filename', '--patch-file', '--from-file', '-k'].includes(name);
  const value = file && chance(0.85) ? pick(PATHS) : pick([...VALUES, ...WORDS]);
  if (roll < 0.35) return [`${name}=${value}`];
  if (roll < 0.8) return [name, value];
  return [name];
}

// Words of a call: mostly a verb and what follows it, now and then anything.
function words() {
  const list = [chance(0.93) ? pick(VERBS.slice(0, 30)) : pick([...VERBS, ...WORDS])];
  const extra = Math.floor(next() * 5);
  for (let i = 0; i < extra; i += 1) {
    if (chance(0.4)) list.push(...flag());
    else if (chance(0.05)) list.push('--');
    else list.push(word());
  }
  if (chance(0.02)) list.splice(Math.floor(next() * list.length), 0, pick(['', 'a\nb', 'a\tb', '\u0085', 'x'.repeat(4096), 'x'.repeat(4097), 'é'.repeat(2049), '\u007f']));
  return list;
}

// The words that a rule may be made of, for a call that comes near it.
function ruleFrom(list) {
  const tokens = list.map((w) => {
    const roll = next();
    if (roll < 0.25) return '*';
    if (roll < 0.28) return '\\*';
    return w;
  });
  if (chance(0.25)) tokens.splice(Math.floor(next() * tokens.length) + 1);
  if (chance(0.3)) tokens.push('...');
  return tokens.join(' ');
}

const escaped = (w) => w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const PIECES = [' ', ' ', ' ', '\\s', '\\s+', ' +', ' ?', ' *', ' {1,2}', '\\x20', '\\u0020', '[ ]', '\\ ', '.', '.*', '\\S+', '[^ ]*', '[a-z-]+', '\\w+', '\\d', '[ab]', '[s]', 'e?', 's*', 's{0,3}', 'a{2}',
  '|', '|', '(', ')', ')?', ')*', '){0,2}', ')+', '(?:', '(?<n>', '(?i:', '(?m:', '(?=', '(?!', '\\b', '\\1', '^', '$', '\\.', '\\-', '\\/', ',', ',pods', '/web1', '"', '=', '\\cJ', '\\n', '\\\n', '\\\r', '\\\u2028', '\n', '\\x41', '\\t', '{', '}', '😀'];
const HEADS = ['get', 'exec', 'cp', 'attach', 'run', 'debug', 'port-forward', 'create', 'delete', 'describe', 'logs', 'kustomize', 'proxy', 'auth', 'get', 'create'];
const NOUNS = ['secrets', 'secret', 'token', 'pods', 'sa', 'create', 'exec', 'web1', '-n', '-A', '--', 'secrets/db', 'pods,secrets', 'dump', 'sh', '-it', '--from-file'];
function atom() {
  const roll = next();
  if (roll < 0.25) return pick(HEADS);
  if (roll < 0.45) return pick(NOUNS);
  if (roll < 0.52) return `(${pick(HEADS)}|${pick(NOUNS)})`;
  if (roll < 0.56) return `(?:${pick(NOUNS)} )?`;
  return pick(PIECES);
}

function regexRule(list) {
  let source;
  const roll = next();
  if (list !== undefined && roll < 0.35) {
    source = list.map((w) => (chance(0.2) ? pick(['\\S+', '.*', '[^ ]+', `(${escaped(w)}|x)`]) : escaped(w))).join(pick([' ', ' ', '\\s+', ' +']));
    if (chance(0.3)) source += pick([' .*', '( .*)?', '( \\S+)*', '.*', ' -n \\w+']);
  } else if (roll < 0.75) {
    source = [pick(HEADS), ...Array.from({ length: Math.floor(next() * 4) }, () => [pick([' ', ' ', ' ', '\\s+', ' +', '( )?']), atom()].join(''))].join('');
    if (chance(0.3)) source += pick([' .*', '.*', '( .*)?', `|${pick(HEADS)} ${pick(NOUNS)}`]);
  } else {
    source = Array.from({ length: 1 + Math.floor(next() * 9) }, atom).join('');
  }
  if (chance(0.3)) source = `^${source}`;
  if (chance(0.3)) source += '$';
  return `regex(${source})`;
}

const RULES = ['get ...', 'get * ...', 'describe ...', 'logs ...', 'apply -f *', 'get pods', '* ...', '...', '*', 'get secrets', 'get secret *', 'exec * -- ls',
  'exec ...', 'cp * *', 'attach *', 'run * --image=x', 'debug ...', 'port-forward * *', 'create token *', 'create ...', 'config view', 'kustomize .',
  'kustomize *', 'kustomize ...', 'create configmap * --from-file *', 'create configmap ...', 'get secrets -n *', '-n web get', 'get -ojson', 'apply -ffile.yaml',
  'delete -- x', 'exec * -- *', 'kubectl get', 'Get pods', 'regex(get .*)', 'regex(exec \\S+ -- ls( -l)?)', 'regex((get|describe) (pods|secrets)( .*)?)',
  'regex(create token \\S+)', 'regex(.*)', 'regex(kustomize \\.)'];
function rule(list) {
  const roll = next();
  const made = roll < 0.3 ? pick(RULES) : roll < 0.55 && list !== undefined ? ruleFrom(list) : regexRule(list);
  try {
    validateRule(made);
  } catch {
    return pick(RULES);
  }
  return made;
}

const json = (v) => JSON.stringify(v);
const ROOTS = [`${W}/roots`, `${W}/files`, `${W}/cwd`, `${W}/roots/dir`, `${W}`, '/', `${W}/missing`, 'sub', `${W}/state`, `${W}/roots/in`, `${W}/files/out`, ''];
const roots = () => {
  const roll = next();
  if (roll < 0.5) return json([`${W}/roots`, `${W}/files`]);
  if (roll < 0.9) return json(some(ROOTS, 3));
  return pick(['null', '"x"', '7', '{}', '[7]', `[7,${json(`${W}/roots`)}]`, '[null]', 'true']);
};
const ODD = ['null', '7', 'true', '{}', '[7]', '[null]', '[["get"]]', '[""]', '"get pods"', '"*"', '"ANY"', '[{}]', '["get ...",7]', '[7,"get ..."]', '"any "'];
function allowText(list) {
  const roll = next();
  if (roll < 0.06) return '"any"';
  if (roll < 0.09) return pick(ODD);
  const rules = Array.from({ length: 1 + Math.floor(next() * next() * 4) }, () => rule(list));
  return json(rules);
}
const blockText = (list) => {
  const roll = next();
  if (roll < 0.7) return undefined;
  if (roll < 0.96) return json([rule(list), ...(chance(0.3) ? [rule()] : [])]);
  return pick(ODD);
};

function targetText(list) {
  const fields = [['kind', '"kubernetes"'], ['name', '"lab"']];
  if (chance(0.99)) fields.push(['allow', allowText(list)]);
  const block = blockText(list);
  if (block !== undefined) fields.push(['block', block]);
  if (chance(0.8)) fields.push(['manifestRoots', roots()]);
  if (chance(0.6)) fields.push(['fileRoots', roots()]);
  if (chance(0.5)) fields.push(['protected', chance(0.85) ? json(some([`${W}/files/app.properties`, `${W}/roots/a.yaml`, `${W}/cfg`], 2)) : pick(['null', '"x"', '7', '[7]', '{}'])]);
  if (chance(0.15)) fields.push(['protectedProblem', pick(['true', 'false', '1', '"true"'])]);
  // A key that stands twice: the second one counts.
  if (chance(0.03)) fields.push(['allow', allowText(list)]);
  return `{${fields.map(([k, v]) => `${json(k)}:${v}`).join(',')}}`;
}

function argsText(list) {
  const roll = next();
  if (roll < 0.985) return json(list);
  return pick(['null', '"get pods"', '7', '{}', '[]', '[["get"]]', '["get",7]', '["get",null]', '{"0":"get","length":1}']);
}

const lines = [];
const note = (f, raw, work, mark = false) => {
  const line = { f, raw, ...(mark ? { marked: true } : {}) };
  try {
    const args = raw.map((text) => JSON.parse(text));
    line.want = mark ? marked(() => work(args)) : work(args);
  } catch (err) {
    line.threw = String(err.message);
  }
  lines.push(line);
};
for (let i = 0; i < Number(count); i += 1) {
  const list = words();
  // The call that the rules were made from, or a neighbour of it.
  const near = chance(0.45) ? list : words();
  const target = targetText(near);
  const roll = next();
  if (roll < 0.93) note('decide', [target, argsText(list)], ([t, a]) => kind.decide(t, a, env), chance(0.1));
  else if (roll < 0.97) {
    const allow = allowText(list);
    const block = blockText(list) ?? '[]';
    note('rejectPaths', [allow, block], ([a, b]) => rejectPaths(a, b));
    note('lockWarnings', [allow, block], ([a, b]) => lockWarnings(a, b));
  } else note('ruleWarnings', [target], ([t]) => kind.ruleWarnings(t));
}
write(out, JSON.parse(JSON.stringify(lines).replaceAll(world, '@W')));
fs.rmSync(world, { recursive: true, force: true });
