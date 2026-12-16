import { isObject, LOCAL_HOSTS } from '../../checks.js';
import { reachReason } from '../engines/http.js';

// Every request of the browser login of a remote MCP server: the metadata, the registration, the token address and
// the revocation. None follows a redirect, each has a time limit and a size limit, and none throws. TLS is the owner's
// choice: an address of the login may be http or https, and plainLoginHosts names the hosts that the login warns of.

export const LOGIN_REQUEST_MS = 30000;
export const MAX_LOGIN_ANSWER_BYTES = 1048576;
// A scope name (RFC 6749): printable ASCII but the space, the double quote and the backslash, 1 to 128 characters.
export const SCOPE_RE = /^[\x21\x23-\x5b\x5d-\x7e]{1,128}$/;
// An address of the login as it is written: printable ASCII without a space, so that no control character or other
// letter ever reaches the terminal or a request.
const ADDRESS_TEXT = /^[\x21-\x7e]+$/;

// The two texts of the login that more than one module gives: defined here, the lowest module of the login.
export const NOT_HTTP = 'an address of the login is not an http or https address';
export const UNUSABLE = 'a server of the login gave an answer that cannot be used';
const REDIRECT = 'a server of the login answered with a redirect, which is not followed';
const UNREACHABLE = 'a server of the login could not be reached';

// The length from which a hidden text is matched anywhere in a text of the login. A shorter one is matched only as a
// whole piece (addressPieces), so that a short secret does not end every login by matching an ordinary word of its
// addresses, such as "to" in "token".
export const MIN_HIDDEN = 8;
// The characters that part the pieces of an address. A short hidden text that holds one cannot be a single piece, so it
// is matched anywhere in the text, as written and decoded.
const SEPARATOR = /[./=&?:]/;
// The host and the port of an address as it is written, before URL puts the host in small letters and decodes it.
const AUTHORITY = /^[A-Za-z][A-Za-z0-9+.-]*:\/\/(?:[^/?#@]*@)?(\[[^\]/?#]*\]|[^:/?#]*)(?::([^/?#]*))?/;

const decodedText = (text) => {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
};
const decodedPiece = (piece) => decodedText(piece.replaceAll('+', ' '));

// The whole pieces of a text of the login: pieces, the text, and for an address each part of its path, each name and
// value of its query (also as URLSearchParams reads them) and its port, each as written and decoded; labels, each label
// of its host as written, decoded and as URL reads it, in small letters; hosts, its host in the same three forms.
function addressPieces(text) {
  const url = parsed(text);
  if (url === null) return { pieces: [text], labels: [], hosts: [] };
  const [, host = '', port = ''] = AUTHORITY.exec(text) ?? [];
  const raw = [...url.pathname.split('/'), ...url.search.slice(1).split(/[&=]/), url.port, port];
  const hosts = [url.hostname, host, decodedText(host)].map((each) => each.toLowerCase());
  return {
    pieces: [text, ...raw, ...raw.map(decodedPiece), ...[...url.searchParams].flat()],
    labels: hosts.flatMap((each) => each.split('.')),
    hosts,
  };
}

// A short hidden text in a text of the login: one that holds a SEPARATOR anywhere in the text, as written and decoded,
// or in its host in any letter case; another as a whole piece, or as a whole host label in any letter case.
function holdsShort(text, value, found) {
  const lower = value.toLowerCase();
  if (SEPARATOR.test(value)) {
    return [text, decodedText(text), decodedPiece(text)].some((each) => each.includes(value)) || found.hosts.some((each) => each.includes(lower));
  }
  return found.pieces.includes(value) || found.labels.includes(lower);
}

// A text of the servers of the login that holds a hidden text: a value of a secret header of the target or one of its
// forms (none is empty). A hidden text of MIN_HIDDEN characters or more counts anywhere in the text; a shorter one only
// as a whole piece of it (a whole query value or name, path part, port or host label, or a whole scope word, client id
// or token), or anywhere when it holds a SEPARATOR. Such a scope word is dropped, and such an address, client id or
// token is not used, so that the value never reaches the browser, the terminal, the store or another address.
export function holdsHidden(text, hidden) {
  const found = addressPieces(text);
  return hidden.some((value) => ([...value].length >= MIN_HIDDEN ? text.includes(value) : holdsShort(text, value, found)));
}

function parsed(text) {
  try {
    return new URL(text);
  } catch {
    return null;
  }
}

// null for an absolute https or http address of printable ASCII only, without a user name, a password or a fragment;
// else the text that says it is not one. The text is checked as it is written, before URL drops a space or a line end
// and encodes the rest. A query is allowed: an authorization address may have one. Plain http is not refused here.
export function loginUrlProblem(text) {
  const url = typeof text === 'string' && ADDRESS_TEXT.test(text) ? parsed(text) : null;
  if (url === null || (url.protocol !== 'https:' && url.protocol !== 'http:')) return NOT_HTTP;
  if (url.username !== '' || url.password !== '' || url.href.includes('#')) return NOT_HTTP;
  return null;
}

// The host names of the addresses that are plain http to a host that is not this machine, each once and in order. A
// null (an address the server does not have), and anything that is not a URL, is passed over.
export function plainLoginHosts(addresses, localHosts = LOCAL_HOSTS) {
  const hosts = [];
  for (const address of addresses) {
    const url = parsed(address);
    if (url === null) continue;
    const { protocol, hostname } = url;
    if (protocol === 'http:' && !localHosts.includes(hostname) && !hosts.includes(hostname)) hosts.push(hostname);
  }
  return hosts;
}

// The text of a body, or null when it is larger than MAX_LOGIN_ANSWER_BYTES (the rest is not read). A failed read
// throws.
async function limitedText(response) {
  if (response.body === null) return '';
  const reader = response.body.getReader();
  const chunks = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return Buffer.concat(chunks).toString('utf8');
    size += value.length;
    if (size > MAX_LOGIN_ANSWER_BYTES) {
      await reader.cancel();
      return null;
    }
    chunks.push(value);
  }
}

// One request of the login: { status, body, headers }, body the JSON object of the answer or null (not JSON, not an
// object, or too large), headers those of the answer; or { error } for a redirect, which is never followed, and for a
// server out of reach, with reason, the fixed text of reachReason, when the error has one. form goes as a form, json as
// JSON. The time limit timeoutMs, LOGIN_REQUEST_MS unless a caller or a test gives another, covers the whole answer
// and joins signal.
export async function askJson(url, {
  method = 'GET', form, json, headers = {}, fetchImpl = fetch, signal, timeoutMs = LOGIN_REQUEST_MS,
} = {}) {
  const limit = AbortSignal.timeout(timeoutMs);
  const sent = { accept: 'application/json', ...headers };
  let body;
  if (form !== undefined) {
    sent['content-type'] = 'application/x-www-form-urlencoded';
    body = new URLSearchParams(form).toString();
  } else if (json !== undefined) {
    sent['content-type'] = 'application/json';
    body = JSON.stringify(json);
  }
  let response;
  let text;
  try {
    response = await fetchImpl(url, {
      method, headers: sent, body, redirect: 'manual', signal: signal === undefined ? limit : AbortSignal.any([signal, limit]),
    });
    if (response.status >= 300 && response.status < 400) {
      await response.body?.cancel();
      return { error: REDIRECT };
    }
    text = await limitedText(response);
  } catch (err) {
    const reason = reachReason(err);
    return reason === undefined ? { error: UNREACHABLE } : { error: UNREACHABLE, reason };
  }
  let value = null;
  try {
    value = JSON.parse(text);
  } catch {
    // not JSON, or too large (text null gives null)
  }
  return { status: response.status, body: isObject(value) ? value : null, headers: response.headers };
}

// The pieces of a WWW-Authenticate header (RFC 9110, 11.6.1), each read where the last one ended: the commas and
// spaces between the items of the list; a parameter, a name, = and a quoted text (with \ before a character that
// stands for itself) or a token; a scheme, with the token68 after it when there is one; the rest of an item that is
// none of these, up to the next comma.
const TOKEN = "[!#$%&'*+.^_`|~0-9A-Za-z-]";
const SEPARATORS = /[\s,]*/y;
const PARAMETER = new RegExp(`(${TOKEN}+)[ \\t]*=[ \\t]*(?:"((?:[^"\\\\]|\\\\.)*)"|(${TOKEN}*))`, 'y');
const SCHEME = new RegExp(`(${TOKEN}+)(?:[ \\t]+[A-Za-z0-9._~+/-]+=*(?=[ \\t]*(?:,|$)))?`, 'y');
const REST = /[^,]*/y;

// The parameters of the first Bearer challenge of a WWW-Authenticate header, which may hold several challenges (also
// two headers that fetch joined with a comma), each a text or null; null when there is no Bearer challenge. A
// parameter given twice keeps its first value. A quote that is never closed ends the reading. Each piece is read
// once, so a long header takes a time in step with its length.
export function parseChallenge(value) {
  if (typeof value !== 'string') return null;
  let at = 0;
  const read = (pattern) => {
    pattern.lastIndex = at;
    const match = pattern.exec(value);
    if (match !== null) at = pattern.lastIndex;
    return match;
  };
  let params = null;
  for (read(SEPARATORS); at < value.length; read(SEPARATORS)) {
    const param = read(PARAMETER);
    if (param !== null) {
      if (param[2] === undefined && value[at] === '"') break;
      const name = param[1].toLowerCase();
      if (params !== null && !params.has(name)) params.set(name, param[2] === undefined ? param[3] : param[2].replace(/\\(.)/g, '$1'));
      continue;
    }
    const scheme = read(SCHEME);
    if (scheme === null) {
      read(REST);
    } else if (params !== null) {
      break;
    } else if (scheme[1].toLowerCase() === 'bearer') {
      params = new Map();
    }
  }
  if (params === null) return null;
  return { error: params.get('error') ?? null, scope: params.get('scope') ?? null, resourceMetadata: params.get('resource_metadata') ?? null };
}

// The resource of a target's url: the url without its query and fragment, as URL.href writes it.
export function resourceOf(url) {
  const resource = new URL(url);
  resource.search = '';
  resource.hash = '';
  return resource.href;
}
