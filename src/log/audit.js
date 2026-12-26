import fs from 'node:fs';
import path from 'node:path';
import { KINDS, kindByKey } from '../kinds/index.js';
import { OWN_LABEL, ownNameOfTool } from '../kinds/own.js';
import { PROJECT_DEFAULT } from '../inventory/paths.js';
import { clip, sanitizeForTerminal } from '../cli/text.js';
import { ICONS } from '../kinds/icons.js';
import { sayText } from '../texts/say.js';

export { sanitizeForTerminal };

export const MAX_LOG_BYTES = 5 * 1024 * 1024;
export const ROTATED_KEEP = 5;

export function clipEntry(entry) {
  const out = { ...entry };
  if (typeof out.target === 'string') out.target = clip(out.target, 64);
  if (typeof out.command === 'string') out.command = clip(out.command, 2000);
  if (Array.isArray(out.args)) {
    out.args = out.args.slice(0, 50).map((a) => (typeof a === 'string' ? clip(a, 500) : a));
  }
  if (typeof out.reason === 'string') out.reason = clip(out.reason, 500);
  if (typeof out.short === 'string') out.short = clip(out.short, 120);
  if (typeof out.message === 'string') out.message = clip(out.message, 2000);
  if (typeof out.description === 'string') out.description = clip(out.description, 200);
  return out;
}

export function appendAudit(file, entry) {
  const line = JSON.stringify({ ts: new Date().toISOString(), ...clipEntry(entry) });
  fs.appendFileSync(file, `${line}\n`, { mode: 0o600 });
}

const ROTATED_NAME = /^audit-(\d{8}-\d{6})(?:-(\d+))?\.log$/;

function stamp(when) {
  return when.toISOString().slice(0, 19).replace(/[-:]/g, '').replace('T', '-');
}

export function rotatedLogs(dir) {
  let names;
  try {
    names = fs.readdirSync(dir);
  } catch {
    return [];
  }
  return names
    .map((name) => ({ name, match: ROTATED_NAME.exec(name) }))
    .filter(({ match }) => match !== null)
    .map(({ name, match }) => ({ name, time: Number(match[1].replace('-', '')), n: Number(match[2] ?? 1) }))
    .sort((a, b) => (b.time - a.time) || (b.n - a.n))
    .map(({ name }) => name);
}

export function moveToRotated(file, dir, when) {
  const base = `audit-${stamp(when)}`;
  let target = path.join(dir, `${base}.log`);
  for (let n = 2; fs.existsSync(target); n += 1) target = path.join(dir, `${base}-${n}.log`);
  fs.renameSync(file, target);
  return target;
}

export function pruneRotated(dir) {
  for (const name of rotatedLogs(dir).slice(ROTATED_KEEP)) {
    try {
      fs.rmSync(path.join(dir, name));
    } catch {
      // try the others
    }
  }
}

export function rotateAudit(file, maxBytes = MAX_LOG_BYTES, now = new Date(), afterRename = () => {}) {
  try {
    if (fs.statSync(file).size <= maxBytes) return null;
    const target = moveToRotated(file, path.dirname(file), now);
    afterRename(target);
    pruneRotated(path.dirname(file));
    return target;
  } catch {
    return null;
  }
}

export function adoptOldLogs(sessionDir, file) {
  const oldCurrent = path.join(sessionDir, 'audit.log');
  const oldRotated = path.join(sessionDir, 'audit.log.1');
  for (const old of [oldRotated, oldCurrent]) {
    try {
      const st = fs.lstatSync(old);
      if (!st.isFile()) continue;
      if (old === oldCurrent && !fs.existsSync(file)) fs.renameSync(old, file);
      else moveToRotated(old, path.dirname(file), st.mtime);
    } catch {
      // not there, or not movable
    }
  }
  pruneRotated(path.dirname(file));
}

export function readAuditEntries(file) {
  let text;
  try {
    text = fs.readFileSync(file, 'utf8');
  } catch {
    return [];
  }
  const entries = [];
  for (const raw of text.split('\n')) {
    if (raw.trim() === '') continue;
    try {
      const entry = JSON.parse(raw);
      if (entry !== null && typeof entry === 'object' && !Array.isArray(entry)) entries.push({ entry, raw });
    } catch {
      // not an audit entry
    }
  }
  return entries;
}

const two = (n) => String(n).padStart(2, '0');

export function clock(ts) {
  const d = new Date(ts);
  if (Number.isNaN(d.getTime())) return '--:--:--';
  return `${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
}

// The local date of ts, YYYY-MM-DD, the year at least four digits; ten dashes for a time that is no date.
function day(ts) {
  const d = new Date(ts);
  if (Number.isNaN(d.getTime())) return '----------';
  return `${String(d.getFullYear()).padStart(4, '0')}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
}

export function formatDuration(ms) {
  if (typeof ms !== 'number' || !Number.isFinite(ms) || ms < 0) return '';
  if (ms < 60000) return `${(ms / 1000).toFixed(1)}s`;
  const total = Math.floor(ms / 1000);
  return `${Math.floor(total / 60)}m${String(total % 60).padStart(2, '0')}s`;
}

export function logOptionsFor(stream, env = process.env) {
  if (!stream || stream.isTTY !== true) return { width: 240, color: false };
  const width = Number.isInteger(stream.columns) && stream.columns > 0 ? stream.columns : 120;
  const color = env.NO_COLOR === undefined && env.TERM !== 'dumb';
  return { width, color };
}

// The width of a line when the one given is no integer of at least 2, in src/log/log-format.js.
export const DEFAULT_WIDTH = 240;
const LIFECYCLE_STATUS = {
  target_opening: 'OPENING',
  target_reconnect: 'REOPEN',
  target_up: 'UP',
  target_skipped: 'SKIPPED',
  target_warn: 'WARN',
  target_review: 'REVIEW',
  target_down: 'DOWN',
  target_recovered: 'UP',
  session_start: 'READY',
  session_exposed: 'EXPOSED',
  session_unexposed: 'CLOSED',
  session_closing: 'CLOSING',
  session_end: 'CLOSED',
  doctor_ok: 'OK',
  doctor_fail: 'FAIL',
};
const GREEN = '32';
const YELLOW = '33';
const RED = '31';
const STATUS_COLOR = {
  ok: GREEN,
  OK: GREEN,
  UP: GREEN,
  READY: GREEN,
  REVIEW: GREEN,
  TIMEOUT: YELLOW,
  ERROR: YELLOW,
  WARN: YELLOW,
  SKIPPED: YELLOW,
  DENIED: RED,
  DOWN: RED,
  FAIL: RED,
};

// The status of a call that shows a web answer's code, such as 404: three digits, 100 to 599. 2xx is green, the rest yellow.
export function statusColor(status) {
  if (/^[1-5]\d\d$/.test(status)) return status.startsWith('2') ? GREEN : YELLOW;
  if (status.startsWith('exit ')) return YELLOW;
  return STATUS_COLOR[status];
}

const DEFAULT_CALL_KIND = 'ssh';

const namesKind = (entry, kind) => entry.kind === kind.label || entry.kind === kind.key;

// Whether a label is one that ksproxy uses itself: of a kind of ksproxy, or of a port of the owner.
const ofKsproxy = (label) => label === PORT_KIND || KINDS.some((kind) => kind.label === label);

// entry.kind when it has the shape of the label of an own kind and is none of ksproxy's, else undefined.
const ownLabel = (entry) => (typeof entry.kind === 'string' && OWN_LABEL.test(entry.kind) && !ofKsproxy(entry.kind) ? entry.kind : undefined);

// The kind of a call, as far as a line shows it: { key, label, tool }. The line of an own kind says by its tool, NAME_exec,
// that it is one, before its label is looked at, and needs no inventory: the file can have lost the kind since.
function callKind(entry) {
  const own = ownNameOfTool(entry.tool);
  if (own !== null) {
    // A label of ksproxy, which ksproxy never writes on such a line, gives way to the first signs of the own name.
    const label = ofKsproxy(entry.kind) ? own.slice(0, 4) : ownLabel(entry) ?? '--';
    return { key: own, label, tool: { detailKey: 'command' } };
  }
  const other = KINDS.find((kind) => kind.key !== DEFAULT_CALL_KIND && (entry.tool === kind.tool.name || namesKind(entry, kind)));
  return other ?? kindByKey(DEFAULT_CALL_KIND);
}

// The rule of a call as a reader shows it, or undefined. A line of 0.19.1 and before has rule, the text of the rule,
// shown as it is. A newer line has ruleAt, the place of the rule (src/rules/rules-id.js), and rulesVersion: shown as ruleAt
// and, after it, the text of that rule that ruleText(kind, target, rulesVersion, ruleAt) finds in the rules history
// (src/rules/rules-history.js ruleLookup), or ruleAt alone when it finds none or there is no ruleText. kind is the key of
// the kind of the call.
export function ruleShown(entry, ruleText) {
  if (typeof entry.ruleAt !== 'string') return entry.rule === undefined ? undefined : String(entry.rule);
  const text = ruleText?.(callKind(entry).key, entry.target, entry.rulesVersion, entry.ruleAt) ?? null;
  return text === null ? entry.ruleAt : `${entry.ruleAt} ${text}`;
}

// The command of a call; with plain, only that: no reason in brackets, no rule, no sizes and no review after it.
// ruleText is for ruleShown.
function callDetail(entry, verbose, plain, ruleText) {
  const { tool } = callKind(entry);
  const raw = entry[tool.detailKey];
  let text = sayText('invalidCommand');
  if (Array.isArray(raw)) text = raw.join(' ');
  else if (typeof raw === 'string') text = raw;
  else if (raw === undefined) text = '';
  else if (tool.detailText !== undefined && raw !== null && typeof raw === 'object') text = tool.detailText(raw);
  text = sanitizeForTerminal(text);
  if (plain) return text;
  if (entry.decision === 'refused') {
    const reason = entry.short ?? (entry.reason === undefined ? undefined : clip(entry.reason, 60));
    if (reason === undefined) return text;
    const bracket = `[${clip(sanitizeForTerminal(reason), 120)}]`;
    return text === '' ? bracket : `${text}  ${bracket}`;
  }
  const model = entry.review !== null && typeof entry.review === 'object'
    ? (entry.review.reason
      ? sayText('reviewerReason', { why: clip(sanitizeForTerminal(entry.review.reason), 120) })
      : sayText('reviewer'))
    : null;
  const parts = [];
  const rule = verbose ? ruleShown(entry, ruleText) : undefined;
  if (rule !== undefined) parts.push(sayText('rule', { rule: sanitizeForTerminal(rule) }));
  if (model !== null) parts.push(model);
  if (verbose && Number.isFinite(entry.stdoutBytes)) parts.push(sayText('reviewStdout', { bytes: entry.stdoutBytes }));
  if (verbose && Number.isFinite(entry.stderrBytes)) parts.push(sayText('reviewStderr', { bytes: entry.stderrBytes }));
  return parts.length === 0 ? text : `${text}  (${parts.join(', ')})`;
}

// The status code of the web answer of a call entry, a whole number from 100 to 599, or undefined for anything else.
export function httpStatusOf(entry) {
  const code = entry.httpStatus;
  return Number.isInteger(code) && code >= 100 && code <= 599 ? code : undefined;
}

// The word of the status column of a call: DENIED, ERROR, TIMEOUT, then the code of a web answer when the exit code agrees
// with it (2xx with 0, any other with 1; an answer that was cut off has exit code 1), then ok or exit N. The one place
// that makes it: ksproxy log, the terminal of start and the web page all come here.
function callStatus(entry) {
  if (entry.decision === 'refused') return 'DENIED';
  if (entry.spawnError !== undefined && entry.spawnError !== null) return 'ERROR';
  if (entry.timedOut) return 'TIMEOUT';
  const code = httpStatusOf(entry);
  if (code !== undefined && entry.exitCode === (code < 300 ? 0 : 1)) return String(code);
  if (entry.exitCode === 0) return 'ok';
  return clip(`exit ${sanitizeForTerminal(entry.exitCode ?? '?')}`, 12);
}

// The kind column of the lines of a port of the owner (src/ports/owner-ports.js), which is no kind.
export const PORT_KIND = 'fwd';
// The logo of those ports in the list of targets of start --interactive: an icon of ksproxy's font.
export const PORT_GLYPH = ICONS.fwd;
// The entries of ksproxy portforward (src/cli/portforward-cli.js): a port that it opened, and closed again, by the name of
// the port forward (port) and the pid of the run. They have no kind and no target, so that nothing that tallies the
// targets of a project counts them.
export const PORT_OPEN_EVENT = 'portforward_open';
export const PORT_CLOSE_EVENT = 'portforward_close';
const PORT_STATUS = { [PORT_OPEN_EVENT]: 'OPEN', [PORT_CLOSE_EVENT]: 'CLOSED' };

function lifecycleKind(entry) {
  return KINDS.find((kind) => namesKind(entry, kind))?.label ?? (entry.kind === PORT_KIND ? PORT_KIND : ownLabel(entry) ?? '--');
}

const MAX_FROM = 64;

// The text of an UP entry that has its count, in a log line: the description of the target and the count, such as
// "Jira, 10 of 63 tools", or the count alone for a target without a description. Not cleaned yet.
export function upText({ description, count }) {
  return typeof description === 'string' && description !== '' ? `${description}, ${count}` : count;
}

// The columns of an audit entry other than the time and the name: kind, target, status, duration and command, and
// whether the line belongs to a target. null for an event that has no line.
function entryColumns(entry, verbose, plain, ruleText) {
  const event = entry.event ?? 'call';
  let kind;
  let target;
  let status;
  let duration = '';
  let detail;
  let ofTarget = true;
  if (event === 'call' || event === 'call_start') {
    // A call_start, written just before an allowed call runs, is shown as a call, STARTED and with no duration.
    const started = event === 'call_start';
    kind = callKind(entry).label;
    target = entry.target ?? '';
    status = started ? 'STARTED' : callStatus(entry);
    if (!started && entry.decision !== 'refused') duration = formatDuration(entry.durationMs);
    detail = callDetail(entry, verbose, plain, ruleText);
  } else if (event === 'list') {
    kind = '--';
    target = 'agent';
    status = 'LIST';
    detail = 'list_targets';
    ofTarget = false;
  } else if (Object.hasOwn(PORT_STATUS, event)) {
    // A port for yourself, by its name as a target: PROJECT/NAME with several projects.
    kind = PORT_KIND;
    target = entry.port ?? '';
    status = PORT_STATUS[event];
    detail = sayText('portforwardPid', { pid: sanitizeForTerminal(entry.pid ?? '?') });
  } else if (Object.hasOwn(LIFECYCLE_STATUS, event)) {
    status = LIFECYCLE_STATUS[event];
    if (event.startsWith('session_')) {
      kind = '--';
      target = 'session';
      ofTarget = false;
    } else {
      kind = lifecycleKind(entry);
      target = entry.target ?? '';
    }
    detail = sanitizeForTerminal(event === 'target_up' && typeof entry.count === 'string' ? upText(entry) : entry.message ?? '');
  } else {
    return null;
  }

  if (!plain && typeof entry.from === 'string') {
    const from = sayText('from', { from: clip(sanitizeForTerminal(entry.from), MAX_FROM) });
    detail = detail === '' ? from : `${from}  ${detail}`;
  }
  return {
    kind, target, status, duration, command: detail, ofTarget,
  };
}

// The columns of a line that a kind says about one of its targets through ctx.say, { ts, kind, target, text }: the
// kind's label, the target, no status and no duration, the text as the command.
function saidColumns({ kind, target, text }) {
  return {
    kind: sanitizeForTerminal(kind), target, status: '', duration: '', command: sanitizeForTerminal(text), ofTarget: true,
  };
}

// The text with each space and each sign outside plain ASCII written as \uXXXX, one for each UTF-16 unit, as
// sanitizeForTerminal writes a control sign. The agent chooses the target of a refused call: a wide sign (Chinese, an
// emoji, U+3000) takes two places on the terminal, and spaces inside the name can pass for the columns that follow, such
// as a status.
export function plainAscii(text) {
  return text.replace(/[^!-~]/g, (ch) => `\\u${ch.charCodeAt(0).toString(16).padStart(4, '0')}`);
}

// The cleaned text of every field of a log line, or null for an event that has no line. project is the project of the
// entry, null for the default one; several says that the run has several projects. name is PROJECT/TARGET with several
// projects, the project alone for a line that belongs to no target or whose target is empty, and the target with one
// project. The target has every space and sign outside plain ASCII written as \uXXXX; a real target name is plain
// ASCII. plain gives the command as it is, with nothing added after it and no from before it (the page shows the rest in
// fields of its own). said reads entry as a line that a target says, { ts, kind, target, text }, which is never an audit entry: an
// event field plays no part in it, and an entry that names the event said gives null as any other unknown event.
// ruleText finds the text of the rule of a newer line, with verbose (ruleShown).
export function logFields(entry, {
  project = null, several = false, verbose = false, said = false, plain = false, ruleText, id,
} = {}) {
  const columns = said ? saidColumns(entry) : entryColumns(entry, verbose, plain, ruleText);
  if (columns === null) return null;
  const owner = sanitizeForTerminal(project ?? PROJECT_DEFAULT);
  const target = plainAscii(sanitizeForTerminal(columns.target));
  let name = target;
  if (several) name = columns.ofTarget && target !== '' ? `${owner}/${target}` : owner;
  return {
    ...(id === undefined ? {} : { id: String(id) }),
    time: clock(entry.ts),
    date: day(entry.ts),
    kind: columns.kind,
    project: owner,
    target,
    name,
    status: columns.status,
    duration: columns.duration,
    command: columns.command,
  };
}
