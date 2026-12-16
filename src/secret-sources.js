import { runSecretCommand } from './secret-command.js';

// The sources of a secret, in order: the variable read at start (held), the command that the inventory's secrets name
// for it (commands), the value remembered in the store (vault), and one hidden question in the terminal (only when ask
// is true and the terminal can ask). One object per project of a start: a name is looked up once, and its result is
// kept until clear, also when it is an error or an empty answer. A cache entry holds the promise of { value, from },
// from being env, command, store or typed, or of { error }, and whether remember already took it. The error of a name that
// nothing could ask for (ask false, or a terminal that cannot ask) has unasked: true, so that a key alone may be tried. A value is never
// put in a text: every error text is a fixed one or one of runSecretCommand and the store, which hold none.
// Two options are for a reconnect; their defaults keep a start and doctor as they were. commandsOnTerminal false runs
// a command without the terminal (its input /dev/null, its standard error never shown) and outside the terminal lock.
// beforeStore is called once for this object, just before its first read of the store, also when that read then
// fails, and never when the store is not read; it is given nothing, its result is not used, and a throw of it rejects
// that lookup before the store is read: it counts as called only once it returned, so the next read calls it again.
export function secretSources({
  held, commands, commandEnv, vault, terminal, ask, label = '', signal, say, runner,
  commandsOnTerminal = true, beforeStore = () => {},
}) {
  const cache = new Map();
  const notSet = (name) => ({ error: `${name} is not set` });
  let storeTold = false;

  // On the terminal, the command runs inside the terminal lock, as it may ask a question there; without it, outside
  // the lock, as it cannot ask. Its error text is given unchanged. After a stop was asked, also while it waited for the
  // lock, it runs nothing.
  async function fromCommand(name) {
    const runIt = () => (signal?.aborted ? notSet(name) : runSecretCommand(
      name,
      commands[name].command,
      commandsOnTerminal ? { env: commandEnv, signal, runner } : {
        env: commandEnv, signal, runner, terminal: false,
      },
    ));
    const got = await (commandsOnTerminal ? terminal.exclusive(runIt) : runIt());
    return got.error ? got : { value: got.value, from: 'command' };
  }

  // The question takes the lock by itself; after a stop was asked while it waited, it asks nothing.
  function fromQuestion(name, about) {
    if (!ask || !terminal.canAsk) return signal?.aborted ? notSet(name) : { ...notSet(name), unasked: true };
    return terminal.exclusive(async () => {
      if (signal?.aborted) return notSet(name);
      const answer = await terminal.ask(`${label}${name} for ${about} (hidden, Enter to skip): `);
      return answer.cancelled || answer.value === '' ? notSet(name) : { value: answer.value, from: 'typed' };
    });
  }

  // The four sources in order. The store is read outside the lock: its own unlock takes the lock when it asks. After a
  // stop was asked, the store is not read: it could run a keychain program or ask for the passphrase.
  async function find(name, about) {
    const value = held.get(name);
    if (value) return { value, from: 'env' };
    if (Object.hasOwn(commands, name)) return fromCommand(name);
    if (signal?.aborted) return notSet(name);
    // Marked once the call returned: after a throw, the next read tells first again.
    if (!storeTold) {
      beforeStore();
      storeTold = true;
    }
    const stored = await vault.read('secret', name);
    if (stored.error) return { error: stored.error };
    if (stored.missing) return fromQuestion(name, about);
    // ksproxy writes a secret to the store only as a text that is not empty: anything else is damaged.
    if (typeof stored.value !== 'string' || stored.value === '') {
      return { error: `${name}: the remembered value cannot be read; replace it with ksproxy secrets set ${name}` };
    }
    return { value: stored.value, from: 'store' };
  }

  return {
    lookup(name, about) {
      if (!cache.has(name)) cache.set(name, { result: find(name, about), remembered: false });
      return cache.get(name).result;
    },
    // Writes the typed values of these names to the store, each at most once, and says what happened, without the value.
    // Each name is handled on its own: a throw stops no other name, and the first one is thrown again after the list.
    async remember(names) {
      let failure = null;
      for (const name of names) {
        const entry = cache.get(name);
        if (entry === undefined || entry.remembered) continue;
        // Marked before the wait, so that two calls at once never write a name twice.
        entry.remembered = true;
        try {
          const got = await entry.result;
          // Nothing is written once a stop was asked: the write could make the store and ask for a passphrase.
          if (got.from !== 'typed' || signal?.aborted) continue;
          const written = await vault.write('secret', name, got.value);
          // A stop asked while the store was made or written: its answer is the stop's, so no line is shown.
          if (written.error && signal?.aborted) continue;
          say(written.error ? `${name} was not remembered: ${written.error}` : `remembered ${name}`);
        } catch (err) {
          failure ??= { err };
        }
      }
      if (failure !== null) throw failure.err;
    },
    clear() {
      cache.clear();
    },
  };
}
