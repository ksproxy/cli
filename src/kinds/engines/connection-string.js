import net from 'node:net';
import { jsonForms } from '../shared.js';

// Reads the connection string of a database target: postgres, mysql and redis. It knows nothing of secrets, targets or
// inventory files; a kind gives the schemes it takes and the checks of its written fields. One function, cut, splits
// the raw text, and both readConnectionString and hiddenParts use it, so that the two never disagree on where the
// password is. new URL is not used: it drops tabs and line ends in silence, can read a password as a port, and its
// error holds the whole string.
//
// The texts. Every text here is meant to follow the name of the variable that held the string, directly: a sentence
// starts with a space (" cannot be read ...") and the text of a part's check with a colon (": user: must be ...").
// describe(name, result) joins them: "SHOP_DB_URI cannot be read ...", "SHOP_DB_URI: user: must be ...". No text holds
// any part of the string: only fixed words, the allowed schemes, and option names from fixed lists.

// The schemes, the drivers that may follow a "+", and whether "jdbc:" may stand in front, for each kind.
export const POSTGRES_STRINGS = Object.freeze({
  schemes: ['postgres', 'postgresql'], drivers: ['psycopg', 'psycopg2', 'asyncpg', 'pg8000'], jdbc: true,
});
export const MYSQL_STRINGS = Object.freeze({
  schemes: ['mysql', 'mariadb', 'mysql2'], drivers: ['pymysql', 'mysqldb', 'mysqlconnector', 'aiomysql', 'asyncmy'], jdbc: true,
});
export const REDIS_STRINGS = Object.freeze({ schemes: ['redis', 'rediss'], drivers: [], jdbc: false });

// The longest string, in UTF-8 bytes.
export const MAX_STRING_BYTES = 8192;

const HOW_TO_WRITE = 'write @ : / ? # % & and + in a user name or password as %40 %3A %2F %3F %23 %25 %26 %2B';
export const STRING_TEXTS = Object.freeze({
  cannotRead: ` cannot be read as a connection string; ${HOW_TO_WRITE}`,
  laterForm: ' holds a connection string in a form that ksproxy does not read; use a URL, or "host" with credentials.user and credentials.password',
  severalServers: ' names several servers; ksproxy connects to one',
  noServer: ' names no server that ksproxy can use',
  loginTwice: ' gives a login in two places',
  tlsUnknown: ' sets a TLS option that ksproxy cannot read; name "tls" on the target',
  noUser: ' names no user; the target needs credentials.user and credentials.password',
  noPassword: ' holds no password; add credentials.password to the target',
  noDatabase: ' names no database; add "database" to the target',
  userWithoutPassword: ' names a user without a password; add credentials.password to the target',
  noLogin: ' holds no login',
});

// Items joined as English: "a", "a or b", "a, b or c".
function listed(items, word) {
  return items.length === 1 ? items[0] : `${items.slice(0, -1).join(', ')} ${word} ${items.at(-1)}`;
}

// The text for a string whose scheme is not one of schemes.
export const otherScheme = (schemes) => ` does not hold a connection string that starts with ${listed(schemes.map((scheme) => `${scheme}://`), 'or')}`;
// The text for an option that would change the server, the login or the database; name is from the fixed list.
export const optionRefused = (name) => ` sets the option ${name}, which ksproxy does not take from a string`;

// The whole text: the name of the variable, then a text of this file, or the error of a result.
export function describe(name, result) {
  return `${name}${typeof result === 'string' ? result : result.error}`;
}

// The name of an option, or its value, as names are compared: without case, "-" and "_".
export const optionKey = (name) => name.toLowerCase().replace(/[-_]/g, '');

// Options that would change the server, the login or the database, by their key; the value is the name as printed.
const SERVER_OPTIONS = new Map([
  'host', 'hostaddr', 'port', 'user', 'username', 'password', 'dbname', 'database', 'databaseName', 'db', 'service',
  'passfile', 'options', 'socket', 'unixSocket', 'pghost', 'pgport', 'pgdbname', 'servicefile', 'localSocket', 'pipe',
  'namedPipe', 'protocol', 'sslhostname',
].map((name) => [optionKey(name), name]));
// The options that a note on unused options may name, by their key. Any other name is only counted: in a broken string
// it could be a piece of the password. One spelling per key: connectTimeout of the jdbc drivers is connect_timeout.
const KNOWN_OPTIONS = new Map([
  'schema', 'connection_limit', 'pool_timeout', 'pgbouncer', 'connect_timeout', 'application_name', 'allowPublicKeyRetrieval',
  'require_auth', 'gssencmode', 'channel_binding', 'target_session_attrs', 'currentSchema', 'prepareThreshold',
  'reWriteBatchedInserts', 'keepalives', 'serverTimezone', 'characterEncoding', 'useUnicode', 'charset', 'socketTimeout', 'sslsni',
  'sslcompression', 'gsslib', 'sslmode', 'ssl', 'sslcert', 'sslkey', 'sslrootcert', 'sslcrl', 'sslpassword', 'ssl_ca', 'sslaccept',
  'useSSL', 'requireSSL', 'verifyServerCertificate', 'tls', 'trustServerCertificate', 'trustCertificateKeyStoreUrl',
  'clientCertificateKeyStoreUrl',
].map((name) => [optionKey(name), name]));

// A control character (C0, DEL, C1), a line or paragraph separator, or half of a surrogate pair.
const CONTROL = /[\u0000-\u001f\u007f-\u009f\u2028\u2029]|\p{Cs}/u;
const HEAD = /^(jdbc:)?([A-Za-z][A-Za-z0-9.+-]*):\/\//i;
const SERVER = /^(?:\[([0-9A-Fa-f:.]+)\]|([A-Za-z0-9._-]*))(?::([0-9]{1,5}))?$/;
const OPTION = /^([A-Za-z][A-Za-z0-9_.-]*)=(.*)$/;

// The pieces of a string as text, nothing decoded, or null when it does not start with a scheme and "://". jdbc: whether
// "jdbc:" stands in front, in any letter case; scheme: as written, with a "+driver"; the authority runs to the first
// "/", "?" or "#"; the login is the authority before its first "@" (null without one), the user the login before its
// first ":", the password after it (null without one); the server is the authority after that "@"; the path runs from
// the end of the authority to the first "?" or "#", and the query is all after that "?" (null without one); tail is all
// after the authority. Never throws for a string.
function cut(text) {
  const head = HEAD.exec(text);
  if (head === null) return null;
  const rest = text.slice(head[0].length);
  const end = rest.search(/[/?#]/);
  const authority = end === -1 ? rest : rest.slice(0, end);
  const tail = rest.slice(authority.length);
  const at = authority.indexOf('@');
  const login = at === -1 ? null : authority.slice(0, at);
  const colon = login === null ? -1 : login.indexOf(':');
  const pathEnd = tail.search(/[?#]/);
  const path = pathEnd === -1 ? tail : tail.slice(0, pathEnd);
  const after = tail.slice(path.length);
  return {
    jdbc: head[1] !== undefined,
    scheme: head[2],
    authority,
    login,
    user: colon === -1 ? login : login.slice(0, colon),
    password: colon === -1 ? null : login.slice(colon + 1),
    server: authority.slice(at + 1),
    path,
    query: after.startsWith('?') ? after.slice(1) : null,
    tail,
  };
}

// Whether the text holds a connection string in a form that is left for later: key=value (psql, .NET, Azure for
// redis), Go's tcp( or unix(, or JSON. Such a text has no "://".
export function laterForm(text) {
  if (typeof text !== 'string' || text.includes('://')) return false;
  return /^\s*\{/.test(text) || /(?:^|@)(?:tcp|unix)\(/i.test(text) || text.includes('=');
}

// The scheme and the driver of the pieces, both in small letters, or null when they are not allowed.
function schemeOf(pieces, { schemes, drivers, jdbc }) {
  if (pieces === null || (pieces.jdbc && !jdbc)) return null;
  const [scheme, driver, ...more] = pieces.scheme.toLowerCase().split('+');
  if (more.length > 0 || !schemes.includes(scheme)) return null;
  if (driver !== undefined && (pieces.jdbc || !drivers.includes(driver))) return null;
  return { scheme, driver: driver ?? '' };
}

// The host, whether it is an IPv6 address (written in brackets, given without), and the port (null when none) of the
// server part, or null when it cannot be read: a port of 0 or above 65535, a bracket that holds no IPv6 address.
function serverOf(server) {
  const match = SERVER.exec(server);
  if (match === null) return null;
  const [, v6, name, written] = match;
  if (v6 !== undefined && !net.isIPv6(v6)) return null;
  const port = written === undefined ? null : Number(written);
  if (port === 0 || port > 65535) return null;
  return { host: v6 ?? name, ipv6: v6 !== undefined, port };
}

// The text percent-decoded, or null when it holds a "%" that is no escape, bytes that are no UTF-8, or after decoding
// a control character.
function decoded(text) {
  const value = tryDecoded(text);
  return value === null || CONTROL.test(value) ? null : value;
}

// The text percent-decoded, or null when decodeURIComponent cannot decode it.
function tryDecoded(text) {
  try {
    return decodeURIComponent(text);
  } catch {
    return null;
  }
}

// The options of a query: [{ name, key, raw, value }], or null when one cannot be read: a piece that is not a name
// written without escapes, then "=", or a value that decoded cannot be read. Empty pieces are skipped.
function optionsOf(query) {
  const options = [];
  for (const piece of query === null ? [] : query.split('&')) {
    if (piece !== '') {
      const match = OPTION.exec(piece);
      const value = match === null ? null : decoded(match[2]);
      if (value === null) return null;
      options.push({
        name: match[1], key: optionKey(match[1]), raw: match[2], value,
      });
    }
  }
  return options;
}

const fail = (error) => ({ error });

// The text of the first part that fails its check, or null. check holds a function for each part it checks (host,
// port, user, database); it is called with the value of a part that the string holds (port a number, the others text)
// and throws an Error whose message is the text of the written field without the value, such as "user: must be ...";
// a ": " in front, from a check called with an empty place, is dropped.
function failedCheck(read, check) {
  const parts = [['host', read.host], ['port', read.port], ['user', read.user], ['database', read.database]];
  for (const [part, value] of parts) {
    if (check[part] !== undefined && value !== '' && value !== null) {
      try {
        check[part](value);
      } catch (error) {
        return `: ${error.message.replace(/^:\s*/, '')}`;
      }
    }
  }
  return null;
}

// The login that a jdbc: string gives as options: user and password in exactly this spelling, at most once each, with
// no raw "+" in their values. -> { user, password, options, given }: the two values ('' when absent), the options
// without them, and whether either was there; or { error }.
// In any other string they stay options, and are refused below as every option that changes the login.
function jdbcLogin(options, jdbc) {
  const login = jdbc ? options.filter((option) => option.name === 'user' || option.name === 'password') : [];
  const names = login.map((option) => option.name);
  if (new Set(names).size < names.length) return fail(STRING_TEXTS.loginTwice);
  if (login.some((option) => option.raw.includes('+'))) return fail(STRING_TEXTS.cannotRead);
  const value = (name) => login.find((option) => option.name === name)?.value ?? '';
  return { user: value('user'), password: value('password'), options: options.filter((option) => !login.includes(option)), given: login.length > 0 };
}

// Reads a connection string. schemes: the allowed ones, without ":"; drivers: the names that may follow a "+" (never
// after "jdbc:"); jdbc: whether "jdbc:" may stand in front; check: the checks of the written fields, see failedCheck.
// Every part that the string holds is checked, also one that the entry overrides.
// -> { scheme, driver, jdbc, host, ipv6, port, user, password, database, options }: scheme and driver in small letters
//    (driver '' when none), host without brackets, port a number or null, user, password and database decoded and ''
//    when the string has none (an empty password is ''), options [{ name, key, value }] in their order: name as
//    written, key as optionKey gives it, value decoded; the user and password options of a jdbc: string are not there.
// -> { error }: a text of this file, see describe. It never holds a part of the string.
export function readConnectionString(text, {
  schemes, drivers = [], jdbc = false, check = {},
}) {
  if (typeof text !== 'string' || text === '' || Buffer.byteLength(text) > MAX_STRING_BYTES) return fail(STRING_TEXTS.cannotRead);
  if (laterForm(text)) return fail(STRING_TEXTS.laterForm);
  if (CONTROL.test(text) || /^\s|\s$/.test(text)) return fail(STRING_TEXTS.cannotRead);
  const pieces = cut(text);
  const named = schemeOf(pieces, { schemes, drivers, jdbc });
  if (named === null) return fail(otherScheme(schemes));
  if (text.includes('#') || pieces.server.includes('@') || pieces.tail.includes('@')) return fail(STRING_TEXTS.cannotRead);
  if (pieces.server.includes(',')) return fail(STRING_TEXTS.severalServers);
  if (pieces.server.includes('%')) return fail(STRING_TEXTS.noServer);
  const server = serverOf(pieces.server);
  if (server === null) return fail(STRING_TEXTS.cannotRead);
  if (server.host === '') return fail(STRING_TEXTS.noServer);
  const user = decoded(pieces.user ?? '');
  const password = decoded(pieces.password ?? '');
  const database = decoded(pieces.path.slice(1));
  const options = optionsOf(pieces.query);
  if (user === null || password === null || database === null || options === null) return fail(STRING_TEXTS.cannotRead);
  const login = jdbcLogin(options, pieces.jdbc);
  if (login.error !== undefined) return login;
  const refused = login.options.find((option) => SERVER_OPTIONS.has(option.key));
  if (refused !== undefined) return fail(optionRefused(SERVER_OPTIONS.get(refused.key)));
  if (login.given && pieces.login !== null) return fail(STRING_TEXTS.loginTwice);
  const read = {
    ...named,
    jdbc: pieces.jdbc,
    ...server,
    user: login.given ? login.user : user,
    password: login.given ? login.password : password,
    database,
    options: login.options.map(({ name, key, value }) => ({ name, key, value })),
  };
  const failed = failedCheck(read, check);
  return failed === null ? read : fail(failed);
}

// Options of the jdbc drivers (Connector/J, MariaDB Connector/J, PgJDBC) that name a key store or a trust store, how one
// is read, or how the TLS library is chosen, by key: a set one is never read here (unknown).
const STORE_OPTIONS = new Set([
  'trustcertificatekeystoreurl', 'trustcertificatekeystoretype', 'trustcertificatekeystorepassword', 'clientcertificatekeystoreurl',
  'clientcertificatekeystoretype', 'clientcertificatekeystorepassword', 'keystore', 'keystoretype', 'keystorepassword', 'truststore',
  'truststoretype', 'truststorepassword', 'fallbacktosystemkeystore', 'fallbacktosystemtruststore', 'keymanagerfactoryprovider',
  'trustmanagerfactoryprovider', 'fipscompliantjsse',
]);

// Options of libpq whose names hold ssl but that ask for no TLS, by key: the server name sent in the handshake, the
// compression of a TLS connection, and the GSSAPI library on Windows.
const NOT_TLS_OPTIONS = new Set(['sslsni', 'sslcompression', 'gsslib']);

// Whether an option is a TLS option: its key holds ssl, tls, cert, keystore or truststore (verifyServerCertificate,
// trustServerCertificate, trustCertificateKeyStoreUrl), or it is one of STORE_OPTIONS, and it is none of
// NOT_TLS_OPTIONS. When in doubt a name counts: a TLS option that cannot be read is refused unless the entry names tls.
export const isTlsOption = (key) => !NOT_TLS_OPTIONS.has(key) && (/ssl|tls|cert|keystore|truststore/.test(key) || STORE_OPTIONS.has(key));

const LEVELS = ['nothing', 'require', 'verify', 'unknown'];
const stronger = (a, b) => (LEVELS.indexOf(a) >= LEVELS.indexOf(b) ? a : b);
// Values by their key (see optionKey).
const NOTHING_VALUES = new Set(['disable', 'disabled', 'allow', 'prefer', 'preferred', 'false', '0', 'no', 'off', '']);
const YES_VALUES = new Set(['true', '1', 'yes', 'on']);
const REQUIRE_VALUES = new Set([...YES_VALUES, 'require', 'required', 'trust', 'acceptinvalidcerts', 'skipverify']);
const VERIFY_VALUES = new Set(['verifyca', 'verifyfull', 'verifyidentity', 'strict']);
// Options that name a CA file, and options of a client certificate, by their key.
const CA_FILE_OPTIONS = new Set(['sslrootcert', 'sslca', 'sslcafile', 'sslcacert', 'tlscafile', 'tlscacert']);
const CLIENT_OPTIONS = new Set(['sslcert', 'sslkey', 'sslpassword', 'sslcertfile', 'sslkeyfile', 'tlscert', 'tlskey', 'tlscertfile', 'tlskeyfile']);
// The switches whose yes value is read as asking for a checked certificate: ssl and tls, and useSsl (useSSL), unless
// trustServerCertificate is set in a mariadb string (trustedServer). Drivers differ in what they do with these
// switches, and some check the certificate; ksproxy takes that stricter reading in every string, so that it never
// checks less than the program that the string was written for.
const VERIFY_SWITCHES = new Set(['ssl', 'tls']);
const USE_SSL = 'usessl';

// Whether an option names a CA file (sslrootcert, ssl_ca and the like), by its key.
export const isCaFileOption = (key) => CA_FILE_OPTIONS.has(key);

// What one TLS option asks for: { level, caFile, clientCertificate }. trusted: the string is of the mariadb scheme and
// every trustServerCertificate in it is set (see trustedServer). A CA file of exactly system is the system's CAs, any
// other a file. In a jdbc: string an empty value of a switch is not read as nothing, since a jdbc driver may take an
// empty value as true: an empty ssl or useSsl counts as yes there, the stricter reading, and any other empty switch as
// unknown. An empty file option is nothing everywhere.
function optionAsks(option, read, trusted) {
  const value = optionKey(option.value);
  const none = { level: 'nothing', caFile: false, clientCertificate: false };
  if (CA_FILE_OPTIONS.has(option.key)) {
    if (value === '') return none;
    return { ...none, level: 'verify', caFile: option.value !== 'system' };
  }
  if (CLIENT_OPTIONS.has(option.key)) return value === '' ? none : { ...none, level: 'unknown', clientCertificate: true };
  if (STORE_OPTIONS.has(option.key)) return value === '' ? none : { ...none, level: 'unknown' };
  const isSwitch = VERIFY_SWITCHES.has(option.key) || option.key === USE_SSL;
  if (read.jdbc && value === '' && !isSwitch) return { ...none, level: 'unknown' };
  const yes = YES_VALUES.has(value) || (read.jdbc && value === '');
  if (yes && VERIFY_SWITCHES.has(option.key)) return { ...none, level: 'verify' };
  if (yes && option.key === USE_SSL) return { ...none, level: trusted ? 'require' : 'verify' };
  if (NOTHING_VALUES.has(value)) return none;
  if (/verify|check/.test(option.key) && (yes || value === 'require' || value === 'required')) return { ...none, level: 'verify' };
  if (REQUIRE_VALUES.has(value)) return { ...none, level: 'require' };
  if (VERIFY_VALUES.has(value)) return { ...none, level: 'verify' };
  return { ...none, level: 'unknown' };
}

// The values of trustServerCertificate that count as set, decoded, in exactly this spelling: not TRUE, yes or on.
const TRUST_VALUES = new Set(['true', '1']);

// Whether trustServerCertificate lowers useSsl to require: only in a string of the mariadb scheme (in jdbc:mysql and
// mysql:// useSSL keeps its check), and only when the option is there and every one of its values is true or 1 in
// exactly this spelling, so that a later false, or a value that a driver may not read as true, is never passed over:
// such a string is read as one that checks the certificate, which is the stricter reading.
function trustedServer(read) {
  const trust = read.options.filter((option) => option.key === 'trustservercertificate');
  return read.scheme === 'mariadb' && trust.length > 0 && trust.every((option) => TRUST_VALUES.has(option.value));
}

// What the TLS options of a read string ask for, the strongest of them: { level, caFile, clientCertificate }. level is
// 'nothing', 'require', 'verify' or 'unknown' (a value that cannot be read, or a client certificate: refused unless the
// entry names tls); caFile: an option names a CA file (verify, and the entry needs caFile); clientCertificate: sslcert,
// sslkey or the like is set. rediss:// is handled here: it asks for verify at least, which the redis kind reads as
// "tls": true.
export function tlsAsked(read) {
  const trusted = trustedServer(read);
  const asked = read.options.filter((option) => isTlsOption(option.key)).map((option) => optionAsks(option, read, trusted));
  return asked.reduce((all, one) => ({
    level: stronger(all.level, one.level),
    caFile: all.caFile || one.caFile,
    clientCertificate: all.clientCertificate || one.clientCertificate,
  }), { level: read.scheme === 'rediss' ? 'verify' : 'nothing', caFile: false, clientCertificate: false });
}

// What channel_binding of a read string asks for: 'require', 'nothing' (absent, prefer, disable, empty) or 'unknown'
// (any other value), the strongest when it is there more than once.
export function channelBinding(read) {
  return read.options.filter((option) => option.key === 'channelbinding').reduce((level, option) => {
    const value = optionKey(option.value);
    if (value === 'require') return stronger(level, 'require');
    return ['prefer', 'disable', ''].includes(value) ? level : 'unknown';
  }, 'nothing');
}

// The methods that require_auth of libpq names, each of which may stand with a "!" in front.
const AUTH_METHODS = new Set(['password', 'md5', 'gss', 'sspi', 'scram-sha-256', 'none']);

// What require_auth of a read string asks for: { level: 'nothing' } when it is absent or empty once;
// { level: 'require', methods } when it is there once and lists methods of AUTH_METHODS as written, comma-separated,
// each once, with a "!" in front of all of them or of none (methods: the value, decoded); else { level: 'unknown' }.
export function requireAuth(read) {
  const given = read.options.filter((option) => option.key === 'requireauth');
  if (given.length === 0 || (given.length === 1 && given[0].value === '')) return { level: 'nothing' };
  if (given.length > 1) return { level: 'unknown' };
  const methods = given[0].value.split(',');
  const names = methods.map((method) => method.replace(/^!/, ''));
  const negated = methods.filter((method) => method.startsWith('!')).length;
  const known = names.every((name) => AUTH_METHODS.has(name)) && new Set(names).size === names.length && (negated === 0 || negated === methods.length);
  return known ? { level: 'require', methods: given[0].value } : { level: 'unknown' };
}

// Whether gssencmode of a read string is require, in any letter case and spelling, once or more.
export const gssRequired = (read) => read.options.some((option) => option.key === 'gssencmode' && optionKey(option.value) === 'require');

// The options of a read string that the kind does not use: { known, others }. known: the names from the fixed list,
// once each, as the list writes them; others: how many other names, once each. used.tls: the kind uses the TLS
// options (false when the entry names tls); used.channelBinding and used.requireAuth: the kind uses channel_binding
// and require_auth (postgres, when the string asks for them).
export function unusedOptions(read, used = {}) {
  const keys = [...new Set(read.options.map((option) => option.key))]
    .filter((key) => !(used.tls && isTlsOption(key)) && !(used.channelBinding && key === 'channelbinding') && !(used.requireAuth && key === 'requireauth'));
  const known = keys.filter((key) => KNOWN_OPTIONS.has(key)).map((key) => KNOWN_OPTIONS.get(key));
  return { known, others: keys.length - known.length };
}

// The note on unused options, to follow the name of the variable, or null when there are none:
// ": not used: schema, connection_limit and 1 more", ": not used: 2 options".
export function unusedNote({ known, others }) {
  if (known.length === 0 && others === 0) return null;
  if (known.length === 0) return `: not used: ${others} ${others === 1 ? 'option' : 'options'}`;
  return `: not used: ${listed(others === 0 ? known : [...known, `${others} more`], 'and')}`;
}

// The text percent-decoded as far as it can be: the whole, or else each run of escapes that decodes, or else each
// escape of the run that decodes alone, the rest as written. Control characters are kept.
function looseDecoded(text) {
  return tryDecoded(text) ?? text.replace(/(?:%[0-9A-Fa-f]{2})+/g, (run) => tryDecoded(run) ?? run.replace(/%[0-9A-Fa-f]{2}/g, (escape) => tryDecoded(escape) ?? escape));
}

const SECRET_NAME = /pass|pwd|secret|token/;
// The least length of a guess, and of a piece of one, that hiddenParts adds beside the passwords the string gives.
const LEAST_PIECE = 3;
// The most values that optionSecrets takes, so that a long string full of options stays cheap.
const MOST_OPTION_GUESSES = 16;
const PIECE_END = /[?&;#,\s]/;
const NEXT_OPTION = /&[A-Za-z][A-Za-z0-9_.-]*=/;
const OPTION_NAMES = /(?:^|[?&;#,\s])([^?&;#,\s=]+)=/g;

// The text after the first ":" up to the first raw "@" after it, and up to the last raw "@", after the scheme: the
// password, also when a raw "@", "/", "?" or "#" broke the string. Two at most, whatever the number of "@".
function loginGuesses(text) {
  const start = text.indexOf('://');
  const rest = start === -1 ? text : text.slice(start + 3);
  const colon = rest.indexOf(':');
  const first = colon === -1 ? -1 : rest.indexOf('@', colon);
  if (first === -1) return [];
  return [rest.slice(colon + 1, first), rest.slice(colon + 1, rest.lastIndexOf('@'))];
}

// The values of the name=value pieces whose name, decoded as far as it can be and compared as optionKey compares,
// holds pass, pwd, secret or token: password, PassWord, pass%77ord, sslpassword, Pwd of .NET. A name stands at the start
// or after ? & ; # , or a space. Each gives two values: up to the next of these signs, and up to the next &name= or the
// end, for a password with a raw "&". At most MOST_OPTION_GUESSES values.
function optionSecrets(text) {
  const found = [];
  for (const match of text.matchAll(OPTION_NAMES)) {
    if (found.length >= MOST_OPTION_GUESSES) break;
    if (SECRET_NAME.test(optionKey(looseDecoded(match[1])))) {
      const rest = text.slice(match.index + match[0].length);
      const end = rest.search(PIECE_END);
      const next = rest.search(NEXT_OPTION);
      found.push(end === -1 ? rest : rest.slice(0, end), next === -1 ? rest : rest.slice(0, next));
    }
  }
  return found;
}

// The values of the password options of a jdbc: query as the reader reads them, written as they are.
function jdbcPasswords(query) {
  return query === null ? [] : query.split('&').filter((piece) => piece.startsWith('password=')).map((piece) => piece.slice('password='.length));
}

// Options that hold a secret beside the password, by key: the password of a client key (sslpassword of libpq), of a key
// store or a trust store of the jdbc drivers, and the passwords of the further factors of a MySQL login. None is used,
// and none is a guess: in a string that the reader accepts, its value is hidden at any length, as the password is.
const SECRET_OPTIONS = new Set([
  'sslpassword', 'trustcertificatekeystorepassword', 'clientcertificatekeystorepassword', 'keystorepassword', 'truststorepassword',
  'password1', 'password2', 'password3',
]);

// The values of the options of a query whose key is one of SECRET_OPTIONS, written as they are; a value with a raw "+"
// also with each "+" as "%20", since some drivers read "+" in a query as a space. Only for a string that the reader
// accepts, where every piece but an empty one is a name, "=" and a value.
function secretOptions(query) {
  return (query ?? '').split('&').map((piece) => OPTION.exec(piece))
    .filter((match) => match !== null && SECRET_OPTIONS.has(optionKey(match[1])))
    .flatMap(([, , value]) => (value.includes('+') ? [value, value.replaceAll('+', '%20')] : [value]));
}

// Every scheme and driver of the three kinds, with "jdbc:": a string that the reader takes so is one whose password
// is only where the reader reads it.
const ANY_STRINGS = Object.freeze({
  schemes: [...POSTGRES_STRINGS.schemes, ...MYSQL_STRINGS.schemes, ...REDIS_STRINGS.schemes],
  drivers: [...POSTGRES_STRINGS.drivers, ...MYSQL_STRINGS.drivers],
  jdbc: true,
});

// The guesses for a string: none from options when the reader takes it (accepted, with ANY_STRINGS), since its
// password is then only in the login or the password option of a jdbc: string, and its other secrets only in
// SECRET_OPTIONS, while an option such as passwordCharacterEncoding=UTF-8 would hide UTF-8 everywhere; else
// loginGuesses and optionSecrets.
function guessesOf(text, accepted) {
  return [...loginGuesses(text), ...(accepted ? [] : optionSecrets(text))];
}

const both = (value) => [value, looseDecoded(value)];
// The part after the first ";" (Neon's endpoint=...;password), and the pieces between raw "@", "/", "?" and "#".
const afterSemicolon = (value) => (value.includes(';') ? [value.slice(value.indexOf(';') + 1)] : []);
const brokenPieces = (value) => (/[@/?#]/.test(value) ? value.split(/[@/?#]/) : []);

// Every text that must be hidden for a connection string. Never throws, also for a broken string or a value that is
// not a string ([] then). A text of more than MAX_STRING_BYTES, which the reader refuses, gives only itself and its
// printed forms. Else: the passwords the string gives (that of the cut, and in a jdbc: string the password options),
// and in a string that the reader accepts the values of SECRET_OPTIONS, as written and decoded, at any length; the
// guesses (guessesOf), as written and decoded; the part
// after a ";" of each of these, decoded or not; the pieces of each raw one between raw "@", "/", "?" and "#"; guesses
// and parts only of LEAST_PIECE characters or more; then the whole string; then printedForms of each (by default
// jsonForms; mysql gives batchForms, redis escapeText).
export function hiddenParts(text, printedForms = (value) => jsonForms([value])) {
  if (typeof text !== 'string' || text === '') return [];
  if (Buffer.byteLength(text) > MAX_STRING_BYTES) return [...new Set([text, ...printedForms(text)])];
  const pieces = cut(text);
  const accepted = readConnectionString(text, ANY_STRINGS).error === undefined;
  const sure = [pieces?.password, ...(pieces?.jdbc ? jdbcPasswords(pieces.query) : []), ...(accepted ? secretOptions(pieces.query) : [])]
    .filter((value) => typeof value === 'string');
  const guesses = guessesOf(text, accepted);
  const sureValues = sure.flatMap(both);
  const guessValues = guesses.flatMap(both);
  const derived = [...[...sureValues, ...guessValues].flatMap(afterSemicolon), ...[...sure, ...guesses].flatMap(brokenPieces)];
  const long = [...guessValues, ...derived].filter((value) => value.length >= LEAST_PIECE);
  const all = [...new Set([...sureValues, ...long, text])].filter((value) => value !== '');
  return [...new Set([...all, ...all.flatMap((value) => printedForms(value))])];
}
