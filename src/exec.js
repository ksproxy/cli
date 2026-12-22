import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';

// The last size bytes written to it, in one buffer of that size: write(chunk) adds a chunk, bytes() gives them in order.
function lastBytes(size) {
  const buffer = Buffer.alloc(size);
  let at = 0;
  let total = 0;
  return {
    write(chunk) {
      const piece = chunk.subarray(Math.max(0, chunk.length - size));
      const first = Math.min(piece.length, size - at);
      piece.copy(buffer, at, 0, first);
      piece.copy(buffer, 0, first);
      at = (at + piece.length) % size;
      total += piece.length;
    },
    bytes: () => (total < size ? buffer.subarray(0, total) : Buffer.concat([buffer.subarray(at), buffer.subarray(0, at)])),
  };
}

// The pids of the programs that pid started, and of those that they started, as ps lists them now; none when ps fails.
// A program whose own parent ended before is not found.
export function descendants(pid, ps = 'ps') {
  const out = spawnSync(ps, ['-A', '-o', 'pid=,ppid='], {
    encoding: 'utf8', env: { PATH: process.env.PATH }, timeout: 2000, maxBuffer: 16 * 1024 * 1024,
  });
  const rows = (out.stdout ?? '').split('\n').map((line) => line.trim().split(/\s+/).map(Number));
  const found = [pid];
  // found grows while it is walked. A pid is taken once, so a list that changed while it was read cannot loop.
  for (const parent of found) {
    for (const [child, of] of rows) if (of === parent && !found.includes(child)) found.push(child);
  }
  return found.slice(1);
}

// Sends signal to each pid; one that ended is passed over.
function signalEach(pids, signal) {
  for (const pid of pids) {
    try {
      process.kill(pid, signal);
    } catch {
      // it ended already
    }
  }
}

// signal: an AbortSignal that kills the child at once. stopAtLimit: kill the child as soon as a stream passes maxBytes.
// tailBytes: keep the last tailBytes bytes of each stream, whatever maxBytes kept, as stdoutTail and stderrTail.
// input: a string written whole to the child's standard input, a pipe that is then ended. Without it standard input
// is /dev/null; with inherit it is the terminal and input is not used. Without them run behaves as it always did.
// stderrFile: with inherit, standard error is appended to this file and not the terminal's.
// terminal: for a credential command that may ask a question; standard input and standard error are those of this
// process, standard output is collected, and the child stays in this process group, as a child in its own group cannot
// read the terminal (and Ctrl-C reaches it with ksproxy); inherit and input are not used then. The result gains
// stdoutBuffer, the bytes kept, in this mode. keepStdout: the result gains stdoutBuffer without terminal too, for a
// credential command run without the terminal; nothing else changes with it. onSpawn(pid): called once, right after
// the spawn, with the pid of the child; not when the spawn failed.
// tree: with terminal, a signal to the child goes to every program below it too (descendants), and those that it did not
// end are killed when the run finishes: left alive, they would go on reading the terminal, and so the next answer typed.
// cutOff is true when the grace period after the exit ended with a stream still open (a child of the program still
// writing): the streams were destroyed there, so they did not end on their own.
export function run(file, args, {
  timeoutMs = 60000, maxBytes = 262144, env = process.env, inherit = false, cwd, graceMs = 500, signal, stopAtLimit = false,
  tailBytes = 0, input, terminal = false, keepStdout = false, onSpawn, stderrFile, tree = false,
} = {}) {
  return new Promise((resolve) => {
    const started = Date.now();
    const result = {
      exitCode: null,
      signal: null,
      stdout: '',
      stderr: '',
      stdoutBytes: 0,
      stderrBytes: 0,
      stdoutTail: null,
      stderrTail: null,
      truncated: false,
      cutOff: false,
      timedOut: false,
      durationMs: 0,
      spawnError: null,
    };
    let settled = false;
    let timer = null;
    let killTimer = null;
    let graceTimer = null;
    let onAbort = null;
    // The programs below the child that got a signal (tree).
    let below = [];

    const finish = () => {
      if (settled) return;
      settled = true;
      if (onAbort !== null) signal.removeEventListener('abort', onAbort);
      if (grouped && child && Number.isInteger(child.pid)) {
        try {
          process.kill(-child.pid, 'SIGKILL');
        } catch {
          // the group is already gone
        }
      }
      signalEach(below, 'SIGKILL');
      clearTimeout(timer);
      clearTimeout(killTimer);
      clearTimeout(graceTimer);
      result.durationMs = Date.now() - started;
      resolve(result);
    };

    // shared: the whole terminal. grouped: the child's own process group, with every stream piped or ignored.
    // With stderrFile, inherit leaves standard input and output to the terminal, and standard error goes to that file
    // (appended, mode 0600): a program that leaves a process behind (ssh -f) then never writes on the terminal later.
    const mixed = inherit && stderrFile !== undefined && !terminal;
    const shared = inherit && !terminal && !mixed;
    const grouped = !inherit && !terminal;
    const piped = grouped && typeof input === 'string';
    let stdio = [piped ? 'pipe' : 'ignore', 'pipe', 'pipe'];
    if (terminal) stdio = ['inherit', 'pipe', 'inherit'];
    else if (shared) stdio = 'inherit';
    let child;
    let errFd = null;
    try {
      if (mixed) {
        errFd = fs.openSync(stderrFile, 'a', 0o600);
        stdio = ['inherit', 'inherit', errFd];
      }
      child = spawn(file, args, { env, cwd, stdio, detached: grouped });
    } catch (err) {
      result.spawnError = err.message;
      finish();
      return;
    } finally {
      if (errFd !== null) fs.closeSync(errFd);
    }
    if (onSpawn !== undefined && Number.isInteger(child.pid)) onSpawn(child.pid);

    const chunks = { stdout: [], stderr: [] };
    const kept = { stdout: 0, stderr: 0 };
    const tails = tailBytes > 0 ? { stdout: lastBytes(tailBytes), stderr: lastBytes(tailBytes) } : null;
    const collect = (name) => (chunk) => {
      result[`${name}Bytes`] += chunk.length;
      tails?.[name].write(chunk);
      const room = maxBytes - kept[name];
      if (room > 0) {
        const piece = chunk.length > room ? chunk.subarray(0, room) : chunk;
        chunks[name].push(piece);
        kept[name] += piece.length;
      }
      if (chunk.length > room) {
        result.truncated = true;
        if (stopAtLimit) signalChild('SIGKILL');
      }
    };
    const signalChild = (signal) => {
      if (!grouped) {
        // Listed before the signal: once the child ended, they are no longer below it.
        if (tree && terminal && Number.isInteger(child.pid)) below = [...new Set([...below, ...descendants(child.pid)])];
        signalEach(below, signal);
        child.kill(signal);
        return;
      }
      try {
        process.kill(-child.pid, signal);
      } catch {
        child.kill(signal);
      }
    };

    const collectOutput = () => {
      const stdout = Buffer.concat(chunks.stdout);
      result.stdout = stdout.toString('utf8');
      if (terminal || keepStdout) result.stdoutBuffer = stdout;
      result.stderr = Buffer.concat(chunks.stderr).toString('utf8');
      result.stdoutTail = tails?.stdout.bytes() ?? null;
      result.stderrTail = tails?.stderr.bytes() ?? null;
    };

    let open = 0;
    let exited = false;
    const maybeDone = () => {
      if (exited && open === 0) {
        collectOutput();
        finish();
      }
    };
    let streams = [];
    if (terminal) streams = [['stdout', child.stdout]];
    else if (grouped) streams = [['stdout', child.stdout], ['stderr', child.stderr]];
    for (const [name, stream] of streams) {
      open += 1;
      stream.on('data', collect(name));
      stream.on('close', () => {
        open -= 1;
        maybeDone();
      });
    }

    if (signal !== undefined) {
      onAbort = () => signalChild('SIGKILL');
      if (signal.aborted) onAbort();
      else signal.addEventListener('abort', onAbort, { once: true });
    }

    timer = setTimeout(() => {
      result.timedOut = true;
      signalChild('SIGTERM');
      killTimer = setTimeout(() => signalChild('SIGKILL'), 2000);
    }, timeoutMs);

    child.on('error', (err) => {
      result.spawnError = err.message;
      finish();
    });
    child.on('exit', (code, signal) => {
      result.exitCode = code;
      result.signal = signal;
      exited = true;
      if (shared) return;
      graceTimer = setTimeout(() => {
        result.cutOff = true;
        for (const [, stream] of streams) stream.destroy();
        collectOutput();
        finish();
      }, graceMs);
      maybeDone();
    });
    if (shared) {
      child.on('close', () => {
        collectOutput();
        finish();
      });
    }
    if (piped) {
      // EPIPE when the child exits or closes its standard input without reading all of it: its exit code and output
      // are the result. Any other error of the pipe must not throw either.
      child.stdin.on('error', () => {});
      child.stdin.end(input);
    }
  });
}

export function minimalEnv(env = process.env, extra = {}, { own = true } = {}) {
  const out = {};
  for (const key of ['PATH', 'HOME', 'LANG', 'LC_ALL', 'TMPDIR']) {
    if (env[key] !== undefined) out[key] = env[key];
  }
  for (const [key, value] of Object.entries(env)) {
    if (own && key.startsWith('KSPROXY_')) out[key] = value;
  }
  return { ...out, ...extra };
}
