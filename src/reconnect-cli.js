import { sanitizeForTerminal } from './audit.js';
import { NAME_RE } from './checks.js';
import { askControl } from './control.js';
import { openBrowser as openOfLogin } from './kinds/mcp/browser-login.js';
import { loginUrlProblem } from './kinds/mcp/oauth-http.js';
import { controlSocketPath, startCommand, withProject } from './paths.js';
import { everyCredential, liveSessions } from './projects.js';
import { withoutVariables } from './start.js';

export const RECONNECT_USAGE = 'usage: ksproxy reconnect [--project NAME] TARGET';
const NO_REQUESTS = 'the running start does not take reconnect requests: stop it and start it again';
const STOPPED = 'the running start stopped before the reconnect ended';
const WAITING = 'waiting for the passphrase of the store in the terminal of start';
const SHOW_LOGIN = 'open this address in a browser to log in:';
const WAIT_LOGIN = 'waiting for the login in the browser';

// Whether the session file lists a selected target, or a port of the owner (forwards), with this name. A session file
// without a list of the selection holds none.
const listsName = (list, name) => Array.isArray(list) && list.some((entry) => entry?.name === name);
const selects = (session, name) => Array.isArray(session.selected) && (listsName(session.selected, name) || listsName(session.forwards, name));

// The one live session that the request goes to, as { live }, or the text to print, as { problem }. named is whether
// --project was given: then only that project is looked at, else every live session is. It never guesses: more than
// one session that selects the name is a problem, and so is a lone session that cannot tell what it selects.
// isRunning is the check of a live session of liveSessions: isLive when not given.
function findSession(project, named, name, env, isRunning) {
  const found = liveSessions(env, isRunning);
  const pool = named ? found.filter((live) => live.project === project) : found;
  if (pool.length === 0) return { problem: `no session — run: ${startCommand(withProject(env, named ? project : null))}` };
  const holders = pool.filter((live) => selects(live.session, name));
  if (holders.length > 1) {
    const names = holders.map((live) => live.project ?? 'default').join(', ');
    return { problem: `${name} is in more than one running project (${names}): add --project NAME` };
  }
  if (holders.length === 1) return { live: holders[0] };
  if (pool.length === 1 && !Array.isArray(pool[0].session.selected)) return { problem: NO_REQUESTS };
  return { problem: named ? `${name} is not part of the running session` : `no running session has a target named ${name}` };
}

// The login address of a browser login that the running start does again: false, and nothing printed or opened, for a
// text that is not an http or https address (loginUrlProblem); else its href is printed on stderr between the two
// lines of the browser login, and given to the opener (openBrowser of a test, else the one of the browser login) with
// the environment of env without any credential variable of any valid inventory file. The opener runs after this
// returns and is never waited for: what it, or the making of its environment, throws or rejects is dropped. Plain
// http is printed and opened: TLS is never required. quiet prints none of the three lines: a host that runs
// starts in one process gives it for a start that runs in it, which says the same address on the same terminal itself, before its question.
function showLogin(address, env, ctx, openBrowser, quiet) {
  if (loginUrlProblem(address) !== null) return false;
  const { href } = new URL(address);
  const say = quiet ? () => {} : ctx.err;
  say(SHOW_LOGIN);
  say(href);
  const opener = openBrowser ?? openOfLogin;
  Promise.resolve().then(() => opener(href, { env: withoutVariables(env, everyCredential(env)) })).catch(() => {});
  say(WAIT_LOGIN);
  return true;
}

// ksproxy reconnect: asks the running start of one project to connect one target again, and prints what it answers.
// taken is what takeProject gave, with named. Lines of the answer go to stdout, errors and the wait to stderr, each
// with every control character written out. A login address is shown and opened by showLogin, and the request goes
// on, with no time limit, to its end; an address that showLogin refuses ends the request at once, as a start that
// stopped. Exit 0 or 1 as the running start ends it; 1 for every problem found here. quietLogin: see showLogin. The
// host that runs starts in one process gives live, a check of signal 0 that runs no ps, and signal, whose abort, a Ctrl-C there,
// drops the connection and ends with 1 without a line.
export async function reconnectCommand(taken, env, ctx, {
  openBrowser, quietLogin = false, live: isRunning, signal,
} = {}) {
  if (taken.rest.length !== 1 || !NAME_RE.test(taken.rest[0])) return ctx.usage(RECONNECT_USAGE);
  const [name] = taken.rest;
  const found = findSession(taken.project, taken.named, name, env, isRunning);
  if (found.problem !== undefined) {
    ctx.err(found.problem);
    return 1;
  }
  let socket;
  try {
    socket = controlSocketPath(found.live.env);
  } catch {
    ctx.err(NO_REQUESTS);
    return 1;
  }
  const result = await askControl(socket, name, (message) => {
    if (Object.hasOwn(message, 'line')) ctx.out(sanitizeForTerminal(message.line));
    else if (Object.hasOwn(message, 'error')) ctx.err(sanitizeForTerminal(message.error));
    else if (Object.hasOwn(message, 'wait')) ctx.err(WAITING);
    else return showLogin(message.login, env, ctx, openBrowser, quietLogin);
    return true;
  }, { signal });
  if (Object.hasOwn(result, 'end')) return result.end;
  if (result.gone === 'aborted') return 1;
  ctx.err(result.gone === 'refused' ? NO_REQUESTS : STOPPED);
  return 1;
}
