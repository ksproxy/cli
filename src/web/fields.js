import { DEFAULT_OUTPUT_KIB, SECRET_VARIABLE_RE, isObject } from '../inventory/checks.js';
import { describeRule } from '../kinds/mcp/rules.js';
import { FORWARD_KEY } from '../ports/portforward.js';

// The settings of a target as the page of one target shows them: what this file gives is data, never cleaned; the
// views clean every text before it is shown. The page shows no connection: only the fields of the lists below are
// shown, named as the validated target names them. They are what a target is and may do: its description, the names of
// the variables that hold a credential, whether it may write, its TLS mode, its limits and the name of the portforward
// entry that it uses. No host, port, user, database, address, URL, folder, file, program, tunnel or option, nothing of
// where a portforward leads, and no field that the lists do not name, also none of a later version: of the URL of a
// target, only its scheme shows, https or http, as its TLS mode. A field that has its default
// is left out, except a tls that an entry with uriEnv names itself. A credential is never shown, only the name of its
// variable, or SET for a field of the list whose value is no name. The rules are shown whole, as the agent sees them
// too. No warning of ksproxy check: one can name the host, as that of plain http does.

export const SET = 'set';

const isText = (value) => ['string', 'number', 'boolean'].includes(typeof value);
// The value of a key of a table, only when the table has that key itself: a key such as constructor finds nothing.
const own = (table, key) => (Object.hasOwn(table, key) ? table[key] : undefined);

// The formats of a field: each gives the rows of a field, [name, text] pairs, with SET for a value that is not shown.
// A format whose row has another name than its field says it as row, for an entry of a file that is not valid too.
const asSet = (name) => [[name, SET]];

// The JSON view (jsonOf below) gives each format a second form, .json(value, room, depth): the value as the entry has it
// written, where the table shows it, and HIDDEN where the table shows SET or no part of it. room counts the keys that the
// tree may still hold, depth the level of the value. A format without that form shows nothing.
export const HIDDEN = '[hidden]';
const JSON_DEPTH = 4;
const JSON_KEYS = 500;
const withJson = (format, json) => Object.assign(format, { json });
// The keys of an object that the tree may still hold: at most room.left of them, which that number then loses.
function takeKeys(value, room) {
  const keys = Object.keys(value).slice(0, room.left);
  room.left -= keys.length;
  return keys;
}
// A value that nothing of it shows: an object keeps its keys, each with HIDDEN, down to JSON_DEPTH levels, and at most as
// many keys as room says; a list, a text, a number and the rest are one HIDDEN, so that no length shows.
function hide(value, room, depth) {
  if (!isObject(value) || depth >= JSON_DEPTH) return HIDDEN;
  return Object.fromEntries(takeKeys(value, room).map((key) => [key, hide(value[key], room, depth + 1)]));
}
const textOrHidden = (value) => (isText(value) ? value : HIDDEN);
const asText = withJson((name, value) => [[name, isText(value) ? String(value) : SET]], textOrHidden);

// The TLS mode of a target with a URL, as the row tls: the scheme of the URL, https or plain http, and nothing more of
// it, never its host, port or path. SET for a value that is no URL of either scheme.
const TLS = 'tls';
const SCHEMES = new Map([['https:', 'https'], ['http:', 'http']]);
// The JSON view shows no part of an address, not even its scheme: the scheme is the row tls of the table.
const asScheme = withJson(Object.assign((name, value) => [[TLS, SCHEMES.get(URL.parse(String(value))?.protocol) ?? SET]], { row: TLS }), () => HIDDEN);

// The rows of a field that is an object: each of its keys that shown gives a format for, as NAME.KEY in that format,
// and no other key; an empty part left out. Not an object: SET.
function asParts(shown) {
  const rows = (name, value) => {
    if (!isObject(value)) return asSet(name);
    return Object.entries(value).filter(([, part]) => !isDefault(part))
      .flatMap(([key, part]) => shown(key)?.(`${name}.${key}`, part) ?? []);
  };
  // As written: each key that shown gives a format for keeps its value in that format, each other key is hidden.
  const json = (value, room, depth) => {
    if (!isObject(value) || depth >= JSON_DEPTH) return HIDDEN;
    return Object.fromEntries(takeKeys(value, room).map((key) => [key, (shown(key)?.json ?? hide)(value[key], room, depth + 1)]));
  };
  return withJson(rows, json);
}

// A source object as written: from, and the name of a secret or a variable. The path of a file and the args of bash
// are hidden. In another object, such as credentials and its headers, each key stays and each text is hidden.
const SOURCE_WORDS = ['secret', 'env', 'file', 'bash'];
const isSource = (value) => isObject(value) && SOURCE_WORDS.includes(value.from);
function sourcesJson(value, room, depth) {
  if (!isObject(value) || depth >= JSON_DEPTH) return HIDDEN;
  if (isSource(value)) {
    const named = ['secret', 'env'].includes(value.from) && SECRET_VARIABLE_RE.test(value.key);
    return Object.fromEntries(takeKeys(value, room).map((key) => [key, key === 'from' || (key === 'key' && named) ? value[key] : HIDDEN]));
  }
  return Object.fromEntries(takeKeys(value, room).map((key) => [key, sourcesJson(value[key], room, depth + 1)]));
}

// A variable that is {"fromEnv": NAME}, as written: its name shows, and no other key of it.
function fromEnvJson(value, room, depth) {
  return Object.fromEntries(takeKeys(value, room).map((key) => [key, key === 'fromEnv' ? value[key] : hide(value[key], room, depth + 1)]));
}
const isFromEnv = (value) => isObject(value) && isText(value.fromEnv);

// The variables of an mcp server: a plain value is never shown, a {"fromEnv": NAME} shows the name of its variable.
const asServerEnv = asParts(() => withJson(
  (name, value) => [[name, isFromEnv(value) ? String(value.fromEnv) : SET]],
  (value, room, depth) => (isFromEnv(value) ? fromEnvJson(value, room, depth) : (isSource(value) ? sourcesJson(value, room, depth) : HIDDEN)),
));
// The env of a command: a text shows, and a {"fromEnv": NAME} shows its name (the validated target keeps only the name).
const asCommandEnv = asParts(() => withJson((name, value) => asText(name, value), (value, room, depth) => (isFromEnv(value) ? fromEnvJson(value, room, depth) : (isSource(value) ? sourcesJson(value, room, depth) : textOrHidden(value)))));
// The names of the variables that hold a credential, in auth: each key that ends in Env. The other keys, such as the
// name of a header, are left out.
const asAuth = asParts((key) => (key.endsWith('Env') ? asText : undefined));

// The fields of every kind: the description, maxOutputKiB, a limit, and the name of the portforward entry, which the
// item has beside the validated target (forward), and an entry of a file that is not valid as it is written.
const EVERY = { description: asText, maxOutputKiB: asText, [FORWARD_KEY]: asText };
// The fields of each kind, by the names of the validated target: the variables of a credential (the env of a command
// names the variables of start that it reads), readOnly and writes, the TLS mode (tls, or the scheme of baseUrl or url),
// and timeoutSeconds, a limit. elasticsearch and rabbitmq write their URL as url in the file, which validate makes
// baseUrl: url is for an entry of a file that is not valid, which has the keys of the file.
const SQL = {
  uriEnv: asText, userEnv: asText, passwordEnv: asText, readOnly: asText, tls: asText,
};
const KIND_FORMATS = {
  ssh: {},
  kubernetes: {},
  local: {},
  http: { baseUrl: asScheme, auth: asAuth },
  command: { env: asCommandEnv, ping: asText, pingEvery: asText },
  elasticsearch: { baseUrl: asScheme, url: asScheme, auth: asAuth },
  rabbitmq: { baseUrl: asScheme, url: asScheme, auth: asAuth },
  redis: {
    tls: asText, uriEnv: asText, userEnv: asText, passwordEnv: asText,
  },
  postgres: SQL,
  mysql: SQL,
  sqlite: { readOnly: asText },
  oracle: { userEnv: asText, passwordEnv: asText, readOnly: asText, tls: asText },
  mongodb: { uriEnv: asText, writes: asText },
  kafka: { writes: asText },
  cassandra: {
    userEnv: asText, passwordEnv: asText, readOnly: asText, tls: asText,
  },
  mcp: {
    url: asScheme, env: asServerEnv, tokenEnv: asText, userEnv: asText, timeoutSeconds: asText, pingTimeoutSeconds: asText,
  },
  mssql: {
    userEnv: asText, passwordEnv: asText, readOnly: asText, tls: asText,
  },
};

export const EVERY_KIND = Object.freeze(Object.keys(EVERY));
export const SHOWN = Object.freeze(Object.fromEntries(Object.entries(KIND_FORMATS).map(([key, formats]) => [key, Object.freeze(Object.keys(formats))])));

// The defaults that validate gives a field of the lists, beyond none, an empty text and an empty object;
// a function gives the default of the target it is given.
const sqlTls = (target) => (target.caFile === null ? 'prefer' : 'verify');
const cassandraTls = (target) => (target.caFile === null ? 'off' : 'verify');
const DEFAULTS = {
  every: { maxOutputKiB: DEFAULT_OUTPUT_KIB },
  command: { pingEvery: 30 },
  redis: { tls: false },
  postgres: { readOnly: true, tls: sqlTls },
  mysql: { readOnly: true, tls: sqlTls },
  oracle: { readOnly: true, tls: (target) => (target.caFile === null ? 'off' : 'verify') },
  cassandra: { readOnly: true, tls: cassandraTls },
  sqlite: { readOnly: true },
  mssql: { readOnly: true, tls: (target) => (target.caFile === null ? 'off' : 'verify') },
  mongodb: { writes: false },
  kafka: { writes: false },
  mcp: { timeoutSeconds: 60 },
};

// Whether the entry itself names tls beside uriEnv: then a default value is shown too, since the entry asks for less
// than the string may ask for. The validated target knows it as tlsNamed, which is read here and never copied.
const namesTlsBesideString = (name, target) => name === 'tls' && target.uriEnv !== undefined && target.tlsNamed === true;

// Whether a value is the default of its field: none, an empty text or object, or the default given (of the owner, when
// it is a function). No field of the lists holds a list.
function isDefault(value, given, owner) {
  if (value === undefined || value === null || value === '') return true;
  if (isObject(value) && Object.keys(value).length === 0) return true;
  if (given === undefined) return false;
  const wanted = typeof given === 'function' ? given(owner) : given;
  return JSON.stringify(value) === JSON.stringify(wanted);
}

// The kind whose fields a Target has: command for one of an own kind.
const baseOfItem = (item) => item.base ?? item.kind;

// The formats of the fields of a kind: those of every kind and its own; only those of every kind for a kind that this
// version does not know.
const formatsOf = (kind) => ({ ...EVERY, ...own(KIND_FORMATS, kind) });

// The fields of a Target of readProjects of src/web/data.js, in the order of the validated target, then its
// portforward: { name, value }, value a text or SET, only for a field of the lists. kind, allow and block are not fields: the page shows
// the rules. An entry of a file that is not valid gives each field of the lists that it has as SET, by the name of its
// row.
export function fieldsOf(item) {
  const kind = baseOfItem(item);
  const formats = formatsOf(kind);
  if (item.target === null) {
    return Object.keys(item.raw).filter((name) => Object.hasOwn(formats, name)).map((name) => ({ name: formats[name].row ?? name, value: SET }));
  }
  const defaults = { ...DEFAULTS.every, ...own(DEFAULTS, kind) };
  return Object.entries({ ...item.target, [FORWARD_KEY]: item.forward }).filter(([name]) => Object.hasOwn(formats, name))
    .filter(([name, value]) => namesTlsBesideString(name, item.target) || !isDefault(value, own(defaults, name), item.target))
    .flatMap(([name, value]) => formats[name](name, value))
    .map(([name, value]) => ({ name, value }));
}

const ruleText = (rule) => (typeof rule === 'string' ? rule : describeRule(rule));

// The rules of a Target, each one whole as a line: { allow, block }; allow "any" is the line any. null for an entry of a
// file that is not valid.
export function rulesOf(item) {
  if (item.target === null) return null;
  const { allow, block } = item.target;
  return { allow: allow === 'any' ? ['any'] : allow.map(ruleText), block: block.map(ruleText) };
}

// The credential variables that an entry of elasticsearch or rabbitmq writes at its top level (validate puts them into
// auth, where the table finds them): the names of the variables show in the JSON view, as the table shows them.
const WRITTEN = { elasticsearch: { apiKeyEnv: asText, userEnv: asText, passwordEnv: asText }, rabbitmq: { apiKeyEnv: asText, userEnv: asText, passwordEnv: asText } };

// The entry of a target as the JSON view shows it: a plain tree that has each key of the entry as it is written, in its order, with
// name first. An allowlist, as the table: name shows; allow and block show whole, as rulesOf gives them (allow "any" as any);
// a field of the lists of the kind shows in its format (see .json above); every other key, such as a host, a port, a
// user, a database, an address, a tunnel, a file, a program, an option, a header and every field of a later version,
// shows HIDDEN, an object with the keys it has and each of their values HIDDEN, a list one HIDDEN. The entry of a
// file that is not valid shows its name only, as the table shows no field of it but SET. written is the entry as the file
// has it (item.raw for a file that is not valid); without it the validated target stands in, with the same allowlist,
// and none of either gives null. At most JSON_KEYS keys and JSON_DEPTH levels.
export function jsonOf(item, written = item.raw) {
  const entry = isObject(written) ? written : item.target;
  if (!isObject(entry)) return null;
  const valid = item.target !== null;
  const rules = valid ? rulesOf(item) : null;
  const formats = { ...formatsOf(baseOfItem(item)), ...own(WRITTEN, baseOfItem(item)) };
  const room = { left: JSON_KEYS };
  const keys = takeKeys(entry, room);
  const shown = (key) => {
    const value = entry[key];
    if (key === 'name') return typeof value === 'string' ? value : HIDDEN;
    if (valid && (key === 'allow' || key === 'block')) return key === 'allow' && item.target.allow === 'any' ? 'any' : rules[key];
    if (valid && key === 'credentials') return sourcesJson(value, room, 1);
    if (valid && Object.hasOwn(formats, key)) return formats[key].json(value, room, 1);
    return hide(value, room, 1);
  };
  const names = Object.hasOwn(entry, 'name') ? ['name', ...keys.filter((key) => key !== 'name')] : keys;
  return Object.fromEntries(names.map((key) => [key, shown(key)]));
}
