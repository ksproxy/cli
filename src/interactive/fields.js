import { DEFAULT_OUTPUT_KIB, isObject } from '../checks.js';
import { describeRule } from '../kinds/mcp/rules.js';
import { FORWARD_KEY } from '../portforward.js';

// The settings of a target as the screen of one target shows them: what this file gives is data, never cleaned; the
// views clean every text before it is shown. The screens show no connection: only the fields of the lists below are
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
const asText = (name, value) => [[name, isText(value) ? String(value) : SET]];

// The TLS mode of a target with a URL, as the row tls: the scheme of the URL, https or plain http, and nothing more of
// it, never its host, port or path. SET for a value that is no URL of either scheme.
const TLS = 'tls';
const SCHEMES = new Map([['https:', 'https'], ['http:', 'http']]);
const asScheme = Object.assign((name, value) => [[TLS, SCHEMES.get(URL.parse(String(value))?.protocol) ?? SET]], { row: TLS });

// The rows of a field that is an object: each of its keys that shown gives a format for, as NAME.KEY in that format,
// and no other key; an empty part left out. Not an object: SET.
function asParts(shown) {
  return (name, value) => {
    if (!isObject(value)) return asSet(name);
    return Object.entries(value).filter(([, part]) => !isDefault(part))
      .flatMap(([key, part]) => shown(key)?.(`${name}.${key}`, part) ?? []);
  };
}

// The variables of an mcp server: a plain value is never shown, a {"fromEnv": NAME} shows the name of its variable.
const asServerEnv = asParts(() => (name, value) => [[name, isObject(value) && isText(value.fromEnv) ? String(value.fromEnv) : SET]]);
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
  command: { env: asParts(() => asText) },
  elasticsearch: { baseUrl: asScheme, url: asScheme, auth: asAuth },
  rabbitmq: { baseUrl: asScheme, url: asScheme, auth: asAuth },
  redis: {
    tls: asText, uriEnv: asText, userEnv: asText, passwordEnv: asText,
  },
  postgres: SQL,
  mysql: SQL,
  sqlite: { readOnly: asText },
  mongodb: { uriEnv: asText, writes: asText },
  kafka: { writes: asText },
  mcp: {
    url: asScheme, env: asServerEnv, tokenEnv: asText, userEnv: asText, timeoutSeconds: asText,
  },
};

export const EVERY_KIND = Object.freeze(Object.keys(EVERY));
export const SHOWN = Object.freeze(Object.fromEntries(Object.entries(KIND_FORMATS).map(([key, formats]) => [key, Object.freeze(Object.keys(formats))])));

// The defaults that validate gives a field of the lists, beyond none, an empty text and an empty object;
// a function gives the default of the target it is given.
const sqlTls = (target) => (target.caFile === null ? 'prefer' : 'verify');
const DEFAULTS = {
  every: { maxOutputKiB: DEFAULT_OUTPUT_KIB },
  redis: { tls: false },
  postgres: { readOnly: true, tls: sqlTls },
  mysql: { readOnly: true, tls: sqlTls },
  sqlite: { readOnly: true },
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

// The formats of the fields of a kind: those of every kind and its own; only those of every kind for a kind that this
// version does not know.
const formatsOf = (kind) => ({ ...EVERY, ...own(KIND_FORMATS, kind) });

// The fields of a Target of readProjects of src/interactive/data.js, in the order of the validated target, then its
// portforward: { name, value }, value a text or SET, only for a field of the lists. kind, allow and block are not fields: the screen shows
// the rules. An entry of a file that is not valid gives each field of the lists that it has as SET, by the name of its
// row.
export function fieldsOf(item) {
  const formats = formatsOf(item.kind);
  if (item.target === null) {
    return Object.keys(item.raw).filter((name) => Object.hasOwn(formats, name)).map((name) => ({ name: formats[name].row ?? name, value: SET }));
  }
  const defaults = { ...DEFAULTS.every, ...own(DEFAULTS, item.kind) };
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
