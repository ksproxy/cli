import { InventoryError, checkInteger, checkSecretVariable } from '../../checks.js';
import {
  MYSQL_STRINGS, POSTGRES_STRINGS, STRING_TEXTS, channelBinding, describe, hiddenParts, isCaFileOption, isTlsOption,
  readConnectionString, tlsAsked,
  unusedNote, unusedOptions,
} from './connection-string.js';
import { checkDbHost, checkDbName } from './sql-service.js';

// The parts of a postgres or mysql connection that come from the secrets: the whole connection string from uriEnv, and
// the user name from userEnv. withConnection wraps the kind object that sqlServiceKind builds, so that every part of it
// that connects (tunnelTo, open, perform, doctor) gets the filled target, and the target as the inventory and the
// session record hold it never has a value of a secret.

// A user name that passes checkDbName: the kind checks an entry with userEnv with it in place of user, and the target
// gets null there at once.
const STAND_IN_USER = 'user';
// The host and the database that the kind checks an entry with uriEnv with, which names neither; the target gets null
// there at once.
const STAND_IN_HOST = 'host';
const STAND_IN_DATABASE = 'database';

// What each kind reads in a string: its schemes and drivers, its default port, and whether it keeps channel_binding.
// The ports are those of the kinds (defaultPort of their spec); connectionOf is called with a target alone.
const KIND_STRINGS = {
  postgres: { strings: POSTGRES_STRINGS, port: 5432, channelBinding: true },
  mysql: { strings: MYSQL_STRINGS, port: 3306, channelBinding: false },
};

// The checks of the written fields, which every part of a string passes, also one that the entry overrides. Each
// throws with the text of the field after a colon and no value: ": host: must be ...", "user: must be ...".
const STRING_CHECKS = {
  host: (value) => checkDbHost(value, ''),
  port: (value) => checkInteger(value, null, 1, 65535, 'port'),
  user: (value) => checkDbName(value, 'user'),
  database: (value) => checkDbName(value, 'database'),
};

// The text, after the name of the variable, of a channel_binding that is neither require, prefer nor disable.
export const CHANNEL_BINDING_UNKNOWN = ' sets the option channel_binding to a value that ksproxy does not know; use require, prefer or disable';

// The texts, after the name of the variable, of a string that asks for more TLS than an entry gives that does not name
// tls. The client of mysql is not known when the string is read, so its texts are fixed by the kind and the tunnel:
// the MariaDB client cannot require TLS without a check, and through a tunnel neither client can check a certificate.
const ASKS = ' asks for TLS';
const ACCEPT_LESS = 'or name "tls" yourself to accept less';
export const TLS_ASKED = Object.freeze({
  require: `${ASKS}; set "tls": "require" on the target, ${ACCEPT_LESS}`,
  verify: `${ASKS} with a checked certificate; set "tls": "verify" on the target, ${ACCEPT_LESS}`,
  caFile: `${ASKS} with a certificate checked against a CA file; set "tls": "verify" and "caFile" on the target, ${ACCEPT_LESS}`,
  mysqlRequire: `${ASKS}; set "tls": "require" (the MariaDB client needs "verify")`,
  mysqlRequireTunnel: `${ASKS}; set "tls": "require", or "prefer" with the MariaDB client`,
  mysqlVerifyTunnel: `${ASKS}; a checked certificate is not possible through a tunnel; name "tls": "require" or "prefer" to accept less`,
});
// What the tls of an entry gives, as the levels of tlsAsked.
const TLS_LEVELS = { prefer: 'nothing', require: 'require', verify: 'verify' };
const RANKS = ['nothing', 'require', 'verify'];

// What perform throws when the secrets of a target no longer make its connection, after an open that checked them.
export const NO_CONNECTION = 'the secrets of this target no longer give a connection that ksproxy can use';

// The user of an entry that takes it from a variable: { userEnv } after the rules of the entry, else null.
function checkUserEnv(entry, where) {
  if (entry.userEnv === undefined) return null;
  if (entry.user !== undefined) throw new InventoryError(`${where}: give user or userEnv, not both`);
  const userEnv = checkSecretVariable(entry.userEnv, `${where}: userEnv`, 'the user name');
  if (userEnv === entry.passwordEnv) {
    throw new InventoryError(`${where}: userEnv: names the same variable as passwordEnv; the user name and the password each need a variable of their own`);
  }
  return { userEnv };
}

// The string of an entry that takes it from a variable: { uriEnv, tlsNamed } after the rules of the entry, else null.
// The string names the server, so host and port are refused; a user of the entry needs passwordEnv, since a password in
// the string belongs to the user in the string; one variable in two places would show the password as another part.
function checkUriEnv(entry, where) {
  if (entry.uriEnv === undefined) return null;
  for (const field of ['host', 'port']) {
    if (entry[field] !== undefined) throw new InventoryError(`${where}: give uriEnv or ${field}, not both`);
  }
  const uriEnv = checkSecretVariable(entry.uriEnv, `${where}: uriEnv`, 'the connection string');
  for (const [field, holds] of [['passwordEnv', 'the password'], ['userEnv', 'the user name']]) {
    if (entry[field] === uriEnv) {
      throw new InventoryError(`${where}: uriEnv: names the same variable as ${field}; the connection string and ${holds} each need a variable of their own`);
    }
  }
  const login = ['user', 'userEnv'].find((field) => entry[field] !== undefined);
  if (login !== undefined && entry.passwordEnv === undefined) {
    throw new InventoryError(`${where}: ${login} next to uriEnv needs passwordEnv; the password in the string belongs to the user in the string`);
  }
  return { uriEnv, tlsNamed: entry.tls !== undefined };
}

// The text of a string whose TLS options ask for more than the tls of an entry that does not name it, or null. caFile
// without tls is verify already (validate). A TLS option that cannot be read, or a client certificate, gives tlsUnknown.
// Asking for nothing, or no more than the entry gives, passes: the entry's tls is used, as it is.
function tlsRefusal(asked, target, tunnel) {
  if (asked.level === 'unknown') return STRING_TEXTS.tlsUnknown;
  const needsCa = asked.caFile && target.caFile === null;
  if (RANKS.indexOf(asked.level) <= RANKS.indexOf(TLS_LEVELS[target.tls]) && !needsCa) return null;
  const mysql = target.kind === 'mysql';
  if (asked.level === 'verify') {
    if (mysql && tunnel) return TLS_ASKED.mysqlVerifyTunnel;
    return needsCa ? TLS_ASKED.caFile : TLS_ASKED.verify;
  }
  if (!mysql) return TLS_ASKED.require;
  if (tunnel) return TLS_ASKED.mysqlRequireTunnel;
  // The MariaDB client cannot require TLS without a check, so its way is verify.
  return target.client === 'mariadb' ? TLS_ASKED.verify : TLS_ASKED.mysqlRequire;
}

// The read string without the TLS options that the kind used: none when the entry names tls; else all, but a CA file
// that the caFile of the entry replaces, which the note then names.
function withoutUsedTls(read, target) {
  if (target.tlsNamed) return read;
  const replaced = (option) => target.caFile !== null && isCaFileOption(option.key) && option.value !== '';
  return { ...read, options: read.options.filter((option) => !isTlsOption(option.key) || replaced(option)) };
}

// The parts of a string that connectionOf takes, or an error: the options. An entry that names tls wins, also a weaker
// one, and the TLS options are then not used; else they are compared with its tls (tlsRefusal). channel_binding=require
// is kept on postgres; prefer and disable are not used, any other value is refused. tunnel: the target has a tunnel,
// for the texts of mysql. -> { channelBinding, notes } or { error }.
function stringOptions(read, target, name, tunnel) {
  const refused = target.tlsNamed ? null : tlsRefusal(tlsAsked(read), target, tunnel);
  if (refused !== null) return { error: describe(name, refused) };
  const binding = KIND_STRINGS[target.kind].channelBinding ? channelBinding(read) : 'nothing';
  if (binding === 'unknown') return { error: describe(name, CHANNEL_BINDING_UNKNOWN) };
  const note = unusedNote(unusedOptions(withoutUsedTls(read, target), { channelBinding: binding === 'require' }));
  return { channelBinding: binding === 'require', notes: note === null ? [] : [describe(name, note)] };
}

// The host, port, database and user from uriEnv, and the password: { parts, password, notes } or { error }, whose text
// names the variable, never a part of the string. A part that the entry names wins (database, user, and the password
// of passwordEnv); the string's own part is checked all the same. A part that neither gives is an error; an empty
// password counts as none, so that the client never looks for a stored one. Without passwordEnv the filled target
// names uriEnv as its passwordEnv, and innerOf puts the password there.
function uriPart(target, secrets, { tunnel = false }) {
  if (target.uriEnv === undefined) return { parts: {} };
  const name = target.uriEnv;
  const own = KIND_STRINGS[target.kind];
  const read = readConnectionString(secrets[name], { ...own.strings, check: STRING_CHECKS });
  if (read.error !== undefined) return { error: describe(name, read) };
  const options = stringOptions(read, target, name, tunnel);
  if (options.error !== undefined) return options;
  const userNamed = target.user !== null || target.userEnv !== undefined;
  if (!userNamed && read.user === '') return { error: describe(name, STRING_TEXTS.noUser) };
  const password = target.passwordEnv === null ? read.password : secrets[target.passwordEnv];
  if (password === '') return { error: describe(name, STRING_TEXTS.noPassword) };
  const database = target.database ?? read.database;
  if (database === '') return { error: describe(name, STRING_TEXTS.noDatabase) };
  return {
    parts: {
      host: read.host,
      port: read.port ?? own.port,
      database,
      ...(userNamed ? {} : { user: read.user }),
      passwordEnv: target.passwordEnv ?? name,
      ...(options.channelBinding ? { channelBinding: 'require' } : {}),
    },
    password,
    notes: options.notes,
  };
}

// The user from userEnv, checked as a written user: { parts } or { error }, whose text names the variable, never its value.
function userPart(target, secrets) {
  if (target.userEnv === undefined) return { parts: {} };
  try {
    return { parts: { user: checkDbName(secrets[target.userEnv], `${target.userEnv}: user`) } };
  } catch (err) {
    return { error: err.message };
  }
}

// The parts of a connection that come from the secrets, in this order; each sees what the ones before it filled. A
// part gives { parts }, and may give the password and notes, or gives { error }.
const PARTS = [uriPart, userPart];

// The target that a connection uses, with the parts filled from the secrets, and the password: { target, password },
// with notes (texts for the owner, such as the options of a string that are not used) when there are some, or
// { error }. context.tunnel: the target has a tunnel, which changes only a text. A target with nothing from the secrets
// is the same object. Nothing of it is kept.
export function connectionOf(target, secrets, context = {}) {
  let filled = target;
  let password;
  const notes = [];
  for (const part of PARTS) {
    const got = part(filled, secrets, context);
    if (got.error !== undefined) return { error: got.error };
    if (Object.keys(got.parts).length > 0) filled = { ...filled, ...got.parts };
    password = got.password ?? password;
    notes.push(...(got.notes ?? []));
  }
  return { target: filled, password: password ?? secrets[filled.passwordEnv], ...(notes.length === 0 ? {} : { notes }) };
}

// The hidden parts of the string of a target (hiddenParts, with the printed forms of the kind) under names that are no
// variable, for the secrets of the inner kind: its doctor check hides every value of them. None without uriEnv.
function hiddenEntries(target, secrets, printedForms) {
  if (target.uriEnv === undefined) return {};
  return Object.fromEntries(hiddenParts(secrets[target.uriEnv], printedForms).map((text, i) => [`${target.uriEnv} hidden ${i}`, text]));
}

// What the inner kind gets: the filled target, and the secrets with the hidden parts of the string and the password
// under the passwordEnv of that target; a target with nothing from the secrets gets its own target and secrets.
// context as connectionOf takes it. { target, secrets, notes } or { error }.
function innerOf(target, secrets, printedForms, context) {
  const made = connectionOf(target, secrets, context);
  if (made.error !== undefined) return made;
  const notes = made.notes ?? [];
  if (made.target === target) return { target, secrets, notes };
  return {
    target: made.target,
    secrets: { ...secrets, ...hiddenEntries(target, secrets, printedForms), [made.target.passwordEnv]: made.password },
    notes,
  };
}

// The result of the inner open with the notes of the connection after its own; a failed open, or no note, as it is.
function withNotes(opened, notes) {
  if (!opened.ok || notes.length === 0) return opened;
  return { ...opened, notes: [...(opened.notes ?? []), ...notes] };
}

// The opened entry with the filled target: the entry itself when the target is the same, else a copy of every own
// property of it, so that the tunnel, which start puts on the entry as a property that a spread does not copy, stays.
function withTarget(opened, target) {
  if (target === opened.target) return opened;
  return Object.defineProperties({}, {
    ...Object.getOwnPropertyDescriptors(opened),
    target: {
      value: target, enumerable: true, writable: true, configurable: true,
    },
  });
}

// The text of the address of a target whose string or user comes from a variable, which names the variable and no
// part of the string; null for any other.
export function namedAddress(target) {
  if (target.uriEnv !== undefined) {
    return target.userEnv === undefined ? `connection string from ${target.uriEnv}` : `connection string from ${target.uriEnv}, user from ${target.userEnv}`;
  }
  if (target.userEnv === undefined) return null;
  return `user from ${target.userEnv} at ${target.host}:${target.port}/${target.database}`;
}

// The kind with the parts from the secrets: validate takes uriEnv and userEnv, secrets names them (userEnv in users
// too), shownSecrets gives userEnv, hiddenForms adds the hidden parts of the string, and tunnelTo, open, perform and
// doctor get the filled target. spec is the spec of sqlServiceKind: its printedForms. Every other part of the kind is
// the same.
export function withConnection(kind, spec) {
  return {
    ...kind,
    validate(entry, where, ctx) {
      const named = checkUserEnv(entry, where);
      const uri = checkUriEnv(entry, where);
      if (named === null && uri === null) return kind.validate(entry, where, ctx);
      const { userEnv, uriEnv, ...rest } = entry;
      const standIn = uri === null ? { user: STAND_IN_USER } : {
        host: STAND_IN_HOST,
        user: rest.user ?? STAND_IN_USER,
        database: rest.database ?? STAND_IN_DATABASE,
        passwordEnv: rest.passwordEnv ?? uri.uriEnv,
      };
      const checked = kind.validate({ ...rest, ...standIn }, where, ctx);
      return {
        ...checked,
        ...(named === null ? {} : { user: null, ...named }),
        ...(uri === null ? {} : {
          host: null,
          port: null,
          database: rest.database === undefined ? null : checked.database,
          user: rest.user === undefined ? null : checked.user,
          passwordEnv: rest.passwordEnv ?? null,
          ...uri,
        }),
      };
    },
    secrets(target) {
      const own = [target.uriEnv, target.userEnv].filter((name) => name !== undefined);
      if (own.length === 0) return kind.secrets(target);
      const { env, files } = kind.secrets(target);
      return { env: [...own, ...env.filter((name) => name !== null)], files, ...(target.userEnv === undefined ? {} : { users: [target.userEnv] }) };
    },
    // The variables whose values the core does not hide in the output of a call: the user name, which is in names
    // such as shop_orders. Only by name: a password equal to the user name stays hidden.
    shownSecrets(target) {
      return target.userEnv === undefined ? [] : [target.userEnv];
    },
    // The forms of the password of passwordEnv, and for a string every text that hiddenParts gives with the printed
    // forms of the kind: the password as written and decoded, guesses of a broken one, the whole string.
    hiddenForms(target, secrets) {
      if (target.uriEnv === undefined) return kind.hiddenForms(target, secrets);
      const own = target.passwordEnv === null ? [] : kind.hiddenForms(target, secrets);
      return [...own, ...hiddenParts(secrets[target.uriEnv], spec.printedForms)];
    },
    // The server of a string comes from the secrets, which start gives here; a string that does not make a connection
    // gives its text, so the target is skipped before any tunnel is made.
    tunnelTo(target, secrets) {
      if (target.uriEnv === undefined) return kind.tunnelTo(target);
      const made = connectionOf(target, secrets, { tunnel: true });
      return made.error === undefined ? kind.tunnelTo(made.target) : { error: made.error };
    },
    // The connection is made first, so that a target whose secrets do not make one is skipped and never remembered.
    // Its notes go after those of the kind.
    async open(target, ctx) {
      const inner = innerOf(target, ctx.secrets, spec.printedForms, { tunnel: ctx.tunnel !== undefined });
      if (inner.error !== undefined) return { ok: false, error: inner.error };
      return withNotes(await kind.open(inner.target, { ...ctx, secrets: inner.secrets }), inner.notes);
    },
    perform(target, decision, ctx) {
      const inner = innerOf(target, ctx.secrets, spec.printedForms, {});
      if (inner.error !== undefined) throw new Error(NO_CONNECTION);
      return kind.perform(inner.target, decision, { ...ctx, secrets: inner.secrets });
    },
    async doctor(opened, ctx) {
      const inner = innerOf(opened.target, ctx.secrets, spec.printedForms, { tunnel: opened.tunnel !== undefined });
      if (inner.error !== undefined) return { ok: false, detail: inner.error };
      return kind.doctor(withTarget(opened, inner.target), { ...ctx, secrets: inner.secrets });
    },
  };
}
