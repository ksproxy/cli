import path from 'node:path';
import { allowWarnings, validateRule } from './allowlist.js';
import { expandHome } from './paths.js';

export class InventoryError extends Error {}

export const HOST_RE = /^[A-Za-z0-9][A-Za-z0-9._@-]*$/;
export const NAME_RE = /^[a-z0-9][a-z0-9-]{0,30}$/;

const REVIEW_KEYS = ['reviewer', 'policy', 'accept', 'programs'];
const PROGRAM_RE = /^[A-Za-z0-9_./][A-Za-z0-9_./-]{0,199}$/;
const ACCEPTABLE = ['sure', 'likely'];
export const SECRET_VARIABLE_RE = /^[A-Z_][A-Z0-9_]{0,63}$/;
const SESSION_ENV = [
  'PATH', 'HOME', 'USER', 'LOGNAME', 'SHELL', 'PWD', 'OLDPWD', 'TERM', 'TMPDIR', 'LANG', 'LANGUAGE', 'TZ', 'DISPLAY', 'KUBECONFIG',
];
const SESSION_ENV_PREFIXES = ['LC_', 'SSH_', 'NODE_', 'NPM_', 'XDG_'];

// The names of this machine: plain http to one of them gives no warning (plainHttpWarnings, and the browser login).
export const LOCAL_HOSTS = ['localhost', '127.0.0.1', '[::1]'];

function parseUrl(value) {
  try {
    return new URL(value);
  } catch {
    return null;
  }
}

// The URL of a service that ksproxy sends requests to: a reviewer's baseUrl, an http target's baseUrl.
// http or https: TLS is the owner's choice, never required (plainHttpWarnings says what plain http means). No user
// name, password, query or fragment. at names the field.
export function checkServiceUrl(value, at) {
  const url = typeof value === 'string' ? parseUrl(value) : null;
  if (url === null) throw new InventoryError(`${at}: must be a URL`);
  if (url.protocol !== 'https:' && url.protocol !== 'http:') throw new InventoryError(`${at}: must use http or https`);
  if (url.username !== '' || url.password !== '' || url.search !== '' || url.hash !== '') {
    throw new InventoryError(`${at}: must not contain a user name, a password, a query or a fragment`);
  }
  return url;
}

// The warning of start and check for a URL that a kind has checked, in a list: one when it is plain http to a host
// that is not this machine, none for https and for the loopback names. field names the field of the inventory; the
// host is never named, as start shows no connection.
export function plainHttpWarnings(value, field) {
  const url = new URL(value);
  if (url.protocol !== 'http:' || LOCAL_HOSTS.includes(url.hostname)) return [];
  return [`${field}: plain http: any credential, every request and every answer travel without TLS, and anyone on the way to the server can read them; use https when the server has it`];
}

// The name of an environment variable that holds a secret. start reads it and removes it from the environment of
// everything it runs, so it may be neither a variable the session needs nor one of ksproxy's own.
// at names the field, for example: reviewer "r1": keyEnv; holds says what the variable holds, for the message.
export const sessionVariable = (name) => SESSION_ENV.includes(name) || SESSION_ENV_PREFIXES.some((p) => name.startsWith(p));

// Whether value has the form of such a name; sessionVariable is the other half of the rule.
export const isSecretName = (value) => typeof value === 'string' && SECRET_VARIABLE_RE.test(value) && !value.startsWith('KSPROXY_');

export function checkSecretVariable(value, at, holds = 'the secret') {
  if (!isSecretName(value)) {
    throw new InventoryError(`${at}: must be the name of an environment variable (capitals, digits and "_") that does not start with KSPROXY_`);
  }
  if (sessionVariable(value)) {
    throw new InventoryError(`${at}: ${value} is a variable the session needs; name a variable that must hold only ${holds}`);
  }
  return value;
}

export function isObject(v) {
  return v !== null && typeof v === 'object' && !Array.isArray(v);
}

export function checkKeys(obj, allowed, where) {
  for (const key of Object.keys(obj)) {
    if (!allowed.includes(key)) throw new InventoryError(`${where}: unknown key "${key}"`);
  }
}

export const portUsed = (where, value) => new InventoryError(`${where}: port ${value} is already used elsewhere in the inventory`);

export function checkPort(value, where, seenPorts) {
  if (!Number.isInteger(value) || value < 1024 || value > 65535) {
    throw new InventoryError(`${where}: must be an integer between 1024 and 65535`);
  }
  if (seenPorts.has(value)) throw portUsed(where, value);
  seenPorts.add(value);
}

export function checkHost(value, where) {
  if (typeof value !== 'string' || !HOST_RE.test(value)) {
    throw new InventoryError(`${where}: must match ${HOST_RE} (no leading "-")`);
  }
}

export function absolutePath(value, where) {
  if (typeof value !== 'string' || value === '') throw new InventoryError(`${where}: must be a non-empty path`);
  const expanded = expandHome(value);
  if (!path.isAbsolute(expanded)) throw new InventoryError(`${where}: must be an absolute path or start with "~/"`);
  return expanded;
}

// The optional fileRoots of a target of any kind: the folders that a command may read data files from. undefined when
// it is left out, else the list of the paths with "~/" expanded, as absolutePath gives them. An empty list is valid, a
// path may be there twice, and the count has no limit. where names the entry, for example: ssh "web1".
export function checkFileRoots(value, where) {
  if (value === undefined) return undefined;
  if (!Array.isArray(value)) throw new InventoryError(`${where}: fileRoots: must be an array`);
  return value.map((entry, j) => absolutePath(entry, `${where}: fileRoots[${j}]`));
}

// A character that ssh reads in another way in the path of an identity file, or a control character: ssh replaces "%"
// tokens and ${NAME} in that path when it connects, so the file ksproxy checks would not be the file ssh uses.
const NOT_IN_KEY_PATH = /[%$\u0000-\u001f\u007f]/;

// The optional private key of an ssh connection that start opens: undefined when it is left out, else the path with
// "~/" expanded, as absolutePath gives it. where names the field, for example: ssh "web1": identityFile. The file is
// not looked at here; openMaster checks that it is a regular file, and never reads it.
export function checkIdentityFile(value, where) {
  if (value === undefined) return undefined;
  const file = absolutePath(value, where);
  if (NOT_IN_KEY_PATH.test(file)) throw new InventoryError(`${where}: may not contain "%", "$" or a control character`);
  return file;
}

export function checkAllow(entry, where, { any = true, program = false } = {}) {
  if (entry.allow === undefined) return [];
  if (entry.allow === 'any') {
    if (!any) throw new InventoryError(`${where}: allow: "any" is not supported for local targets; list the commands`);
    return 'any';
  }
  if (!Array.isArray(entry.allow)) {
    throw new InventoryError(`${where}: allow: must be ${any ? '"any" or ' : ''}an array of rule strings`);
  }
  entry.allow.forEach((rule, i) => {
    try {
      validateRule(rule);
    } catch (err) {
      throw new InventoryError(`${where}: allow[${i}]: ${err.message}`);
    }
    if (program && ['*', '...'].includes(rule.trim().split(/\s+/)[0])) {
      throw new InventoryError(`${where}: allow[${i}]: a local rule must start with the program name`);
    }
  });
  return [...entry.allow];
}

// The optional block list of a target: [] when it is left out, else a copy of its rules, each checked as an allow rule
// is. A call that one of them matches is refused (src/block.js). where names the entry, for example: ssh "web1".
export function checkBlock(entry, where) {
  if (entry.block === undefined) return [];
  if (!Array.isArray(entry.block)) throw new InventoryError(`${where}: block: must be an array of rule strings`);
  entry.block.forEach((rule, i) => {
    try {
      validateRule(rule);
    } catch (err) {
      throw new InventoryError(`${where}: block[${i}]: ${err.message}`);
    }
  });
  return [...entry.block];
}

function entryLabel(kind, entry, index) {
  const label = isObject(entry) && typeof entry.name === 'string' && NAME_RE.test(entry.name)
    ? `"${entry.name}"`
    : `#${index}`;
  return `${kind} ${label}`;
}

export function checkCommon(kind, entry, index, seenNames) {
  const where = entryLabel(kind, entry, index);
  if (!isObject(entry)) throw new InventoryError(`${where}: must be an object`);
  if (typeof entry.name !== 'string' || !NAME_RE.test(entry.name)) {
    throw new InventoryError(`${where}: name: must match ${NAME_RE}`);
  }
  // seenNames maps a name to the inventory key of the kind that holds it: a name is used once in one inventory file.
  const holder = seenNames.get(entry.name);
  if (holder === kind) throw new InventoryError(`${where}: name: duplicate name`);
  if (holder !== undefined) {
    throw new InventoryError(`${where}: name: duplicate name: "${holder}" already has a target of this name`);
  }
  seenNames.set(entry.name, kind);
  if (entry.description !== undefined && typeof entry.description !== 'string') {
    throw new InventoryError(`${where}: description: must be a string`);
  }
  return where;
}

export function checkInteger(value, fallback, min, max, where) {
  if (value === undefined) return fallback;
  if (!Number.isInteger(value) || value < min || value > max) {
    throw new InventoryError(`${where}: must be an integer from ${min} to ${max}`);
  }
  return value;
}

// The output limit of a target, in KiB per stream: the default, and the most maxOutputKiB may set.
export const DEFAULT_OUTPUT_KIB = 256;
export const MAX_OUTPUT_KIB = 4096;
// The end of a stream that a cut answer also shows when the whole stream was read, in KiB.
export const END_PART_KIB = 16;

// The output limit of a target in KiB per stream: its maxOutputKiB when that is an integer from 256 to 4096, else 256.
// The inventory refuses any other value, so only a session file edited by hand can hold one, and it gives the default.
export function outputKiB(target) {
  const kib = target.maxOutputKiB;
  return Number.isInteger(kib) && kib >= DEFAULT_OUTPUT_KIB && kib <= MAX_OUTPUT_KIB ? kib : DEFAULT_OUTPUT_KIB;
}

export function checkReview(entry, where, reviewers, allow, { programs: needsPrograms }) {
  if (entry.review === undefined) return {};
  const at = `${where}: review`;
  if (!isObject(entry.review)) throw new InventoryError(`${at}: must be an object`);
  checkKeys(entry.review, REVIEW_KEYS, at);
  if (allow === 'any') throw new InventoryError(`${at}: has no effect with allow: "any"; remove one of them`);
  const {
    reviewer, policy, accept, programs,
  } = entry.review;
  let listed = {};
  if (needsPrograms) {
    const ok = Array.isArray(programs) && programs.length >= 1 && programs.length <= 50
      && programs.every((p) => typeof p === 'string' && PROGRAM_RE.test(p) && p !== '...')
      && new Set(programs).size === programs.length;
    if (!ok) {
      throw new InventoryError(`${at}.programs: must be a list of 1 to 50 program names or paths without repeats, for example ["git", "ls"]`);
    }
    listed = { programs: [...programs] };
  } else if (programs !== undefined) {
    throw new InventoryError(`${at}.programs: is only for local targets`);
  }
  if (typeof reviewer !== 'string' || !Object.hasOwn(reviewers, reviewer)) {
    throw new InventoryError(`${at}.reviewer: must name an entry of "reviewers"`);
  }
  if (typeof policy !== 'string' || policy.trim() === '' || policy.length > 1000) {
    throw new InventoryError(`${at}.policy: must be 1 to 1000 characters`);
  }
  let levels = ['sure'];
  if (accept !== undefined) {
    const ok = Array.isArray(accept) && accept.length > 0
      && accept.every((a) => ACCEPTABLE.includes(a)) && new Set(accept).size === accept.length;
    if (!ok) throw new InventoryError(`${at}.accept: must be a list of "sure" and "likely", for example ["sure"]`);
    levels = [...accept];
  }
  return {
    review: {
      reviewer, policy: policy.trim(), accept: levels, ...listed,
    },
  };
}

// "Does this look like a secret?" One answer for every field that ksproxy writes down or shows: secretLike.

const NAME_WORDS = new Set([
  'authorization', 'bearer', 'token', 'secret', 'password', 'passwd', 'pass', 'pwd', 'passphrase', 'passcode', 'pat', 'cred',
  'credential', 'jwt', 'assertion', 'cookie', 'sig', 'signature', 'dsn', 'apikey', 'accesskey', 'secretkey',
]);
const LONG_WORDS = ['password', 'passwd', 'passphrase', 'passcode', 'secret', 'token', 'apikey', 'accesskey', 'secretkey', 'credential'];
const AUTH_AFTER = new Set(['rediscli']);
const KEY_BEFORE = new Set(['api', 'app', 'application', 'access', 'secret', 'private', 'auth', 'signing', 'encryption', 'master', 'license']);
const NEVER_LAST = new Set(['type', 'name', 'user', 'email', 'mode', 'affinity', 'version', 'id', 'url', 'host', 'region', 'file']);
const VALUE_STARTS = ['eyJ', 'ghp_', 'github_pat_', 'glpat-', 'glsa_', 'hvs.', 'npm_', 'xox', 'AKIA', '-----BEGIN'];
const SCHEME_WORD = /^(?:Bearer|Basic|Token) \S{12,}$/i;
const SCHEME_ONLY = /^(?:Bearer|Basic|Token)$/i;
const LEAST_SCHEME_TOKEN = 12;
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const QUERY_NAME = /[?&]([^=&#\s]+)=/g;
const SCHEME_URL = /^[A-Za-z][A-Za-z0-9+.-]*:\/\//;
const NAME_PARTS = /[^A-Za-z0-9]+/;
const LEAST_MAYBE = 20;
const LEAST_SK = 20;

const singular = (word) => (word.endsWith('s') ? word.slice(0, -1) : word);
const isOne = (set, word) => set.has(word) || set.has(singular(word));

// The parts of a name, split at "-", "_" and capital letters, in lower case: Cf-Access-Jwt-Assertion, OPENAI_API_KEYS, X-ApiKeys.
function partsOf(name) {
  return name.replace(/([a-z0-9])([A-Z])/g, '$1-$2').replace(/([A-Z]+)([A-Z][a-z])/g, '$1-$2')
    .split(NAME_PARTS).filter((part) => part !== '').map((part) => part.toLowerCase());
}

// Whether a name (of a header, a variable or a query) says that its value is a secret. Never by the name alone when
// its last part says what the value is (type, name, user, email, mode, affinity, version, id, url, host, region, file),
// but a webhook url is one.
export function nameLooksSecret(name) {
  const parts = typeof name === 'string' ? partsOf(name) : [];
  if (parts.includes('webhook') && parts.includes('url')) return true;
  if (parts.length === 0 || isOne(NEVER_LAST, parts[parts.length - 1])) return false;
  return parts.some((part, i) => isOne(NAME_WORDS, part)
    || (['key', 'code'].includes(singular(part)) && i > 0 && KEY_BEFORE.has(parts[i - 1]))
    || (part.length > 6 && LONG_WORDS.some((word) => part.endsWith(word) || part.endsWith(`${word}s`)))
    || (part === 'auth' && AUTH_AFTER.has(parts[i - 1]))
    || (part === 'connection' && singular(parts[i + 1] ?? '') === 'string'));
}

// The names of the query of a text that holds one, ?name=value or &name=value, that look like a secret.
const queryHasSecretName = (text) => [...text.matchAll(QUERY_NAME)].some((match) => nameLooksSecret(match[1]));

// An address that holds a user part, or a query name that looks like a secret.
function addressHoldsSecret(text) {
  if (!SCHEME_URL.test(text)) return false;
  const url = parseUrl(text);
  return url !== null && (url.username !== '' || url.password !== '' || queryHasSecretName(text));
}

// Whether a value is a secret by its own form: a scheme word and a long word, a known start of a token, an address with
// a user part or (for an address with a scheme only) a query name that looks like a secret.
function valueLooksSecret(value) {
  if (SCHEME_WORD.test(value)) return true;
  if (value.startsWith('sk-') && value.length >= LEAST_SK) return true;
  return VALUE_STARTS.some((start) => value.startsWith(start)) || addressHoldsSecret(value);
}

// A long text of letters and digits with no space, "/", ":" or ".", that is no UUID: it may be a key.
const looksRandom = (value) => value.length >= LEAST_MAYBE && !/[\s/:.]/.test(value) && /[A-Za-z]/.test(value) && /[0-9]/.test(value) && !UUID.test(value);

// 'value' when the value is a secret by its form, 'name' when the name says so, 'maybe' when the value is long and random,
// else null. name may be '' for a text that has none. The value is never part of an answer, so no text can leak it.
export function secretLike(name, value) {
  const text = typeof value === 'string' ? value : '';
  if (valueLooksSecret(text)) return 'value';
  if (nameLooksSecret(name)) return 'name';
  return looksRandom(text) ? 'maybe' : null;
}

// How sure a field is that it holds a secret: 'strong' for a value that is one, or a name that says so with a value of
// 12 characters or more; 'weak' for a name with a short value, or a maybe; else null. A field that takes plain values
// refuses the strong ones and warns for the weak ones.
const LEAST_NAMED = 12;
export function secretStrength(name, value) {
  const found = secretLike(name, value);
  if (found === null) return null;
  const long = typeof value === 'string' && value.length >= LEAST_NAMED;
  return found === 'value' || (found === 'name' && long) ? 'strong' : 'weak';
}

// The pieces of a text that rules, descriptions and command words are checked by: the whole text, the pieces cut at
// spaces, "=", brackets and quotes, and those cut again at "/", so that "GET /hooks/ghp_..." and "--url=https://TOKEN@host"
// are both found.
export function textPieces(text) {
  const words = text.split(/[\s=()'"]+/).filter((piece) => piece !== '');
  return [...new Set([text, ...words, ...words.flatMap((word) => word.split('/').filter((piece) => piece !== ''))])];
}

// Whether a text holds a secret by its form: a piece of it is one (secretLike gives 'value'), a scheme word is followed by a
// long word ("Authorization: Bearer abc..."), or a name=value piece has a secret name with a value of 12 characters or more.
function holdsSecretText(text) {
  const words = text.split(/[\s'"()]+/).filter((word) => word !== '');
  if ([...textPieces(text), ...words].some((piece) => secretLike('', piece) === 'value')) return true;
  if (words.some((word, i) => SCHEME_ONLY.test(word) && (words[i + 1] ?? '').length >= LEAST_SCHEME_TOKEN)) return true;
  return words.some((word) => {
    const at = word.indexOf('=');
    return at > 0 && secretStrength(word.slice(0, at), word.slice(at + 1)) === 'strong';
  });
}
export const textHoldsSecret = (text) => typeof text === 'string' && holdsSecretText(text);

// The texts of a rule: a string is one, an object (a rule of an mcp target) gives every string in it.
function ruleTexts(rule) {
  if (typeof rule === 'string') return [rule];
  if (Array.isArray(rule)) return rule.flatMap(ruleTexts);
  return isObject(rule) ? Object.values(rule).flatMap(ruleTexts) : [];
}

// The warnings of a target for the texts that the agent reads: its description and each rule of allow and block that
// holds a secret. Each names the field, with the number of the rule, never the text.
export function secretTextWarnings(target) {
  const warning = (field) => `${field}: holds a text that looks like a secret; the agent reads it, so name a variable for the secret instead`;
  const holds = (rule) => ruleTexts(rule).some(textHoldsSecret);
  const rules = (field) => (Array.isArray(target[field]) ? target[field].flatMap((rule, i) => (holds(rule) ? [warning(`${field}[${i}]`)] : [])) : []);
  return [...(textHoldsSecret(target.description) ? [warning('description')] : []), ...rules('allow'), ...rules('block')];
}

// The text decoded from percent-encoding, or as it is when that is not possible.
function unescaped(text) {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

// The pieces of the path and the values of the query of an address that look like a secret: a list of { at, hide },
// at "path[N]" or "query[N]" (N counts the non-empty pieces, and the pairs, in order), hide the texts to hide, as they
// stand in the address and decoded. A path piece has no name; a query value is checked with its name.
export function addressFindings(href) {
  const url = typeof href === 'string' ? parseUrl(href) : null;
  if (url === null) return [];
  const found = [];
  url.pathname.split('/').filter((piece) => piece !== '').forEach((piece, n) => {
    const plain = unescaped(piece);
    if (secretLike('', plain) !== null || secretLike('', piece) !== null) found.push({ at: `path[${n}]`, hide: [...new Set([piece, plain])] });
  });
  url.search.slice(1).split('&').filter((pair) => pair !== '').forEach((pair, n) => {
    const [name, ...rest] = pair.split('=');
    const raw = rest.join('=');
    const plain = unescaped(raw.replaceAll('+', ' '));
    if (secretLike(unescaped(name), plain) !== null) found.push({ at: `query[${n}]`, hide: [...new Set([raw, plain])].filter((text) => text !== '') });
  });
  return found;
}

// The address without its query, and each path piece that looks like a secret written as [hidden]: what the log and
// session.json hold. The address as the inventory has it stays in memory, and is what is sent.
export function shownAddress(href) {
  const url = parseUrl(href);
  const pieces = new Set(addressFindings(href).filter((one) => one.at.startsWith('path')).map((one) => one.hide[0]));
  return `${url.origin}${url.pathname.split('/').map((piece) => (pieces.has(piece) ? '[hidden]' : piece)).join('/')}`;
}

// The values of the query of an address of 8 characters or more, as written and decoded: the texts that an answer may
// repeat, and that a call hides.
export function queryValues(href) {
  const url = parseUrl(href);
  const raw = url === null ? [] : url.search.slice(1).split('&').map((pair) => pair.split('=').slice(1).join('='));
  return [...new Set(raw.flatMap((text) => [text, unescaped(text.replaceAll('+', ' '))]))].filter((text) => [...text].length >= 8);
}

// Every text of an address to hide in an answer: the pieces of the path that look like a secret and the values of the
// query of 8 characters or more.
export function addressHidden(href) {
  return [...new Set([...addressFindings(href).filter((one) => one.at.startsWith('path')).flatMap((one) => one.hide), ...queryValues(href)])];
}

// The warnings for an address, in a list: one for each piece of the path and each value of the query that looks like a
// secret, by field and place, never the text. why says what is done with it.
export function addressWarnings(href, field, why) {
  return addressFindings(href).map((one) => `${field}.${one.at}: looks like a secret; ${why}`);
}

// The groups of the header names that ksproxy sets itself or that change what a server does with a request, by the
// lower case name: null for any other name. A name of the group "route" can make a server treat a request as another
// method, path or host than the rule allowed.
const HEADER_GROUPS = [
  ['connection', (n) => ['host', 'connection', 'keep-alive', 'te', 'trailer', 'transfer-encoding', 'upgrade', 'expect', 'content-length'].includes(n) || n.startsWith('proxy-')],
  ['body', (n) => ['accept', 'accept-encoding', 'content-type', 'content-encoding', 'range'].includes(n)],
  ['login', (n) => ['authorization', 'cookie', 'cookie2', 'set-cookie'].includes(n)],
  ['route', (n) => ['x-http-method-override', 'x-http-method', 'x-method-override', 'x-original-method', 'x-original-url', 'x-original-uri', 'x-rewrite-url', 'x-http-host-override', 'x-original-host', 'x-host'].includes(n)],
  ['who', (n) => ['origin', 'referer', 'forwarded', 'via', 'x-real-ip'].includes(n) || n.startsWith('x-forwarded-') || n.startsWith('sec-')],
  ['mcp', (n) => n.startsWith('mcp-') || n === 'last-event-id'],
];
export const headerGroup = (name) => HEADER_GROUPS.find(([, test]) => test(name.toLowerCase()))?.[0] ?? null;

// Every warning of start and check for a target: those of its kind (or of its allow rules when the kind has none), then
// those for a description or a rule that holds a secret.
export function targetWarnings(kind, target) {
  const own = kind.ruleWarnings === undefined ? allowWarnings(target.allow) : kind.ruleWarnings(target);
  return [...own, ...secretTextWarnings(target)];
}

// The names of the header fields of an http target and of a remote mcp server: headers (plain texts) and secretHeaders
// (each a variable that holds the value). Shared by both, so that one table of refused names stands for them.
const HEADER_NAME = /^[A-Za-z0-9-]{1,64}$/;
const HEADER_TEXT = /^[\x20-\x7e]{1,256}$/;
export const MAX_HEADERS = { headers: 16, secretHeaders: 8 };
const HEADER_FIELDS = ['secretHeaders', 'headers'];
const REFUSED_WHY = {
  connection: 'is set by ksproxy or by Node for the connection, so it is refused',
  body: 'is set by ksproxy for the body and the answer, so it is refused',
  login: 'is a login: give it through "auth", not as a header',
  route: 'is a name that can make the server use another method, path or host than the rule allowed, so it is refused',
  who: 'says who asks or from where, so it is refused',
  mcp: 'is set by ksproxy for an MCP server, so it is refused',
};

// The text that says why a header name may not be given, or null. mcp: the target is a remote MCP server, which refuses the
// group "mcp" too (an http target does not), and never lets "accept" through; for a plain header of an http target
// (plain, not mcp) "accept" is allowed and takes the place of ksproxy's own.
export function headerNameRefusal(name, { mcp, plain }) {
  const group = headerGroup(name);
  if (group === 'mcp' && !mcp) return null;
  if (group === 'body' && name.toLowerCase() === 'accept' && plain && !mcp) return null;
  return group === null ? null : REFUSED_WHY[group];
}

// The place of a header in a message: headers["X-Key"], or its number when its name is not a header name (it is not shown).
export const headerPlace = (field, name, n) => (HEADER_NAME.test(name) ? `${field}["${name}"]` : `${field}[#${n + 1}]`);

// The value of the header fields of an entry, checked. Gives { headers?, secretHeaders? } with the fields that the entry
// has, as plain objects. where is the start of the message. mcp: see headerNameRefusal. Never names a value.
export function checkHeaderFields(entry, where, { mcp }) {
  const out = {};
  const seen = new Map();
  for (const field of HEADER_FIELDS) {
    const given = entry[field];
    if (given === undefined) continue;
    const limit = MAX_HEADERS[field];
    const size = isObject(given) ? Object.keys(given).length : 0;
    if (size < 1 || size > limit) throw new InventoryError(`${where}: ${field}: must be an object of 1 to ${limit} entries`);
    out[field] = {};
    Object.entries(given).forEach(([name, value], n) => {
      const at = `${where}: ${headerPlace(field, name, n)}`;
      if (!HEADER_NAME.test(name)) throw new InventoryError(`${at}: a header name is letters, digits and "-", 1 to 64 characters`);
      const refusal = headerNameRefusal(name, { mcp, plain: field === 'headers' });
      if (refusal !== null) throw new InventoryError(`${at}: ${refusal}`);
      const before = seen.get(name.toLowerCase());
      if (before !== undefined) throw new InventoryError(`${at}: the name is also given in ${before}; names that differ only in letter case are the same name`);
      seen.set(name.toLowerCase(), headerPlace(field, name, n));
      if (field === 'secretHeaders') {
        checkSecretVariable(value, at, 'the header value');
      } else {
        if (typeof value !== 'string' || !HEADER_TEXT.test(value) || value !== value.trim()) {
          throw new InventoryError(`${at}: must be 1 to 256 printable ASCII characters, with no space at its ends`);
        }
        if (secretStrength(name, value) === 'strong') {
          throw new InventoryError(`${at}: looks like a secret; remember it with ksproxy secrets set NAME and name it in "credentials": { "headers": { ... } }`);
        }
      }
      out[field][name] = value;
    });
  }
  return out;
}

// The warnings for the plain headers that may hold a secret (secretStrength gives 'weak'), by place, never the value.
export function headerWarnings(headers, field = 'headers') {
  return Object.entries(headers ?? {}).flatMap(([name, value], n) => (secretStrength(name, value) === 'weak'
    ? [`${headerPlace(field, name, n)}: looks like a secret; a plain value is sent as written and is not hidden, so a secret belongs in "credentials": { "headers": { ... } }`]
    : []));
}
