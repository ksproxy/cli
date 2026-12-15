import { InventoryError, checkInteger, checkSecretVariable } from '../../checks.js';
import {
  REDIS_STRINGS, STRING_TEXTS, describe, hiddenParts, readConnectionString, tlsAsked, unusedNote, unusedOptions,
} from '../engines/connection-string.js';
import { escapeText } from '../engines/resp.js';

// The connection string of a redis target from a variable, uriEnv: redis:// or rediss://, with the user, the password,
// the server and the database. withUri wraps the kind object of src/kinds/redis/index.js, so that every part of it that
// connects (tunnelTo, open, perform, doctor) gets the filled target, and the target as the inventory and the session
// record hold it never has a part of the string. The host check of the kind is given to withUri, so that this file does
// not import the kind's file, which imports it.

// The host that the kind checks an entry with uriEnv with, which names none; the target gets null there at once.
const STAND_IN_HOST = 'host';
// The default port of redis, for a string without one.
const DEFAULT_PORT = 6379;
const DB_TEXT = 'db: must be an integer from 0 to 65535';

// The text, after the name of the variable, of a string that asks for TLS when the entry does not name tls.
export const TLS_ASKED = ' asks for TLS; set "tls": true on the target, or name "tls" yourself to accept less';
// What perform throws when the secrets of a target no longer make its connection, after an open that checked them.
export const NO_CONNECTION = 'the secrets of this target no longer give a connection that ksproxy can use';

// The checks of the written fields, which every part of a string passes, also one that the entry overrides. Each
// throws with the text of the field and no value. The path is the db: 1 to 5 digits (Number would take 1e2 as 100),
// then the range of a written db.
function stringChecks(checkHost) {
  return {
    host: (value) => checkHost(value, ''),
    port: (value) => checkInteger(value, null, 1, 65535, 'port'),
    database: (value) => {
      if (!/^[0-9]{1,5}$/.test(value)) throw new InventoryError(DB_TEXT);
      return checkInteger(Number(value), null, 0, 65535, 'db');
    },
  };
}

// The string of an entry that takes it from a variable: { uriEnv, tlsNamed } after the rules of the entry. The string
// names the server, so host and port are refused; userEnv needs passwordEnv, since a password in the string belongs to
// the user in the string; one variable in two places would show the password as another part, also userEnv and
// passwordEnv.
function checkUriEnv(entry, where) {
  for (const field of ['host', 'port']) {
    if (entry[field] !== undefined) throw new InventoryError(`${where}: give uriEnv or ${field}, not both`);
  }
  const uriEnv = checkSecretVariable(entry.uriEnv, `${where}: uriEnv`, 'the connection string');
  for (const [field, holds] of [['passwordEnv', 'the password'], ['userEnv', 'the user name']]) {
    if (entry[field] === uriEnv) {
      throw new InventoryError(`${where}: uriEnv: names the same variable as ${field}; the connection string and ${holds} each need a variable of their own`);
    }
  }
  if (entry.userEnv !== undefined && entry.userEnv === entry.passwordEnv) {
    throw new InventoryError(`${where}: userEnv: names the same variable as passwordEnv; the user name and the password each need a variable of their own`);
  }
  if (entry.userEnv !== undefined && entry.passwordEnv === undefined) {
    throw new InventoryError(`${where}: userEnv next to uriEnv needs passwordEnv; the password in the string belongs to the user in the string`);
  }
  return { uriEnv, tlsNamed: entry.tls !== undefined };
}

// The target that a connection uses, filled from the string of uriEnv: { target, values, notes } or { error }, whose
// text names the variable, never a part of the string. values are the user and the password of the string under the
// names the filled target gives them in userEnv and passwordEnv (the user under "<uriEnv> user", the password under
// uriEnv), for the secrets of the inner kind. The entry wins for each part it names (db, userEnv and passwordEnv);
// the string's own part is checked all the same. An entry that does not name tls has none, so a string that asks for
// TLS (rediss:// or an option) is refused; an entry that names tls wins, and the TLS options are then not used. A
// user without a password is refused; a password without a user is sent alone; no login at all gives a note, since a
// string that was cut at a raw "#" looks the same. A target without uriEnv is the same object. checkHost is the host
// check of the kind.
export function redisConnection(target, secrets, checkHost) {
  if (target.uriEnv === undefined) return { target, values: {}, notes: [] };
  const name = target.uriEnv;
  const read = readConnectionString(secrets[name], { ...REDIS_STRINGS, check: stringChecks(checkHost) });
  if (read.error !== undefined) return { error: describe(name, read) };
  if (!target.tlsNamed) {
    const asked = tlsAsked(read).level;
    if (asked === 'unknown') return { error: describe(name, STRING_TEXTS.tlsUnknown) };
    if (asked !== 'nothing') return { error: describe(name, TLS_ASKED) };
  }
  const values = {};
  let { passwordEnv, userEnv } = target;
  if (passwordEnv === null && read.password !== '') {
    passwordEnv = name;
    values[name] = read.password;
  }
  if (userEnv === null && read.user !== '') {
    if (passwordEnv === null) return { error: describe(name, STRING_TEXTS.userWithoutPassword) };
    userEnv = `${name} user`;
    values[userEnv] = read.user;
  }
  const note = unusedNote(withRediss(unusedOptions(read, { tls: !target.tlsNamed }), read, target));
  const notes = [...(note === null ? [] : [describe(name, note)]), ...(passwordEnv === null ? [describe(name, STRING_TEXTS.noLogin)] : [])];
  return {
    target: {
      ...target,
      host: read.host,
      port: read.port ?? DEFAULT_PORT,
      db: target.db ?? (read.database === '' ? 0 : Number(read.database)),
      userEnv,
      passwordEnv,
    },
    values,
    notes,
  };
}

// The unused options with rediss first when the entry names "tls": false and the string is rediss://: its TLS is not
// used, as an option of the string that the entry overrides. rediss is a fixed word, never a part of the string.
function withRediss(unused, read, target) {
  return read.scheme === 'rediss' && target.tls === false ? { ...unused, known: ['rediss', ...unused.known] } : unused;
}

// escapeText as the printed forms that hiddenParts takes.
const escapedForms = (value) => [escapeText(value)];

// The user of the string that the target sends, as it is and escaped (once when both are the same), or none: when the
// entry has userEnv, or the string cannot be read or has no user. Redis hides the user name, as it hides the value of
// userEnv.
function userForms(target, secrets) {
  if (target.userEnv !== null) return [];
  const read = readConnectionString(secrets[target.uriEnv], REDIS_STRINGS);
  return read.error !== undefined || read.user === '' ? [] : [...new Set([read.user, escapeText(read.user)])];
}

// The texts to hide for the string of a target other than its user: hiddenParts with escapeText. Never throws.
const secretForms = (target, secrets) => hiddenParts(secrets[target.uriEnv], escapedForms);

// Every text to hide for the string of a target: secretForms, and the user. Never throws.
function stringForms(target, secrets) {
  return [...secretForms(target, secrets), ...userForms(target, secrets)];
}

// What the inner kind gets: the filled target, and the secrets with the user and the password of the string and every
// text to hide under names that are no variable (the doctor check of the kind hides every value of its secrets); a
// target without uriEnv gets its own target and secrets. { target, secrets, notes } or { error }.
function innerOf(target, secrets, checkHost) {
  const made = redisConnection(target, secrets, checkHost);
  if (made.error !== undefined) return made;
  if (made.target === target) return { target, secrets, notes: [] };
  const hidden = Object.fromEntries(stringForms(target, secrets).map((text, i) => [`${target.uriEnv} hidden ${i}`, text]));
  return { target: made.target, secrets: { ...secrets, ...hidden, ...made.values }, notes: made.notes };
}

// The opened entry with the filled target; the tunnel, which start puts on the entry as a property that a spread does
// not copy, stays, not enumerable.
function withTarget(opened, target) {
  const copy = { ...opened, target };
  return opened.tunnel === undefined ? copy : Object.defineProperty(copy, 'tunnel', { value: opened.tunnel, enumerable: false });
}

// The text of a target with uriEnv in the menu and the opening line: the variable, never a part of the string.
const named = (target) => `connection string from ${target.uriEnv}`;

// The login that an entry with uriEnv names itself, after a comma, or nothing: the login of the string is not named.
function loginText(target) {
  if (target.passwordEnv === null) return '';
  if (target.userEnv === null) return `, password from ${target.passwordEnv}`;
  return `, user from ${target.userEnv} and password from ${target.passwordEnv}`;
}

// The redis kind with uriEnv: validate takes it, secrets names it first, the hint and the opening line name the
// variable, record carries uriEnv and tlsNamed, hiddenForms adds the hidden parts of the string, and tunnelTo, open,
// perform and doctor get the filled target. checkHost is checkHostName of the kind. A target without uriEnv goes to the
// kind as it is.
export function withUri(kind, checkHost) {
  return {
    ...kind,
    validate(entry, where, ctx) {
      if (entry.uriEnv === undefined) return kind.validate(entry, where, ctx);
      const uri = checkUriEnv(entry, where);
      const { uriEnv, ...rest } = entry;
      const checked = kind.validate({ ...rest, host: STAND_IN_HOST }, where, ctx);
      return {
        ...checked, host: null, port: null, db: rest.db === undefined ? null : checked.db, ...uri,
      };
    },
    secrets(target) {
      const own = kind.secrets(target);
      return target.uriEnv === undefined ? own : { ...own, env: [target.uriEnv, ...own.env] };
    },
    hint(target) {
      if (target.uriEnv === undefined) return kind.hint(target);
      return target.description ? `${named(target)} - ${target.description}` : named(target);
    },
    // The variable in place of the address, then what the entry names: TLS, a db that is not 0, its own login. The
    // login of the string is not named.
    openingMessage(target) {
      if (target.uriEnv === undefined) return kind.openingMessage(target);
      const tls = target.tls ? ' over TLS' : '';
      const db = target.db === null || target.db === 0 ? '' : `, database ${target.db}`;
      return `${named(target)}${tls}${db}${loginText(target)}`;
    },
    record(opened, options) {
      const recorded = kind.record(opened, options);
      const { target } = opened;
      return target.uriEnv === undefined ? recorded : { ...recorded, uriEnv: target.uriEnv, tlsNamed: target.tlsNamed };
    },
    // The forms of the values, and for a string every text that hiddenParts gives with escapeText, and its user.
    hiddenForms(target, secrets) {
      const own = kind.hiddenForms(target, secrets);
      return target.uriEnv === undefined ? own : [...own, ...stringForms(target, secrets)];
    },
    // The forms of hiddenForms that are only the user of the string, which start does not count in its warning on
    // short secrets: the user default of many providers is hidden, but it is no secret that hiding could give away. A
    // form that is also a form of a secret (a password equal to the user) is left out of this list, so it is counted.
    userForms(target, secrets) {
      if (target.uriEnv === undefined) return [];
      const secret = [...kind.hiddenForms(target, secrets), ...secretForms(target, secrets)];
      return userForms(target, secrets).filter((form) => !secret.includes(form));
    },
    // The server of a string comes from the secrets, which start gives here; a string that does not make a connection
    // gives its text, so the target is skipped before any tunnel is made.
    tunnelTo(target, secrets) {
      if (target.uriEnv === undefined) return kind.tunnelTo(target);
      const made = redisConnection(target, secrets, checkHost);
      return made.error === undefined ? kind.tunnelTo(made.target) : { error: made.error };
    },
    // The connection is made first, so that a target whose secrets do not make one is skipped and never remembered.
    open(target, ctx) {
      const inner = innerOf(target, ctx.secrets, checkHost);
      if (inner.error !== undefined) return { ok: false, error: inner.error };
      const opened = kind.open(inner.target, { ...ctx, secrets: inner.secrets });
      return inner.notes.length === 0 ? opened : { ...opened, notes: inner.notes };
    },
    perform(target, decision, ctx) {
      const inner = innerOf(target, ctx.secrets, checkHost);
      if (inner.error !== undefined) throw new Error(NO_CONNECTION);
      return kind.perform(inner.target, decision, { ...ctx, secrets: inner.secrets });
    },
    async doctor(opened, ctx) {
      const inner = innerOf(opened.target, ctx.secrets, checkHost);
      if (inner.error !== undefined) return { ok: false, detail: inner.error };
      return kind.doctor(withTarget(opened, inner.target), { ...ctx, secrets: inner.secrets });
    },
  };
}
