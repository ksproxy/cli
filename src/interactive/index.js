import { logOptionsFor } from '../audit.js';
import { checkAccess } from '../inventory-access.js';
import { withProject } from '../paths.js';
import { everyCredential, projectNames } from '../projects.js';
import { ruleLookup } from '../rules-history.js';
import { withoutVariables } from '../start.js';
import { nameOf } from '../start-many.js';
import {
  STOP_ELSEWHERE, quitQuestion, readyGate, runDoctor, runReconnect, screenStore, startProject, talkers,
} from './actions.js';
import {
  WORDS, followLogs, readProjects, sessionView,
} from './data.js';
import { makeScreen } from './screen.js';
import { makeShared } from './terminals.js';
import {
  fits, initialState, putData, reduce, view,
} from './views.js';

// ksproxy --interactive: the main loop of the screen. It joins the screen (screen.js), the data (data.js), the views
// (views.js) and the actions (actions.js). See the section of this file in docs/LOGIC.md.

export const NEEDS_TERMINAL = '--interactive needs a terminal';
export const NOTHING_AFTER = '--interactive takes nothing after it: run ksproxy --interactive';
// How often the states of the projects are read again, and how many lines a session said are kept for each project.
export const REFRESH_MS = 2000;
export const KEPT_SAID = 200;
// The reason of a stop on the screen, as start writes it in its CLOSING line.
export const STOPPED_HERE = 'stopped on the screen';
// The question of s on a project that may be opening in another terminal: its start has not written its session yet,
// so start itself would not refuse a second one.
export const openingQuestion = (name) => `${name} may be opening in another terminal. Start it here too? y/n`;
// The words of a project that runs, or may run, in another terminal: the screen does not stop it.
const ELSEWHERE = new Set([WORDS.elsewhere, WORDS.noRequests, WORDS.closing, WORDS.opening]);
// The reasons that the screen ends with on its own (onEnd of src/interactive/screen.js). Any other value is an error.
const SCREEN_ENDS = new Set(['SIGTERM', 'SIGHUP', 'input ended']);

// The screen opens only in a real terminal: stdin, stdout and stderr each a terminal, stdin with raw mode, and a TERM
// that is not dumb.
export function canOpen({ stdin, stdout, stderr }, env) {
  return stdin?.isTTY === true && typeof stdin.setRawMode === 'function' && stdout?.isTTY === true
    && stderr?.isTTY === true && env.TERM !== 'dumb';
}

// env is the root env, without a project. host: process, the process of the screen (the real one by default); clock,
// for the screen; refreshMs, followMs and controlWaitMs, the paces of the data; keptSaid, KEPT_SAID; spawn, for doctor;
// openBrowser, tlsModule and limits, for each start and reconnect. The exit code: 1 for an error of the screen or a project of the
// screen that ended with 1 at the quit, else 0.
export async function interactive(env, host = {}) {
  const real = host.process ?? process;
  if (!canOpen(real, env)) {
    real.stderr.write(`${NEEDS_TERMINAL}\n`);
    return 1;
  }
  // Who can change the inventory files, before the screen opens: it shows them and starts what they name.
  const access = checkAccess(projectNames(env).names, env, host.access);
  if (access.refusal !== null) {
    for (const line of access.refusal) real.stderr.write(`${line}\n`);
    return 1;
  }
  const screen = makeScreen({
    input: real.stdin, output: real.stderr, process: real, clock: host.clock,
  });
  const shared = makeShared({
    screen, input: real.stdin, output: real.stderr, process: real,
  });
  const { color } = logOptionsFor(real.stderr, env);
  // The text of the rule of a call line comes from the rules history of its project.
  const rulesOf = (project) => ruleLookup(withProject(env, project));
  const refreshMs = host.refreshMs ?? REFRESH_MS;
  const keptSaid = host.keptSaid ?? KEPT_SAID;
  const hooks = { openBrowser: host.openBrowser, tlsModule: host.tlsModule, limits: host.limits };

  // The credential variables of every valid inventory file seen so far: no command and no keychain program gets them.
  const credentials = new Set();
  const allCredentials = () => {
    for (const name of everyCredential(env)) credentials.add(name);
    return [...credentials];
  };
  const store = screenStore(() => withoutVariables(env, allCredentials()));
  const gate = readyGate();
  const talking = talkers();
  // The starts of the screen that have not ended, by project (null: the default).
  const own = new Map();
  const said = new Map();
  // What runs aside now, for a Ctrl-C: { interrupt } of a start before it is ready, doctor or a reconnect.
  let current = null;
  // The question on the message line: what yes does, whether a Ctrl-C counts as yes, and shown, the number of the first
  // draw that shows it at the size of the window now (null until then). A key answers it only once the terminal shows
  // that draw.
  let pending = null;
  // s reads the session of its project afresh: the keys that come meanwhile are dropped, as those after a key that
  // steps aside are.
  let checking = false;
  // The promises of the actions, waited for at the end.
  const actions = new Set();

  let state = initialState();
  let projects = readProjects(env);
  let views = new Map();
  let follow = null;
  let entriesDirty = true;
  let drawSoon = false;
  let refreshing = null;
  let again = false;
  let timer = null;

  // The end: finished settles once finish ran; failure is the first error of the screen, which may be any value, once
  // failed is true.
  let finishedNow;
  const finished = new Promise((resolve) => { finishedNow = resolve; });
  let closed = false;
  let failed = false;
  let failure;
  let stopping = [];

  const relayed = (name) => (...args) => {
    for (const run of own.values()) run.wrapper.emit(name, ...args);
  };
  // After the screen closed, a Ctrl-C, a kill or a closed terminal goes to every start that has not ended yet.
  const late = ['SIGINT', 'SIGTERM', 'SIGHUP'].map((name) => [name, relayed(name)]);
  // A crash closes the screen first, so that what each start says of it is shown.
  const fatal = (err) => {
    fail(err);
    relayed('uncaughtException')(err);
  };
  const outErrors = [['stdout', (err) => {
    for (const run of own.values()) run.wrapper.stdout.fail(err);
  }], ['stderr', (err) => {
    for (const run of own.values()) run.wrapper.stderr.fail(err);
  }]];

  // reason: quit, Ctrl-C, SIGTERM, SIGHUP or input ended; error is true when reason is an error, of any value.
  function finish(reason, error = false) {
    if (closed) return;
    closed = true;
    pending = null;
    if (timer !== null) clearInterval(timer);
    follow?.stop();
    screen.close();
    shared.terminal.stop();
    // doctor and a reconnect end with the screen; a start before it is ready is stopped below with the others.
    if (current !== null && current.start !== true) current.interrupt();
    for (const [name, fn] of late) real.on(name, fn);
    stopping = [...own.values()];
    for (const run of stopping) {
      run.thin.stop();
      run.picker.emit('SIGHUP');
      if (error) run.stop(`error: ${reason?.message ?? reason}`);
      else if (reason === 'SIGTERM') run.wrapper.emit('SIGTERM');
      else if (reason === 'SIGHUP' || reason === 'input ended') run.wrapper.emit('SIGHUP');
      else run.stop(reason);
    }
    finishedNow();
  }

  function fail(err) {
    if (!failed) {
      failed = true;
      failure = err;
    }
    finish(err, true);
  }

  // The screen of the state now, drawn at most once a turn of the event loop however often the data changed.
  // A question is shown by the first draw of a size that shows the message line, after the last new size.
  const render = () => {
    drawSoon = false;
    if (closed) return;
    if (entriesDirty) {
      entriesDirty = false;
      state = putData(state, { entries: follow.all() });
    }
    const { size } = screen;
    const number = screen.draw(view(state, { ...size, color, rulesOf }));
    if (pending !== null && pending.shown === null && fits(size)) pending.shown = number;
  };
  const changed = () => {
    if (drawSoon || closed) return;
    drawSoon = true;
    setImmediate(render);
  };
  const say = (text) => {
    state = putData(state, { message: text });
    changed();
  };
  // A question on the message line, and what yes does (answer: yes, and ctrlC when a Ctrl-C counts as yes). The rest of
  // the read that asked it is dropped: no key typed before the question was seen answers it.
  const ask = (question, answer) => {
    pending = { ...answer, shown: null };
    screen.dropRead();
    say(question);
  };
  const track = (promise) => {
    const going = promise.catch(fail);
    actions.add(going);
    going.then(() => actions.delete(going));
  };

  // A line a session said and did not log, or a line of a start while the screen was full: the last KEPT_SAID of each
  // project are kept, for the Log screen.
  const keep = (item) => {
    const list = said.get(item.project) ?? [];
    said.set(item.project, list);
    list.push(item);
    if (list.length > keptSaid) list.shift();
    state = putData(state, { said: [...said.values()].flat().sort((a, b) => a.time - b.time) });
    changed();
  };

  // One round of the data: the projects, a follower for each new one, and the state of each. Rounds never overlap: a
  // round asked while one runs comes right after it.
  async function round() {
    do {
      again = false;
      projects = readProjects(env, projects);
      for (const project of projects.projects) follow.add(project);
      const here = new Set(own.keys());
      const found = await Promise.all(projects.projects.map((project) => sessionView(env, project, {
        here, last: views.get(project.name) ?? null, waitMs: host.controlWaitMs,
      })));
      views = new Map(found.map((v) => [v.project, v]));
      if (closed) return;
      state = putData(state, { projects: projects.projects, problem: projects.problem, sessions: found });
      changed();
    } while (again);
  }
  const refresh = () => {
    if (closed) return;
    if (refreshing !== null) {
      again = true;
      return;
    }
    refreshing = round().catch(fail).finally(() => { refreshing = null; });
  };

  // The actions.
  function startHere(project) {
    const run = startProject(project, {
      env, real, screen, shared, store, gate, credentials: allCredentials, keep, talking, hooks,
    });
    own.set(project, run);
    run.done.then(() => {
      own.delete(project);
      refresh();
    });
    current = { interrupt: () => run.wrapper.emit('SIGINT'), start: true };
    track(screen.aside(() => talking.during(project, () => run.opened)).finally(() => {
      current = null;
      refresh();
    }));
    refresh();
  }

  // The word of the last round may be up to REFRESH_MS old: another start of the project may have written its OPENING
  // line since. So the session of this one project is read again first, as a round reads it.
  async function startOne(project) {
    const name = nameOf(project);
    if (own.has(project)) {
      say(`${name} runs here already.`);
      return;
    }
    checking = true;
    const view = await sessionView(env, state.projects.find((p) => p.name === project), {
      here: new Set(own.keys()), last: views.get(project), waitMs: host.controlWaitMs,
    });
    checking = false;
    if (closed) return;
    if (view.word !== WORDS.opening) {
      startHere(project);
      return;
    }
    ask(openingQuestion(name), { yes: () => startHere(project) });
  }

  function stopOne(project) {
    const name = nameOf(project);
    const run = own.get(project);
    if (run === undefined) {
      say(ELSEWHERE.has(state.sessions.get(name)?.word) ? STOP_ELSEWHERE : `${name} is not running.`);
      return;
    }
    ask(`Stop ${name}? y/n`, {
      yes: () => {
        run.stopping = true;
        run.stop(STOPPED_HERE);
        refresh();
      },
    });
  }

  // doctor and a reconnect run aside, one at a time, as the keys are not read meanwhile. A reconnect is one of its
  // project: the lines of that project show meanwhile, those of the others wait.
  function aside(begin, project) {
    const going = () => {
      current = begin();
      return current.done;
    };
    track(screen.aside(() => (project === undefined ? going() : talking.during(project, going))).finally(() => {
      current = null;
      refresh();
    }));
  }

  function doctorOf(project) {
    const release = gate.hold();
    aside(() => {
      const run = runDoctor(project, {
        env, execPath: real.execPath, spawn: host.spawn, say: (text) => real.stderr.write(`${text}\n`),
      });
      run.done.then(release);
      return run;
    });
  }

  function reconnectOne({ project, target }) {
    ask(`Reconnect ${target} of ${nameOf(project)}? This ends its running calls. y/n`, {
      yes: () => aside(() => runReconnect({ project, target }, {
        env,
        out: (text) => real.stdout.write(`${text}\n`),
        err: (text) => real.stderr.write(`${text}\n`),
        openBrowser: host.openBrowser,
        quietLogin: own.has(project),
      }), project),
    });
  }

  // The question names the projects of the screen that still run: not one that x stops already.
  function quit(key) {
    const running = [...own.values()].filter((run) => run.stopping !== true);
    if (running.length === 0) {
      finish('quit');
      return;
    }
    ask(quitQuestion(running.map((run) => run.name)), { yes: () => finish(key === 'ctrl-c' ? 'Ctrl-C' : 'quit'), ctrlC: true });
  }

  const ACTIONS = {
    start: ({ project }) => track(startOne(project)),
    stop: ({ project }) => stopOne(project),
    doctor: ({ project }) => doctorOf(project),
    reconnect: reconnectOne,
    quit: ({ key }) => quit(key),
  };

  // A key: the answer to the question on the message line (y yes, also Ctrl-C for a quit; any other key no), once the
  // terminal shows it, else what reduce makes of it. A key that comes before the question is shown is dropped.
  function onKey(key) {
    if (checking) return;
    if (pending !== null) {
      if (pending.shown === null || screen.painted < pending.shown) return;
      const { yes, ctrlC } = pending;
      pending = null;
      say(null);
      if (key === 'y' || key === 'Y' || (ctrlC === true && key === 'ctrl-c')) yes();
      return;
    }
    const next = reduce(state, key);
    state = next.state;
    changed();
    if (next.action !== null) ACTIONS[next.action.type](next.action);
  }

  // A SIGINT: on the full screen a Ctrl-C key; aside it goes to what runs there, and is dropped when nothing does.
  function onSignal() {
    if (screen.state === 'full') onKey('ctrl-c');
    else current?.interrupt();
  }

  real.on('uncaughtException', fatal);
  real.on('unhandledRejection', fatal);
  try {
    screen.open({
      onKey,
      onSignal,
      // A new size: a question counts as not shown until a draw at this size shows it, as the window may hide it now, or
      // be too small for it.
      onResize: (size) => {
        state = putData(state, { size });
        if (pending !== null) pending.shown = null;
        changed();
      },
      onEnd: (reason) => (SCREEN_ENDS.has(reason) ? finish(reason) : fail(reason)),
    });
    // After the screen's own listener: an error of its output closes it first.
    for (const [name, fn] of outErrors) real[name].on('error', fn);
    follow = followLogs(projects.projects, () => {
      entriesDirty = true;
      changed();
    }, { intervalMs: host.followMs, onError: fail });
    state = putData(state, { projects: projects.projects, problem: projects.problem, size: screen.size });
    render();
    // The first paint may find the terminal gone, and the screen ended then: no timer is left behind.
    if (!closed) {
      timer = setInterval(refresh, refreshMs);
      refresh();
    }
  } catch (err) {
    fail(err);
  }

  await finished;
  const codes = await Promise.all(stopping.map((run) => run.done));
  await Promise.all([...actions, refreshing]);
  for (const [name, fn] of late) real.off(name, fn);
  real.off('uncaughtException', fatal);
  real.off('unhandledRejection', fatal);
  for (const [name, fn] of outErrors) real[name].off('error', fn);
  if (failed) {
    try {
      real.stderr.write(`ksproxy: ${failure?.message ?? failure}\n`);
    } catch {
      // the terminal is gone
    }
  }
  return failed || codes.some((code) => code !== 0) ? 1 : 0;
}
