import fs from 'node:fs';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { GO_BACK } from '../src/interactive/screen.js';
import { interactive } from '../src/interactive/index.js';
import { main } from '../src/cli.js';
import { makeGrid, fakeInput, listeners } from './screen-grid.js';
import { waitFor } from './start-helpers.js';

// The screen of ksproxy --interactive in this process, on the model terminal of test/screen-grid.js: one grid takes
// stdout and stderr, as one terminal shows both, and a fake terminal input gives the keys. Not a test file.

export const DOWN = '\u001b[B';
export const ENTER = '\r';
export const CTRL_C = '\u0003';

// A process for the screen: its signals and errors are events that a test emits; its streams are the grid and the input.
export function screenProcess({ columns = 100, rows = 20 } = {}) {
  const grid = makeGrid({ columns, rows });
  const input = fakeInput();
  const proc = new EventEmitter();
  proc.stdin = input;
  proc.stdout = grid;
  proc.stderr = grid;
  proc.pid = process.pid;
  proc.execPath = process.execPath;
  return {
    grid, input, proc, before: listeners(input, grid, proc),
  };
}

const opened = new Set();

// The screen opened by main with ksproxy --interactive and env, or by interactive itself with host: the run, with done,
// the exit code. TERM is never dumb there.
export function openScreen(env, { size, host = {}, viaMain = false } = {}) {
  const t = screenProcess(size);
  const full = {
    process: t.proc, refreshMs: 100, followMs: 50, ...host,
  };
  const terminalEnv = { ...env, TERM: 'xterm' };
  t.done = viaMain ? main(['--interactive'], terminalEnv, full) : interactive(terminalEnv, full);
  t.code = null;
  t.done.then((code) => { t.code = code; }, () => {});
  opened.add(t);
  return t;
}

// Every screen that a failed test left open ends as at a kill, so that its starts stop and the process can end.
export async function closeScreens() {
  const left = [...opened].filter((t) => t.code === null);
  for (const t of left) t.proc.emit('SIGTERM');
  await Promise.all(left.map((t) => t.done.catch(() => {})));
  opened.clear();
}

// The rows of the full screen, as one text.
export const shown = (t) => t.grid.screenRows('alternate').join('\n');

// The text of a wait that timed out, made when it is shown: what the screen shows then.
export const later = (fn) => ({ toString: fn });

// Waits until the full screen shows text.
export async function showing(t, text, ms = 20000) {
  await waitFor(() => t.grid.alternate && shown(t).includes(text), ms, later(() => `the screen to show ${JSON.stringify(text)}:\n${shown(t)}`));
}

// The number of times the normal screen shows text.
export const timesOnNormal = (t, text) => t.grid.normalText().split(text).length - 1;

// Waits until the normal screen shows text, nth times.
export async function onNormal(t, text, ms = 20000, nth = 1) {
  await waitFor(() => timesOnNormal(t, text) >= nth, ms, later(() => `the normal screen to show ${JSON.stringify(text)} ${nth} times:\n${t.grid.normalText()}`));
}

export function type(t, keys) {
  t.input.write(keys);
}

// Enter at the wait for Enter, the nth wait, and the full screen again.
export async function goBack(t, nth = 1) {
  await onNormal(t, GO_BACK, 30000, nth);
  await waitFor(() => !t.input.isPaused() && t.input.isRaw, 10000, 'the wait for Enter to read');
  type(t, ENTER);
  await waitFor(() => t.grid.alternate, 10000, 'the full screen');
}

export const HOME = '\u001b[H';

// The row of the screen that starts with name in the list of projects, chosen with home, then j: each key is waited
// for, so that no key of the test runs ahead of the screen.
export async function choose(t, name) {
  const rows = () => t.grid.screenRows('alternate');
  const pointed = () => rows().find((line) => line.startsWith('>')) ?? '';
  const isName = (line) => line.slice(1).trimStart().startsWith(`${name} `);
  await waitFor(() => t.grid.alternate && rows().some(isName), 20000, later(() => `the row of ${name}:\n${shown(t)}`));
  type(t, HOME);
  // The first row of the list is the third of the screen, below the title and the heads of the columns.
  await waitFor(() => rows()[2].startsWith('>'), 10000, later(() => `the first row:\n${shown(t)}`));
  for (let i = 0; i < 50 && !isName(pointed()); i += 1) {
    const before = pointed();
    type(t, 'j');
    // eslint-disable-next-line no-await-in-loop
    await waitFor(() => pointed() !== before, 10000, later(() => `the next row:\n${shown(t)}`));
  }
  if (!isName(pointed())) throw new Error(`no row of ${name}:\n${shown(t)}`);
}

// The picker of start on the normal screen: every target, then enter.
export async function pickAll(t, nth = 1) {
  await onNormal(t, 'targets?', 30000, nth);
  await waitFor(() => t.input.isRaw && !t.input.isPaused(), 10000, 'the picker to read');
  type(t, `a${ENTER}`);
}

// Writes an inventory for project (null for the default) in the config folder of env.
export function writeProject(env, project, inventory) {
  const file = project === null ? path.join(env.KSPROXY_CONFIG_DIR, 'inventory.json')
    : path.join(env.KSPROXY_CONFIG_DIR, 'projects', `${project}.json`);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify(inventory));
}

export { GO_BACK };
