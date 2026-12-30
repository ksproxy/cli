import {
  InventoryError, absolutePath, isObject, isSecretName, sessionVariable,
} from '../inventory/checks.js';
import { secretNameOf, shownAbout } from './credentials.js';
import {
  SECRET_MAX_BYTES, UNUSABLE_VALUE, runSecretCommand, valueOf,
} from './secret-command.js';
import { FileProblem, readLimitedFile } from '../inventory/trust.js';
import { sayText } from '../texts/say.js';
import { BRACES } from '../texts/values.js';

// The field beside from in a source object of the inventory, by the word of from.
const SOURCE_FIELDS = {
  secret: 'key', env: 'key', file: 'key', bash: 'args',
};
// A line end or a NUL character, for the one line of bash; any control character, for a path.
const NOT_ONE_LINE = /[\r\n\u0000]/;
// Variables that make bash run a file first, or trace its commands with their values: a bash source never gets them.
const BASH_SETTINGS = ['BASH_ENV', 'ENV', 'SHELLOPTS', 'BASHOPTS', 'BASH_XTRACEFD'];
const CONTROL = /[\u0000-\u001f\u007f]/;

// The check of a source object of the inventory: { from: "secret" | "env" | "file", key } or { from: "bash", args },
// with exactly these two keys. key of secret and env is a name with the rule of tokenEnv (checkSecretVariable), key of
// file a path, absolute or after ~/, and args one line that is not empty. at names the field, for example: postgres
// "shop-db": credentials.password; holds says what the field holds. Gives a frozen copy, the path expanded. No text
// repeats anything of raw, not even a key of it or a name that the session needs: a credential may stand there by
// mistake.
export function checkSource(raw, at, holds = 'value') {
  if (!isObject(raw)) throw new InventoryError(sayText('valSourceShape', { where: at, holds, ...BRACES }));
  const { from } = raw;
  if (typeof from !== 'string' || !Object.hasOwn(SOURCE_FIELDS, from)) {
    throw new InventoryError(sayText('valSourceFrom', { where: at }));
  }
  const field = SOURCE_FIELDS[from];
  if (Object.keys(raw).length !== 2 || !Object.hasOwn(raw, field)) {
    throw new InventoryError(sayText('valSourceFields', { where: at, from, field }));
  }
  const text = raw[field];
  if (from === 'bash') {
    if (typeof text !== 'string' || text.trim() === '' || NOT_ONE_LINE.test(text)) {
      throw new InventoryError(sayText('valSourceArgs', { where: at }));
    }
    return Object.freeze({ from, args: text });
  }
  if (from === 'file') {
    const file = absolutePath(text, `${at}: key`);
    if (CONTROL.test(file)) throw new InventoryError(sayText('valSourceFile', { where: at }));
    return Object.freeze({ from, key: file });
  }
  if (!isSecretName(text) || sessionVariable(text)) {
    throw new InventoryError(sayText('valSourceName', { where: at }));
  }
  return Object.freeze({ from, key: text });
}

// The text of a missing secret or variable as a line of start or doctor ends with it, after the key of credentials
// that named it and, for an ssh login that tried the key alone, the error of that try: the name, and whether it is a
// variable of env, which the store cannot give, or a whole file, which only --from-file sets. A text of another program that only ends alike is not one.
const NOT_SET = /^(?:[^\n]*; the key alone was tried: )?(?:(?:tunnel\.)?credentials\.[^:\n]{1,80}: |env\[[^\]\n]{0,80}\]: )?(?:secrets ([A-Za-z_]\w{0,127}) is not set; run ksproxy secrets set \1( --from-file PATH)?|env ([A-Za-z_]\w{0,127}) is not set|([A-Za-z_]\w{0,127}) is not set)$/;

export function notSetName(message) {
  const found = NOT_SET.exec(message);
  if (found === null) return null;
  const [, secret, whole, variable, old] = found;
  return { name: secret ?? variable ?? old, env: variable !== undefined, file: whole !== undefined };
}

// The end of the error of a stored value that cannot be used.
const replaceWith = (command) => sayText('whyReplace', { command });

// The result for the bytes that a source gave: { value, from }, or { error }: what, the words for the source, and what
// is wrong, then more.
function usable(bytes, from, what, more = '') {
  const got = valueOf(bytes);
  if (got.empty) return { error: sayText('whyEmpty', { what, more }) };
  if (got.unusable) return { error: sayText('whyHolds', { what, unusable: UNUSABLE_VALUE, more }) };
  return { value: got.value, from };
}

// The value of a file source: its content. Only a regular file is read (readLimitedFile), so a named pipe never blocks.
// The text of a failure names no path, only the code of the system.
function fromFile(file) {
  let bytes;
  try {
    // Room for a line end of two bytes, as for a command.
    bytes = readLimitedFile(file, { maxBytes: SECRET_MAX_BYTES + 2 });
  } catch (err) {
    return { error: err instanceof FileProblem ? sayText('secretFileProblem', { why: err.message }) : sayText('secretFileNotRead', { code: err.code }) };
  }
  return usable(bytes, 'file', sayText('whyFileWhat'));
}

// The values of the secrets of one project. lookup is for an old field (passwordEnv and the like), which names a
// variable. Its sources, in order: the variable read at start (held), the command that the inventory's secrets name for
// it (commands), the value remembered in the store (vault), and one hidden question in the terminal (only when ask is
// true and the terminal can ask). read is for a source object that checkSource gave, which has one source and no order:
// secret is the store, then the same hidden question; env the variable read at start; file the content of the file;
// bash the output of bash -c ARGS, run as a command of the inventory's secrets is. The store and the question of a name
// are shared by lookup and read, so a name is asked once. A text of read names the source, not the field of the
// inventory that holds it, which the caller adds.
// One object per project of a start: a name or a source is looked up once, and its result is kept until clear, also
// when it is an error or an empty answer. A cache entry holds the promise of { value, from }, from being env, command,
// store, typed, file or bash, or of { error }, and whether remember already took it. The error of a name of the store
// that nothing could ask for (ask false, or a terminal that cannot ask) has unasked: true, so that a key alone may be
// tried. A value is never put in a text: every error text is a fixed one or one of runSecretCommand and the store,
// which hold none.
// Two options are for a reconnect; their defaults keep a start and doctor as they were. commandsOnTerminal false runs
// a command without the terminal (its input /dev/null, its standard error never shown) and outside the terminal lock.
// beforeStore is called once for this object, just before its first read of the store, also when that read then
// fails, and never when the store is not read; it is given nothing, its result is not used, and a throw of it rejects
// that lookup before the store is read: it counts as called only once it returned, so the next read calls it again.
export function secretSources({
  held, commands, commandEnv, vault, terminal, ask, label = '', signal, say, runner,
  commandsOnTerminal = true, beforeStore = () => {}, now = () => new Date(), refs = new Map(),
}) {
  // By the name of an old field, or by the text of a source object: never the same key for both.
  const cache = new Map();
  // What the store or the question gave, by name, for both.
  const kept = new Map();
  const notSet = (name) => ({ error: sayText('whyNotSet', { name }) });
  let storeTold = false;

  // On the terminal, the command runs inside the terminal lock, as it may ask a question there; without it, outside
  // the lock, as it cannot ask. Its error text is given unchanged. After a stop was asked, also while it waited for the
  // lock, it runs nothing and gives stopped. own holds env.
  async function fromCommand(name, command, from, stopped, own = { env: commandEnv }) {
    const runIt = () => (signal?.aborted ? stopped : runSecretCommand(
      name,
      command,
      {
        ...own, signal, runner, ...(commandsOnTerminal ? {} : { terminal: false }),
      },
    ));
    const got = await (commandsOnTerminal ? terminal.exclusive(runIt) : runIt());
    return got.error ? got : { value: got.value, from };
  }

  // The question takes the lock by itself; after a stop was asked while it waited, it asks nothing.
  function fromQuestion(name, about) {
    if (!ask || !terminal.canAsk) return signal?.aborted ? { missing: true } : { missing: true, unasked: true };
    return terminal.exclusive(async () => {
      if (signal?.aborted) return { missing: true };
      const answer = await terminal.ask(sayText('whyAsk', { label, name, about: shownAbout(about) }));
      return answer.cancelled || answer.value === '' ? { missing: true } : { value: answer.value, from: 'typed' };
    });
  }

  // The store, then the question: { value, from }, { error }, or { missing: true }, with unasked when nothing could
  // ask. The store is read outside the lock: its own unlock takes the lock when it asks. After a stop was asked, the
  // store is not read: it could run a keychain program or ask for the passphrase.
  async function fromStore(name, about, item, whole) {
    if (signal?.aborted) return { missing: true };
    // Marked once the call returned: after a throw, the next read tells first again.
    if (!storeTold) {
      beforeStore();
      storeTold = true;
    }
    const stored = await vault.read('secret', name);
    if (stored.error) return { error: stored.error };
    // A whole file cannot be typed into the one-line question.
    if (stored.missing) return whole ? { missing: true } : fromQuestion(name, about);
    // ksproxy writes a secret to the store only as a text that is not empty: anything else is damaged.
    if (typeof stored.value !== 'string' || stored.value === '') {
      return { error: sayText('storeValueUnreadableReplace', { name }) };
    }
    // The date is kept beside the result, never in it: origins gives it, lookup does not.
    item.since = typeof stored.written === 'string' ? stored.written : null;
    return { value: stored.value, from: 'store' };
  }

  // What the store or the question gave for the name of entry, once for each name; a name without a value gets the
  // error text of the caller.
  async function storeOrQuestion(name, about, entry, error, whole = false) {
    const id = whole ? `file ${name}` : name;
    if (!kept.has(id)) {
      const item = { result: null, since: null, taken: false };
      kept.set(id, item);
      item.result = fromStore(name, about, item, whole);
    }
    entry.item = kept.get(id);
    const got = await entry.item.result;
    if (!got.missing) return got;
    return got.unasked ? { error, unasked: true } : { error };
  }

  // The four sources of an old field, in order. A value from the store loses one final line end, as a source object's
  // does (usable): secrets set --from-file keeps the file whole.
  async function find(name, about, entry) {
    const value = held.get(name);
    if (value) return { value, from: 'env' };
    if (Object.hasOwn(commands, name)) return fromCommand(name, commands[name].command, 'command', notSet(name));
    const got = await storeOrQuestion(name, about, entry, notSet(name).error);
    return got.from === 'store' ? usable(Buffer.from(got.value), 'store', name, replaceWith(sayText('whySetCommand', { name }))) : got;
  }

  // The one source of a source object. A variable that is set but empty is not set.
  const readers = {
    async secret({ key }, about, entry, whole) {
      const set = whole ? sayText('whySetFileCommand', { name: key }) : sayText('whySetCommand', { name: key });
      const got = await storeOrQuestion(key, about, entry, sayText('whyStoreNotSet', { name: key, command: set }), whole);
      return got.error ? got : usable(Buffer.from(got.value), got.from, sayText('whyStoreWhat', { name: key }), got.from === 'store' ? replaceWith(set) : '');
    },
    async env({ key }) {
      const value = held.get(key);
      if (!value) return { error: sayText('whyVariableNotSet', { name: key }) };
      // Node reads a byte that is not UTF-8 as U+FFFD: the value would be another one than the owner set.
      const what = sayText('whyVariableWhat', { name: key });
      if (value.includes('\uFFFD')) return { error: sayText('whyHolds', { what, unusable: UNUSABLE_VALUE, more: '' }) };
      return usable(Buffer.from(value), 'env', what);
    },
    async file({ key }) {
      return fromFile(key);
    },
    // A plain user name of credentials: no secret, and no source that origins lists.
    async plain({ value }) {
      return { value, from: 'plain' };
    },
    async bash({ args }) {
      const env = Object.fromEntries(Object.entries(commandEnv).filter(([name]) => !BASH_SETTINGS.includes(name)));
      return fromCommand('bash', ['bash', '-c', args], 'bash', { error: sayText('whyBashStopped') }, { env });
    },
  };

  // The result of the cache for id, looked up by start(entry) the first time. name is the one that origins lists, null
  // for a source that has none.
  function once(id, name, start) {
    if (!cache.has(id)) {
      const entry = {
        name, result: null, remembered: false, item: null, got: null,
      };
      cache.set(id, entry);
      entry.result = start(entry);
      // Kept once settled, for origins; a rejection is left to the caller.
      entry.result.then((got) => { entry.got = got; }, () => {});
    }
    return cache.get(id).result;
  }

  // The key of the cache for a name, or for a source object, whose text is no name. A plain user name has only a value.
  const idOf = (wanted) => (typeof wanted === 'string' ? wanted : JSON.stringify([wanted.from, wanted.key ?? wanted.args ?? wanted.value]));

  function read(source, about, whole = false) {
    const name = ['secret', 'env'].includes(source.from) ? source.key : null;
    // Only a secret of a whole file is read in another way (no question), so only it has a result of its own.
    const id = whole && source.from === 'secret' ? `file ${idOf(source)}` : idOf(source);
    return once(id, name, (entry) => readers[source.from](source, about, entry, whole));
  }

  return {
    // name is a variable's name, for an old field, or a reference of refs (credentialRefs of src/secrets/credentials.js), whose
    // source is read; its error names the key of credentials of about first.
    lookup(name, about) {
      const ref = refs.get(name);
      if (ref === undefined) return once(name, name, (entry) => find(name, about, entry));
      const field = ref.fields.get(about) ?? ref.field;
      return read(ref.source, about, ref.whole).then((got) => (got.error === undefined ? got : { ...got, error: `${field}: ${got.error}` }));
    },
    read,
    // Writes the typed values of these names and source objects to the store, each name at most once, and says what
    // happened, without the value. Each is handled on its own: a throw stops no other name, and the first one is thrown
    // again after the list.
    async remember(wanted) {
      let failure = null;
      for (const one of wanted) {
        const entry = cache.get(idOf(refs.get(one)?.source ?? one));
        if (entry === undefined || entry.remembered) continue;
        // Marked before the wait, so that two calls at once never write a name twice.
        entry.remembered = true;
        try {
          const got = await entry.result;
          // Nothing is written once a stop was asked: the write could make the store and ask for a passphrase.
          if (got.from !== 'typed' || signal?.aborted || entry.item.taken) continue;
          // A name that an old field and a source object share is written once.
          entry.item.taken = true;
          const { name } = entry;
          const written = await vault.write('secret', name, got.value);
          // A stop asked while the store was made or written: its answer is the stop's, so no line is shown.
          if (written.error && signal?.aborted) continue;
          if (!written.error) entry.item.since = now().toISOString();
          say(written.error ? sayText('whyNotRemembered', { name, why: written.error }) : sayText('whyRemembered', { name }));
        } catch (err) {
          failure ??= { err };
        }
      }
      if (failure !== null) throw failure.err;
    },
    // Where each name that was looked up has its value from, without any value: [{ name, source, since }], in the
    // order of the first lookup, source one of env, command, store and typed, since the date of the store's item
    // (store), or of the write of a typed value that remember wrote, else null. A name that has no value (an error, an
    // empty answer, a lookup that threw) or whose lookup still runs is left out: it waits for nothing, starts nothing,
    // and asks and reads nothing. skip, an array or a Set of names, leaves those names out: a kind's users variables
    // (kind.secrets(target).users) are looked up like the others but hold a user name, so the caller gives their union.
    // A file and a bash source have no name and are left out. A name of an old field and of a source object is listed
    // once for each place that its value came from. The caller reads it after the open and before clear.
    origins(skip = []) {
      const left = new Set([...skip].map(secretNameOf));
      const out = [];
      for (const { name, got, item } of cache.values()) {
        if (name === null || got === null || got.from === undefined || left.has(name)) continue;
        if (out.some((one) => one.name === name && one.source === got.from)) continue;
        out.push({ name, source: got.from, since: item?.since ?? null });
      }
      return out;
    },
    clear() {
      cache.clear();
      kept.clear();
    },
  };
}
