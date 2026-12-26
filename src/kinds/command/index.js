import fs from 'node:fs';
import path from 'node:path';
import {
  LOOKAROUNDS, allowWarnings, decideNamed, describeAllow, isRegexRule, markedWith, matchNamed, plainWordsRefusal, readerTrace, regexSource,
  splitCommand, withAt, writtenInPattern,
} from '../../rules/allowlist.js';
import { blockRefusal, blockWarnings, describeBlock } from '../../rules/block.js';
import {
  InventoryError, checkAllow, checkBlock, checkInteger, checkKeys, checkReview, checkSecretVariable, isObject, outputKiB, secretStrength,
  sessionVariable,
} from '../../inventory/checks.js';
import { configDir, expandHome, rootStateDir, stateDir } from '../../inventory/paths.js';
import { clip } from '../../cli/text.js';
import { commandPlaces } from '../../rules/spans.js';
import { REVIEWED, echoForms, jsonBodyForms } from '../shared.js';
import { isInside, realish } from '../local/folder.js';
import { WORK_FOLDER, runClient } from '../engines/command.js';
import { limitsChecker } from '../../secrets/secret-file.js';
import { hideSecrets, trimmedForms } from '../engines/http.js';
import { neverBlocksText, ruleWords } from './block-words.js';

const COMMAND_KEYS = ['name', 'program', 'args', 'env', 'description', 'allow', 'block', 'review', 'ping', 'pingEvery'];
const PROGRAM_NAME = /^[A-Za-z0-9_+][A-Za-z0-9_.+-]*$/;
const MAX_PROGRAM_BYTES = 1024;
const MAX_ARGS = 50;
const MAX_ARG_BYTES = 1024;
const MAX_ENV = 50;
const MAX_PING_BYTES = 4096;
const PING_EVERY = { fallback: 30, min: 5, max: 3600 };
const PING_MS = 30000;
// The room past the output limit that a call is read with before it is stopped.
const PING_MARGIN = 32 * 1024;
const MAX_PING_LINE = 300;
// A colour code of a terminal: ESC [, its numbers, m.
const COLOUR_CODE = /\u001b\[[0-9;:]*m/g;
// How long before the time limit of doctor its ping ends, so that the line it printed can still be given.
const DOCTOR_ROOM_MS = 1000;
const CONTROL_CHAR = /[\u0000-\u001f\u007f-\u009f]/;
export const LOADER_PREFIXES = ['LD_', 'DYLD_'];
const HOME_PREFIX = '~/';
export const PLAIN_WORDS = 'A command is plain words only: letters, digits and `_ @ % + = : , . / -`, and the first word does not start with `-`. A word that a rule writes out may hold other characters, but not a control character. No quotes, pipes, redirects, variables or other shell syntax; no shell runs it.';

// A leading ~/ is the user's home; any other text is kept as written.
const withHome = (text) => (text.startsWith(HOME_PREFIX) ? expandHome(text) : text);

// The program: a plain name, looked up on PATH when the target opens, or an absolute path, written or after ~/.
export function checkProgram(value, where) {
  const message = `${where}: program: must be an absolute path, a path that starts with "~/", or a program name of letters, digits and _ . + - that is looked up on PATH`;
  if (typeof value !== 'string' || Buffer.byteLength(value) > MAX_PROGRAM_BYTES || CONTROL_CHAR.test(value)) {
    throw new InventoryError(message);
  }
  if (PROGRAM_NAME.test(value)) return value;
  const expanded = withHome(value);
  if (!path.isAbsolute(expanded)) throw new InventoryError(message);
  return path.resolve(expanded);
}

// The fixed arguments: the user's text, passed as written after a leading ~/ is expanded.
function checkArgs(value, where) {
  if (value === undefined) return [];
  const ok = Array.isArray(value) && value.length <= MAX_ARGS
    && value.every((arg) => typeof arg === 'string' && Buffer.byteLength(arg) <= MAX_ARG_BYTES && !CONTROL_CHAR.test(arg));
  if (!ok) {
    throw new InventoryError(`${where}: args: must be a list of at most ${MAX_ARGS} strings, each at most ${MAX_ARG_BYTES} bytes and without control characters`);
  }
  return value.map(withHome);
}

// The ping of a target, the words of one command: { ping, pingEvery }, or {} without ping.
function checkPing(entry, where) {
  if (entry.ping === undefined) {
    if (entry.pingEvery !== undefined) throw new InventoryError(`${where}: pingEvery: needs "ping"`);
    return {};
  }
  const { ping } = entry;
  if (typeof ping !== 'string' || Buffer.byteLength(ping) > MAX_PING_BYTES || CONTROL_CHAR.test(ping.replaceAll('\t', ' ')) || ping.trim() === '') {
    throw new InventoryError(`${where}: ping: must be the words of a command: a text of at most ${MAX_PING_BYTES} bytes, not empty, without control characters`);
  }
  const { fallback, min, max } = PING_EVERY;
  return { ping, pingEvery: checkInteger(entry.pingEvery, fallback, min, max, `${where}: pingEvery`) };
}

const VARIABLE = /^[A-Za-z_][A-Za-z0-9_]{0,127}$/;
const MAX_VALUE_BYTES = 4096;
export const REFUSED_EXACT = new Set([
  'BASH_ENV', 'ENV', 'SHELLOPTS', 'BASHOPTS', 'PS4', 'IFS', 'CDPATH', 'ZDOTDIR', 'PERL5LIB', 'PERL5OPT', 'PERLLIB', 'RUBYLIB', 'RUBYOPT',
  'JAVA_TOOL_OPTIONS', '_JAVA_OPTIONS', 'JDK_JAVA_OPTIONS', 'JAVA_HOME', 'MAVEN_OPTS', 'CLASSPATH', 'PHPRC', 'PHP_INI_SCAN_DIR',
  'DOTNET_STARTUP_HOOKS', 'GCONV_PATH', 'GLIBC_TUNABLES', 'OPENSSL_CONF', 'OPENSSL_MODULES', 'OPENSSL_ENGINES', 'ODBCSYSINI', 'EDITOR',
  'VISUAL', 'PAGER', 'BROWSER', 'LESSOPEN', 'LESSCLOSE', 'KUBECTL_EXTERNAL_DIFF', 'HELM_PLUGINS', 'CLOUDSDK_PYTHON', 'PSQLRC', 'DOCKER_CONFIG',
  'PROMPT_COMMAND', 'MANPAGER', 'PERL5DB', 'PERL5SHELL', 'JAVA_OPTS', 'GOFLAGS', 'RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER', 'R_PROFILE',
  'R_PROFILE_USER', 'R_ENVIRON', 'R_ENVIRON_USER', 'TERMINFO', 'TERMINFO_DIRS', 'TERMCAP', 'HOSTALIASES', 'LOCPATH', 'NLSPATH', 'INPUTRC',
  'LESSKEY', 'TCLLIBPATH', 'PGSERVICEFILE', 'SSLKEYLOGFILE', 'LIBMYSQL_PLUGINS', 'LIBMYSQL_PLUGIN_DIR', 'MYSQL_HOME', 'PGSYSCONFDIR', 'HGRCPATH',
  'ERL_AFLAGS', 'ERL_FLAGS', 'ERL_ZFLAGS', 'TF_PLUGIN_CACHE_DIR', 'HELM_DATA_HOME', 'JULIA_LOAD_PATH', 'JULIA_DEPOT_PATH', 'LESS', 'GOTOOLCHAIN', 'CC', 'RUSTC',
  'CURL_HOME', 'WGETRC', 'PGPASSFILE', 'KRB5_CONFIG', 'GNUPGHOME', 'BOTO_CONFIG', 'CLOUDSDK_CONFIG', 'HELM_CONFIG_HOME',
]);
export const REFUSED_PREFIXES = ['PYTHON', 'BASH_FUNC_', 'GEM_', 'BUNDLE_', 'LUA_', 'TF_CLI_ARGS', 'GIT_'];
export const REFUSED_SUFFIXES = ['_EDITOR', '_PAGER', '_BROWSER', '_ASKPASS', '_CONFIG_FILE', '_CREDENTIALS_FILE'];
// Whether a name makes a program run other code, another file or another program (compared in capitals).
export const refusedName = (name) => {
  const upper = name.toUpperCase();
  return REFUSED_EXACT.has(upper) || REFUSED_PREFIXES.some((p) => upper.startsWith(p)) || REFUSED_SUFFIXES.some((s) => upper.endsWith(s));
};
const switchesOffPager = (name, value) => value === '' && (name.toUpperCase() === 'PAGER' || name.toUpperCase().endsWith('_PAGER'));

// The child's variables: each name maps to a text, kept apart in plainEnv, or to the variable of ksproxy start that holds
// its secret, {"fromEnv": NAME}, kept in env. A fromEnv entry with a name of the long list of refused names still loads,
// with a warning (ruleWarnings).
function checkEnv(value, where) {
  if (value === undefined) return { env: {}, plainEnv: {} };
  if (!isObject(value) || Object.keys(value).length > MAX_ENV) {
    throw new InventoryError(`${where}: env: must be an object of at most ${MAX_ENV} variables, each a text or { "from": "secret", "key": NAME }`);
  }
  const env = {};
  const plainEnv = {};
  const seen = new Set();
  for (const [name, source] of Object.entries(value)) {
    const at = `${where}: env[${JSON.stringify(clip(name, 64))}]`;
    if (!VARIABLE.test(name)) throw new InventoryError(`${at}: must be the name of an environment variable: letters, digits and "_", not starting with a digit`);
    const upper = name.toUpperCase();
    if (seen.has(upper)) throw new InventoryError(`${at}: another variable has the same name in other letter case`);
    seen.add(upper);
    if (upper.startsWith('KSPROXY_') || sessionVariable(upper)) {
      throw new InventoryError(`${at}: ${name} is a variable the session needs or one of ksproxy's own; name another variable`);
    }
    if (LOADER_PREFIXES.some((prefix) => upper.startsWith(prefix))) {
      throw new InventoryError(`${at}: ${name} changes how programs are loaded; name another variable`);
    }
    if (typeof source === 'string') {
      if (Buffer.byteLength(source) > MAX_VALUE_BYTES || CONTROL_CHAR.test(source)) {
        throw new InventoryError(`${at}: a text value is at most ${MAX_VALUE_BYTES} bytes, without control characters`);
      }
      if (refusedName(name) && !switchesOffPager(name, source)) {
        throw new InventoryError(`${at}: ${name} makes a program run other code, another file or another program; name another variable`);
      }
      if (secretStrength(name, source) === 'strong') {
        throw new InventoryError(`${at}: looks like a secret; remember it with ksproxy secrets set NAME and write { "from": "secret", "key": NAME }`);
      }
      plainEnv[name] = source;
    } else {
      if (!isObject(source) || Object.keys(source).length !== 1 || !Object.hasOwn(source, 'fromEnv')) {
        throw new InventoryError(`${at}: must be a text or { "from": "secret", "key": NAME }`);
      }
      env[name] = checkSecretVariable(source.fromEnv, `${at}.fromEnv`);
    }
  }
  return { env, plainEnv };
}

// Whether a pattern holds a lookaround: (?= (?! (?<= or (?<! outside an escape and outside a character class.
export function hasLookaround(source) {
  let i = 0;
  while (i < source.length) {
    if (source[i] === '\\') {
      i += 2;
    } else if (source[i] === '[') {
      i += 1;
      while (i < source.length && source[i] !== ']') i += source[i] === '\\' ? 2 : 1;
      i += 1;
    } else {
      if (LOOKAROUNDS.some((open) => source.startsWith(open, i))) return true;
      i += 1;
    }
  }
  return false;
}

// A flag written inside a lookaround would count as written by the pattern, so such a rule is refused here.
function checkCommandAllow(entry, where, key) {
  if (entry.allow === 'any') {
    throw new InventoryError(`${where}: allow: "any" is not supported for ${key} targets; list the commands`);
  }
  const allow = checkAllow(entry, where, { any: false });
  allow.forEach((rule, i) => {
    if (isRegexRule(rule) && hasLookaround(regexSource(rule))) {
      throw new InventoryError(`${where}: allow[${i}]: a regex rule of a ${key} target may not use a lookaround, (?= (?! (?<= or (?<!, because ksproxy could not tell which options the rule allows`);
    }
  });
  return allow;
}

function isExecutableFile(file) {
  try {
    if (!fs.statSync(file).isFile()) return false;
    fs.accessSync(file, fs.constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

// ksproxy's state and configuration folders, as written and resolved: the root state folder, every project included.
function ownFolders(env) {
  return [rootStateDir(env), configDir(env)].flatMap((dir) => [dir, realish(dir)]).filter(Boolean);
}

// The program as it will run: { program } with an absolute path, or { error }. A plain name is looked up on the
// absolute entries of the PATH of ksproxy start. Nothing inside ksproxy's own folders runs.
export function resolveProgram(program, env) {
  let found = program;
  if (!path.isAbsolute(program)) {
    const dirs = (env.PATH ?? '').split(':').filter((dir) => path.isAbsolute(dir));
    found = dirs.map((dir) => path.join(dir, program)).find(isExecutableFile);
    if (found === undefined) return { error: `program ${program} was not found on PATH` };
  } else if (!isExecutableFile(program)) {
    return { error: `program ${program} is not an executable file` };
  }
  const spellings = [found, realish(found)].filter(Boolean);
  const own = ownFolders(env);
  if (spellings.some((p) => own.some((dir) => isInside(p, dir)))) {
    return { error: `program ${found} is inside ksproxy's own folders` };
  }
  return { program: found };
}

// The warnings of the block rules that surely never match, or that start with the program name: the words of a command
// come after the program and its fixed arguments. A rule of allow that starts with the same word shows that the program takes
// it as a word of its own, so then there is no warning.
function neverBlocks(target) {
  const names = [target.program, path.basename(target.program)];
  const written = new Set(target.allow.filter((rule) => !isRegexRule(rule)).map((rule) => ruleWords(rule)[0]));
  return (target.block ?? []).flatMap((rule, i) => {
    const [first] = ruleWords(rule);
    const program = !isRegexRule(rule) && names.includes(first) && !written.has(first);
    const text = neverBlocksText(rule) ?? (program
      ? `the first word of this rule is "${first}", the name of the program: the words of a command come after the program and its fixed arguments, so this rule only sees a command whose first word is "${first}"`
      : null);
    return text === null ? [] : [`block[${i}]: ${text}`];
  });
}

const blockIndex = (warning) => Number(/^block\[(\d+)\]/.exec(warning)[1]);

// The first word that limitsChecker refuses and that no rule writes out: null or the refusal. reach is that of this
// command, and seen keeps its answers, since each rule asks again.
function stateRefusal(words, named, reach, seen) {
  for (const [at, word] of words.entries()) {
    if (named[at]) continue;
    if (!seen.has(word)) seen.set(word, reach(word));
    const reached = seen.get(word);
    if (reached === 'system') {
      return withAt({ reason: `"${word}" has a part in /proc, /dev/fd or /sys, which is refused: no rule of this target writes it`, short: 'system path' }, [at]);
    }
    if (reached === 'state') {
      return withAt({ reason: `"${word}" is a path into ksproxy's own files, or to a folder that holds them, which are off limits: no rule of this target writes it`, short: 'ksproxy files' }, [at]);
    }
    if (reached === 'many') return withAt({ reason: 'too many paths in one word to check', short: 'too many paths' }, [at]);
  }
  return null;
}

function decideCommand(target, input, env = process.env) {
  let words;
  try {
    words = splitCommand(input);
  } catch (err) {
    return markedWith({ allowed: false, reason: err.message, short: err.short }, () => readerTrace(err));
  }
  // The block list comes right after the words exist: a blocked command gets the block text, whatever else is wrong with it.
  const blocked = blockRefusal(words, target.block);
  if (blocked !== null) return blocked;
  // The folder of its own that the program runs in: a word without ".." names a file of it, which is empty.
  const reach = limitsChecker({ from: path.join(stateDir(env), WORK_FOLDER, 'call'), env, parents: true });
  const seen = new Map();
  const check = (args, named) => plainWordsRefusal(args, named) ?? repeatedRefusal(target, args, named) ?? stateRefusal(args, named, reach, seen);
  return withArgv(decideNamed(words, target.allow, check, matchNamedFlags), words);
}

// What one rule names of the words by its way number way, or null. A way of matchNamed counts when every word that
// starts with "-" is named by it or, for a regex rule, written whole in the pattern (writtenInPattern, the test of main);
// way N is the N-th way that counts. The vector is the one of matchNamed, so a check that main made whatever the rules
// opens only for a word that the way names. A wildcard never takes a flag.
export function matchNamedFlags(words, rule, way = 0) {
  // A word rule needs no text test: * and ... never take a word that starts with "-", so such a word that it
  // matched is one of its literal words, which matchNamed names.
  const source = isRegexRule(rule) ? regexSource(rule) : null;
  const written = (word) => source !== null && writtenInPattern(word, source);
  let found = -1;
  for (let k = 0, named = matchNamed(words, rule, 0); named !== null; k += 1, named = matchNamed(words, rule, k)) {
    if (words.every((word, i) => !word.startsWith('-') || named[i] || written(word))) {
      found += 1;
      if (found === way) return named;
    }
  }
  return null;
}

// A word that starts with "-", equals one of the fixed arguments and is not named: null, or the refusal.
function repeatedRefusal(target, words, named) {
  const at = words.findIndex((word, i) => !named[i] && word.startsWith('-') && target.args.includes(word));
  if (at === -1) return null;
  return withAt({ reason: `"${words[at]}" repeats an option the user fixed for this target: no rule of this target names it`, short: 'repeats a fixed option' }, [at]);
}

// The decision with the words as argv when it is allowed or goes to the reviewer; a fixed refusal is given as it is.
export function withArgv(decision, words) {
  return decision.allowed || decision.unmatched ? { ...decision, argv: words } : decision;
}

function envText(env) {
  const names = Object.entries(env).map(([child, source]) => (child === source ? child : `${child} from ${source}`));
  return names.length === 0 ? 'no secrets' : `secrets ${names.join(', ')}`;
}

function performCommand(target, decision, {
  env, secrets, timeoutMs, maxBytes, signal, opened,
}) {
  const childEnv = {
    ...(opened?.target.plainEnv ?? {}),
    ...Object.fromEntries(Object.entries(target.env).map(([child, source]) => [child, secrets[source]])),
  };
  return runClient({
    program: target.program, fixedArgs: target.args, words: decision.argv, env, childEnv, timeoutMs, maxBytes, signal,
  });
}

// The forms of a secret that a program may print, where they differ from the value: without the spaces and line ends at
// its ends, written inside a JSON text, and the forms of echoForms.
function commandForms(target, secrets) {
  const values = Object.values(secrets);
  const own = values.flatMap(trimmedForms);
  return [...own, ...jsonBodyForms([...values, ...own]), ...values.flatMap(echoForms)];
}

// The running ping of each target, by state folder and name: a ping waits for the one before it.
const pings = new Map();

async function oneAtATime(key, run) {
  const mine = (pings.get(key) ?? Promise.resolve()).then(run, run);
  pings.set(key, mine);
  try {
    return await mine;
  } finally {
    if (pings.get(key) === mine) pings.delete(key);
  }
}

// The line of a ping that failed: the first that is not empty of standard error, else of standard output. A stream is
// hidden whole, then cleaned of colour codes and control characters, then hidden once more, as a secret can then show.
function pingLine(result, hidden, ms) {
  // A stream that did not end on its own can end in a part of a secret, which no hiding knows: its last line, when it
  // has no line end, is left out.
  const ended = !result.timedOut && !result.truncated && !result.cutOff;
  const whole = (text) => (ended ? text : text.slice(0, text.lastIndexOf('\n') + 1));
  const cleaned = (text) => hideSecrets(hideSecrets(whole(text), hidden).replace(COLOUR_CODE, '').replace(/[^\P{Cc}\n]+/gu, ' '), hidden);
  const first = [result.stderr, result.stdout].flatMap((text) => cleaned(text).split('\n')).map((text) => text.trim()).find((text) => text !== '') ?? '';
  const line = clip(first, MAX_PING_LINE);
  if (line !== '') return line;
  if (result.truncated) return 'the ping printed more than the output limit';
  if (result.timedOut) return `the ping did not finish within ${ms / 1000} seconds`;
  return result.exitCode === null ? 'the ping ended without an exit code' : `the ping exited with code ${result.exitCode}`;
}

// The owner's ping, run as a call of the target runs, with no rule, review or audit entry: null when it exits with 0,
// else the line that says why not.
function runPing(opened, { env, secrets, timeoutMs = PING_MS, signal }) {
  const { target, program } = opened;
  const ms = Math.min(timeoutMs, PING_MS);
  return oneAtATime(`${stateDir(env)}\0${target.name}`, async () => {
    let result;
    try {
      result = await performCommand({ ...target, program }, { argv: splitCommand(target.ping) }, {
        env, secrets, timeoutMs: ms, maxBytes: outputKiB(target) * 1024 + PING_MARGIN, signal, opened,
      });
    } catch {
      return 'the ping could not run';
    }
    if (result.exitCode === 0 && !result.timedOut && !result.truncated) return null;
    const values = Object.values(secrets);
    return pingLine(result, [...values, ...commandForms(target, secrets)], ms);
  });
}

// What probe gives for a ping that failed, before its line; no other state starts so.
const PING_FAILED = 'ping: ';

// The text of command_exec in tools/list, and of the tool of an own kind without a description.
export const TOOL_TEXT = 'Run one command of a command target the user opened. The user fixed the program and its first arguments; give the words that follow, separated by spaces. Each command is checked against the target\'s allowlist and logged; shell syntax is not accepted.';

// A kind object on the command engine, from its names: that of command, and that of each own kind (src/kinds/own.js).
// flag may be left out. tool is the name of the tool, description its text, bullet its line in the Tools list of
// AGENT.md, title the start of the heading of a target there.
export function commandKind({
  key, flag, label, word, noun, countNoun, sample, tool, title, description, bullet,
}) {
  const kind = {
    key,
    ...(flag === undefined ? {} : { flag }),
    label,
    word,
    noun,
    countNoun,
    brokered: true,
    sample,
    validate(entry, where, { reviewers }) {
      checkKeys(entry, COMMAND_KEYS, where);
      const program = checkProgram(entry.program, where);
      const args = checkArgs(entry.args, where);
      const { env, plainEnv } = checkEnv(entry.env, where);
      const allow = checkCommandAllow(entry, where, key);
      const block = checkBlock(entry, where);
      return {
        kind: key,
        name: entry.name,
        program,
        args,
        env,
        plainEnv,
        description: entry.description ?? '',
        allow,
        block,
        ...checkPing(entry, where),
        ...checkReview(entry, where, reviewers, allow, { programs: false }),
      };
    },
    secrets(target) {
      return { env: [...new Set(Object.values(target.env))], files: [] };
    },
    // A working folder left by a killed run; start calls this only when no session is live.
    async reapStale({ env }) {
      fs.rmSync(path.join(stateDir(env), WORK_FOLDER), { recursive: true, force: true });
      return [];
    },
    openingMessage(target) {
      return `${target.program}, ${target.args.length} fixed arguments, ${envText(target.env)}`;
    },
    // With ping, the program is found and the ping runs once; doctor (checking) leaves that run to its check.
    open(target, { env, secrets, signal, checking }) {
      const resolved = resolveProgram(target.program, env);
      if (resolved.error !== undefined) return { ok: false, error: resolved.error };
      const found = { ok: true, extras: { program: resolved.program } };
      if (target.ping === undefined || checking === true) return found;
      return runPing({ target, program: resolved.program }, { env, secrets, signal }).then((line) => {
        if (line === null) return found;
        return signal.aborted ? { ok: false, late: true } : { ok: false, error: line };
      });
    },
    // The check of ksproxy doctor: the program is found as open finds it. Without ping nothing runs; with it the ping
    // runs once.
    doctor(opened, {
      env, secrets, timeoutMs = PING_MS, signal,
    }) {
      const resolved = resolveProgram(opened.target.program, env);
      if (resolved.error !== undefined) {
        return { ok: false, detail: clip(resolved.error.replace(/[\u0000-\u001f\u007f]+/g, ' '), MAX_PING_LINE) };
      }
      if (opened.target.ping === undefined) return { ok: true, detail: 'program found' };
      return runPing({ target: opened.target, program: resolved.program }, {
        env, secrets, timeoutMs: timeoutMs - Math.min(DOCTOR_ROOM_MS, timeoutMs / 10), signal,
      }).then((line) => (line === null ? { ok: true, detail: 'ping passed' } : { ok: false, detail: line }));
    },
    // The seconds between two pings of an opened target, or null without ping: start then asks probe at that interval.
    probeEvery(opened) {
      return opened.target.pingEvery ?? null;
    },
    async probe(target, {
      env, secrets, opened, signal,
    }) {
      const line = await runPing(opened, {
        env, secrets, signal,
      });
      return line === null ? 'up' : `${PING_FAILED}${line}`;
    },
    record(opened, { reviewed }) {
      const { target } = opened;
      return {
        kind: key,
        name: target.name,
        description: target.description,
        allow: target.allow,
        ...(target.block?.length > 0 ? { block: target.block } : {}),
        program: opened.program,
        args: target.args,
        env: target.env,
        ...(Object.keys(target.plainEnv ?? {}).length > 0 ? { plainEnv: Object.keys(target.plainEnv) } : {}),
        state: 'up',
        ...(reviewed ? { review: true } : {}),
      };
    },
    // The state of probe, or that of the call service for a target without ping.
    downMessage(target, state) {
      return state?.startsWith(PING_FAILED) ? state.slice(PING_FAILED.length) : 'the call service is not answering';
    },
    backMessage: 'the call service is back',
    // The UP line of a target with a ping; null leaves backMessage.
    upMessage(opened) {
      return opened.target.ping === undefined ? null : 'the ping passed';
    },
    decide: decideCommand,
    wordPlaces: commandPlaces,
    perform: performCommand,
    // The warnings of start and check: a slow pattern of allow; then the warnings of the block list, in this order: a slow or never
    // matching block rule, a block rule that starts with the program name, the warnings of allow, an allow rule that a block rule
    // makes dead.
    ruleWarnings(target) {
      const block = blockWarnings(target.allow, target.block);
      const slow = block.filter((warning) => warning.startsWith('block['));
      const dead = block.filter((warning) => !warning.startsWith('block['));
      const first = [...slow, ...neverBlocks(target)].sort((a, b) => blockIndex(a) - blockIndex(b));
      return [...first, ...allowWarnings(target.allow), ...dead];
    },
    hiddenForms: commandForms,
    forCheck(target, { env }) {
      const resolved = resolveProgram(target.program, env);
      return resolved.error === undefined ? { target: { ...target, program: resolved.program } } : { refusal: resolved.error };
    },
    toolBullet: `- \`${tool} { target, command, timeout_seconds? }\` - ${bullet}`,
    cutHint: 'a narrower command or option',
    agentSection(target) {
      const lines = [
        `### ${title} \`${target.name}\`${target.description ? ` - ${target.description}` : ''}`,
        '',
        `- Tool: \`${tool}\` with \`target: "${target.name}"\`. The user fixed the program and its first arguments; give only the words that follow them.`,
        `- Allowed commands: ${describeAllow(target.allow)}`,
        ...(target.block?.length > 0 ? [`- Blocked commands: ${describeBlock(target.block)} (refused whatever is allowed, and never sent to a reviewer)`] : []),
        `- ${PLAIN_WORDS}`,
        '- `*` in a rule matches exactly one word and `...` any number of words, never a word that starts with `-`: a flag is allowed only where the user wrote it into a rule, or when the target has a reviewer and it approves a call that no rule matches. A word that repeats one of the options the user fixed is refused, unless a rule writes it.',
        '- The program runs in an empty folder of its own, removed afterwards, with a small environment. Its output stops at the output limit.',
        '- ksproxy does not know what this program does: the rules only say which words may be passed. Do not look for words that make it read files or start other programs.',
      ];
      if (target.review === true) lines.push(REVIEWED);
      return lines.join('\n');
    },
    tool: {
      name: tool,
      nameKey: 'target',
      detailKey: 'command',
      detailIsArray: false,
      definition: {
        name: tool,
        description,
        inputSchema: {
          type: 'object',
          required: ['target', 'command'],
          additionalProperties: false,
          properties: {
            target: { type: 'string', description: 'Target name from list_targets' },
            command: { type: 'string', description: 'The words after the fixed program and arguments, separated by spaces' },
            timeout_seconds: { type: 'integer', minimum: 1, maximum: 600, default: 60 },
          },
        },
      },
    },
  };
  return kind;
}

export default commandKind({
  key: 'command',
  flag: 'command',
  label: 'cmd',
  word: 'command',
  noun: 'command target',
  countNoun: 'command target(s)',
  sample: [{
    name: 'disk-report',
    program: '/usr/local/bin/report',
    args: ['--format', 'text'],
    env: { REPORT_TOKEN: { fromEnv: 'REPORT_TOKEN' } },
    description: 'disk usage report',
    allow: ['usage *', 'summary'],
  }],
  tool: 'command_exec',
  title: 'Command target',
  description: TOOL_TEXT,
  bullet: 'run one allowlisted command of a command target.',
});
