import path from 'node:path';
import { logFields, ruleShown } from '../log/audit.js';
import { isObject } from '../inventory/checks.js';
import { KINDS } from '../kinds/index.js';
import { ownNameOfTool } from '../kinds/own.js';
import {
  CONTROL_WAIT_MS, FOLLOW_MS, feedLogTally, inventoryOf, newLogTally, readProjects, sessionTargets, sessionView,
} from './data.js';
import { readListener } from '../server/listen-status.js';
import { startFollower } from '../log/log-follow.js';
import { bare, isCall } from '../log/log-read.js';
import {
  PROJECT_DEFAULT, auditLogPath, sessionDir, withProject,
} from '../inventory/paths.js';
import { ownFile } from '../cli/self.js';
import { forwardsOf } from '../ports/portforward.js';
import { SESSION_FILE, pidAlive } from '../server/session.js';
import { ruleLookup, ruleTextAt } from '../rules/rules-history.js';
import { targetRulesId } from '../rules/rules-id.js';
import {
  countsLine, helloLine, listenerLine, logLine, pathsLine, projectsLine, recordLine, rememberedLine, unlogLine,
} from './lines.js';
import {
  forwardLines, itemsOf, keyOf, labelOf, outName, projectLineOf, secretsLineOf, settingsOf, targetLines,
} from './project-lines.js';
import {
  entryAt, firstRead, olderLines, placeText, sessionForwards, tokenDates,
} from './read.js';
import {
  UNKNOWN_KIND, UNKNOWN_NAME, countCall, countsOf, feedTally, newCounts, newTally, ruleOf,
} from './tally.js';

// The state of the web page of ksproxy start --view: what it reads of the files that start and ksproxy mcp write anyway,
// what start told it, and what of it may leave the process. makeState(env) gives:
//   open(onChange)  starts to read: the projects and their logs at once, then the logs every FOLLOW_MS and the sessions
//                   and the listener every SESSION_MS. Each change goes to onChange as a line, all of one read together.
//   close()         stops all reading, ends every timer and drops what was read. Nothing is read before open or after.
//   told(line)      a line of start: {project}, {ended}, {secrets}, {remembered}, {stopping}; kept also while closed.
//   picture()       the whole state as lines: what a new tab gets first. Empty while closed.
//   projects()      the names of the projects, default for the default one.
//   older(project, at)   the OLDER_LINES log lines before a place, or null.
//   record(project, at)  the record line of the entry at a place, or null.
//   testLine(project, at)  the call of the entry at a place for a line test of the rule test, or null.
//   kindOfLabel(project, label, name)  the kind key of the target name with that label of a project, or undefined.
// Only the lines below leave the process, each built field by field in src/web/lines.js. A project is its name, default
// for the default one; a kind is the label that the log uses (ssh, kube, pg, fwd); a time is a text as the files have it,
// ms a number of ms since 1970.
//   {t:'hello', stopping}                                          first; again when start says it stops
//   {t:'projects', names, problem}                                 problem: the projects folder cannot be read
//   {t:'project', project, word, own, error, startedAt, calls, lastCall, more, targets:[{kind,name}], forwards:[name]}
//       word one of WORDS of src/web/data.js or null while not known; own: this start runs it; error null,
//       'could not read the inventory' or 'not valid'; calls and lastCall of this session; more: targets not listed
//   {t:'target', project, kind, like, name, description, state, since, otherRules, running, fields:[{name,value}],
//       like only for a target of an own kind: the label that the page treats its kind as (cmd)
//       rules:{allow,block}|null, json}   state up, down, connecting, skipped or null; fields and rules as fieldsOf and rulesOf;
//       json as jsonOf: the entry as written, a tree of keys with their texts, numbers and booleans, every value that is not
//       shown the text [hidden], or null
//   {t:'forward', project, name, description, port, state}  port the local port
//   {t:'secrets', project, known, items:[{name, source, since, state, usedBy:[{kind,name}]}]}
//       source env, command, store or typed; state set, missing, not used, or null when not known (known false)
//   {t:'remembered', items:[{name, since}]|null}                   null: the store is locked
//   {t:'listener', on, addresses, tls, token:{state,created,expires}, clients:[{from, client, connected, lastCall,
//       calls, wrong, projects}]}                                   only on when a live listener wrote listen.json
//   {t:'paths', node, bin}   the absolute paths of node and of bin/ksproxy.js, bin null inside a program file, where node
//       is that file; only in the picture, once; only for the
//       Full paths view of Agents; never in a log line, a record or an error
//   {t:'counts', project, kind, name, hours:[{at,allowed,denied}], minutes:[...], rules:[{rule,allowed,denied}]}
//       at the start of the hour or minute in ms; rule allow[N], allow, block[N], block, no-rule, built-in or reviewer; kind --
//       and name 'unknown name' for calls to a name the project does not know
//   {t:'log', project, at, ms, time, date, kind, name, target, status, color, duration, command, cut}
//       the cells of logFields of an entry after bare; at its place device:inode:offset; color green, yellow, red or
//       null; command cut to CELL_MAX, cut says so
//   {t:'unlog', project, at}                                       the STARTED line of a call that has ended goes
//   {t:'record', project, at, ...the cells, command whole and bare, detail:{...}}   only as the answer of record; bare: with
//       no from before it and no rule, size, reason or review after it (detail holds those as fields)
// The picture is hello, projects, then for each project its project, target, forward and secrets lines, remembered,
// listener, paths, the counts and the log lines, oldest first. Changes are lines of the same types, unlog too: a project,
// target, forward, secrets, remembered, listener or hello line whose JSON did not change is not sent again; a counts line
// whenever a call changed it; each new log line once. A project, target or forward that is gone is no longer in the
// list of its projects or project line: no line says that it went.

// How often the sessions and the listener are read, while open.
export const SESSION_MS = 2000;
// The log lines kept for all projects together: at most this many, and at most this many bytes of their JSON.
export const MAX_LINES = 2000;
export const MAX_BYTES = 8 * 1024 * 1024;
// The lines that older gives.
export const OLDER_LINES = 200;
// How far back the first read reads, for the counts.
const READ_BACK_MS = 25 * 60 * 60 * 1000;
const SOURCES = new Set(['env', 'command', 'store', 'typed']);
const SECRET_NAME_RE = /^[A-Za-z_][A-Za-z0-9_]{0,127}$/;
const DAY_RE = /^\d{4}-\d{2}-\d{2}/;
const MAX_TOLD = 1000;

// The project of a told line: a project name, or null and default for the default project.
const projectName = (value) => (value === null || value === PROJECT_DEFAULT ? null : value);

// The items of told secrets or remembered: only those of a good name, source and date, each picked by name.
function toldItems(list, withSource) {
  if (!Array.isArray(list)) return [];
  return list.slice(0, MAX_TOLD).filter((item) => isObject(item) && typeof item.name === 'string' && SECRET_NAME_RE.test(item.name)
    && (!withSource || SOURCES.has(item.source)))
    .map((item) => ({
      name: item.name,
      source: withSource ? item.source : null,
      since: typeof item.since === 'string' && DAY_RE.test(item.since) ? item.since.slice(0, 32) : null,
    }));
}

// The port forwards of the inventory of a project, with a local port: name, description and port only.
function forwardsOfProject(project) {
  const inventory = inventoryOf(project);
  if (inventory === null) return [];
  return forwardsOf(inventory).filter((f) => f.localPort !== null)
    .map((f) => ({ name: f.name, description: f.description, localPort: f.localPort }));
}

// A list of log lines, newest last, at most max lines and bytes: { items, bytes }; an item { line, bytes, callId, start,
// order, seq }: order its time in ms for the sort, seq the number of its taking, which tells whether it was sent.
const newRing = () => ({ items: [], bytes: 0 });
function pushItem(ring, item, max) {
  ring.items.push(item);
  ring.bytes += item.bytes;
  while (ring.items.length > max.lines || ring.bytes > max.bytes) ring.bytes -= ring.items.shift().bytes;
}

// Takes the line of the call_start of a call away from ring, and gives it, or null.
function dropStart(ring, project, callId) {
  const at = ring.items.findLastIndex((item) => item.start && item.callId === callId && item.line.project === project);
  if (at === -1) return null;
  const [item] = ring.items.splice(at, 1);
  ring.bytes -= item.bytes;
  return item;
}

// The cells of an entry after bare, or null for one that gives no line.
function cellsOf(entry, name, verbose, plain = false) {
  try {
    return logFields(bare(entry), {
      project: name, several: true, verbose, plain,
    });
  } catch {
    return null;
  }
}

export function makeState(env, {
  followMs = FOLLOW_MS, sessionMs = SESSION_MS, waitMs = CONTROL_WAIT_MS, now = Date.now,
  max = { lines: MAX_LINES, bytes: MAX_BYTES }, live = ({ pid }) => pidAlive(pid),
  node = process.execPath, bin = ownFile(new URL('../../bin/ksproxy.js', import.meta.url)),
} = {}) {
  const told = {
    own: new Set(), secrets: new Map(), remembered: undefined, stopping: false,
  };
  let names = [];
  // What is read while open; null while closed.
  let run = null;

  const logOf = (name) => auditLogPath(withProject(env, name));

  // A log line and what is needed to take it away again.
  function itemOf(r, w, entry, place, cells) {
    const ms = Date.parse(entry.ts);
    const line = logLine({
      project: outName(w.name), at: placeText(place), ms, cells,
    });
    return {
      line,
      bytes: JSON.stringify(line).length,
      callId: typeof entry.callId === 'string' ? entry.callId : null,
      start: entry.event === 'call_start',
      order: Number.isFinite(ms) ? ms : 0,
      seq: (r.seq += 1),
    };
  }

  // One call into the counts of its target, or of unknown name.
  function count(r, w, entry, cells) {
    const known = `${cells.kind}:${entry.target}`;
    const key = w.items.has(known) || w.live.has(known) ? known : `${UNKNOWN_KIND}:${UNKNOWN_NAME}`;
    const item = w.items.get(key);
    const rules = item === undefined ? null : settingsOf(item).rules;
    const version = item?.target ? targetRulesId(item.kind, item.target) : null;
    const textOf = (one) => ruleTextAt(withProject(env, w.name), item.kind, one.target, one.rulesVersion, one.ruleAt);
    const rule = ruleOf(entry, rules, w.live.get(key)?.otherRules === true, { version, textOf });
    if (!w.counts.has(key)) w.counts.set(key, newCounts());
    if (countCall(w.counts.get(key), { ms: Date.parse(entry.ts), allowed: entry.decision !== 'refused', rule }, now())) r.dirty.add(w.counts.get(key));
  }

  // One entry of the log of a watched project, at its place: into the tally, the counts and the lines kept.
  function take(r, w, entry, place, ring) {
    if (!isObject(entry)) return;
    feedLogTally(w.logTally, entry);
    const cells = cellsOf(entry, w.name, false);
    feedTally(w.tally, entry, cells?.kind ?? null);
    if (cells === null) return;
    if (isCall(entry) && cells.status !== 'STARTED') count(r, w, entry, cells);
    const item = itemOf(r, w, entry, place, cells);
    if (!item.start && item.callId !== null) {
      const gone = dropStart(ring, item.line.project, item.callId);
      // Only a line that was sent is taken away on the page; there are never more of them than lines kept.
      if (gone !== null && gone.seq <= r.sent) r.unlogs.push(unlogLine(gone.line));
    }
    pushItem(ring, item, max);
  }

  // The lines of the projects, of start and of the listener, by key, in the order of the picture.
  function keyed(r) {
    const out = [['hello', helloLine(told)], ['projects', projectsLine({ names, problem: r.problem !== null })]];
    for (const w of r.watched.values()) {
      const own = told.own.has(w.name);
      const targets = targetLines(w);
      const p = outName(w.name);
      out.push([`project ${p}`, projectLineOf(w, own, targets)]);
      for (const t of targets) out.push([`target ${p} ${t.kind}:${t.name}`, t]);
      for (const f of forwardLines(w)) out.push([`forward ${p} ${f.name}`, f]);
      out.push([`secrets ${p}`, secretsLineOf(w, own, told.secrets.get(w.name))]);
    }
    if (told.remembered !== undefined) out.push(['remembered', rememberedLine({ items: told.remembered })]);
    out.push(['listener', listenerLine(r.listener)]);
    out.push(['paths', pathsLine({ node, bin })]);
    return out;
  }

  // The counts lines of every target with a call.
  function countLines(r, only = null) {
    const lines = [];
    for (const w of r.watched.values()) {
      for (const [key, counts] of w.counts) {
        if (only !== null && !only.has(counts)) continue;
        const at = key.indexOf(':');
        lines.push(countsLine({
          project: outName(w.name), kind: key.slice(0, at), name: key.slice(at + 1), ...countsOf(counts, now()),
        }));
      }
    }
    return lines;
  }

  // What changed since the last time: each keyed line whose JSON is new, then the counts that a call changed, the
  // lines to take away, and the log lines kept that were not sent yet; all to onChange together. A run that was closed
  // meanwhile sends nothing.
  function flush(r) {
    if (run !== r) return;
    // Made first: what throws here leaves everything to the next flush.
    const lines = keyed(r);
    const counts = countLines(r, r.dirty);
    const seen = new Set();
    const changes = [];
    for (const [key, line] of lines) {
      seen.add(key);
      const json = JSON.stringify(line);
      if (r.shown.get(key) !== json) {
        r.shown.set(key, json);
        changes.push(line);
      }
    }
    for (const key of r.shown.keys()) {
      if (!seen.has(key)) r.shown.delete(key);
    }
    changes.push(...counts, ...r.unlogs, ...r.ring.items.filter((item) => item.seq > r.sent).map((item) => item.line));
    r.dirty.clear();
    r.unlogs = [];
    r.sent = r.seq;
    for (const line of changes) r.onChange(line);
  }

  // Flushes once the read that is under way has ended: the follower gives its lines one by one.
  function soon(r) {
    if (r.queued) return;
    r.queued = true;
    queueMicrotask(() => {
      r.queued = false;
      try {
        flush(r);
      } catch {
        // sent with the next change
      }
    });
  }

  // The targets of a View or of sessionTargets, by key.
  const liveOf = (targets) => new Map(targets.map((t) => [keyOf(labelOf(t), t.name), t]));

  // Begins to watch a project: its tallies and counts, a first read of its log into a ring of its own, then a follower
  // from where it ended. The targets of a running session are read first, so that the first read counts the calls of
  // a target that only the session has, with the rules of the session. Gives the ring.
  function watch(r, project) {
    const w = {
      name: project.name,
      project,
      items: itemsOf(project),
      live: liveOf(sessionTargets(env, project)),
      forwards: forwardsOfProject(project),
      tally: newTally(),
      logTally: newLogTally(),
      counts: new Map(),
      view: null,
      session: null,
      follower: null,
    };
    r.watched.set(project.name, w);
    const ring = newRing();
    const from = firstRead(project.logFile, now() - READ_BACK_MS, (entry, place) => take(r, w, entry, place, ring));
    // Its stop reads nothing more (stop(false)), so no line comes after close or after the project is gone.
    w.follower = startFollower(project.logFile, (entry, place) => {
      take(r, w, entry, place, r.ring);
      soon(r);
    }, from, followMs);
    return ring;
  }

  // Puts the rings of first reads into the ring of the run, by time: only the lines that stay are kept, and sent.
  function merge(r, rings) {
    const all = [r.ring, ...rings].flatMap((ring) => ring.items).sort((a, b) => a.order - b.order);
    r.ring = newRing();
    for (const item of all) pushItem(r.ring, item, max);
  }

  // The projects again: a new or changed file is taken, a new project watched, one that is gone no longer.
  function syncProjects(r) {
    const read = readProjects(env, r.projects);
    if (read === r.projects) return;
    r.projects = read;
    r.problem = read.problem;
    const wanted = new Set(read.projects.map((p) => p.name));
    for (const [name, w] of r.watched) {
      if (!wanted.has(name)) {
        w.follower.stop(false);
        r.watched.delete(name);
      }
    }
    const rings = [];
    for (const project of read.projects) {
      const w = r.watched.get(project.name);
      if (w === undefined) {
        rings.push(watch(r, project));
      } else if (w.project !== project) {
        w.project = project;
        w.items = itemsOf(project);
        w.forwards = forwardsOfProject(project);
      }
    }
    if (rings.length > 0) merge(r, rings);
    // The order of the inventory files.
    r.watched = new Map(read.projects.map((p) => [p.name, r.watched.get(p.name)]));
    names = read.projects.map((p) => outName(p.name));
  }

  // The sessions and the listener: each project's View, the port forwards of a running session, listen.json and the
  // dates of the token. The control socket of a project of this start is never asked, that of another one only when its
  // session.json changed.
  async function tick(r) {
    if (r.busy) return;
    r.busy = true;
    try {
      syncProjects(r);
      for (const w of [...r.watched.values()]) {
        // eslint-disable-next-line no-await-in-loop
        const view = await sessionView(env, w.project, {
          here: told.own, last: w.view, waitMs, askOnce: true, tally: w.logTally,
        });
        if (run !== r) return;
        w.view = view;
        w.live = liveOf(view.targets);
        const file = path.join(sessionDir(withProject(env, w.name)), SESSION_FILE);
        w.session = view.pid === null ? null : sessionForwards(file, w.session);
      }
      const record = readListener(env, live);
      r.listener = { record, token: record === null ? null : tokenDates(env) };
      flush(r);
    } catch {
      // read again on the next tick
    } finally {
      r.busy = false;
    }
  }

  function open(onChange) {
    if (run !== null) {
      run.onChange = onChange;
      return;
    }
    const r = {
      onChange,
      projects: null,
      problem: null,
      watched: new Map(),
      ring: newRing(),
      shown: new Map(),
      unlogs: [],
      seq: 0,
      sent: 0,
      dirty: new Set(),
      queued: false,
      busy: false,
      timer: null,
      listener: { record: null, token: null },
    };
    run = r;
    const read = readProjects(env);
    r.projects = read;
    r.problem = read.problem;
    names = read.projects.map((p) => outName(p.name));
    // Each project's first read goes to a ring of its own; then all are put together by time. They are the picture.
    merge(r, read.projects.map((project) => watch(r, project)));
    r.sent = r.seq;
    r.dirty.clear();
    for (const [key, line] of keyed(r)) r.shown.set(key, JSON.stringify(line));
    r.timer = setInterval(() => tick(r), sessionMs);
    tick(r);
  }

  function close() {
    if (run === null) return;
    const r = run;
    run = null;
    clearInterval(r.timer);
    for (const w of r.watched.values()) w.follower.stop(false);
  }

  function picture() {
    if (run === null) return [];
    const r = run;
    // As of the last flush: what came since goes to every tab with the next one.
    const lines = r.ring.items.filter((item) => item.seq <= r.sent).map((item) => item.line);
    return [...[...r.shown.values()].map((json) => JSON.parse(json)), ...countLines(r), ...lines];
  }

  function hear(line) {
    const fits = (map, key) => map.size < MAX_TOLD || map.has(key);
    if (Object.hasOwn(line, 'project') && (line.project === null || typeof line.project === 'string') && fits(told.own, projectName(line.project))) {
      told.own.add(projectName(line.project));
    }
    if (isObject(line.secrets) && (line.secrets.project === null || typeof line.secrets.project === 'string') && fits(told.secrets, projectName(line.secrets.project))) {
      told.secrets.set(projectName(line.secrets.project), toldItems(line.secrets.items, true));
    }
    if (Object.hasOwn(line, 'remembered')) told.remembered = line.remembered === null ? null : toldItems(line.remembered, false);
    // A project of --all-projects that was left out: it is not this start's any more, so its word comes from its session
    // file, as for a project of another start.
    if (Object.hasOwn(line, 'ended') && (line.ended === null || typeof line.ended === 'string')) {
      told.own.delete(projectName(line.ended));
      told.secrets.delete(projectName(line.ended));
    }
    if (line.stopping === true) told.stopping = true;
    if (run !== null) soon(run);
  }

  // The project of a name of projects(), and its log file.
  const fileOf = (project) => logOf(project === PROJECT_DEFAULT ? null : project);

  function older(project, at) {
    return olderLines(fileOf(project), at, OLDER_LINES, (entry, place) => {
      const cells = cellsOf(entry, projectName(project), false);
      if (cells === null) return null;
      const line = logLine({
        project, at: placeText(place), ms: Date.parse(entry.ts), cells,
      });
      return { line, callId: typeof entry.callId === 'string' ? entry.callId : null, start: entry.event === 'call_start' };
    });
  }

  // The call of the entry at a place, as a line test of the rule test sends it to start (src/web/tester-route.js), or null
  // for an entry that is not a call of a known kind: the kind key, the target, the call as logged, and what the line
  // says: its decision, ruleAt and rulesVersion (null when it has none).
  function testLine(project, at) {
    const entry = entryAt(fileOf(project), at);
    if (entry === null || !(isCall(entry) || entry.event === 'call_start')) return null;
    // The line of an own kind says by its tool that it is one, whatever its label.
    const own = ownNameOfTool(entry.tool);
    const kind = own === null ? KINDS.find((one) => one.label === entry.kind) : { key: own, tool: { detailKey: 'command' } };
    const input = kind === undefined ? undefined : entry[kind.tool.detailKey];
    if (input === undefined || typeof entry.target !== 'string') return null;
    const text = (value) => (typeof value === 'string' ? value : null);
    return {
      kind: kind.key,
      name: entry.target,
      input,
      logged: { decision: entry.decision === 'allowed' ? 'allowed' : 'refused', ruleAt: text(entry.ruleAt), rulesVersion: text(entry.rulesVersion) },
    };
  }

  function record(project, at) {
    const entry = entryAt(fileOf(project), at);
    if (entry === null) return null;
    const shown = bare(entry);
    const cells = cellsOf(shown, projectName(project), true, true);
    if (cells === null) return null;
    // The rule as ksproxy log shows it: the text of a newer line comes from the rules history of the project.
    const rule = ruleShown(shown, ruleLookup(withProject(env, project)));
    return recordLine({
      project, at, cells, entry: rule === undefined ? shown : { ...shown, rule },
    });
  }

  // A target name is used once in an inventory file, so the label and the name give the kind.
  function kindOfLabel(project, label, name) {
    const watched = run?.watched.get(project === PROJECT_DEFAULT ? null : project);
    const key = keyOf(label, name);
    return (watched?.items.get(key) ?? watched?.live.get(key))?.kind;
  }

  return {
    open,
    close,
    told: hear,
    kindOfLabel,
    picture,
    projects: () => [...new Set([...names, ...[...told.own].map(outName)])],
    older,
    record,
    testLine,
  };
}
