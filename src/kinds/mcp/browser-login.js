import { spawn } from 'node:child_process';
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import http from 'node:http';
import { hideSecrets } from '../engines/http.js';
import { STOPPED } from '../engines/mcp-client.js';
import { MAX_SCOPES, scopesFor } from './discover.js';
import { clientIdFor } from './oauth-client.js';
import {
  askJson, holdsHidden, loginUrlProblem, MIN_HIDDEN, SCOPE_RE, UNUSABLE,
} from './oauth-http.js';

// Steps 3 to 7 of the browser login: the client id, PKCE and state, the listener on 127.0.0.1 for the answer of the
// browser, the address shown to the owner and given to the opener, the wait for the callback or a pasted address, and
// the trade of the code for the tokens. The code, the PKCE verifier and the tokens are never shown, written or put in
// an error text; the state and the PKCE challenge appear only in the address shown to the owner and given to the
// opener.

export { STOPPED };
export const WAIT_MS = 300000;

const ANSWER_PATH = '/callback';
const NO_ANSWER = 'no answer from the browser within 5 minutes';
const OTHER_ISSUER = 'the answer of the browser names another issuer';
const NOT_THE_ANSWER = 'that address is not the answer of this login';
const DONE_PAGE = "ksproxy: the browser's part of the login is done; you can close this tab.";
const FAILED_PAGE = 'ksproxy: the login did not succeed; see the terminal.';
const WRONG_PAGE = 'ksproxy: this is not the answer this login waits for.';
const AN_ERROR = 'the browser answered with an error';
const NOT_GIVEN = 'the login address could not be given to ksproxy reconnect';
// The requests held before wait is called; a further one gets 400 at once.
const MAX_HELD = 16;
// expires_in as some servers write it: a text of 1 to 10 digits that does not begin with 0.
const SECONDS_TEXT = /^[1-9][0-9]{0,9}$/;
// A token as it may go in a header: printable ASCII without a space.
export const TOKEN_TEXT = /^[\x21-\x7e]+$/;
const MAX_ERROR = 64;

const base64url = (bytes) => bytes.toString('base64url');

// The PKCE challenge of a verifier (RFC 7636, S256): base64url of its SHA-256.
export function challengeOf(verifier) {
  return base64url(createHash('sha256').update(verifier).digest());
}

// A new PKCE pair: a verifier of 32 random bytes in base64url, 43 characters, and its challenge.
export function pkcePair() {
  const verifier = base64url(randomBytes(32));
  return { verifier, challenge: challengeOf(verifier) };
}

// A new state: 32 random bytes in base64url, 43 characters.
export function newState() {
  return base64url(randomBytes(32));
}

// The address the owner opens: the authorization address of the server, read with URL, with the parameters of this
// login set through searchParams; scope only when there is one. Its href, never a text joined by hand.
export function authorizeAddress({
  authorization, clientId, redirectUri, challenge, state, resource, scopes,
}) {
  const address = new URL(authorization);
  const params = address.searchParams;
  params.set('response_type', 'code');
  params.set('client_id', clientId);
  params.set('redirect_uri', redirectUri);
  params.set('code_challenge', challenge);
  params.set('code_challenge_method', 'S256');
  params.set('state', state);
  params.set('resource', resource);
  if (scopes.length > 0) params.set('scope', scopes.join(' '));
  return address.href;
}

const isSet = (value) => typeof value === 'string' && value !== '';

// Opens the address in the browser of this machine, when that is possible: open on macOS, xdg-open on a Linux desktop
// (DISPLAY or WAYLAND_DISPLAY set and not empty in env); else nothing. The address is the only argument, no shell; the
// program gets env as its whole environment (no variable is read from this process), runs on its own and is never
// waited for. True when the program was started; an error of the program is ignored.
export function openBrowser(address, { platform = process.platform, env = {}, spawnImpl = spawn } = {}) {
  if (loginUrlProblem(address) !== null) return false;
  let program = null;
  if (platform === 'darwin') program = 'open';
  else if (platform === 'linux' && (isSet(env.DISPLAY) || isSet(env.WAYLAND_DISPLAY))) program = 'xdg-open';
  if (program === null) return false;
  try {
    const child = spawnImpl(program, [address], { env, detached: true, stdio: 'ignore' });
    child.on('error', () => {});
    child.unref();
    return true;
  } catch {
    return false;
  }
}

const digestOf = (text) => createHash('sha256').update(text).digest();
// Two texts compared in a time that does not depend on where they differ.
const sameText = (a, b) => timingSafeEqual(digestOf(a), digestOf(b));

function parsed(text, base) {
  try {
    return new URL(text, base);
  } catch {
    return null;
  }
}

// What an address that came back from the browser says for this login: null when it is not its answer (another
// origin or path than redirectUri, another state, or neither a code nor an error); else { error } for an iss that
// differs from the issuer (or is missing when the server sends it), for an error the server named, or { code }.
function outcomeOf(url, redirectUri, { state, issuer, issRequired }) {
  const expected = new URL(redirectUri);
  if (url === null || url.origin !== expected.origin || url.pathname !== expected.pathname) return null;
  const params = url.searchParams;
  const given = params.get('state');
  if (given === null || !sameText(given, state)) return null;
  const iss = params.get('iss');
  if (iss === null ? issRequired : iss !== issuer) return { error: OTHER_ISSUER };
  const error = params.get('error');
  if (error !== null) {
    const name = error.replace(/[^A-Za-z0-9_.-]/g, '').slice(0, MAX_ERROR);
    return { error: name === '' ? AN_ERROR : `the browser answered with the error ${name}` };
  }
  const code = params.get('code');
  return code === null || code === '' ? null : { code };
}

// Listens on 127.0.0.1 only, at port (0 for a free one), for the answer of the browser at /callback, for one login:
// { redirectUri, wait, close } or { error } when the port cannot be used. A request that comes before wait is held
// until wait is called, at most MAX_HELD of them; a further one gets 400 at once.
// wait({ state, issuer, issRequired, terminal, label, signal, waitMs, hidden }) gives { code } or { error }: from the first GET
// of /callback that is the answer, from an address pasted into terminal.ask, from the time limit or from signal. Any
// other request gets 400 and the wait goes on. close frees the port. A note of the wait hides each text of hidden.
export async function listenForAnswer({ port }) {
  const server = http.createServer();
  const early = [];
  let current = null;
  let redirectUri = '';

  const page = (res, status, text) => {
    res.writeHead(status, { 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store' });
    res.end(text);
  };
  const handle = (req, res) => {
    if (current === null && early.length < MAX_HELD) {
      early.push([req, res]);
      return;
    }
    const open = current?.open === true && req.method === 'GET';
    const outcome = open ? outcomeOf(parsed(req.url, redirectUri), redirectUri, current.expected) : null;
    if (outcome === null) {
      page(res, 400, WRONG_PAGE);
      return;
    }
    // The page says only what the browser's part gave: the code is not traded yet.
    page(res, 200, outcome.code === undefined ? FAILED_PAGE : DONE_PAGE);
    current.end(outcome);
  };
  server.on('request', handle);

  const listening = await new Promise((resolve) => {
    server.once('error', () => resolve(false));
    server.listen(port, '127.0.0.1', () => resolve(true));
  });
  if (!listening) return { error: `the port ${port} for the answer of the browser cannot be used` };
  // An error after the start, such as a failed accept, ends nothing: the wait goes on until its time limit.
  server.on('error', () => {});
  redirectUri = `http://127.0.0.1:${server.address().port}${ANSWER_PATH}`;

  // The pasted address, asked until it is the answer or the question ends (a stop, Ctrl-C, the end of input). A wrong
  // address, or one too long, is said and asked again.
  const askFor = async (terminal, prompt, stop, hidden) => {
    for (;;) {
      const typed = await terminal.ask(prompt, { stop });
      if (typed.cancelled || !current.open) return;
      const outcome = typed.tooLong ? null : outcomeOf(parsed(typed.value.trim()), redirectUri, current.expected);
      if (outcome !== null) {
        current.end(outcome);
        return;
      }
      terminal.note(hideSecrets(NOT_THE_ANSWER, hidden));
    }
  };

  const wait = ({
    state, issuer, issRequired, terminal, label = '', signal, waitMs = WAIT_MS, hidden = [],
  }) => new Promise((resolve) => {
    const askStop = new AbortController();
    let asking = Promise.resolve();
    let timer = null;
    const onAbort = () => current.end({ error: STOPPED });
    current = {
      open: true,
      expected: { state, issuer, issRequired },
      // Called once: every way in checks open first, and the timer and the signal are taken away here.
      end(outcome) {
        current.open = false;
        clearTimeout(timer);
        signal?.removeEventListener('abort', onAbort);
        askStop.abort();
        asking.then(() => resolve(outcome));
      },
    };
    if (signal?.aborted) {
      onAbort();
      return;
    }
    signal?.addEventListener('abort', onAbort, { once: true });
    timer = setTimeout(() => current.end({ error: NO_ANSWER }), waitMs);
    for (const [req, res] of early.splice(0)) handle(req, res);
    if (current.open && terminal?.canAsk) {
      const prompt = `${label}or paste here the address the browser ended on (hidden): `;
      // A question that fails leaves the callback: the wait goes on.
      asking = askFor(terminal, prompt, askStop.signal, hidden).catch(() => {});
    }
  });

  const close = () => new Promise((resolve) => {
    server.closeAllConnections();
    server.close(() => resolve());
  });

  return { redirectUri, wait, close };
}

// The scope names of a token answer: the words of its scope that match SCOPE_RE, each once, at most MAX_SCOPES; the
// walk stops once that many are kept, so a long scope costs little. null when it gives no scope as a text.
function scopeWords(scope) {
  if (typeof scope !== 'string') return null;
  const names = [];
  for (const name of scope.split(' ')) {
    if (names.length === MAX_SCOPES) break;
    if (SCOPE_RE.test(name) && !names.includes(name)) names.push(name);
  }
  return names;
}

// The tokens of an answer of the token address, read at now (a Date): { tokens: { accessToken, refreshToken,
// expiresAt, scope } } or { error } for an answer that cannot be used: no access token of printable ASCII without a
// space, a token type that is not Bearer, a refresh token that is not such a text, an expires_in that is not a
// positive whole number of seconds (or a text of 1 to 10 digits that does not begin with 0), or one too large for a
// date, or a token that holds a text of hidden (a value of a secret header or one of its forms), which the store would
// keep. refreshToken is null without one, expiresAt null without expires_in.
export function readTokens(body, now, hidden = []) {
  const unusable = { error: UNUSABLE };
  if (body === null || typeof body !== 'object') return unusable;
  const accessToken = body.access_token;
  if (typeof accessToken !== 'string' || !TOKEN_TEXT.test(accessToken) || holdsHidden(accessToken, hidden)) return unusable;
  if (typeof body.token_type !== 'string' || body.token_type.toLowerCase() !== 'bearer') return unusable;
  const refreshToken = body.refresh_token ?? null;
  if (refreshToken !== null && (typeof refreshToken !== 'string' || !TOKEN_TEXT.test(refreshToken) || holdsHidden(refreshToken, hidden))) return unusable;
  const given = body.expires_in ?? null;
  const expiresIn = typeof given === 'string' && SECONDS_TEXT.test(given) ? Number(given) : given;
  let expiresAt = null;
  if (expiresIn !== null) {
    const end = Number.isSafeInteger(expiresIn) && expiresIn > 0 ? new Date(now.getTime() + expiresIn * 1000) : null;
    if (end === null || Number.isNaN(end.getTime())) return unusable;
    expiresAt = end.toISOString();
  }
  return {
    tokens: {
      accessToken, refreshToken, expiresAt, scope: scopeWords(body.scope),
    },
  };
}

// Steps 3 to 7 of Part 5 for a target and what discover found, all inside one terminal.exclusive: { tokens, clientId,
// scopes } or { error }. say writes a line on the terminal; openBrowser(address) is called with the address only and
// never waited for, and only when it is a function and the terminal can ask: without one nothing is opened, and the
// owner opens the address shown, or pastes the answer. showAddress(address), given by a reconnect, is called in place
// of the opener, also without a terminal that can ask: it gives the address to ksproxy reconnect, which shows it and
// opens the browser, and gives true; false (the address could not be sent) ends the login at once with NOT_GIVEN. The
// paste question is asked only when the terminal can ask. The listener is closed before the code is traded. hidden,
// the values of the target's secret headers and their forms: a client id or a token that holds one is not used (see
// holdsHidden), and every note on the terminal, the address too, hides those of MIN_HIDDEN characters or more. A
// shorter one is not hidden there: the address holds it only inside a longer piece, which hiding would break.
export async function browserLogin(target, found, {
  env, terminal, label = '', openBrowser: opener, showAddress, fetchImpl, signal, say, now = () => new Date(), waitMs = WAIT_MS, hidden = [],
}) {
  const stopped = { error: STOPPED };
  const shown = hidden.filter((text) => [...text].length >= MIN_HIDDEN);
  return terminal.exclusive(async () => {
    if (signal?.aborted) return stopped;
    const listener = await listenForAnswer({ port: target.callbackPort ?? 0 });
    if (listener.error !== undefined) return listener;
    const { redirectUri } = listener;
    let answer;
    let clientId;
    let scopes;
    let verifier;
    try {
      const client = await clientIdFor({ issuer: found.issuer, redirectUri, registration: found.endpoints.registration }, {
        env, fetchImpl, signal, hidden,
      });
      if (signal?.aborted) return stopped;
      if (client.error !== undefined) return client;
      ({ clientId } = client);
      scopes = scopesFor(target, found);
      const pair = pkcePair();
      ({ verifier } = pair);
      const state = newState();
      const address = authorizeAddress({
        authorization: found.endpoints.authorization, clientId, redirectUri, challenge: pair.challenge, state, resource: found.resource, scopes,
      });
      say('open this address in a browser to log in:');
      terminal.note(hideSecrets(address, shown));
      if (showAddress !== undefined) {
        if (showAddress(address) !== true) return { error: NOT_GIVEN };
      } else if (typeof opener === 'function' && terminal.canAsk) {
        // The opener of a test is async: it is not waited for, and what it throws is dropped.
        Promise.resolve().then(() => opener(address)).catch(() => {});
      }
      say('waiting for the login in the browser');
      answer = await listener.wait({
        state, issuer: found.issuer, issRequired: found.issInAnswer, terminal, label, signal, waitMs, hidden: shown,
      });
    } finally {
      await listener.close();
    }
    if (answer.error !== undefined) return answer;
    const traded = await askJson(found.endpoints.token, {
      method: 'POST',
      form: {
        grant_type: 'authorization_code', code: answer.code, redirect_uri: redirectUri, client_id: clientId, code_verifier: verifier, resource: found.resource,
      },
      fetchImpl,
      signal,
    });
    if (signal?.aborted) return stopped;
    if (traded.error !== undefined) return traded;
    if (traded.status < 200 || traded.status > 299) return { error: `the token address refused the code (HTTP ${traded.status})` };
    const read = readTokens(traded.body, now(), hidden);
    if (read.error !== undefined) return read;
    say('logged in');
    return { tokens: read.tokens, clientId, scopes };
  });
}
