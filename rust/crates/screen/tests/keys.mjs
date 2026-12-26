// Drives the controller of the screen of the Node version for src/tests/beside.rs: one JSON line for each step on the
// input, one with the rows as they are drawn then on the output. The earlier rows of the key h are those of the Node
// version, so that they are the same on both sides.
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import readline from 'node:readline';
import { auditLogPath, logDir, withProject } from '../../../../src/inventory/paths.js';
import { earlierRows } from '../../../../src/start/screen/history.js';
import { makeScreen } from '../../../../src/start/screen/index.js';

const stream = () => ({
  isTTY: true, write: () => true, on() {}, off() {},
});

let world;

function start(step) {
  const proc = Object.assign(new EventEmitter(), { stdout: stream(), stderr: stream(), stdin: { isTTY: false } });
  let time = step.began;
  const timers = [];
  const clock = {
    now: () => time,
    pass(ms) { time += ms; },
    setTimeout: (fn) => { timers.push(fn); return fn; },
    clearTimeout: (timer) => { const at = timers.indexOf(timer); if (at !== -1) timers.splice(at, 1); },
    flush() { while (timers.length > 0) timers.shift()(); },
  };
  const term = {
    size: { columns: step.columns, rows: step.rows },
    lines: [],
    handlers: null,
    open(handlers) { this.handlers = handlers; },
    draw(lines) { this.lines = lines; },
    close() {},
  };
  const screen = makeScreen({
    process: proc, env: step.env, label: step.label, several: step.several, serves: step.serves, verbose: step.verbose, term, clock, makeTerminal: () => null,
  });
  screen.targets(step.chosen);
  for (const { project, entries } of step.logs) {
    const env = withProject(step.env, project);
    fs.mkdirSync(logDir(env), { recursive: true });
    fs.writeFileSync(auditLogPath(env), entries.map((entry) => `${JSON.stringify(entry)}\n`).join(''));
  }
  world = {
    proc, clock, term, screen, step, registered: new Map(),
  };
}

function register({ project, rule }) {
  const info = {
    project,
    ruleText: () => rule,
    item: () => null,
    vault: { write: () => Promise.resolve({}) },
    reconnect: (name, send) => {
      send({ line: `ssh ${name} UP` });
      send({ error: 'WARN slow' });
      send({ wait: true });
      return Promise.resolve();
    },
  };
  world.registered.set(project, info);
  world.screen.register(info);
}

function apply(step) {
  const { screen, term, clock } = world;
  if (step.op === 'register') register(step);
  else if (step.op === 'open') screen.open();
  else if (step.op === 'record') screen.rows.record(step.info);
  else if (step.op === 'text' && step.whole) screen.rows.text(step.name, step.text);
  else if (step.op === 'text') screen.rows.stream(step.name).write(step.text);
  else if (step.op === 'started') screen.rows.started('stdout', step.row);
  else if (step.op === 'take') {
    const slot = screen.rows.take(step.callId);
    if (slot !== null) {
      screen.rows.record({ ...step.info, id: slot.id });
      slot.replace(step.text);
    }
  } else if (step.op === 'key') term.handlers?.onKey(step.key);
  else if (step.op === 'resize') term.size = { columns: step.columns, rows: step.rows };
  else if (step.op === 'pass') clock.pass(step.ms);
  else if (step.op === 'connect') screen.connect(step.part);
  else if (step.op === 'ask') screen.terminal.ask(step.prompt);
  else if (step.op === 'say') screen.say(step.text);
}

// One drawing for each step, as src/tests/beside.rs draws once.
async function draw() {
  const { term, clock } = world;
  await new Promise((resolve) => { setImmediate(resolve); });
  term.handlers?.onResize();
  clock.flush();
}

for await (const line of readline.createInterface({ input: process.stdin })) {
  const step = JSON.parse(line);
  const reply = {};
  if (step.op === 'new') start(step);
  else {
    const { s } = world.screen.state;
    const before = s.history !== null;
    apply(step);
    reply.shows = !before && s.history !== null;
    if (reply.shows) {
      const {
        env, began, several, verbose,
      } = world.step;
      reply.earlier = earlierRows({
        env, projects: [...world.registered.values()], before: began, several, verbose, color: s.color,
      }).map(({ line: text, entry, project }) => ({ line: text, entry, project }));
    }
    await draw();
    reply.lines = world.term.lines;
  }
  process.stdout.write(`${JSON.stringify(reply)}\n`);
}
