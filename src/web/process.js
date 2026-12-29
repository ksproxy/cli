import childProcess from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { configDir, rootStateDir, vaultDir } from '../inventory/paths.js';
import { isInside, realish } from '../kinds/local/folder.js';
import { IN_PROGRAM, PART_VARIABLE } from '../cli/self.js';
import { sayText } from '../texts/say.js';

// ksproxy start --view: the page runs in a process of its own, which start begins and ends. Nothing here may hold up,
// end or outlive start: no error of the page becomes an error of start, nothing waits for the page but the one wait
// for its address, and the page is ended with SIGKILL. The texts of a failure hold no path, host or stack.

// The folder of ksproxy's code: the one that holds src and package.json.
export const CODE_DIR = fileURLToPath(new URL('../..', import.meta.url));
// How long start waits for the address of the page.
export const READY_MS = 5000;
// More than this many bytes waiting for the page on its standard input: the page is ended.
export const MAX_WAITING = 64 * 1024;
// A line between start and the page is at most this long; a longer one is dropped.
export const MAX_LINE = 64 * 1024;
// The only variables the page gets.
export const PAGE_ENV = ['HOME', 'KSPROXY_CONFIG_DIR', 'XDG_CONFIG_HOME', 'KSPROXY_STATE_DIR', 'TZ'];

const KEY_RE = /^[0-9a-f]{64}$/;
// Node takes no escape for these in a permission flag: a star is a wildcard anywhere, and a comma once split the list.
const UNSAFE_RE = /[,*]/;

export const REASONS = Object.freeze({
  noSwitch: sayText('pageNoSwitch'),
  unsafeName: sayText('pageUnsafeName'),
  store: sayText('pageStoreReadable'),
  noCode: sayText('pageNoCode'),
  noStart: sayText('pageNoProcess'),
  ended: sayText('pageProcessStopped'),
  stopped: sayText('pageStopAsked'),
});

// A function that takes text as it comes and calls onLine for each whole line of at most max characters. A longer
// line is dropped whole, also its part after the limit.
export function lineSplitter(onLine, max = MAX_LINE) {
  let rest = '';
  let skipping = false;
  return (chunk) => {
    const parts = (rest + chunk).split('\n');
    rest = parts.pop();
    for (const part of parts) {
      if (skipping) skipping = false;
      else if (part.length <= max) onLine(part);
    }
    if (rest.length > max) {
      rest = '';
      skipping = true;
    }
  };
}

// The object of one line, or null when it is not JSON or not a plain object.
export function parseLine(text) {
  try {
    const value = JSON.parse(text);
    return value !== null && typeof value === 'object' && !Array.isArray(value) ? value : null;
  } catch {
    return null;
  }
}

// The environment of the page: only the names of PAGE_ENV that are set.
export function pageEnv(env) {
  const out = {};
  for (const name of PAGE_ENV) {
    if (typeof env[name] === 'string') out[name] = env[name];
  }
  return out;
}

// The options of the spawn: a process group of its own, so that Ctrl-C to the terminal does not end it first; standard
// error ignored, since Node prints stack and paths there. extra is added to the environment.
export function spawnOptions(env, extra = {}) {
  return { detached: true, stdio: ['pipe', 'pipe', 'ignore'], env: { ...pageEnv(env), ...extra } };
}

// The flags as a value of NODE_OPTIONS: each in double quotes, in which Node reads a backslash before a sign as that
// sign, so that a folder name with a space, a quote or a backslash stays one value.
export function nodeOptions(flags) {
  return flags.map((flag) => `"${flag.replace(/["\\]/g, '\\$&')}"`).join(' ');
}

// The flags of Node that the program accepts, as this Node lists them: --allow-net is there when this Node has it, not
// by the number of its version.
export function nodeFlags(proc = process) {
  return new Set(proc.allowedNodeEnvironmentFlags);
}

// The permission flags of the page, from the real code folder and the folders of env: { flags } or { error }. allowed
// is the set of flags this Node takes. Each folder is given as DIR/*, which also covers a folder made later; the
// inventory is inventory.json and projects only. The store's folder must not lie inside one of them, nor they in it.
// codeDir null: a program file, whose code and page files are in the program itself.
export function permissionFlags({ env, codeDir, allowed }) {
  if (!allowed.has('--permission')) return { error: REASONS.noSwitch };
  const config = path.resolve(configDir(env));
  const root = path.resolve(rootStateDir(env));
  const code = (name) => (codeDir === null ? [] : [path.join(codeDir, name)]);
  const dirs = [...code('src'), path.join(config, 'projects'),
    ...['session', 'logs', 'p', 'listen'].map((name) => path.join(root, name))];
  const files = [...code('package.json'), path.join(config, 'inventory.json')];
  if ([...dirs, ...files].some((p) => UNSAFE_RE.test(p))) return { error: REASONS.unsafeName };
  const spell = (p) => [p, realish(p)].filter(Boolean);
  const store = spell(path.resolve(vaultDir(env)));
  const near = (p, isDir) => spell(p).some((one) => store.some((s) => isInside(one, s) || (isDir && isInside(s, one))));
  if (dirs.some((dir) => near(dir, true)) || files.some((file) => near(file, false))) return { error: REASONS.store };
  const flags = ['--permission', ...dirs.map((dir) => `--allow-fs-read=${dir}/*`),
    ...files.map((file) => `--allow-fs-read=${file}`)];
  if (allowed.has('--allow-net')) flags.push('--allow-net');
  return { flags };
}

// Starts the page process. Gives a promise that is never rejected: { address, send, close } once the page told its
// address, else { failed: REASON }. send(object) writes one line and never waits; close() ends the page with SIGKILL
// and never waits. onLine gets each object that the page writes after its address; onEnd is called once when the page
// ends by itself after its address, not after close(). Both are first called after the promise is resolved, and a throw
// of either is ignored. signal, an AbortSignal, ends the wait for the address at once with { failed: REASONS.stopped }.
export function openPage({
  env = process.env, spawn = childProcess.spawn, kill = process.kill, onLine = () => {}, onEnd = () => {},
  setPriority = os.setPriority, codeDir = CODE_DIR, allowed = nodeFlags(), readyMs = READY_MS, signal,
  inProgram = IN_PROGRAM,
} = {}) {
  return new Promise((resolve) => {
    let real = null;
    try {
      if (!inProgram) real = fs.realpathSync(codeDir);
    } catch {
      resolve({ failed: REASONS.noCode });
      return;
    }
    const permission = permissionFlags({ env, codeDir: real, allowed });
    if (permission.error) {
      resolve({ failed: permission.error });
      return;
    }
    // A program file takes no flag of Node as a word and has no script: it starts itself, with the part of the page and
    // the flags in its environment. --disable-sigusr1 is inside it.
    const flags = ['--max-old-space-size=64', ...permission.flags];
    const args = inProgram ? [] : ['--disable-sigusr1', ...flags, path.join(real, 'src', 'web', 'main.js')];
    const extra = inProgram ? { [PART_VARIABLE]: 'page', NODE_OPTIONS: nodeOptions(flags) } : {};
    let child;
    try {
      child = spawn(process.execPath, args, spawnOptions(env, extra));
    } catch {
      resolve({ failed: REASONS.noStart });
      return;
    }
    let settled = false;
    // closed: no more traffic; asked: close() was called, by start or by a limit here.
    let closed = false;
    let asked = false;
    // Lines that come before the promise is resolved wait, so that onLine can use the page it got.
    let open = false;
    const held = [];
    let endHeld = false;
    let timer = null;

    // A throw of start's callbacks is not ours to raise in the middle of a stream event.
    function safely(fn, value) {
      try {
        fn(value);
      } catch {
        // ignored
      }
    }

    // The page is ended: once, never waited for. A process that has ended is not signalled: its pid may be another's.
    function close() {
      if (asked) return;
      asked = true;
      closed = true;
      clearTimeout(timer);
      if (child.exitCode === null && child.signalCode === null && Number.isInteger(child.pid)) {
        try {
          kill(child.pid, 'SIGKILL');
        } catch {
          // gone already
        }
      }
      child.stdin.destroy();
      child.stdout.destroy();
    }

    function fail(reason) {
      if (settled) return;
      settled = true;
      try {
        close();
      } catch {
        // a stand-in whose streams cannot be destroyed
      }
      resolve({ failed: reason });
    }

    function send(line) {
      if (closed) return;
      let text;
      try {
        text = JSON.stringify(line);
      } catch {
        return;
      }
      if (typeof text !== 'string' || text.length > MAX_LINE) return;
      child.stdin.write(`${text}\n`);
      if (child.stdin.writableLength > MAX_WAITING) close();
    }

    // After the promise is resolved: the lines that waited, then an end that waited, unless close() came first.
    function flush() {
      open = true;
      for (const line of held) {
        if (asked) return;
        safely(onLine, line);
      }
      if (endHeld && !asked) safely(onEnd);
    }

    try {
      // Before anything else: an error of the page or of a pipe is never an error of start.
      child.on('error', () => fail(REASONS.noStart));
      child.stdin.on('error', () => {});
      child.stdout.on('error', () => {});
      child.unref();
      child.stdin.unref();
      child.stdout.unref();
      try {
        if (Number.isInteger(child.pid)) setPriority(child.pid, 10);
      } catch {
        // a lower priority is only a wish
      }
      child.on('exit', () => {
        if (!settled) fail(REASONS.ended);
        else if (!closed) {
          closed = true;
          if (open) safely(onEnd);
          else endHeld = true;
        }
      });
      child.stdout.setEncoding('utf8');
      child.stdout.on('data', lineSplitter((text) => {
        const line = parseLine(text);
        if (line === null || closed) return;
        if (settled) {
          if (open) safely(onLine, line);
          else held.push(line);
          return;
        }
        const ready = line.ready;
        if (ready === null || typeof ready !== 'object' || !Number.isInteger(ready.port) || ready.port < 1
          || ready.port > 65535 || typeof ready.key !== 'string' || !KEY_RE.test(ready.key)) return;
        settled = true;
        clearTimeout(timer);
        resolve({ address: `http://127.0.0.1:${ready.port}/#k=${ready.key}`, send, close });
        // After the code that awaits this promise has its page.
        setImmediate(flush);
      }));
      // This timer keeps start alive while it waits; nothing else of the page does.
      timer = setTimeout(() => fail(sayText('pageNoAddress', { n: Math.ceil(readyMs / 1000) })), readyMs);
      // signal ends the wait for the address: the timer is cleared and the page is killed. After the address it does nothing.
      if (signal !== undefined) {
        if (signal.aborted) fail(REASONS.stopped);
        else signal.addEventListener('abort', () => fail(REASONS.stopped), { once: true });
      }
    } catch {
      fail(REASONS.noStart);
    }
  });
}
