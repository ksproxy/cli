import path from 'node:path';
import { clock, readAuditEntries, rotatedLogs } from './audit.js';
import { NAME_RE, isObject } from '../inventory/checks.js';
import { kindByKey } from '../kinds/index.js';
import { kindsOfSession } from '../kinds/own.js';
import { auditLogPath, logDir } from '../inventory/paths.js';
import { sayText } from '../texts/say.js';

export function isCall(entry) {
  return entry.event === undefined || entry.event === 'call';
}

// Where a text of a log line names a server, and the text without the name. A line of the log file can name the first
// server of a tunnel, the server that plain http goes to, or the host of a certificate, and its text can be cut with …
// anywhere, so no pattern needs what follows the name. Each part that repeats is bounded, for a long line of any file.
const UNNAMED = [
  [/the shared connections to [^\s…]{1,300}(?: and [^\s…]{1,300})?/g, 'the shared connections of two tunnels'],
  [/the shared connection to [^\s…]{1,300}/g, 'the shared connection of its tunnel'],
  [/the first server [^\s…]{1,300}/g, 'its first server'],
  [/anyone on the way to (?!the (?:login )?server\b).{1,300}?(?= can\b|…)/g, 'anyone on the way to the server'],
  [/the host name (?!of the server)[^\s;…]{1,300}(?=;|…)/g, 'the host name of the server'],
];

// An entry of the log as a screen or the web page shows it: an OPENING line without its text, which says where the target
// leads, so that neither shows a connection, and a search does not find one; and no server named in a message or in the
// reason of a refusal. Everything else as it is. ksproxy log and the file keep the whole line.
export function bare(entry) {
  const out = { ...entry };
  for (const key of ['message', 'reason', 'short']) {
    if (typeof out[key] === 'string') out[key] = UNNAMED.reduce((text, [named, unnamed]) => text.replace(named, unnamed), out[key]);
  }
  if (out.event === 'target_opening') delete out.message;
  return out;
}

// The rows of one log file that log shows: those that pass --denied and --from, and without --json no call_start whose
// end was read. ended holds the callIds of the calls among the entries read so far, this file's added: a call_start whose
// callId is among them has its end, and is shown only with --json, which prints every line. Without --json a row that
// gives no line, or that cannot be shown, is left out here, so that -n counts only rows that give a line.
export function logRows(file, options, printer, ended) {
  let rows = readAuditEntries(file);
  for (const { entry } of rows) {
    if (isCall(entry) && typeof entry.callId === 'string') ended.add(entry.callId);
  }
  if (options.denied) rows = rows.filter(({ entry }) => isCall(entry) && entry.decision === 'refused');
  if (options.from !== undefined) rows = rows.filter(({ entry }) => entry.from === options.from);
  if (!options.json) rows = rows.filter(({ entry }) => entry.event !== 'call_start' || !ended.has(entry.callId));
  return rows.filter(({ entry }) => {
    if (options.json) return true;
    try {
      return printer.line(entry) !== null;
    } catch {
      return false;
    }
  });
}

// The newest count entries of the log of env that shows() takes, oldest first: the current file, then older files while
// there are not enough, each walked from its end. A call_start whose end was walked already is left out, as logRows does.
export function lastRows(env, count, shows) {
  const ended = new Set();
  const found = [];
  const files = [auditLogPath(env), ...rotatedLogs(logDir(env)).map((name) => path.join(logDir(env), name))];
  for (const file of files) {
    if (found.length === count) break;
    const entries = readAuditEntries(file);
    for (let i = entries.length - 1; i >= 0 && found.length < count; i -= 1) {
      const { entry } = entries[i];
      if (isCall(entry) && typeof entry.callId === 'string') ended.add(entry.callId);
      if ((entry.event !== 'call_start' || !ended.has(entry.callId)) && shows(entry)) found.push(entry);
    }
  }
  return found.reverse();
}

// The entries since the session started: the current file, and older files while none of them holds the start.
export function sessionEntries(env) {
  const read = (file) => readAuditEntries(file).map(({ entry }) => entry);
  let entries = read(auditLogPath(env));
  for (const name of rotatedLogs(logDir(env))) {
    if (entries.some((entry) => entry.event === 'session_start')) break;
    entries = [...read(path.join(logDir(env), name)), ...entries];
  }
  return entries;
}

export function lastCallSummary(env) {
  const entries = sessionEntries(env);
  let from = 0;
  entries.forEach((entry, i) => {
    if (entry.event === 'session_start') from = i + 1;
  });
  const calls = entries.slice(from).filter(isCall);
  if (calls.length === 0) return null;
  return sayText('lastCall', { time: clock(calls[calls.length - 1].ts), calls: calls.length });
}

// The entries of session.selected, the whole selection of start in its order, when it is a list of { kind, name } with a
// known kind, one of ksproxy or of session.kinds, and a name that passes NAME_RE; else null. A value of the file is never trusted: anything else is ignored.
// A kind and name that the list holds twice keep their first place: the repeat is dropped.
export function selectionOf(session) {
  const { selected } = session;
  const kinds = kindsOfSession(session);
  const valid = Array.isArray(selected) && selected.every((entry) => isObject(entry)
    && kindByKey(entry.kind, kinds) !== undefined && typeof entry.name === 'string' && NAME_RE.test(entry.name));
  if (!valid) return null;
  const seen = new Set();
  return selected.filter(({ kind, name }) => {
    const key = `${kind}:${name}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

// What each line of status is about, in order: { target } for a record of session.targets, { skipped: { kind, name } }
// for a selected target without a record. With a valid selection the order is the selection's, and a record that it does
// not name comes last; without one it is the order of session.targets.
export function lineSubjects(session) {
  const selection = selectionOf(session);
  if (selection === null) return session.targets.map((target) => ({ target }));
  const records = new Map();
  for (const target of session.targets) {
    const key = `${target.kind}:${target.name}`;
    if (!records.has(key)) records.set(key, target);
  }
  const named = selection.map((entry) => {
    const target = records.get(`${entry.kind}:${entry.name}`);
    return target === undefined ? { skipped: entry } : { target };
  });
  const used = new Set(named.map((item) => item.target));
  return [...named, ...session.targets.filter((t) => !used.has(t)).map((target) => ({ target }))];
}
