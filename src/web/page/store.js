// What the page keeps of the stream: the last line of each kind, and the log rows. The lines come from src/web/state.js.
// New log lines do not go into the table at once: they wait, and release lets them in together at most once every
// FLUSH_MS, never while the table is held (the pointer, the focus or the scroll is in it) or paused. So the table
// stands still, and the button counts what waits. Until the picture of a new connection has come (goLive), every batch
// goes in at once.

export const FLUSH_MS = 2000;
// The most rows that the table keeps; older ones are read again when the reader goes to a page that is not held yet.
export const MAX_ROWS = 4000;

// A difference of the clocks of a day or more is no clock skew but a wrong value: it is not used.
export const MAX_SKEW_MS = 24 * 60 * 60 * 1000;

export const newStore = () => ({
  hello: { stopping: false },
  // The time of start minus the time of this page, in ms, from the hello of the connection: 0 until it comes.
  skew: 0,
  names: [],
  problem: false,
  projects: new Map(),
  targets: new Map(),
  forwards: new Map(),
  secrets: new Map(),
  remembered: null,
  listener: { on: false },
  paths: null,
  counts: new Map(),
  rows: [],
  // The width, in characters, of the Name column: the longest name the table has ever shown. It only grows, and only with
  // the rows that need it, so the columns beside it never move while the table is held.
  nameWidth: 4,
  // The lines that wait: log lines and unlog lines, in order; pending counts the log lines among them.
  waiting: [],
  pending: 0,
  paused: false,
  live: false,
  lastFlush: -Infinity,
  noOlder: new Set(),
  // The newest LIST line of each project: { ms, time }. It is kept when the line is taken, not when it reaches the table.
  lists: new Map(),
});

// The key of a target, of a port forward and of a log row.
export const targetKey = (project, kind, name) => `${project}\u0000${kind}\u0000${name}`;
export const forwardKey = (project, name) => `${project}\u0000${name}`;
export const rowKey = (line) => `${line.project} ${line.at}`;

// A line that waits. At most MAX_ROWS wait: while the table is held or paused the oldest are dropped (pending still counts).
function wait(store, line) {
  store.waiting.push(line);
  if (store.waiting.length > MAX_ROWS) store.waiting.shift();
}

// Remembers the newest LIST line of a project, which tells that an agent called list_targets.
function noteList(store, line) {
  const known = store.lists.get(line.project);
  if (line.status === 'LIST' && (known === undefined || line.ms >= known.ms)) store.lists.set(line.project, { ms: line.ms, time: line.time });
}

// Takes one line of the stream. A log line or an unlog line waits; every other line replaces the last of its kind.
export function apply(store, line, now = null) {
  switch (line.t) {
    case 'hello':
      store.hello = { stopping: line.stopping };
      if (now !== null && Number.isFinite(line.now) && Math.abs(line.now - now) < MAX_SKEW_MS) store.skew = line.now - now;
      break;
    case 'projects': store.names = line.names; store.problem = line.problem; break;
    case 'project': store.projects.set(line.project, line); break;
    case 'target': store.targets.set(targetKey(line.project, line.kind, line.name), line); break;
    case 'forward': store.forwards.set(forwardKey(line.project, line.name), line); break;
    case 'secrets': store.secrets.set(line.project, line); break;
    case 'remembered': store.remembered = line.items; break;
    case 'listener': store.listener = line; break;
    case 'paths': store.paths = { nodePath: line.node, binPath: line.bin }; break;
    case 'counts': store.counts.set(targetKey(line.project, line.kind, line.name), line); break;
    case 'log': wait(store, line); store.pending += 1; noteList(store, line); break;
    case 'unlog': wait(store, line); break;
    default: break;
  }
}

const hasTime = (row) => typeof row.ms === 'number' && Number.isFinite(row.ms);

// The newest first. A row whose ms is no finite number (a missing time, NaN, a text) goes after every row with a time. The sort
// is stable, so among the same time the row that stands first stays first (the one that came later, see flush). Never NaN.
export function byTime(a, b) {
  const [first, second] = [hasTime(a), hasTime(b)];
  if (first && second) return b.ms === a.ms ? 0 : (b.ms > a.ms ? 1 : -1);
  if (first !== second) return first ? -1 : 1;
  return 0;
}

// The Name column grows to the longest name of the lines that go in; it never shrinks.
function growName(store, lines) {
  store.nameWidth = Math.max(store.nameWidth, ...lines.map((line) => String(line.name).length));
}

// Lets everything that waits into the rows.
function flush(store, now) {
  const added = [];
  const known = new Set(store.rows.map(rowKey));
  for (const line of store.waiting) {
    const key = rowKey(line);
    if (line.t === 'log') {
      // The same row twice, as when the file of a project vanished and came back, stays once.
      if (!known.has(key)) {
        known.add(key);
        added.unshift(line);
      }
    } else {
      known.delete(key);
      const at = added.findIndex((one) => rowKey(one) === key);
      if (at === -1) store.rows = store.rows.filter((row) => rowKey(row) !== key);
      else added.splice(at, 1);
    }
  }
  store.rows = [...added, ...store.rows].sort(byTime).slice(0, MAX_ROWS);
  growName(store, added);
  store.waiting = [];
  store.pending = 0;
  store.lastFlush = store.live ? now : -Infinity;
}

// Lets the waiting lines in when it is time. held says that the pointer, the focus or the scroll is in the table.
// True when the rows changed.
export function release(store, now, held) {
  if (store.paused || held || store.waiting.length === 0 || now - store.lastFlush < FLUSH_MS) return false;
  flush(store, now);
  return true;
}

// How long until the waiting lines may go in, or null when nothing waits or the table is paused.
export function nextRelease(store, now) {
  if (store.paused || store.waiting.length === 0) return null;
  return Math.max(0, store.lastFlush + FLUSH_MS - now);
}

// The picture of the connection has come.
export function goLive(store) {
  store.live = true;
}

// The button of the table: while paused, or while lines wait, it resumes and lets them in; else it pauses.
export function toggle(store, now) {
  if (store.paused || store.pending > 0) {
    store.paused = false;
    flush(store, now);
  } else {
    store.paused = true;
  }
}

// Older lines of a project, read with Older: the ones not shown yet go into the rows; none new means no older ones.
export function addOlder(store, project, lines) {
  const known = new Set(store.rows.map(rowKey));
  const fresh = lines.filter((line) => {
    if (line.t !== 'log' || known.has(rowKey(line))) return false;
    known.add(rowKey(line));
    return true;
  });
  // The tab holds at most MAX_ROWS rows. Older lines fill what is left, the newest rows are never dropped, and when the tab is
  // full there are no older lines to read (the last page is page 40): next is off there.
  const room = MAX_ROWS - store.rows.length;
  const taken = fresh.sort(byTime).slice(0, Math.max(room, 0));
  if (taken.length === 0 || taken.length === room) store.noOlder.add(project);
  store.rows = [...store.rows, ...taken].sort(byTime);
  growName(store, taken);
}
