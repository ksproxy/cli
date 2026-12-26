import { createSecureContext } from 'node:tls';
import { liveListener, parseListen } from './listen.js';
import { PROJECT_DEFAULT } from '../inventory/paths.js';
import {
  expiryWarning, newToken, tokenPath, tokenState,
} from './token.js';
import { FileProblem, readLimitedFile } from '../inventory/trust.js';
import { sayText } from '../texts/say.js';

// What stands around the network listener (src/server/listen.js): the checks before it listens, and the lines of the terminal
// that runs it, which are those of its token, of the typed new-token, of the daily warning and of its events.

export const LISTEN = '[listen] ';
// The default time between two expiry warnings.
export const WARN_MS = 24 * 60 * 60 * 1000;
// A new token is printed only on a terminal, never into a file or a pipe such as tee.
const NO_TERMINAL = sayText('terminalOnly');
const NO_TERMINAL_START = `${NO_TERMINAL}: run this expose once with its output on a terminal`;

// The line that an owner pastes on another machine, for one project of the listener.
const addCommand = ({ name, url }, token) => `claude mcp add --transport http ksproxy-${name} ${url} --header "Authorization: Bearer ${token}"`;

// The URL of a project that the terminal prints: /mcp for the default, /p/NAME/mcp for a project, on the first bound
// HOST:PORT that has no zone. Only a link-local IPv6 address has one, as parseListen requires; when every address is
// link-local, the first is used, its % written %25 as a URL needs it.
export function projectUrl(scheme, bound, project) {
  const address = bound.find((text) => !text.includes('%')) ?? bound[0].replace('%', '%25');
  return `${scheme}://${address}${project === null ? '/mcp' : `/p/${project}/mcp`}`;
}

// Pre-check 3: each --listen value parses. Gives { addresses } or { error } for the first that does not.
function parseAddresses(listen) {
  const addresses = [];
  for (const text of listen) {
    try {
      addresses.push(parseListen(text));
    } catch (err) {
      return { error: err.message };
    }
  }
  return { addresses };
}

// Pre-check 4: the TLS files, null or the two file names, are read into memory and make a TLS context together.
// Each is read by readLimitedFile with pipes, so that it may come from a process substitution such as
// <(pass show ...), and a named pipe, a device or a file over 4 MiB is refused with its reason.
// Gives { tls }, null without files, or { error }.
export function readTls(files) {
  if (files === null) return { tls: null };
  const tls = {};
  for (const [key, flag] of [['cert', '--tls-cert'], ['key', '--tls-key']]) {
    try {
      tls[key] = readLimitedFile(files[key], { pipes: true });
    } catch (err) {
      return { error: `${flag}: cannot read ${files[key]}${err instanceof FileProblem ? `: ${err.message}` : ''}` };
    }
  }
  try {
    createSecureContext({ cert: tls.cert, key: tls.key });
  } catch (err) {
    return { error: `--tls-cert and --tls-key cannot be used together: ${err.message}` };
  }
  return { tls };
}

// Pre-check 5: the text when another listener is live, else null.
function listenerProblem(env) {
  const pid = liveListener(env);
  return pid === null ? null : `another ksproxy expose is listening (pid ${pid})`;
}

// Pre-checks 6 and 7: the token file can be read unless --new-token replaces it, and a new token is made only when
// stdout is a terminal. The text of the first that fails, else null.
function tokenProblem(plan, env, now, terminal) {
  const { state } = tokenState(env, now());
  if (!plan.newToken && state === 'unreadable') return `cannot read ${tokenPath(env)}: run expose with --new-token to replace it`;
  if ((plan.newToken || state !== 'ok') && !terminal) return NO_TERMINAL_START;
  return null;
}

// Pre-checks 3 to 7, in order; the first failure stops. Gives the addresses and TLS, or { error }.
export function checkListen(plan, env, now, terminal) {
  const parsed = parseAddresses(plan.listen);
  if (parsed.error !== undefined) return parsed;
  const read = readTls(plan.tls);
  if (read.error !== undefined) return read;
  const problem = listenerProblem(env) ?? tokenProblem(plan, env, now, terminal);
  return problem === null ? { addresses: parsed.addresses, tls: read.tls } : { error: problem };
}

// The lines of one terminal for its listener. projects are the names, null for the default, in the order shown; show
// writes a line and complain a line of an error.
export function terminalLines({
  env, now, terminal, scheme, projects, show, complain,
}) {
  const serversOf = (bound) => projects.map((project) => ({ name: project ?? PROJECT_DEFAULT, url: projectUrl(scheme, bound, project) }));
  const showNewToken = (bound) => {
    const token = newToken(env, now());
    show(`${LISTEN}${sayText('tokenMade')}`);
    for (const server of serversOf(bound)) show(addCommand(server, token));
  };
  const warn = () => {
    const at = now();
    const { record } = tokenState(env, at);
    const text = record === null ? null : expiryWarning(record, at);
    if (text !== null) show(`${LISTEN}${text}`);
  };
  return {
    listening(bound) {
      show(`${LISTEN}${sayText('listening', { addresses: bound.join(', '), scheme })}`);
    },
    // The token of a listener that runs: a new one, shown once, when wantsNew or when the one there lets nobody in, else
    // the dates of the one there and the addresses. False when a new one is needed and the output is no terminal: the
    // pre-check refused that, but the token can have been revoked or removed since, and then none is made.
    token(bound, wantsNew) {
      const { state, record } = tokenState(env, now());
      if (wantsNew || state !== 'ok') {
        if (!terminal) return false;
        showNewToken(bound);
      } else {
        show(`${LISTEN}${sayText('tokenDates', { from: record.created.slice(0, 10), until: record.expires.slice(0, 10) })}`);
        for (const { name, url } of serversOf(bound)) show(`${LISTEN}${sayText('projectUrl', { name, url })}`);
      }
      return true;
    },
    // What takes each line that the owner types in the terminal of the listener.
    typed: (bound) => (line) => {
      const word = line.trim();
      if (word === '') return;
      if (word !== 'new-token') {
        show(`${LISTEN}${sayText('typeNewToken')}`);
        return;
      }
      if (!terminal) {
        complain(`${LISTEN}${NO_TERMINAL}`);
        return;
      }
      try {
        showNewToken(bound);
      } catch (err) {
        complain(`${LISTEN}${sayText('tokenNotMade', { why: err.message })}`);
      }
    },
    onEvent(event) {
      if (event.type === 'connected') show(`${LISTEN}${sayText('connected', { from: event.from, client: event.client })}`);
      else show(`${LISTEN}${sayText('wrongTokens', { count: event.count, from: event.from })}`);
    },
    // The warning of a token that expires soon, now and every ms; gives the timer.
    watchExpiry(ms) {
      warn();
      const timer = setInterval(warn, ms);
      timer.unref();
      return timer;
    },
    NO_TERMINAL,
  };
}
