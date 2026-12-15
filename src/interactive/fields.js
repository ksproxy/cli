import { allowWarnings } from '../allowlist.js';
import { DEFAULT_OUTPUT_KIB, isObject } from '../checks.js';
import { kindByKey } from '../kinds/index.js';
import { describeRule } from '../kinds/mcp/rules.js';

// The settings of a target as the screen of one target shows them: what this file gives is data, never cleaned; the
// views clean every text before it is shown. Only the fields of the list below are shown with their value, named as the
// validated target names them. Any other field that is set, also one of a later version, is shown as its name and SET.
// A field that has its default is left out. So the plain values of env, the words of a command, the commands under
// secrets, the path and the query of a URL and every credential are never shown: only the names of the variables that
// hold a credential. The rules are shown whole, as the agent sees them too.

export const SET = 'set';

const isText = (value) => ['string', 'number', 'boolean'].includes(typeof value);
// The value of a key of a table, only when the table has that key itself: a key such as constructor finds nothing.
const own = (table, key) => (Object.hasOwn(table, key) ? table[key] : undefined);

// The pieces of a URL that are shown: its protocol, host and port, the port of the protocol when it has none. null for
// a text that is no URL.
const PORTS = { 'http:': '80', 'https:': '443' };
function addressOf(value) {
  let url;
  try {
    url = new URL(value);
  } catch {
    return null;
  }
  const port = url.port === '' ? PORTS[url.protocol] : url.port;
  return `${url.protocol}//${url.hostname}${port === undefined ? '' : `:${port}`}`;
}

// The formats of a field: each gives the rows of a field, [name, text] pairs, with SET for a value that is not shown.
const asSet = (name) => [[name, SET]];
const asText = (name, value) => [[name, isText(value) ? String(value) : SET]];
const asList = (name, value) => [[name, Array.isArray(value) && value.every(isText) ? value.join(', ') : SET]];
const asCount = (name, value) => [[name, Array.isArray(value) ? String(value.length) : SET]];
const asAddress = (name, value) => [[name, addressOf(value) ?? SET]];
const asProgram = (name, value) => [[name, Array.isArray(value) && isText(value[0]) ? String(value[0]) : SET]];

// The rows of a field that is an object: each of its keys as NAME.KEY, in the format that shown gives for it, else SET;
// a key with its default left out. Not an object: SET.
function asParts(shown, defaults = {}) {
  return (name, value) => {
    if (!isObject(value)) return asSet(name);
    return Object.entries(value).filter(([key, part]) => !isDefault(part, own(defaults, key), value))
      .flatMap(([key, part]) => (shown(key) ?? asSet)(`${name}.${key}`, part));
  };
}

// The variables of an mcp server: a plain value is never shown, a {"fromEnv": NAME} shows the name of its variable.
const asServerEnv = asParts(() => (name, value) => [[name, isObject(value) && isText(value.fromEnv) ? String(value.fromEnv) : SET]]);

// The fields shown with their value for every kind: name, description, maxOutputKiB, fileRoots, the name of the
// reviewer, and the first server of a tunnel with the number of its jumps (the tunnel of readProjects, or the tunnel of
// a kubernetes target).
const EVERY = {
  name: asText,
  description: asText,
  maxOutputKiB: asText,
  fileRoots: asList,
  review: asParts((key) => (key === 'reviewer' ? asText : undefined), { accept: ['sure'] }),
  tunnel: asParts((key) => (['host', 'jumps', 'remote'].includes(key) ? asText : undefined)),
};
// The names of the variables that hold a credential, in auth: each key that ends in Env.
const asAuth = asParts((key) => (key.endsWith('Env') ? asText : undefined));
const HTTP = { baseUrl: asAddress, auth: asAuth };
const SQL = {
  host: asText, port: asText, database: asText, user: asText, passwordEnv: asText, readOnly: asText, tls: asText, caFile: asText,
};
// The fields of each kind shown with their value, by the names of the validated target. The address of a kubernetes
// target is tunnel.remote, its host and port; postgres has no client.
const KIND_FORMATS = {
  ssh: { host: asText, jumps: asCount },
  kubernetes: { proxyPort: asText, manifestRoots: asList, tunnel: EVERY.tunnel },
  local: {
    cwd: asText, paths: asList, programs: asList, protect: asList,
  },
  http: HTTP,
  command: { program: asText, env: asParts(() => asText) },
  elasticsearch: HTTP,
  rabbitmq: HTTP,
  redis: {
    host: asText, port: asText, db: asText, tls: asText, userEnv: asText, passwordEnv: asText,
  },
  postgres: SQL,
  mysql: { ...SQL, client: asText },
  sqlite: { file: asText, readOnly: asText },
  mongodb: {
    database: asText, writes: asText, joins: asText, uriEnv: asText,
  },
  kafka: { bootstrap: asText, writes: asText },
  mcp: {
    url: asAddress, command: asProgram, env: asServerEnv, tokenEnv: asText, userEnv: asText,
  },
};

export const EVERY_KIND = Object.freeze(Object.keys(EVERY));
export const SHOWN = Object.freeze(Object.fromEntries(Object.entries(KIND_FORMATS).map(([key, formats]) => [key, Object.freeze(Object.keys(formats))])));

// The defaults that validate gives a field, beyond none, an empty text, an empty list and an empty object; a function
// gives the default of the target it is given.
const sqlTls = (target) => (target.caFile === null ? 'prefer' : 'verify');
const DEFAULTS = {
  every: { maxOutputKiB: DEFAULT_OUTPUT_KIB },
  redis: { port: 6379, tls: false, db: 0 },
  postgres: { port: 5432, readOnly: true, tls: sqlTls },
  mysql: {
    port: 3306, readOnly: true, tls: sqlTls, client: 'mysql',
  },
  sqlite: { readOnly: true },
  mongodb: { writes: false, joins: false },
  kafka: { writes: false },
  mcp: { timeoutSeconds: 60, login: 'none' },
};

// Whether a value is the default of its field: none, an empty text, list or object, or the default given (of the
// owner, when it is a function).
function isDefault(value, given, owner) {
  if (value === undefined || value === null || value === '') return true;
  if (Array.isArray(value) && value.length === 0) return true;
  if (isObject(value) && Object.keys(value).length === 0) return true;
  if (given === undefined) return false;
  const wanted = typeof given === 'function' ? given(owner) : given;
  return JSON.stringify(value) === JSON.stringify(wanted);
}

// The fields of an entry of a file that is not valid: its name, when it is a text, then every other key as SET.
function rawFields(item) {
  return Object.keys(item.raw).map((key) => ({ name: key, value: key === 'name' && item.name !== null ? item.name : SET }));
}

// The fields of a Target of readProjects of src/interactive/data.js, in the order of the validated target, then its
// tunnel: { name, value }, value a text or SET. kind, allow and block are not fields: the screen shows the rules.
export function fieldsOf(item) {
  if (item.target === null) return rawFields(item);
  const formats = { ...EVERY, ...own(KIND_FORMATS, item.kind) };
  const defaults = { ...DEFAULTS.every, ...own(DEFAULTS, item.kind) };
  const fields = Object.entries(item.target).filter(([name]) => !['kind', 'allow', 'block'].includes(name))
    .filter(([name, value]) => !isDefault(value, own(defaults, name), item.target))
    .flatMap(([name, value]) => (own(formats, name) ?? asSet)(name, value));
  const tunnel = item.tunnel === null ? [] : EVERY.tunnel('tunnel', item.tunnel);
  return [...fields, ...tunnel].map(([name, value]) => ({ name, value }));
}

const hostPort = (host, port) => (host.includes(':') ? `[${host}]:${port}` : `${host}:${port}`);
// Where a target of each kind leads: a host, a folder, a program or the protocol, host and port of an address.
const LEADS = {
  ssh: (t) => t.host,
  kubernetes: (t) => (t.tunnel === null ? `port ${t.proxyPort}` : `${t.tunnel.remote} through ${t.tunnel.host}`),
  local: (t) => t.cwd,
  http: (t) => addressOf(t.baseUrl),
  command: (t) => t.program,
  elasticsearch: (t) => addressOf(t.baseUrl),
  rabbitmq: (t) => addressOf(t.baseUrl),
  redis: (t) => hostPort(t.host, t.port),
  postgres: (t) => hostPort(t.host, t.port),
  mysql: (t) => hostPort(t.host, t.port),
  sqlite: (t) => t.file,
  mongodb: (t) => `database ${t.database}`,
  kafka: (t) => t.bootstrap,
  mcp: (t) => (t.url === undefined ? t.command[0] : addressOf(t.url)),
};

// Where a Target leads, as one text, with the first server of its tunnel; empty for an entry of a file that is not valid,
// a kind that this version does not know, or an address that is no URL.
export function leadsTo(item) {
  if (item.target === null) return '';
  const where = own(LEADS, item.kind)?.(item.target) ?? '';
  return item.tunnel === null ? where : `${where} through ${item.tunnel.host}`;
}

const ruleText = (rule) => (typeof rule === 'string' ? rule : describeRule(rule));

// The rules of a Target, each one whole as a line: { allow, block }; allow "any" is the line any. null for an entry of a
// file that is not valid.
export function rulesOf(item) {
  if (item.target === null) return null;
  const { allow, block } = item.target;
  return { allow: allow === 'any' ? ['any'] : allow.map(ruleText), block: block.map(ruleText) };
}

// The warnings of each target object, worked out once.
const WARNINGS = new WeakMap();

// The WARNING lines that ksproxy check prints for a validated target of a kind: the ruleWarnings of the kind, or
// allowWarnings of its allow rules for a kind without them.
export function warningLines(kind, target) {
  const warnings = kind.ruleWarnings === undefined ? allowWarnings(target.allow) : kind.ruleWarnings(target);
  return warnings.map((warning) => `WARNING: ${kind.key} "${target.name}": ${warning}`);
}

// The warningLines of a Target, worked out once for each target object. None for an entry of a file that is not valid
// or a kind that this version does not know.
export function warningsOf(item) {
  const kind = kindByKey(item.kind);
  if (item.target === null || kind === undefined) return [];
  if (!WARNINGS.has(item.target)) WARNINGS.set(item.target, warningLines(kind, item.target));
  return WARNINGS.get(item.target);
}
