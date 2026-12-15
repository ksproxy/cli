import { MODERN_META, MODERN_VERSION } from '../engines/mcp-client.js';
import {
  askJson, loginUrlProblem, parseChallenge, resourceOf, SCOPE_RE, UNUSABLE,
} from './oauth-http.js';

// Steps 1 and 2 of the browser login: where the server's resource metadata is, what it says, and the metadata of the
// authorization server it names. Nothing here holds a login: every request goes out without one.

const NO_METADATA = 'the server names no resource metadata';
const OTHER_RESOURCE = 'the resource metadata is for another address';
const NOT_READ = 'the authorization server metadata cannot be read';
const OTHER_ISSUER = 'the authorization server names another issuer';
const NO_S256 = 'the authorization server does not offer S256';
export const MAX_SCOPES = 64;
// The longest address of the metadata that is kept: a longer one is an answer that cannot be used.
const MAX_ADDRESS_CHARS = 2048;

// Step 1: one POST of server/discover without a login, with the body and the headers the engine sends for it.
const STEP_ONE = Object.freeze({
  method: 'POST',
  json: {
    jsonrpc: '2.0', id: 1, method: 'server/discover', params: { _meta: MODERN_META },
  },
  headers: { accept: 'application/json, text/event-stream', 'mcp-protocol-version': MODERN_VERSION, 'mcp-method': 'server/discover' },
});

// The places of the resource metadata: the pointer of the 401 when it is an address of the url's own origin, else
// the well-known place with the url's path, then the one without (one place for a url without a path).
function resourcePlaces(url, pointer) {
  const { origin, pathname } = new URL(url);
  if (pointer !== null && loginUrlProblem(pointer) === null && new URL(pointer).origin === origin) return [pointer];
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

// The names of a list that match SCOPE_RE, each once, in order, at most MAX_SCOPES.
function scopeNames(list) {
  const names = [];
  for (const name of list) {
    if (names.length < MAX_SCOPES && typeof name === 'string' && SCOPE_RE.test(name) && !names.includes(name)) names.push(name);
  }
  return names;
}

// The scope names of a server, scopeNames of a list, or null when none is kept. The list is the words of the 401's
// scope, split at spaces (wordsOf), or a scopes_supported that is a list (listOf).
function serverScopes(list) {
  const names = scopeNames(list);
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

// The issuer that was named and the one that a document or a target writes are the same: the same text, or, for an
// issuer that is an origin only, that text with or without its last /. Google names itself in both ways.
export function sameIssuer(named, written) {
  if (named === written) return true;
  const { origin } = new URL(written);
  return [named, written].every((text) => text === origin || text === `${origin}/`);
}

// An address of the metadata: { value }, null for an optional one that is not there; { error } for a required one that
// is not there, one longer than MAX_ADDRESS_CHARS, or one that is not an http or https address.
function addressOf(value, required) {
  if ((value ?? null) === null) return required ? { error: UNUSABLE } : { value: null };
  if (typeof value === 'string' && value.length > MAX_ADDRESS_CHARS) return { error: UNUSABLE };
  const problem = loginUrlProblem(value);
  return problem === null ? { value } : { error: problem };
}

// The resource metadata, checked: { resource, issuer, listedScopes } or { error }; resource as the metadata wrote it.
async function readResource(url, challenge, ask) {
  const found = await firstFound(resourcePlaces(url, challenge?.resourceMetadata ?? null), ask);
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
  return { resource: resource.value, issuer: servers[0], listedScopes: serverScopes(listOf(body.scopes_supported)) };
}

// Steps 1 and 2 for the target's url: { resource, issuer, endpoints: { authorization, token, registration,
// revocation }, issInAnswer, askedScopes, listedScopes, serverScopes } or { error }. The resource of the metadata must
// be the url without its query and fragment (for a url whose path is /, with or without that /), and is given back as
// the metadata wrote it; the issuer of its document must be the one named (sameIssuer) and is given back as that
// document writes it; S256 must be offered. Every address read is checked by loginUrlProblem before it is asked,
// compared or kept.
export async function discover(url, { fetchImpl, signal } = {}) {
  const ask = (address, init = {}) => askJson(address, { ...init, fetchImpl, signal });
  const first = await ask(url, STEP_ONE);
  if (first.error !== undefined) return first;
  const challenge = first.status === 401 ? parseChallenge(first.headers.get('www-authenticate')) : null;
  const named = await readResource(url, challenge, ask);
  if (named.error !== undefined) return named;
  const found = await firstFound(issuerPlaces(named.issuer), ask);
  if (found === null) return { error: NOT_READ };
  if (found.error !== undefined) return found;
  const { body } = found;
  const issuer = addressOf(body.issuer, true);
  if (issuer.error !== undefined) return issuer;
  if (!sameIssuer(named.issuer, issuer.value)) return { error: OTHER_ISSUER };
  if (!Array.isArray(body.code_challenge_methods_supported) || !body.code_challenge_methods_supported.includes('S256')) return { error: NO_S256 };
  const endpoints = {};
  for (const [name, key, required] of [
    ['authorization', 'authorization_endpoint', true], ['token', 'token_endpoint', true],
    ['registration', 'registration_endpoint', false], ['revocation', 'revocation_endpoint', false],
  ]) {
    const address = addressOf(body[key], required);
    if (address.error !== undefined) return address;
    endpoints[name] = address.value;
  }
  return {
    resource: named.resource,
    issuer: issuer.value,
    endpoints,
    issInAnswer: body.authorization_response_iss_parameter_supported === true,
    askedScopes: serverScopes(wordsOf(challenge?.scope)),
    listedScopes: named.listedScopes,
    serverScopes: serverScopes(listOf(body.scopes_supported)),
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
