import { clip } from '../../cli/text.js';
import { hideSecrets } from './http.js';
import { sayText } from '../../texts/say.js';

// The answers of the doctor checks of the brokered kinds, kept in one place: how a result of an engine becomes
// { ok, detail }. A detail is short, plain, free of control characters, and never holds a secret value or a hidden form.

export const DOCTOR_MAX_BYTES = 16384;
const MAX_DETAIL = 160;
const CONTROL = /\p{Cc}/gu;
const SPACES = /\s+/g;
const STATUS = /^HTTP (\d{3})\n/;
const AUTH_REFUSED = /password authentication failed|access denied|authentication fail|not authorized|unauthorized|sasl|authenticat|credentials|noauth|wrongpass|invalid password|forbidden|permission denied/i;
const CONNECT_REFUSED = /refused/i;
const CONNECT_FAILED = /could not connect|can't connect|cannot connect|could not be reached|unreachable|connection to server|timeout expired|no route|not known|getaddrinfo/i;
const NOT_STARTED = /^could not start the program/;

// The text of a detail: every hidden text replaced, control characters and runs of spaces made one space, cut short.
export function shown(text, hidden) {
  return clip(hideSecrets(String(text), hidden).replace(CONTROL, ' ').replace(SPACES, ' ').trim(), MAX_DETAIL);
}

// Every secret value of the target and the forms the kind hides with them.
export const hiddenOf = (secrets, forms = []) => [...Object.values(secrets), ...forms];

// The function that makes { ok, detail } from a flag and a text, hiding the hidden texts in it.
const answer = (hidden) => (ok, text) => ({ ok, detail: shown(text, hidden) });

// The short reason a failure text gives, or null: authentication first, then a refused connection, then any other.
export function reasonOf(text) {
  if (AUTH_REFUSED.test(text)) return sayText('loginRefused');
  if (CONNECT_REFUSED.test(text)) return sayText('serverRefused');
  return CONNECT_FAILED.test(text) ? sayText('notConnected') : null;
}

// The answer of a call that was stopped: the time limit, or Ctrl-C.
export const stopped = (signal) => (signal.aborted ? sayText('checkStopped') : sayText('checkLate'));

// Why an http check failed, by its status: a 401 is a login that failed or is missing; a 403 refuses the request, not
// the login, and may come from the role of the user, a proxy or an access policy in front of the service, so it says no
// more than that.
function statusWhy(status) {
  if (status === '401') return sayText('httpLoginFailed');
  if (status === '403') return sayText('httpRefused');
  return '';
}

// The answer of an http check. result is the result of send. request names the request, for example GET /api/whoami.
// describe(body) gives the detail of a good answer from the parsed JSON body, or null when the answer is not the
// one expected.
export function httpVerdict(result, {
  request, describe, hidden, signal,
}) {
  const say = answer(hidden);
  if (result.timedOut) return say(false, stopped(signal));
  const status = STATUS.exec(result.stdout)?.[1];
  if (result.exitCode !== 0) {
    if (status === undefined) {
      const { reason } = result;
      return say(false, typeof reason === 'string' && reason !== '' ? sayText('notConnectedWhy', { why: reason }) : sayText('notConnected'));
    }
    return say(false, sayText('httpStatus', { status, request, why: statusWhy(status) }));
  }
  let detail = null;
  try {
    detail = describe(JSON.parse(result.stdout.slice(result.stdout.indexOf('\n\n') + 2)));
  } catch {
    detail = null;
  }
  return detail === null ? say(false, sayText('httpUnexpected', { status, request })) : say(true, detail);
}

// The answer of a check run through a client program. result is the result of runClient. name is the program's name.
// describe(stdout) gives the detail of a good answer, or null when the answer is not the one expected.
export function clientVerdict(result, {
  name, describe, hidden, signal,
}) {
  const say = answer(hidden);
  if (result.timedOut) return say(false, stopped(signal));
  if (NOT_STARTED.test(result.stderr)) return say(false, sayText('programNotStarted', { name }));
  if (result.exitCode !== 0) return say(false, reasonOf(result.stderr) ?? sayText('programExit', { name, code: result.exitCode }));
  let detail = null;
  try {
    detail = describe(result.stdout);
  } catch {
    detail = null;
  }
  return detail === null ? say(false, sayText('programUnexpected', { name })) : say(true, detail);
}

// The answer of the redis check. result is the result of exchange.
export function respVerdict(result, { hidden, signal }) {
  const say = answer(hidden);
  if (result.timedOut) return say(false, stopped(signal));
  if (result.exitCode === 0) return result.stdout.trim() === 'PONG' ? say(true, 'PONG') : say(false, sayText('noPong'));
  return say(false, reasonOf(`${result.stderr} ${result.stdout}`) ?? sayText('serverError'));
}
