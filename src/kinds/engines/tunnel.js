import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import net from 'node:net';
import { Duplex } from 'node:stream';
import { tokenizeSshCommand } from '../../rules/allowlist.js';
import {
  InventoryError, checkHost, checkIdentityFile, checkKeys, isObject,
} from '../../inventory/checks.js';
import { minimalEnv } from '../../server/exec.js';
import { fetchPrivate, isSecretRef } from '../../secrets/secret-file.js';
import { socketPath, sshBin } from '../../inventory/paths.js';
import { noted } from '../../start/started.js';
import {
  MAX_JUMPS, checkMaster, checkSshOptions, closeMaster, jumpWords, openMaster, parseJump, zshEqualsWord,
} from '../ssh/master.js';
import { checkPasswordEnv } from '../ssh/index.js';
import {
  keyAloneText, lookedUpLogin, notNeeded, wayOutOf,
} from '../ssh/password-login.js';
import { runClient } from './command.js';
import { forwardAbout, shownAbout } from '../../secrets/credentials.js';

// The service tunnels: one ssh child per connection to a service, each a plain byte stream (-W) over a shared
// connection (a ControlMaster) to the first server, through the jumps of the route when it has some. The same route
// can instead run a client on its last server (runArgs, the runner of sharedMasters): one ssh child per run, with only
// the words of the kind on its command line and the agent's text on its standard input.

const TUNNEL_KEYS = ['host', 'jumps', 'identityFile', 'options', 'passwordEnv'];
export const MAX_LISTENER_CONNECTIONS = 16;
export const MAX_JUMP_CONNECTIONS = 8;
export const MAX_TARGET_JUMP_CONNECTIONS = 6;
export const STDERR_CAP = 4096;
// The name every stream ssh is given: the shared connection answers for it, and HostName ksproxy.invalid with
// ProxyCommand /usr/bin/false keeps it from ever reaching a host by itself.
export const TUNNEL_DESTINATION = 'ksproxy-tunnel';
// After its output ended, a child is given this long to exit by itself before it is killed.
const EXIT_GRACE_MS = 1000;

// The route of a service target: host as an ssh target's host, jumps 0 to MAX_JUMPS ssh commands as an ssh target's
// jumps, and the optional identityFile, options and passwordEnv (the saved password of its login, checked as the one of
// an ssh target) of the shared connection to host. Gives { host, jumps }, jumps always a list of the jump texts with
// their words joined by single spaces, with identityFile, options and passwordEnv only when they are given.
export function checkTunnel(value, where) {
  if (!isObject(value)) throw new InventoryError(`${where}: tunnel: must be an object with "host" and optional "jumps"`);
  checkKeys(value, TUNNEL_KEYS, `${where}: tunnel`);
  checkHost(value.host, `${where}: tunnel.host`);
  const list = value.jumps === undefined ? [] : value.jumps;
  if (!Array.isArray(list) || list.length > MAX_JUMPS) {
    throw new InventoryError(`${where}: tunnel.jumps: must be a list of 0 to ${MAX_JUMPS} ssh commands`);
  }
  const jumps = list.map((jump, j) => {
    const at = `${where}: tunnel.jumps[${j}]`;
    if (typeof jump !== 'string' || jump.trim() === '') {
      throw new InventoryError(`${at}: must be an ssh command, for example "ssh -i .ssh/key user@server"`);
    }
    if (jump.includes('~')) {
      throw new InventoryError(`${at}: "~" is not allowed; a path without a leading "/" starts in the home folder of that login`);
    }
    try {
      const words = tokenizeSshCommand(jump);
      parseJump(words);
      return words.join(' ');
    } catch (err) {
      throw new InventoryError(`${at}: ${err.message}`);
    }
  });
  const identityFile = checkIdentityFile(value.identityFile, `${where}: tunnel.identityFile`);
  const options = checkSshOptions(value.options, `${where}: tunnel.options`);
  const passwordEnv = checkPasswordEnv(value.passwordEnv, `${where}: tunnel.passwordEnv`, options);
  return {
    host: value.host,
    jumps,
    ...(identityFile === undefined ? {} : { identityFile }),
    ...(options.length === 0 ? {} : { options }),
    ...(passwordEnv === undefined ? {} : { passwordEnv }),
  };
}

const LABEL = '[A-Za-z0-9](?:[A-Za-z0-9_-]{0,61}[A-Za-z0-9])?';
const NAME_RE = new RegExp(`^${LABEL}(?:\\.${LABEL})*$`);
const V6_RE = /^\[([0-9A-Fa-f:.]+)\]:([^:]+)$/;
const PORT_RE = /^[1-9][0-9]{0,4}$/;
const BAD_TO = 'the service address must be host:port or [IPv6]:port';

// The -W address: host:port with a host name or an IPv4 address, or [v6]:port without jumps. The value is never in
// the message: it may come from a secret. The "to" of a portforward entry through ssh is checked with it too.
export function checkTo(to, jumped) {
  if (typeof to !== 'string') throw new Error(BAD_TO);
  const v6 = V6_RE.exec(to);
  let port;
  if (v6 !== null) {
    if (!net.isIPv6(v6[1])) throw new Error(BAD_TO);
    port = v6[2];
  } else {
    const at = to.lastIndexOf(':');
    const host = to.slice(0, at);
    if (at < 1 || host.length > 253 || !NAME_RE.test(host)) throw new Error(BAD_TO);
    port = to.slice(at + 1);
  }
  if (!PORT_RE.test(port) || Number(port) > 65535) throw new Error(BAD_TO);
  if (v6 !== null && jumped) throw new Error('an IPv6 service address cannot be used with jumps');
}

// The options that tie a stream ssh to the shared connection at socket and to nothing else: no configuration file of
// the owner, no key, no agent, no prompt, and no connection of its own when the socket is gone.
export function isolationArgs(socket) {
  return [
    '-F', '/dev/null',
    '-o', `ControlPath=${socket}`,
    '-o', 'ControlMaster=no',
    '-o', 'HostName=ksproxy.invalid',
    '-o', 'ProxyCommand=/usr/bin/false',
    '-o', 'BatchMode=yes',
    '-o', 'UserKnownHostsFile=/dev/null',
    '-o', 'IdentityAgent=none',
    '-o', 'IdentitiesOnly=yes',
    '-o', 'IdentityFile=/dev/null',
    '-o', 'PubkeyAuthentication=no',
    '-o', 'PasswordAuthentication=no',
    '-o', 'KbdInteractiveAuthentication=no',
  ];
}

// The arguments of one stream ssh. Without jumps the shared connection itself connects to the address. With jumps the
// first server runs the nested command: each jump's words, its server and --, and for the last jump -W before its
// server and nothing after it. That command is read by the shell of each server on the way, so every word in it must
// be plain: the jump words passed the tokenizer, which keeps only letters, digits and _ @ % + = : , . / -, and
// parseJump; the address passed checkTo, which allows no bracket with jumps. Throws when either is broken.
export function streamArgs({ socket, jumps, to }) {
  if (!Array.isArray(jumps) || jumps.length > MAX_JUMPS) {
    throw new Error(`jumps must be a list of 0 to ${MAX_JUMPS} ssh commands`);
  }
  checkTo(to, jumps.length > 0);
  const own = isolationArgs(socket);
  if (jumps.length === 0) return [...own, '-W', to, '--', TUNNEL_DESTINATION];
  const hops = jumps.map(jumpWords);
  const words = hops.flatMap(({ words: hop, server }, i) => (
    i === hops.length - 1 ? [...hop, '-W', to, server] : [...hop, server, '--']));
  return [...own, '-T', '-e', 'none', '--', TUNNEL_DESTINATION, words.join(' ')];
}

// A word of a command on a server: only characters that no shell on the way reads in another way. A leading - is
// allowed, for the fixed flags of a kind.
const RUN_WORD = /^[A-Za-z0-9_./:@%+=,-]+$/;
const NO_WORDS = 'a command on a server needs at least one word';
const NOT_PLAIN = 'every word of a command on a server must be plain: letters, digits and _ . / : @ % + = , -';
const ZSH_WORD = 'a word of a command on a server may not start with "=" or contain "==" or ":="';
const NO_PROXY_JUMP = 'a jump of a run cannot use -J or ProxyJump; list each server in jumps instead';
const NO_BATCH_MODE = 'an ssh of a run has no BatchMode=yes to put LogLevel=ERROR after';

// The words of one ssh of a run with -o LogLevel=ERROR right after its BatchMode=yes. What ssh notes below ERROR, such
// as a host key added to a known hosts file or the banner of a server, can name a server of the route, and would reach
// the agent with the stderr of the client. ssh keeps the first value given for an option, so a LogLevel of the owner's
// jump, which comes after it, does not count. Errors still print, and ssh still ends with code 255. Throws for words
// without BatchMode=yes, so that the option never lands in another place.
export function quieted(words) {
  const at = words.indexOf('BatchMode=yes');
  if (at === -1) throw new Error(NO_BATCH_MODE);
  return [...words.slice(0, at + 1), '-o', 'LogLevel=ERROR', ...words.slice(at + 1)];
}

// Whether a jump uses -J or ProxyJump, in any written form: -J host, -Jhost, and ProxyJump in any letter case after
// -o, in the same word or the next one, with or without =. ssh then starts one more ssh of its own, which gets no
// LogLevel, so what it notes could name that server.
function proxied(jump) {
  return String(jump).split(/\s+/).some((word) => word.startsWith('-J') || /^(?:-o)?proxyjump(?:=|$)/i.test(word));
}

// The arguments of one ssh that runs words on the last server of a route: the isolation options with LogLevel=ERROR,
// -T -e none, then the fixed name. Without jumps the words follow, one argument each. With jumps the first server runs
// one nested command: each jump's words with LogLevel=ERROR, its server and --, and the words after the last --.
// Every word comes from the kind or the inventory, never from the agent, whose text goes on standard input only; each
// must be plain, and none may be one that zsh rewrites, so that each shell on the way reads it as it is written.
// Without a word ssh would start a login shell that reads its standard input, so at least one is needed. A jump that
// uses -J or ProxyJump is refused. Throws when the jumps or a word are broken; the message never holds a word or a
// jump.
export function runArgs({ socket, jumps, words }) {
  if (!Array.isArray(jumps) || jumps.length > MAX_JUMPS) {
    throw new Error(`jumps must be a list of 0 to ${MAX_JUMPS} ssh commands`);
  }
  if (!Array.isArray(words) || words.length === 0) throw new Error(NO_WORDS);
  for (const word of words) {
    if (typeof word !== 'string' || !RUN_WORD.test(word)) throw new Error(NOT_PLAIN);
    if (zshEqualsWord(word)) throw new Error(ZSH_WORD);
  }
  const head = [...quieted(isolationArgs(socket)), '-T', '-e', 'none', '--', TUNNEL_DESTINATION];
  if (jumps.length === 0) return [...head, ...words];
  const hops = jumps.flatMap((jump) => {
    if (proxied(jump)) throw new Error(NO_PROXY_JUMP);
    const { words: hop, server } = jumpWords(jump);
    return [...quieted(hop), server, '--'];
  });
  return [...head, [...hops, ...words].join(' ')];
}

// The stderr of a run whose ssh failed: the text of an ssh on the route can name a server of it, so it never reaches
// the kind, whose answer goes to the agent.
export const RUN_FAILED = 'the route to the server failed, or the program there ended with code 255';
const SSH_FAILED = 255;

// What a run gives: { result, reason }. result is what runClient gave, but that a run that ended with code 255, or that
// its time limit or its signal stopped, has RUN_FAILED as its stderr: ssh failed on the route, or the program on the
// server ended with that code, and an ssh that was stopped, with code 255 or killed without a code, may have printed a
// server of the route before. reason is null, but for a run that ended with code 255 and was not stopped: the stderr
// trimmed, or the code when it is empty.
function ranOver(result) {
  if (result.exitCode !== SSH_FAILED && !result.timedOut) return { result, reason: null };
  const text = result.stderr.trim();
  let reason = null;
  if (!result.timedOut) reason = text === '' ? `ssh exited with code ${SSH_FAILED}` : text;
  return { result: { ...result, stderr: RUN_FAILED }, reason };
}

function killGroup(child) {
  try {
    process.kill(-child.pid, 'SIGKILL');
  } catch {
    // the child never started, or it is gone already
  }
}

// One ssh child as a Duplex stream: what is written goes to its stdin, what it prints comes out, and the end of each
// side is passed on (half close). Its stderr is read all the time, so the child is never blocked, and its first
// STDERR_CAP bytes are kept. A child that fails, not killed by the stream, sets stream.reason to that text (or to its
// exit code or signal, or the spawn error); when the stream is still in use it is then destroyed with that error.
// stream.exited is fulfilled with { reason } once the child is gone. After a child that ended well, what is written
// is dropped and the stream waits for its user to end it. Destroying the stream kills the child at once when its
// output is still open (its user went away), else after EXIT_GRACE_MS; 'close' comes only after the child is gone.
// 'connect' is emitted when the child is running.
export function openStream(args, env = process.env) {
  const child = spawn(sshBin(env), args, { env: minimalEnv(env), stdio: 'pipe', detached: true });
  const forget = noted(child.pid, { program: sshBin(env), group: true });
  const kept = [];
  let keptBytes = 0;
  let spawnError = null;
  let outputEnded = false;
  let killed = false;
  let gone = false;
  let waiting = null;
  let afterExit = null;
  let timer = null;
  const kill = () => {
    killed = true;
    killGroup(child);
  };
  const release = () => {
    const callback = waiting;
    waiting = null;
    callback?.();
  };

  const stream = new Duplex({
    write(chunk, encoding, callback) {
      if (gone || child.stdin.write(chunk)) {
        callback();
        return;
      }
      waiting = callback;
    },
    final(callback) {
      child.stdin.end();
      callback();
    },
    read() {
      child.stdout.resume();
    },
    destroy(err, callback) {
      if (gone) {
        callback(err);
        return;
      }
      afterExit = () => callback(err);
      // A child that ended by itself while its output was paused closes only when that output is read.
      child.stdout.resume();
      if (outputEnded) {
        // The end of its input lets a child that is ending go at once, before the time is up.
        child.stdin.destroy();
        timer = setTimeout(kill, EXIT_GRACE_MS);
      } else {
        kill();
      }
    },
  });
  stream.reason = null;
  let exited;
  stream.exited = new Promise((resolve) => {
    exited = resolve;
  });

  child.on('spawn', () => stream.emit('connect'));
  child.on('error', (err) => {
    spawnError = err.message;
  });
  child.stdin.on('error', release);
  child.stdin.on('drain', release);
  child.stdout.on('data', (chunk) => {
    // What the child left is read to its end once the stream is destroyed: a paused output never closes the child.
    if (!stream.push(chunk) && !stream.destroyed) child.stdout.pause();
  });
  child.stdout.on('end', () => {
    outputEnded = true;
    stream.push(null);
  });
  child.stderr.on('data', (chunk) => {
    const room = STDERR_CAP - keptBytes;
    if (room <= 0) return;
    const piece = chunk.subarray(0, room);
    kept.push(piece);
    keptBytes += piece.length;
  });
  child.on('close', (code, signal) => {
    gone = true;
    forget();
    clearTimeout(timer);
    release();
    if (!killed && code !== 0) {
      const text = Buffer.concat(kept).toString('utf8').trim();
      const ended = signal === null ? `ssh exited with code ${code}` : `ssh ended with signal ${signal}`;
      stream.reason = spawnError ?? (text === '' ? ended : text);
    }
    exited({ reason: stream.reason });
    if (afterExit !== null) afterExit();
    else if (stream.reason !== null) stream.destroy(new Error(stream.reason));
  });
  return stream;
}

// Joins an accepted socket and a stream, both ways, each end passed on (half close). When the socket closes, the
// stream is destroyed (its child killed); when the stream closes, the socket is ended and then destroyed.
// Gives a promise that is fulfilled once both are closed.
export function join(socket, stream) {
  const closed = (s) => new Promise((resolve) => {
    s.once('close', resolve);
  });
  const done = Promise.all([closed(socket), closed(stream)]);
  const drop = () => {
    socket.destroy();
    stream.destroy();
  };
  socket.on('error', drop);
  stream.on('error', drop);
  socket.on('close', () => stream.destroy());
  stream.on('close', () => socket.end(() => socket.destroy()));
  socket.pipe(stream);
  stream.pipe(socket);
  return done;
}

// A loopback listener on 127.0.0.1 with a port the system chooses. Each accepted connection is joined to connect(),
// a function that gives a Duplex stream; when it throws, the connection is closed. A connection is accepted only while
// the gate is held (hold() gives the release function), close was not asked, and fewer than MAX_LISTENER_CONNECTIONS
// are open; any other is closed at once. A connection belongs to the holds that were taken when it was accepted, and is closed when
// the last of those is released: one that another process made during a call never outlives the calls that ran then,
// however many later calls overlap, and a pair that is ending no longer counts toward the limit. close() takes no new
// hold, waits for the holds to end, then closes the port and every connection, and is fulfilled once they are all gone.
// Gives { host, port, hold, close }.
export function openListener(connect) {
  const live = new Set();
  const ending = new Set();
  const holds = new Set();
  let closing = null;
  let wake = null;
  const server = net.createServer({ allowHalfOpen: true }, (socket) => {
    if (closing !== null || holds.size === 0 || live.size >= MAX_LISTENER_CONNECTIONS) {
      socket.destroy();
      return;
    }
    let stream;
    try {
      stream = connect();
    } catch {
      socket.destroy();
      return;
    }
    const pair = {
      socket, stream, done: join(socket, stream), owners: new Set(holds),
    };
    live.add(pair);
    pair.done.then(() => {
      live.delete(pair);
      ending.delete(pair);
    });
  });

  // Ends every open connection that no hold in owners keeps (all of them without owners); each counts as ending, not
  // as open, until its child is gone.
  const drop = (gone) => {
    for (const pair of live) {
      pair.owners.delete(gone);
      if (gone !== undefined && pair.owners.size > 0) continue;
      live.delete(pair);
      ending.add(pair);
      pair.socket.destroy();
      pair.stream.destroy();
    }
  };

  const hold = () => {
    if (closing !== null) return () => {};
    const mine = {};
    holds.add(mine);
    return () => {
      if (!holds.delete(mine)) return;
      drop(mine);
      if (holds.size === 0 && wake !== null) wake();
    };
  };

  const shut = async () => {
    if (holds.size > 0) {
      await new Promise((resolve) => {
        wake = resolve;
      });
    }
    const stopped = new Promise((resolve) => {
      server.close(resolve);
    });
    drop();
    await Promise.all([stopped, ...[...ending].map((pair) => pair.done)]);
  };

  const close = () => {
    closing ??= shut();
    return closing;
  };

  return new Promise((resolve, reject) => {
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      resolve({
        host: '127.0.0.1', port: server.address().port, hold, close,
      });
    });
  });
}

// The socket of the shared connection to host: tnl- and 8 hex characters of a hash of the host. Throws the error of
// socketPath when the path is too long for ssh.
function masterSocket(host, env) {
  return socketPath('tnl', createHash('sha256').update(host).digest('hex').slice(0, 8), env);
}

const CLOSED = Object.freeze({ ok: false, error: 'the shared connections are closed' });
// The failure of a route with passwordEnv without the helper of the run or a lookup of its value: no ssh starts then.
export const notLookedUp = (name) => `${name} was not looked up for this connection`;

// The shared connections of one start (or one doctor run of a project): at most one per first server.
//   socketFor(host): the socket path, checked for its length (throws), before anything opens.
//   open(host, { identityFile, options, passwordEnv }, label): opens the connection once (openMaster), with the
//     identityFile, options and passwordEnv of that first call; every later call gives the same result, { ok } or
//     { ok: false, error }, whatever it gives. The inventory gives every target behind one host the same identityFile,
//     options and passwordEnv, so the first call has them. With passwordEnv the login goes through the helper of the
//     run with the value of passwords (savedLogin); label is what its questions and lines name (firstServerLabel of
//     src/start/start.js), by default the port forward of a route of one, else "a tunnel".
//     After closeAll it opens nothing, for any host, and gives { ok: false, error: 'the shared connections are closed' }.
//     While an openAgain of the host runs, and after it, it gives the result of that openAgain.
//   openAgain(host, setting, signal, again): the open of a reconnect, asked by the owner, never by the health check. After
//     closeAll, the closed result, as open. While an open or an openAgain of the host runs, that one's promise: two
//     calls at once share one open. Else, as a new open kept as opening: a connection that opened and still answers
//     (checkMaster) is kept, ok again, and { ok: true } is given with nothing closed or opened; else the connection
//     that opened is closed by its pid (closeMaster, bounded, never throws), ok, opened and pid are cleared, and one is
//     opened with setting, as open does, unless closeAll was called or signal, the stop signal of the reconnect's
//     open, fired by then: the closed result. signal also goes to openMaster, so a stop ends its ssh at once, and batch,
//     so it cannot ask a question. With passwordEnv, again is { lookup, say, name } of the reconnect: the value is
//     looked up (lookup(secret, name)) only when a new connection is opened, then one login with it that cannot ask any
//     other question (savedLogin); without again that is the failure notLookedUp. A failure is kept, so connect throws
//     until a later openAgain works.
//   connector({ host, jumps, expect, forward }, to): checks the arguments now (throws streamArgs' errors, then, for the
//     route of a target that uses a portforward entry, an error when to is not expect in any letter case: its address is
//     not the one of portforward FORWARD; the address is never in the message) and gives connect(), which
//     makes one stream over that connection (openStream), or throws when the connection is not open or closeAll was
//     called, when MAX_TARGET_JUMP_CONNECTIONS streams with jumps of this connector are open already, or when
//     MAX_JUMP_CONNECTIONS streams with jumps are open over the connection already. Each connector is one target.
//   runner({ host, jumps }): gives run(words, { input, timeoutMs, maxBytes, signal }), which runs words on the last
//     server of the route (runArgs) with runClient, the ssh program, the env of a stream ssh and the input, and gives
//     what ranOver gives. It throws before anything starts: the errors of runArgs, then as connect when the connection
//     is not open, when MAX_TARGET_JUMP_CONNECTIONS runs of this runner are going, or when MAX_JUMP_CONNECTIONS runs
//     and streams with jumps are open over the connection. A run counts toward both while it lasts, with or without
//     jumps: each is one session on the first server, as a stream with jumps is. Each runner is one target.
//   check(host): false for a connection that never opened or that closeAll closed; else checkMaster, whose answer
//     is kept: connect() throws while the last check failed, and works again once a check passes. A check never opens
//     anything. When an open or an openAgain set ok while the check ran, its answer is not kept, and it gives ok as
//     that open left it.
//   answers(host): the same check, but its answer is only given, never kept, so that one check that fails or is too
//     slow on a busy machine never makes the connection not open for the targets after it.
//   closeAll(): marks every connection closed and not open at once, so that no connect works on any of them from
//     then on, then closes every connection that was opened or tried (closeMaster, with the pid that its open kept),
//     one at a time, after its open has ended.
// passwords, for the routes with passwordEnv or a key from a source (start, doctor, ksproxy portforward): { askpass,
// lookup, remember, say, stopped, privateFiles }. privateFiles is the secretFiles of the run (src/secrets/secret-file.js), where
// a key from a source is written for its ssh. askpass() gives the helper of the run, or null; lookup(name, label) the value, as a target's; remember(names)
// keeps a typed value once its connection opened (start only); say(line) says the way out (wayOutOf) of a value that the
// server may have refused, or that it was not needed; stopped() is asked once the value is there, so that nothing opens
// after a stop. Without it such a route opens nothing (notLookedUp).
export function sharedMasters(env = process.env, passwords = undefined) {
  const masters = new Map();
  const owners = new Map();
  let shut = false;

  const entry = (host) => {
    const known = masters.get(host);
    if (known !== undefined) return known;
    const socket = masterSocket(host, env);
    const other = owners.get(socket);
    if (other !== undefined) {
      throw new Error(`the shared connections to ${other} and ${host} would use the same socket; write one of them in another form`);
    }
    // sessions: the streams with jumps and the runs open over the connection, each one session on the first server.
    // pid: the pid of the connection that openMaster gave, or null, for closeMaster. busy: an open or an open again
    // runs; opening is then its promise. round: one more each time an open or an open again sets ok, so that a check
    // that began before does not change ok when it ends.
    const master = {
      host, socket, opening: null, busy: false, round: 0, ok: false, opened: false, closed: false, sessions: 0, pid: null,
    };
    masters.set(host, master);
    owners.set(socket, host);
    return master;
  };

  // The entry of host, or the result that open and openAgain give without one: after closeAll, or when socketFor throws.
  const reach = (host) => {
    if (shut) return { result: CLOSED };
    try {
      return { master: entry(host) };
    } catch (err) {
      return { result: { ok: false, error: err.message } };
    }
  };

  // The login of a route with passwordEnv: the value looked up with access (passwords at the begin, the again of a
  // reconnect), the memory of the run first, and nothing once stopped; then one login of the helper (lookedUpLogin). The
  // way out of a value that the server may have refused, or the note that it was not needed, goes to access.say; at the
  // begin a value that logged in is remembered. Gives what openMaster gives, with the fields of that login. At a
  // reconnect (reconnect, with again its signal and batch), or at a begin that could not ask, a route with an identityFile whose value is not found opens as
  // one without the field, the key alone and batch, so it cannot send a password; its failure says why (keyAloneText).
  const savedLogin = async (master, { identityFile, options, passwordEnv }, again, access, label, reconnect) => {
    const askpass = passwords?.askpass() ?? null;
    if (!access || askpass === null) return { ok: false, error: notLookedUp(passwordEnv) };
    const hide = passwords?.privateFiles?.hide;
    const open = (login) => openMaster({
      socket: master.socket, host: master.host, identityFile, options, signal: again.signal, askpass: login, hide,
    }, env);
    const keyAlone = async (missing) => {
      const r = await openMaster({
        socket: master.socket, host: master.host, identityFile, options, ...again, batch: true, hide,
      }, env);
      return r.ok ? r : { ...r, error: keyAloneText(r.error, missing) };
    };
    const r = await lookedUpLogin({
      askpass,
      way: {
        name: shownAbout(label), host: master.host, options, passwordEnv,
      },
      lookup: (name) => access.lookup(name, label),
      reconnect,
      signal: again.signal,
      stopped: () => shut || (!reconnect && passwords.stopped()),
      ...(identityFile !== undefined ? { withoutValue: keyAlone } : {}),
    }, open);
    if (r.gaveSecret !== undefined) access.say(wayOutOf(r.gaveSecret, r.from), label);
    else if (r.unusedSecrets !== undefined) access.say(`${shownAbout(label)}: ${notNeeded(passwordEnv)}`, label);
    else if (r.ok && !reconnect) await passwords.remember([passwordEnv]);
    return r;
  };

  // The route of a key from a source (identityFile is a reference) gets the path of its private file, written from the
  // value that access looks up, before each open and reconnect; { ok: false, error } when there is none. The file goes
  // with the connection at closeAll, or at once when the open fails.
  const keyTarget = (host) => `tunnel ${host}`;
  const withKey = async (master, setting, again, access, label) => {
    if (!isSecretRef(setting.identityFile)) return { setting };
    const made = await fetchPrivate(passwords?.privateFiles, {
      target: keyTarget(master.host),
      key: 'tunnel.identityFile',
      value: setting.identityFile,
      lookup: access === null || access === undefined ? undefined : (ref) => access.lookup(ref, label),
      signal: again.signal,
    });
    if (shut) return { result: CLOSED };
    return made.error === undefined ? { setting: { ...setting, identityFile: made.path } } : { result: { ok: false, error: made.error } };
  };

  // The pid stays in the entry: open gives { ok } or { ok: false, error } as before. again, only for openAgain, is
  // the signal and batch for openMaster: a stop ends its ssh at once, and it cannot ask a question. A route with
  // passwordEnv logs in with savedLogin instead, with access and label; the password of openMaster is not kept in the
  // result.
  const opened = async (master, written, again = {}, access = passwords, label = 'a tunnel', reconnect = false) => {
    const prepared = await withKey(master, written, again, access, label);
    const { setting } = prepared;
    const hide = passwords?.privateFiles?.hide;
    const { pid = null, password, ...result } = prepared.result ?? (setting.passwordEnv === undefined ? await openMaster({
      socket: master.socket, host: master.host, identityFile: setting.identityFile, options: setting.options, hide, ...again,
    }, env) : await savedLogin(master, setting, again, access, label, reconnect));
    if (!result.ok) passwords?.privateFiles?.removeTarget(keyTarget(master.host));
    master.ok = result.ok;
    master.opened = result.ok;
    master.pid = pid;
    master.round += 1;
    return result;
  };

  // The open of a reconnect: a connection that opened and answers is kept, and is open again; else the one that opened
  // is closed by its pid, and a new one is opened with setting, unless closeAll was called or signal fired meanwhile.
  const reopened = async (master, setting, signal, again) => {
    if (master.opened) {
      const answers = await checkMaster({ socket: master.socket, host: master.host }, env);
      if (shut) return CLOSED;
      if (answers) {
        master.ok = true;
        master.round += 1;
        return { ok: true };
      }
      const { pid } = master;
      Object.assign(master, { ok: false, opened: false, pid: null });
      await closeMaster({ socket: master.socket, host: master.host, pid }, env);
    }
    if (shut || signal?.aborted) return CLOSED;
    return opened(master, setting, { signal, batch: true }, again ?? null, again?.name, true);
  };

  // Runs work as the open of master, kept as opening while it runs and after.
  const begin = (master, work) => {
    master.busy = true;
    master.opening = work().finally(() => {
      master.busy = false;
    });
    return master.opening;
  };

  return {
    socketFor(host) {
      return entry(host).socket;
    },
    open(host, setting = {}, label = undefined) {
      const { master, result } = reach(host);
      if (master === undefined) return Promise.resolve(result);
      const named = label ?? (setting.forward === undefined ? undefined : forwardAbout(setting.forward));
      if (master.opening === null) begin(master, () => opened(master, setting, {}, passwords, named));
      return master.opening;
    },
    openAgain(host, setting = {}, signal = undefined, again = undefined) {
      const { master, result } = reach(host);
      if (master === undefined) return Promise.resolve(result);
      if (master.busy) return master.opening;
      return begin(master, () => reopened(master, setting, signal, again));
    },
    connector({
      host, jumps, expect, forward,
    }, to) {
      const master = entry(host);
      const args = streamArgs({ socket: master.socket, jumps, to });
      if (expect !== undefined && to.toLowerCase() !== expect.toLowerCase()) {
        throw new Error(`its address is not the one of portforward ${forward}`);
      }
      const jumped = jumps.length > 0;
      let mine = 0;
      return () => {
        if (!master.ok || master.closed || shut) throw new Error('the shared connection is not open');
        if (jumped && mine >= MAX_TARGET_JUMP_CONNECTIONS) {
          throw new Error(`at most ${MAX_TARGET_JUMP_CONNECTIONS} connections with jumps may be open at once for one target`);
        }
        if (jumped && master.sessions >= MAX_JUMP_CONNECTIONS) {
          throw new Error(`at most ${MAX_JUMP_CONNECTIONS} connections with jumps may be open at once over one shared connection`);
        }
        const stream = openStream(args, env);
        if (jumped) {
          master.sessions += 1;
          mine += 1;
          stream.once('close', () => {
            master.sessions -= 1;
            mine -= 1;
          });
        }
        return stream;
      };
    },
    runner({ host, jumps }) {
      const master = entry(host);
      let mine = 0;
      return (words, {
        input, timeoutMs, maxBytes, signal,
      }) => {
        const args = runArgs({ socket: master.socket, jumps, words });
        if (!master.ok || master.closed || shut) throw new Error('the shared connection is not open');
        if (mine >= MAX_TARGET_JUMP_CONNECTIONS) {
          throw new Error(`at most ${MAX_TARGET_JUMP_CONNECTIONS} runs may be open at once for one target`);
        }
        if (master.sessions >= MAX_JUMP_CONNECTIONS) {
          throw new Error(`at most ${MAX_JUMP_CONNECTIONS} runs and connections with jumps may be open at once over one shared connection`);
        }
        master.sessions += 1;
        mine += 1;
        return runClient({
          program: sshBin(env), fixedArgs: args, env, childEnv: minimalEnv(env), input, timeoutMs, maxBytes, signal,
        }).then(ranOver).finally(() => {
          master.sessions -= 1;
          mine -= 1;
        });
      };
    },
    async check(host) {
      const master = masters.get(host);
      if (shut || master === undefined || !master.opened || master.closed) return false;
      const { round } = master;
      const ok = await checkMaster({ socket: master.socket, host }, env);
      if (master.round === round) master.ok = ok && !master.closed;
      return master.ok;
    },
    async answers(host) {
      const master = masters.get(host);
      if (shut || master === undefined || !master.opened || master.closed) return false;
      return checkMaster({ socket: master.socket, host }, env);
    },
    async closeAll() {
      shut = true;
      for (const master of masters.values()) {
        master.closed = true;
        master.ok = false;
      }
      for (const master of masters.values()) {
        if (master.opening === null) continue;
        await master.opening;
        master.ok = false;
        await closeMaster({ socket: master.socket, host: master.host, pid: master.pid }, env);
        passwords?.privateFiles?.removeTarget(keyTarget(master.host));
      }
    },
  };
}
