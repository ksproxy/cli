import { InventoryError, checkInteger, checkSecretVariable } from '../../inventory/checks.js';
import {
  MYSQL_STRINGS, POSTGRES_STRINGS, STRING_TEXTS, channelBinding, describe, gssRequired, hiddenParts, isCaFileOption, isTlsOption,
  readConnectionString, requireAuth, tlsAsked,
  unusedNote, unusedOptions,
} from './connection-string.js';
import { checkDbHost, checkDbName } from './sql-service.js';
import {
  NO_CONNECTION, STAND_IN_HOST, checkUriEnv, hiddenEntries, withTarget,
} from './string-target.js';

export { NO_CONNECTION };

// The parts of a postgres or mysql connection that come from the secrets: the whole connection string from uriEnv, and
// the user name from userEnv. withConnection wraps the kind object that sqlServiceKind builds, so that every part of it
// that connects (tunnelTo, open, perform, doctor) gets the filled target, and the target as the inventory and the
// session record hold it never has a value of a secret.

// A user name that passes checkDbName: the kind checks an entry with userEnv with it in place of user, and the target
// gets null there at once.
const STAND_IN_USER = 'user';
// The database that the kind checks an entry with uriEnv without one with (the host is STAND_IN_HOST of
// string-target.js); the target gets null there at once.
const STAND_IN_DATABASE = 'database';

// What each kind reads in a string: its schemes and drivers, its default port, whether it reads the login options of
// libpq (channel_binding, require_auth and gssencmode), and whether the host localhost means the local socket file:
// the mysql client then uses the socket and drops the port, and a string never names a socket; through a tunnel the
// client gets the loopback address of the tunnel over TCP, and localhost is then the host of the route. The ports are
// those of the kinds (defaultPort of their spec); connectionOf is called with a target alone.
const KIND_STRINGS = {
  postgres: { strings: POSTGRES_STRINGS, port: 5432, loginOptions: true, socketLocalhost: false },
  mysql: { strings: MYSQL_STRINGS, port: 3306, loginOptions: false, socketLocalhost: true },
};

// Whether a host is localhost, in any letter case, also with a trailing dot.
const isLocalhost = (host) => /^localhost\.?$/i.test(host);

// The parts of a variable's name between "_" that make it a name of a password, which never belongs in userEnv.
const SECRET_NAME_PARTS = new Set(['PASS', 'PASSWORD', 'PWD', 'SECRET', 'TOKEN']);

// The checks of the written fields, which every part of a string passes, also one that the entry overrides. Each
// throws with the text of the field after a colon and no value: ": host: must be ...", "user: must be ...".
const STRING_CHECKS = {
  host: (value) => checkDbHost(value, ''),
  port: (value) => checkInteger(value, null, 1, 65535, 'port'),
  user: (value) => checkDbName(value, 'user'),
  database: (value) => checkDbName(value, 'database'),
};

// The texts, after the name of the variable, of a channel_binding that is neither require, prefer nor disable, of a
// require_auth that requireAuth cannot read, and of gssencmode=require. Each holds fixed words only.
const CHANNEL_BINDING_UNKNOWN = ' sets the option channel_binding to a value that ksproxy does not know; use require, prefer or disable';
const REQUIRE_AUTH_UNKNOWN = ' sets the option require_auth to a value that ksproxy does not know; list password, md5, gss, sspi, scram-sha-256 or none, each once, with a "!" in front of all of them or of none';
const GSS_REQUIRED = ' sets the option gssencmode to require, which ksproxy does not take from a string; for an encrypted connection set "tls" on the target';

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

// The user of an entry that takes it from a variable: { userEnv } after the rules of the entry, else null. A name with
// one of SECRET_NAME_PARTS is refused, so that a password swapped into userEnv never goes to the client as the user
// name, on its command line and in its error.
function checkUserEnv(entry, where) {
  if (entry.userEnv === undefined) return null;
  if (entry.user !== undefined) throw new InventoryError(`${where}: give user or userEnv, not both`);
  const userEnv = checkSecretVariable(entry.userEnv, `${where}: userEnv`, 'the user name');
  if (userEnv === entry.passwordEnv) {
    throw new InventoryError(`${where}: userEnv: names the same variable as passwordEnv; the user name and the password each need a variable of their own`);
  }
  if (userEnv.split('_').some((part) => SECRET_NAME_PARTS.has(part))) {
    throw new InventoryError(`${where}: userEnv: ${userEnv} is named like a password; a password belongs in passwordEnv, and userEnv names the variable of the user name`);
  }
  return { userEnv };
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
// one, and the TLS options are then not used; else they are compared with its tls (tlsRefusal). On postgres
// channel_binding=require is kept, prefer and disable are not used, any other value is refused; require_auth is kept
// when requireAuth reads it, not used when empty, else refused; gssencmode=require is refused, as ksproxy does not pass
// it on, and any other gssencmode is not used. On mysql these three are not used. tunnel: the target has a tunnel, for
// the texts of mysql. -> { channelBinding, requireAuth, notes } or { error }; requireAuth is null when not kept.
function stringOptions(read, target, name, tunnel) {
  const refused = target.tlsNamed ? null : tlsRefusal(tlsAsked(read), target, tunnel);
  if (refused !== null) return { error: describe(name, refused) };
  const libpq = KIND_STRINGS[target.kind].loginOptions;
  const binding = libpq ? channelBinding(read) : 'nothing';
  if (binding === 'unknown') return { error: describe(name, CHANNEL_BINDING_UNKNOWN) };
  const auth = libpq ? requireAuth(read) : { level: 'nothing' };
  if (auth.level === 'unknown') return { error: describe(name, REQUIRE_AUTH_UNKNOWN) };
  if (libpq && gssRequired(read)) return { error: describe(name, GSS_REQUIRED) };
  const used = { channelBinding: binding === 'require', requireAuth: auth.level === 'require' };
  const note = unusedNote(unusedOptions(withoutUsedTls(read, target), used));
  return { channelBinding: used.channelBinding, requireAuth: auth.methods ?? null, notes: note === null ? [] : [describe(name, note)] };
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
  if (own.socketLocalhost && isLocalhost(read.host) && !tunnel) return { error: describe(name, STRING_TEXTS.noServer) };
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
      ...(options.requireAuth === null ? {} : { requireAuth: options.requireAuth }),
    },
    password,
    notes: options.notes,
  };
}

// The user from userEnv, checked as a written user: { parts } or { error }, whose text names the variable, never its value.
function userPart(target, secrets, { checkUser = checkDbName }) {
  if (target.userEnv === undefined) return { parts: {} };
  try {
    return { parts: { user: checkUser(secrets[target.userEnv], `${target.userEnv}: user`) } };
  } catch (err) {
    return { error: err.message };
  }
}

// The parts of a connection that come from the secrets, in this order; each sees what the ones before it filled. A
// part gives { parts }, and may give the password and notes, or gives { error }.
const PARTS = [uriPart, userPart];

// The target that a connection uses, with the parts filled from the secrets, and the password: { target, password },
// with notes (texts for the owner, such as the options of a string that are not used) when there are some, or
// { error }. context.tunnel: the target has a tunnel, which changes only a text. context.checkUser: the kind's check of a user name
// from userEnv. A target with nothing from the secrets is the same object. Nothing of it is kept.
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

// The user of the string that the filled target connects as, and its printed forms, or none: when the entry names user
// or userEnv, the string's own user is not the one that connects. Only the doctor check hides it, as doctor hides the
// value of userEnv on the owner's screen; the output of a call shows it (shownSecrets).
function stringUserForms(target, filled, printedForms) {
  if (target.user !== null || target.userEnv !== undefined) return [];
  return [...new Set([filled.user, ...printedForms(filled.user)])];
}

// The hidden parts of the string of a target (hiddenParts, with the printed forms of the kind) and the user of the
// string (stringUserForms) as hiddenEntries of string-target.js: the doctor check of the inner kind hides every value
// of its secrets. None without uriEnv.
function stringEntries(target, filled, secrets, printedForms) {
  if (target.uriEnv === undefined) return {};
  return hiddenEntries(target.uriEnv, [...hiddenParts(secrets[target.uriEnv], printedForms), ...stringUserForms(target, filled, printedForms)]);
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
    secrets: { ...secrets, ...stringEntries(target, made.target, secrets, printedForms), [made.target.passwordEnv]: made.password },
    notes,
  };
}

// The result of the inner open with the notes of the connection after its own; a failed open, or no note, as it is.
function withNotes(opened, notes) {
  if (!opened.ok || notes.length === 0) return opened;
  return { ...opened, notes: [...(opened.notes ?? []), ...notes] };
}

// The text of the address of a target whose string or user comes from a variable, which names the variable and no
// part of the string; null for any other.
export function namedAddress(target, databaseKey = 'database') {
  if (target.uriEnv !== undefined) {
    return target.userEnv === undefined ? `connection string from ${target.uriEnv}` : `connection string from ${target.uriEnv}, user from ${target.userEnv}`;
  }
  if (target.userEnv === undefined) return null;
  return `user from ${target.userEnv} at ${target.host}:${target.port}/${target[databaseKey]}`;
}

// The kind with the parts from the secrets: validate takes uriEnv and userEnv, secrets names them (userEnv in users
// too), shownSecrets gives userEnv, hiddenForms adds the hidden parts of the string, and tunnelTo, open, perform and
// doctor get the filled target. spec is the spec of sqlServiceKind: its key and printedForms. A kind that KIND_STRINGS
// does not name reads no connection string: its entries keep uriEnv for the kind, which refuses it as an unknown field.
// Every other part of the kind is the same.
export function withConnection(kind, spec) {
  const readsString = Object.hasOwn(KIND_STRINGS, spec.key);
  return {
    ...kind,
    validate(entry, where, ctx) {
      const named = checkUserEnv(entry, where);
      const uri = readsString ? checkUriEnv(entry, where) : null;
      if (named === null && uri === null) return kind.validate(entry, where, ctx);
      const { userEnv, ...others } = entry;
      const { uriEnv, ...stringless } = others;
      const rest = readsString ? stringless : others;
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
      const made = connectionOf(target, secrets, { tunnel: true, checkUser: spec.checkUser });
      return made.error === undefined ? kind.tunnelTo(made.target) : { error: made.error };
    },
    // What open would refuse in these values, before it connects anywhere, as its text, which names the source and never a
    // value: for ksproxy validate.
    valueProblem(target, secrets, { tunnel }) {
      if (target.uriEnv === undefined && target.userEnv === undefined) return null;
      return connectionOf(target, secrets, { tunnel, checkUser: spec.checkUser }).error ?? null;
    },
    // The connection is made first, so that a target whose secrets do not make one is skipped and never remembered.
    // Its notes go after those of the kind.
    async open(target, ctx) {
      const inner = innerOf(target, ctx.secrets, spec.printedForms, { tunnel: ctx.tunnel !== undefined, checkUser: spec.checkUser });
      if (inner.error !== undefined) return { ok: false, error: inner.error };
      return withNotes(await kind.open(inner.target, { ...ctx, secrets: inner.secrets }), inner.notes);
    },
    perform(target, decision, ctx) {
      const inner = innerOf(target, ctx.secrets, spec.printedForms, { tunnel: ctx.opened?.tunnel !== undefined, checkUser: spec.checkUser });
      if (inner.error !== undefined) throw new Error(NO_CONNECTION);
      return kind.perform(inner.target, decision, { ...ctx, secrets: inner.secrets });
    },
    async doctor(opened, ctx) {
      const inner = innerOf(opened.target, ctx.secrets, spec.printedForms, { tunnel: opened.tunnel !== undefined, checkUser: spec.checkUser });
      if (inner.error !== undefined) return { ok: false, detail: inner.error };
      return kind.doctor(withTarget(opened, inner.target), { ...ctx, secrets: inner.secrets });
    },
  };
}
