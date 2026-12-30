import { MODERN_META, MODERN_VERSION } from '../engines/mcp-client.js';
import {
  askJson, holdsHidden, loginUrlProblem, parseChallenge, resourceOf, SCOPE_RE, UNUSABLE,
} from './oauth-http.js';
import { sayText } from '../../texts/say.js';

// Steps 1 and 2 of the browser login: where the server's resource metadata is, what it says, and the metadata of the
// authorization server it names. Nothing here holds a login: every request goes out without one.

const NO_METADATA = 'the server names no resource metadata';
const OTHER_RESOURCE = 'the resource metadata is for another address';
const NOT_READ = sayText('svcNoServerMetadata');
const OTHER_ISSUER = 'the authorization server names another issuer';
const NO_S256 = 'the authorization server does not offer S256';
export const HOLDS_HIDDEN = 'an address of the login holds the value of a secret header';
export const MAX_SCOPES = 64;
// The longest address of the metadata that is kept: a longer one is an answer that cannot be used.
const MAX_ADDRESS_CHARS = 2048;

// Step 1: one POST of server/discover without a login, with the body and the headers the engine sends for it. Only this
// request goes to the server's own address, so only it carries the target's own headers (serverHeaders of discover),
// under these.
const STEP_ONE = Object.freeze({
  method: 'POST',
  json: {
    jsonrpc: '2.0', id: 1, method: 'server/discover', params: { _meta: MODERN_META },
  },
  headers: { accept: 'application/json, text/event-stream', 'mcp-protocol-version': MODERN_VERSION, 'mcp-method': 'server/discover' },
});

// The places of the resource metadata: the pointer of the 401 when it is an address of the url's own origin that holds
// no hidden text, else the well-known place with the url's path, then the one without (one place for a url without a
// path).
function resourcePlaces(url, pointer, hidden) {
  const { origin, pathname } = new URL(url);
  if (pointer !== null && loginUrlProblem(pointer) === null && new URL(pointer).origin === origin && !holdsHidden(pointer, hidden)) return [pointer];
  const root = `${origin}/.well-known/oauth-protected-resource`;
  return pathname === '/' ? [root] : [`${root}${pathname}`, root];
}

// The places of the authorization server metadata, in the order of the rules: for an issuer with a path (its / at
// the end left out) the two well-known places with the path after them, then the OpenID place after the path.
function issuerPlaces(issuer) {
  const { origin, pathname } = new URL(issuer);
  const path = pathname.replace(/\/+$/, '');
  if (path === '') return [`${origin}/.well-known/oauth-authorization-server`, `${origin}/.well-known/openid-configuration`];
  return [`${origin}/.well-known/oauth-authorization-server${path}`, `${origin}/.well-known/openid-configuration${path}`, `${origin}${path}/.well-known/openid-configuration`];
}

// The first place that answers 200: { body }, or { error } for an error of the request or a 200 that is not a JSON
// object; null when none does. Any other status goes on to the next place.
async function firstFound(places, ask) {
  for (const place of places) {
    const answer = await ask(place);
    if (answer.error !== undefined) return answer;
    if (answer.status === 200) return answer.body === null ? { error: UNUSABLE } : { body: answer.body };
  }
  return null;
}

const textList = (value) => (Array.isArray(value) && value.every((item) => typeof item === 'string') ? [...value] : null);

// The names of a list that match SCOPE_RE and hold no hidden text, each once, in order, at most MAX_SCOPES.
function scopeNames(list, hidden = []) {
  const names = [];
  for (const name of list) {
    if (names.length < MAX_SCOPES && typeof name === 'string' && SCOPE_RE.test(name) && !names.includes(name) && !holdsHidden(name, hidden)) names.push(name);
  }
  return names;
}

// The scope names of a server, scopeNames of a list, or null when none is kept. The list is the words of the 401's
// scope, split at spaces (wordsOf), or a scopes_supported that is a list (listOf). A word that holds a hidden text, such
// as a server that answers the first request with a secret header in its scope, is dropped.
function serverScopes(list, hidden) {
  const names = scopeNames(list, hidden);
  return names.length === 0 ? null : names;
}
const wordsOf = (text) => (typeof text === 'string' ? text.split(' ') : []);
const listOf = (value) => (Array.isArray(value) ? value : []);

// The target's url and the resource the metadata wrote are the same address: the same text, or, for a url whose path
// is /, that text without its last /.
function sameResource(url, written) {
  const resource = resourceOf(url);
  return written === resource || (new URL(url).pathname === '/' && written === resource.slice(0, -1));
}

// An address of the metadata: { value }, null for an optional one that is not there; { error } for a required one that
// is not there, one longer than MAX_ADDRESS_CHARS, one that is not an http or https address, or one that holds a hidden
// text (HOLDS_HIDDEN).
function addressOf(value, required, hidden = []) {
  if ((value ?? null) === null) return required ? { error: UNUSABLE } : { value: null };
  if (typeof value === 'string' && value.length > MAX_ADDRESS_CHARS) return { error: UNUSABLE };
  const problem = loginUrlProblem(value);
  if (problem !== null) return { error: problem };
  return holdsHidden(value, hidden) ? { error: HOLDS_HIDDEN } : { value };
}

// The resource metadata, checked: { resource, issuer, listedScopes } or { error }; resource as the metadata wrote it.
// An issuer that holds a hidden text is refused before it is asked.
async function readResource(url, challenge, ask, hidden) {
  const found = await firstFound(resourcePlaces(url, challenge?.resourceMetadata ?? null, hidden), ask);
  if (found === null) return { error: NO_METADATA };
  if (found.error !== undefined) return found;
  const { body } = found;
  const resource = addressOf(body.resource, true);
  if (resource.error !== undefined) return resource;
  if (!sameResource(url, resource.value)) return { error: OTHER_RESOURCE };
  const servers = textList(body.authorization_servers);
  if (servers === null || servers.length === 0) return { error: UNUSABLE };
  const problem = loginUrlProblem(servers[0]);
  if (problem !== null) return { error: problem };
  if (holdsHidden(servers[0], hidden)) return { error: HOLDS_HIDDEN };
  return { resource: resource.value, issuer: servers[0], listedScopes: serverScopes(listOf(body.scopes_supported), hidden) };
}

// Steps 1 and 2 for the target's url: { resource, issuer, endpoints: { authorization, token, registration,
// revocation }, issInAnswer, askedScopes, listedScopes, serverScopes } or { error }. The resource of the metadata must
// be the url without its query and fragment (for a url whose path is /, with or without that /), and is given back as
// the metadata wrote it; the issuer of its document must be the one named, and S256 offered. Every address read is
// checked by loginUrlProblem before it is asked, compared or kept. serverHeaders, the target's own headers with their
// names in lower case, go with step 1 only, to url, which is never followed elsewhere (askJson follows no redirect); no
// request of the metadata, also one at the url's own origin, carries them. hidden, the values of the target's secret
// headers and their forms: a scope word that holds one is dropped, a pointer that holds one is not followed, and an
// issuer or an address of the login that holds one fails with HOLDS_HIDDEN.
export async function discover(url, {
  fetchImpl, signal, serverHeaders = {}, hidden = [],
} = {}) {
  const ask = (address, init = {}) => askJson(address, { ...init, fetchImpl, signal });
  const first = await ask(url, { ...STEP_ONE, headers: { ...serverHeaders, ...STEP_ONE.headers } });
  if (first.error !== undefined) return first;
  const challenge = first.status === 401 ? parseChallenge(first.headers.get('www-authenticate')) : null;
  const named = await readResource(url, challenge, ask, hidden);
  if (named.error !== undefined) return named;
  const found = await firstFound(issuerPlaces(named.issuer), ask);
  if (found === null) return { error: NOT_READ };
  if (found.error !== undefined) return found;
  const { body } = found;
  const issuer = addressOf(body.issuer, true);
  if (issuer.error !== undefined) return issuer;
  if (issuer.value !== named.issuer) return { error: OTHER_ISSUER };
  if (!Array.isArray(body.code_challenge_methods_supported) || !body.code_challenge_methods_supported.includes('S256')) return { error: NO_S256 };
  const endpoints = {};
  for (const [name, key, required] of [
    ['authorization', 'authorization_endpoint', true], ['token', 'token_endpoint', true],
    ['registration', 'registration_endpoint', false], ['revocation', 'revocation_endpoint', false],
  ]) {
    const address = addressOf(body[key], required, hidden);
    if (address.error !== undefined) return address;
    endpoints[name] = address.value;
  }
  return {
    resource: named.resource,
    issuer: named.issuer,
    endpoints,
    issInAnswer: body.authorization_response_iss_parameter_supported === true,
    askedScopes: serverScopes(wordsOf(challenge?.scope), hidden),
    listedScopes: named.listedScopes,
    serverScopes: serverScopes(listOf(body.scopes_supported), hidden),
  };
}

// The scopes a login asks for: the target's scopes, else those the 401 asked for, else those the resource metadata
// lists, else none, through scopeNames (each once); then offline_access when the authorization server lists it and
// the list does not hold it.
export function scopesFor(target, found) {
  const scopes = scopeNames(target.scopes ?? found.askedScopes ?? found.listedScopes ?? []);
  if (found.serverScopes?.includes('offline_access') && !scopes.includes('offline_access')) scopes.push('offline_access');
  return scopes;
}
