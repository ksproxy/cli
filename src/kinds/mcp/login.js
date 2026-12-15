import fs from 'node:fs';
import { isObject } from '../../checks.js';
import { pidGone } from '../../session.js';
import { STOPPED } from '../engines/mcp-client.js';
import { jsonBodyForms } from '../shared.js';
import { browserLogin, readTokens, TOKEN_TEXT } from './browser-login.js';
import { discover, sameIssuer } from './discover.js';
import {
  CLIENT_ERRORS, CLIENT_ID_RE, CLIENT_REFUSED, clientForm,
} from './oauth-client.js';
import { askJson, plainLoginHosts } from './oauth-http.js';

// The login object of a browser login: it finds the servers at every open, uses a remembered login, renews it or logs
// in through the browser, keeps it in the encrypted store, and renews the short token, one renewal at a time, also
// between two processes (a lock file next to the item). The access token goes only to the MCP server of the target's
// url, the refresh token only to the token address of this open's discovery, and nothing of a remembered login that is
// not used goes anywhere. The client secret of an own app (target.clientId) goes only to that token address too, and it
// is not in the stored login. No token and no client secret is shown, written in the clear or put in an error text.

export const LOGIN_ENDED = 'the login ended: log in again';
export const NOT_LOGGED_IN = 'not logged in: run ksproxy start in a terminal once, or ksproxy reconnect for this target while start runs';
// The limits of a login: renew so long before the short token ends, wait so long for the lock of a renewal, take over
// a lock so old, and wait so long for the answer of the browser.
export const LOGIN_LIMITS = Object.freeze({
  renewBeforeMs: 60000, lockWaitMs: 30000, lockStaleMs: 120000, loginWaitMs: 300000,
});

const VERSION = 1;
const LOCK_NOT_TAKEN = 'the lock of the login cannot be taken';
const RENEWAL_FAILED = 'the renewal failed';
const OTHER_SERVER = 'the server uses another authorization server than "issuer" names';
const PLAIN_TOKEN_ADDRESS = 'the token address is not https, so the client secret is not sent';
// The answers of the token address that refuse the long token or the client: the login ended. GitHub answers them with
// the status 200.
const REFUSALS = ['invalid_grant', 'unauthorized_client', 'bad_refresh_token', ...CLIENT_ERRORS];

// The error of an answer of the token address that refuses something, or null: with the status 400 or 401, or 200
// without an access token.
function refusalIn({ status, body }) {
  const refusing = status === 400 || status === 401 || (status === 200 && body?.access_token === undefined);
  return refusing && REFUSALS.includes(body?.error) ? body.error : null;
}
const LOCK_PID = /^([1-9][0-9]{0,9}) /;
const LOCK_POLL_MS = 100;
// The most of a lock file that is read: its pid and time take about 40 bytes.
const LOCK_READ_BYTES = 256;
// A lock is opened without waiting, so that a named pipe at its place never holds the process.
const LOCK_READ_FLAGS = fs.constants.O_RDONLY | fs.constants.O_NONBLOCK;

const plainWarning = (host, clientSecret) => `the browser login: plain http: its tokens${clientSecret === undefined ? '' : ' and the client secret'} travel without TLS, and anyone on the way to ${host} can read them; use https when the server has it`;
const failed = (result) => ({ ...result, error: `the browser login failed: ${result.error}` });

// Whether the token address is plain http while the issuer is https: its metadata would move the client secret of an
// own app off TLS, which the owner did not choose. An issuer in plain http is the owner's choice, and is only warned of.
const plainUnder = (found) => new URL(found.issuer).protocol === 'https:' && new URL(found.endpoints.token).protocol !== 'https:';

// The name of a login in the store: the project, default for none, and the target's name.
export function loginName(project, targetName) {
  return `${project ?? 'default'}/${targetName}`;
}

const isToken = (value) => typeof value === 'string' && TOKEN_TEXT.test(value);

// True for a remembered value of the shape of a login: version 1, a url and an issuer as texts, a client id of the rule
// of oauth-client.js, a list of scope texts, two tokens as they may go in a header (no refresh token: null), and
// expiresAt null or the text of a date.
function wellShaped(value) {
  if (!isObject(value) || value.version !== VERSION || typeof value.url !== 'string' || typeof value.issuer !== 'string') return false;
  if (typeof value.clientId !== 'string' || !CLIENT_ID_RE.test(value.clientId)) return false;
  if (!Array.isArray(value.scopes) || !value.scopes.every((name) => typeof name === 'string')) return false;
  if (!isToken(value.accessToken) || (value.refreshToken !== null && !isToken(value.refreshToken))) return false;
  return value.expiresAt === null || (typeof value.expiresAt === 'string' && !Number.isNaN(Date.parse(value.expiresAt)));
}

// True for a login of the right shape that is one of this target with the server found now: the same url and issuer,
// compared as texts; the client id of the target's own app, or, for a target without one, no login of an own app; and,
// when the target names scopes, every one of them among its scopes.
function forTarget(value, target, found) {
  return value.url === target.url && value.issuer === found.issuer
    && (target.clientId === undefined ? value.ownClient !== true : value.clientId === target.clientId)
    && (target.scopes === null || target.scopes.every((name) => value.scopes.includes(name)));
}

const usable = (value, target, found) => wellShaped(value) && forTarget(value, target, found);

// Whether a short token that ends at expiresAt ends within ms after now; never for one without an end.
const endsWithin = (expiresAt, now, ms) => expiresAt !== null && Date.parse(expiresAt) - now().getTime() < ms;

const always = () => true;

const pause = (ms) => new Promise((resolve) => {
  setTimeout(resolve, ms);
});

// What the lock file holds now, from one open file: its text and its time of change; null when it is gone, is not a
// regular file (such as a folder or a named pipe, which is never read), or cannot be opened.
function readLock(lockPath) {
  let fd;
  try {
    fd = fs.openSync(lockPath, LOCK_READ_FLAGS);
  } catch {
    return null;
  }
  // An error of fstat or of the read of a regular file is thrown on: a renewal then gives false.
  try {
    const stat = fs.fstatSync(fd);
    if (!stat.isFile()) return null;
    const bytes = Buffer.alloc(LOCK_READ_BYTES);
    const size = fs.readSync(fd, bytes, 0, LOCK_READ_BYTES, 0);
    return { text: bytes.subarray(0, size).toString('utf8'), changed: stat.mtimeMs };
  } finally {
    fs.closeSync(fd);
  }
}

// True for a lock whose process is gone, or that is older than staleMs.
function isStale(held, staleMs) {
  const pid = LOCK_PID.exec(held.text);
  return (pid !== null && pidGone(Number(pid[1]), process.kill)) || Date.now() - held.changed > staleMs;
}

// Runs fn while this process holds the lock file lockPath, made with wx and mode 0o600 and holding the pid and the
// time: the result of fn, or { error } when the lock cannot be made, is not free within waitMs, or signal fired; a lock
// that cannot be made because its folder is not there gives { error, gone: true }: the item is gone with it. A lock
// that cannot be read, also one gone by the time it is read, is waited for; one whose process is gone or that is older
// than staleMs is taken over. fn gets held(), which reads the lock again and tells whether it still holds this one's
// text: a caller checks it just before it sends what the lock guards. The lock is removed after fn, when it is still
// this one's.
export async function withLoginLock(lockPath, fn, { waitMs, staleMs, signal }) {
  const own = `${process.pid} ${new Date().toISOString()}\n`;
  const started = Date.now();
  for (;;) {
    if (signal?.aborted) return { error: STOPPED };
    try {
      fs.writeFileSync(lockPath, own, { flag: 'wx', mode: 0o600 });
      break;
    } catch (err) {
      if (err.code === 'ENOENT') return { error: LOCK_NOT_TAKEN, gone: true };
      if (err.code !== 'EEXIST') return { error: LOCK_NOT_TAKEN };
    }
    const held = readLock(lockPath);
    if (held !== null && isStale(held, staleMs)) {
      // Read again just before the removal, and removed only when it is still the same lock. A risk is left: another
      // process may take over the same stale lock between this read and the removal, and its new lock is then removed,
      // so that two renewals may overlap once. The refresh token of the slower one is then refused, and that login ends.
      const again = readLock(lockPath);
      if (again?.text === held.text && again.changed === held.changed) fs.rmSync(lockPath, { force: true });
      continue;
    }
    const left = waitMs - (Date.now() - started);
    if (left <= 0) return { error: LOCK_NOT_TAKEN };
    await pause(Math.min(LOCK_POLL_MS, left));
  }
  const ours = () => readLock(lockPath)?.text === own;
  try {
    return await fn(ours);
  } finally {
    // A lock that cannot be read here is left to become stale (staleMs): the release never throws, and the result of
    // fn is given back.
    let mine = false;
    try {
      mine = ours();
    } catch {
      // left to become stale
    }
    if (mine) fs.rmSync(lockPath, { force: true });
  }
}

// The value kept in the store for a login: what the login holds now, with the url, the issuer and the revocation
// address of this open. ownClient is there only for a login of an own app, so that it is not used once clientId is gone
// from the target.
const storedValue = (target, found, state) => ({
  version: VERSION,
  url: target.url,
  issuer: found.issuer,
  clientId: state.clientId,
  scopes: state.scopes,
  accessToken: state.accessToken,
  refreshToken: state.refreshToken,
  expiresAt: state.expiresAt,
  revocationAddress: found.endpoints.revocation,
  ...(target.clientId === undefined ? {} : { ownClient: true }),
});

// The login object of state for target and what discover found. remembered: the state came from the store, so a
// renewal is written there under the lock. gotAt: the time this login got the tokens of state from a token answer, or
// null for tokens read from the store, whose lifetime is not known.
function makeLogin(target, found, state, {
  vault, name, fetchImpl, signal, say, now, limits, clientSecret, remembered, fresh, gotAt,
}) {
  let current = { ...state };
  let got = gotAt;
  let isRemembered = remembered;
  // The login is no longer the remembered one: its item is gone, or is another login. Nothing is written from then on.
  let detached = false;
  // The access token this login last read from the store or wrote to it; null for one never read or written.
  let storedAccess = remembered ? state.accessToken : null;
  let running = null;
  let remembering = null;
  // Set once the token address refused the client id or the secret of an own app: both stay the same as long as this
  // login object lives, so neither they nor the long token are sent again. A start or a reconnect makes a new object.
  let clientRefused = false;
  const ended = [];
  const hidden = [];
  const authorization = () => `Bearer ${current.accessToken}`;
  const hide = (tokens) => {
    for (const token of tokens) {
      if (token === null) continue;
      for (const form of [token, ...jsonBodyForms([token])]) if (!hidden.includes(form)) hidden.push(form);
    }
  };
  const take = (next, at) => {
    hide([next.accessToken, next.refreshToken]);
    current = next;
    got = at;
  };
  const stopped = () => signal?.aborted === true;
  // How long before its end the current token is renewed: renewBeforeMs, and for tokens this login got itself at most
  // half of their lifetime, so that a short-lived token is not renewed before every request.
  const margin = () => {
    if (got === null || current.expiresAt === null) return limits.renewBeforeMs;
    return Math.min(limits.renewBeforeMs, (Date.parse(current.expiresAt) - got) / 2);
  };

  // A renewal that failed without ending the login: it is kept, and renewalError tells why.
  const fail = (reason) => {
    login.renewalError = reason;
    return false;
  };

  // The end of the login: ended is set, and each onEnded function is called once, each in its own try, so that one
  // that throws does not keep the others from being called.
  const end = () => {
    login.ended = LOGIN_ENDED;
    for (const fn of ended.splice(0)) {
      try {
        fn(LOGIN_ENDED);
      } catch {
        // the next one is called still
      }
    }
    return false;
  };

  // The answer of a renewal whose entry was closed while its token request was out, such as at a reconnect. The server
  // may have taken the long token of base and given new tokens, so that it refuses that long token from now on. When a
  // write is due (the lock is still held) and the answer gives new tokens, the item is read again, and the new tokens are
  // written only when it still holds exactly the long token this renewal sent: the entry that took the place of this
  // one then takes them from the store at its next renewal. An item with other tokens (a new login), a damaged item, one
  // that is gone or one that cannot be read is left as it is. Nothing of the answer goes into the login, nothing is
  // said, and it gives false.
  async function closedAnswer(base, answer, write) {
    if (!write || answer.error !== undefined || answer.status < 200 || answer.status > 299) return false;
    const read = readTokens(answer.body, now());
    if (read.error !== undefined) return false;
    const { tokens } = read;
    try {
      const item = await vault.read('login', name);
      if (wellShaped(item.value) && item.value.refreshToken === base.refreshToken) {
        await vault.write('login', name, storedValue(target, found, {
          ...base, accessToken: tokens.accessToken, refreshToken: tokens.refreshToken ?? base.refreshToken, expiresAt: tokens.expiresAt,
        }));
      }
    } catch {
      // nothing is written
    }
    return false;
  }

  // One renewal of the login base (this login's, or the one read from the store) with its long token, its client id and
  // the secret of an own app at the token address of this open. write: the new login is written to the store before it
  // is used. held: under the lock, whether the lock is still this process's, asked just before the long token is sent;
  // when it is not, nothing is sent and the login stays. A short time is left between held and the request, in which
  // another process may take over the lock and send the same long token: the server then refuses one of the two, and
  // that login ends. A failure that is no refusal keeps the login and gives false through fail, with its reason; so
  // does a refusal of an own app, whose secret the owner can correct, but clientRefused then stops every later renewal.
  // Once the entry of the login is closed, the answer goes to closedAnswer: false, with nothing of it taken into the
  // login and nothing said.
  async function refresh(base, write, held = always) {
    const { refreshToken } = base;
    if (refreshToken === null) return end();
    if (!held()) return fail(LOCK_NOT_TAKEN);
    const answer = await askJson(found.endpoints.token, {
      method: 'POST',
      form: {
        grant_type: 'refresh_token', refresh_token: refreshToken, ...clientForm(base.clientId, clientSecret), resource: found.resource,
      },
      fetchImpl,
      signal,
    });
    if (login.closed) return closedAnswer(base, answer, write);
    if (answer.error !== undefined) return fail(answer.error);
    const refusal = refusalIn(answer);
    if (refusal !== null && target.clientId !== undefined && CLIENT_ERRORS.includes(refusal)) {
      clientRefused = true;
      return fail(CLIENT_REFUSED);
    }
    if (refusal !== null) return end();
    if (answer.status < 200 || answer.status > 299) return fail(`the token address answered HTTP ${answer.status}`);
    const at = now();
    const read = readTokens(answer.body, at);
    if (read.error !== undefined) return fail(read.error);
    const { tokens } = read;
    const next = {
      ...base, accessToken: tokens.accessToken, refreshToken: tokens.refreshToken ?? refreshToken, expiresAt: tokens.expiresAt,
    };
    hide([base.accessToken, base.refreshToken, next.accessToken, next.refreshToken]);
    if (write) {
      const written = await vault.write('login', name, storedValue(target, found, next));
      if (written.error === undefined) storedAccess = next.accessToken;
      else say(`the renewed login was not remembered: ${written.error}; the next start logs in again`);
    }
    take(next, at.getTime());
    return true;
  }

  // From now on the login is not the remembered one: no lock, no store, and remember writes nothing.
  const detach = () => {
    isRemembered = false;
    detached = true;
  };

  // What the renewal does with the item read again under the lock: an error of the store fails with its text; a damaged
  // item or one of a wrong shape is replaced; one that is gone, or of another url, issuer, app or scopes, is no longer
  // this login and is not written over; this login's own (its access token the current one or the one last read or
  // written) is renewed; one written by another process is taken, or renewed with its long token when it is about to
  // end.
  async function underLock(held) {
    const item = await vault.read('login', name);
    if (item.error !== undefined && item.damaged !== true) return fail(item.error);
    if (item.damaged === true || (item.missing !== true && !wellShaped(item.value))) return refresh(current, true, held);
    if (item.missing === true || !forTarget(item.value, target, found)) {
      detach();
      return refresh(current, false, held);
    }
    const { value } = item;
    if (value.accessToken === current.accessToken || value.accessToken === storedAccess) return refresh(current, true, held);
    if (!endsWithin(value.expiresAt, now, limits.renewBeforeMs)) {
      take({ ...current, ...value }, null);
      storedAccess = value.accessToken;
      return true;
    }
    return refresh({ ...current, ...value }, true, held);
  }

  // A renewal of a remembered login, under the lock next to its item. A lock whose folder is gone is an item that is
  // gone: the login is detached and renewed in memory with its own long token.
  async function renewRemembered() {
    const place = await vault.itemPath('login', name);
    if (place.error !== undefined) return fail(place.error);
    const done = await withLoginLock(`${place.path}.lock`, underLock, { waitMs: limits.lockWaitMs, staleMs: limits.lockStaleMs, signal });
    if (done.gone === true) {
      detach();
      return refresh(current, false);
    }
    return done.error === undefined ? done : fail(done.error);
  }

  // A renewal waits for a remember that is under way, so that it renews the login as remembered. One that worked sets
  // renewalError back to null; anything thrown is a failure that keeps the login.
  async function renewal() {
    try {
      await remembering;
      const done = await (isRemembered ? renewRemembered() : refresh(current, false));
      if (done) login.renewalError = null;
      return done;
    } catch {
      return fail(RENEWAL_FAILED);
    }
  }

  async function write() {
    if (isRemembered || detached || login.ended !== null) return;
    const written = await vault.write('login', name, storedValue(target, found, current));
    if (written.error !== undefined) {
      say(`the login was not remembered: ${written.error}`);
      return;
    }
    storedAccess = current.accessToken;
    isRemembered = true;
  }

  const login = {
    hidden,
    ended: null,
    // Why the last renewal gave false without ending the login: null while none was tried or the last one worked.
    renewalError: null,
    fresh,
    // Set when the entry of this login is closed: from then on no renewal starts, and the answer of one under way goes
    // to closedAnswer.
    closed: false,
    // Renewed first when the current token ends within its margin; renew itself refuses after an end, a close or a stop.
    async header() {
      if (current.refreshToken !== null && endsWithin(current.expiresAt, now, margin())) await login.renew(authorization());
      return { authorization: authorization() };
    },
    // A renewal after sent, the header a request carried. True when the login has a newer token now; false when the
    // login ended, its entry was closed, a stop was asked, the own app was refused before, or the renewal failed. One at
    // a time: a second caller gets the result of the first.
    renew(sent) {
      if (login.ended !== null || login.closed || stopped()) return Promise.resolve(false);
      if (sent !== authorization()) return Promise.resolve(true);
      if (clientRefused) return Promise.resolve(false);
      running ??= renewal().finally(() => {
        running = null;
      });
      return running;
    },
    // Writes a login made in the browser by this open, after the renewal that is under way, with its current tokens.
    remember() {
      const before = running;
      remembering = (async () => {
        await before;
        await write();
      })();
      return remembering;
    },
    onEnded(fn) {
      if (login.ended === null) ended.push(fn);
      else fn(login.ended);
    },
  };
  hide([current.accessToken, current.refreshToken]);
  return login;
}

// Opens the login of an oauth target: { login } or { error }. Steps 1 and 2 run first, at every open. The authorization
// server found must be the issuer of an own app, before anything of a login is read or sent; else the login fails with
// OTHER_SERVER, which names no address, as start shows none. clientSecret is the secret of the own app, or undefined;
// with one, a token address in plain http under an https issuer fails the login with PLAIN_TOKEN_ADDRESS.
// Each plain http host of the login that is not this machine is said once. A remembered login of this url, issuer, app
// and scopes is used, renewed first when its short token is about to end; one whose renewal is refused, one that is
// about to end without a refresh token, a damaged one, or none (also with ignoreRemembered) needs a login in the
// browser, which runs only with browser and either showAddress (a reconnect: ksproxy reconnect shows the address) or a
// terminal that can ask; else NOT_LOGGED_IN. An error of the store, the stopped text and NOT_LOGGED_IN are given as
// they are; every other reason as the browser login failed: REASON.
export async function openLogin(target, {
  env, vault, terminal, label, project, browser, openBrowser, showAddress, fetchImpl, signal, say, now = () => new Date(),
  limits = LOGIN_LIMITS, localHosts, ignoreRemembered = false, clientSecret,
}) {
  const found = await discover(target.url, { fetchImpl, signal });
  if (signal?.aborted) return { error: STOPPED };
  if (found.error !== undefined) return failed(found);
  if (target.issuer !== undefined && !sameIssuer(target.issuer, found.issuer)) return failed({ error: OTHER_SERVER });
  if (clientSecret !== undefined && plainUnder(found)) return failed({ error: PLAIN_TOKEN_ADDRESS });
  const { endpoints } = found;
  const addresses = [found.issuer, endpoints.authorization, endpoints.token, endpoints.registration, endpoints.revocation];
  for (const host of plainLoginHosts(addresses, localHosts)) say(plainWarning(host, clientSecret));
  const name = loginName(project, target.name);
  const context = {
    vault, name, fetchImpl, signal, say, now, limits, clientSecret,
  };
  if (!ignoreRemembered) {
    const got = await vault.read('login', name);
    if (got.error !== undefined && got.damaged !== true) return { error: got.error };
    const { value } = got;
    if (usable(value, target, found) && !(value.refreshToken === null && endsWithin(value.expiresAt, now, limits.renewBeforeMs))) {
      const login = makeLogin(target, found, value, {
        ...context, remembered: true, fresh: false, gotAt: null,
      });
      await login.header();
      if (login.ended === null) return { login };
    }
  }
  if (!browser || (showAddress === undefined && !terminal.canAsk)) return { error: NOT_LOGGED_IN };
  const result = await browserLogin(target, found, {
    env, terminal, label, openBrowser, showAddress, fetchImpl, signal, say, now, waitMs: limits.loginWaitMs, clientSecret,
  });
  if (result.error !== undefined) return result.error === STOPPED ? result : failed(result);
  const { tokens, clientId, scopes } = result;
  const state = {
    clientId, scopes, accessToken: tokens.accessToken, refreshToken: tokens.refreshToken, expiresAt: tokens.expiresAt,
  };
  return {
    login: makeLogin(target, found, state, {
      ...context, remembered: false, fresh: true, gotAt: now().getTime(),
    }),
  };
}
