import { isObject } from '../inventory/checks.js';
import { KINDS } from '../kinds/index.js';

// The rule test of the page, on the side of the page process: POST /api/test of src/web/server.js gives each body to
// ask, which checks it, makes the one line that start takes, {test: {id, mode, project, kind, name, input, logged}},
// writes it to start through send, and gives the answer of start, {tested: {id, answer}}, which answer() takes. One test
// is with start at a time, at most QUEUE wait behind it, and at most PER_SECOND are taken in a second; more are busy.
// A test that has no answer within TIMEOUT_MS of its arrival is timeout; a late answer is dropped. ask never rejects:
// it gives { status, value }, value { ok: true, ... } as start built it, or { ok: false, code, error } with a fixed
// text.

export const TEST_LIMITS = Object.freeze({
  timeoutMs: 2000, queue: 4, perSecond: 5, inputChars: 1000,
});
// The fixed texts of the codes, and the status of each.
const ERRORS = {
  bad_request: ['the test is not valid', 400],
  too_large: ['the test is too large', 413],
  busy: ['a test is running; try again in a moment', 429],
  timeout: ['the test took too long', 503],
  unknown_target: ['no such target in this start', 404],
  closed: ['the target is not open', 409],
  unsupported: ['this test is not available for this target', 422],
};
export const STATUS_OF = Object.freeze(Object.fromEntries(Object.entries(ERRORS).map(([code, [, status]]) => [code, status])));
export const failed = (code) => ({ status: ERRORS[code][1], value: { ok: false, code, error: ERRORS[code][0] } });
const AT_RE = /^\d+:\d+:\d+$/;
const NAME_MAX = 200;
// The fields of each mode of a body.
const FIELDS = {
  try: ['mode', 'project', 'kind', 'name', 'input'],
  examples: ['mode', 'project', 'kind', 'name'],
  line: ['mode', 'project', 'at'],
};

const isName = (value) => typeof value === 'string' && value.length > 0 && value.length <= NAME_MAX;
const exactly = (value, keys) => Object.keys(value).length === keys.length && keys.every((key) => Object.hasOwn(value, key));

// The size of an input in characters: a text's length, the words of a list joined by spaces, an object as JSON.
const sizeOf = (input) => {
  if (typeof input === 'string') return input.length;
  if (Array.isArray(input)) return input.join(' ').length;
  return JSON.stringify(input).length;
};

// The kind key of the label that the page shows (ssh, kube, pg ...), or undefined.
const keyOfLabel = (label) => KINDS.find((kind) => kind.label === label)?.key;

// The message to start for a body, { message } without its id, or { code } of a body that is not a test.
// state.projects() gives the projects of the page, state.testLine(project, at) the call of a line of the log, and
// state.kindOfLabel(project, label, name) the kind of a target of an own kind.
export function messageOf(body, state, inputChars = TEST_LIMITS.inputChars) {
  if (!isObject(body) || !Object.hasOwn(FIELDS, body.mode) || !exactly(body, FIELDS[body.mode])) return { code: 'bad_request' };
  const { mode, project } = body;
  if (!isName(project)) return { code: 'bad_request' };
  if (!state.projects().includes(project)) return { code: 'unknown_target' };
  if (mode === 'line') {
    if (typeof body.at !== 'string' || !AT_RE.test(body.at)) return { code: 'bad_request' };
    const line = state.testLine(project, body.at);
    if (line === null) return { code: 'bad_request' };
    return {
      message: {
        mode, project, kind: line.kind, name: line.name, input: line.input, logged: line.logged,
      },
    };
  }
  if (!isName(body.name)) return { code: 'bad_request' };
  const kind = keyOfLabel(body.kind) ?? state.kindOfLabel?.(project, body.kind, body.name);
  if (kind === undefined) return { code: 'bad_request' };
  const input = mode === 'try' ? body.input : null;
  if (mode === 'try') {
    const typed = typeof input === 'string' || isObject(input) || (Array.isArray(input) && input.every((one) => typeof one === 'string'));
    if (!typed) return { code: 'bad_request' };
    if (sizeOf(input) > inputChars) return { code: 'too_large' };
  }
  return {
    message: {
      mode, project, kind, name: body.name, input, logged: null,
    },
  };
}

// The asker of the page process. send(line) writes one line to start.
export function makeTestAsker({
  send, state, limits = TEST_LIMITS, now = Date.now, setTimer = setTimeout, clearTimer = clearTimeout,
}) {
  const limit = { ...TEST_LIMITS, ...limits };
  let inFlight = null;
  const waiting = [];
  const taken = [];
  let nextId = 0;

  function dispatch(job) {
    inFlight = job;
    nextId += 1;
    job.id = nextId;
    try {
      send({ test: { id: job.id, ...job.message } });
    } catch {
      // the answer does not come: the test times out
    }
  }

  function finish(job, result) {
    if (job.done) return;
    job.done = true;
    clearTimer(job.timer);
    const at = waiting.indexOf(job);
    if (at !== -1) waiting.splice(at, 1);
    if (inFlight === job) {
      inFlight = null;
      // A waiting test whose time is up is not sent: start would decide it for nothing.
      for (const late of waiting.filter((one) => now() >= one.deadline)) finish(late, failed('timeout'));
      const next = waiting.shift();
      if (next !== undefined) dispatch(next);
    }
    job.resolve(result);
  }

  function ask(body) {
    let built;
    try {
      built = messageOf(body, state, limit.inputChars);
    } catch {
      built = { code: 'bad_request' };
    }
    if (built.code !== undefined) return Promise.resolve(failed(built.code));
    const at = now();
    while (taken.length > 0 && at - taken[0] >= 1000) taken.shift();
    if (taken.length >= limit.perSecond || (inFlight !== null && waiting.length >= limit.queue)) return Promise.resolve(failed('busy'));
    taken.push(at);
    return new Promise((resolve) => {
      const job = {
        message: built.message, resolve, done: false, id: null, timer: null, deadline: at + limit.timeoutMs,
      };
      job.timer = setTimer(() => finish(job, failed('timeout')), limit.timeoutMs);
      if (inFlight === null) dispatch(job);
      else waiting.push(job);
    });
  }

  // An answer of start: only the one of the test that is with start, and only an object with ok.
  function answer(tested) {
    if (!isObject(tested) || inFlight === null || tested.id !== inFlight.id) return;
    const value = tested.answer;
    if (!isObject(value) || typeof value.ok !== 'boolean') {
      finish(inFlight, failed('unsupported'));
      return;
    }
    if (value.ok) {
      finish(inFlight, { status: 200, value });
      return;
    }
    finish(inFlight, Object.hasOwn(ERRORS, value.code) ? failed(value.code) : failed('unsupported'));
  }

  return { ask, answer };
}
