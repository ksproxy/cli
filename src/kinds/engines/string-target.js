import { InventoryError, checkSecretVariable } from '../../inventory/checks.js';

// What the kinds that take a connection string from a variable (uriEnv) share, whatever they connect to: postgres and
// mysql (src/kinds/engines/sql-connection.js) and redis (src/kinds/redis/connection.js). Each wraps its kind object so
// that every part of it that connects gets the target filled from the string; this file holds the rules of the entry,
// the stand-in host, the copy of an opened entry with the filled target, the hidden texts as secrets, and the fixed
// error of perform.

// The host that a kind checks an entry with uriEnv with, which names none; the target gets null there at once.
export const STAND_IN_HOST = 'host';

// What perform throws when the secrets of a target no longer make its connection, after an open that checked them.
export const NO_CONNECTION = 'the secrets of this target no longer give a connection that ksproxy can use';

// The string of an entry that takes it from a variable: { uriEnv, tlsNamed } after the rules of the entry, else null.
// The string names the server, so host and port are refused; one variable in two places would show the password as
// another part, also userEnv and passwordEnv; a login of the entry (a field of logins: user or userEnv) needs
// passwordEnv, since a password in the string belongs to the user in the string.
export function checkUriEnv(entry, where, logins = ['user', 'userEnv']) {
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
  if (entry.userEnv !== undefined && entry.userEnv === entry.passwordEnv) {
    throw new InventoryError(`${where}: userEnv: names the same variable as passwordEnv; the user name and the password each need a variable of their own`);
  }
  const login = logins.find((field) => entry[field] !== undefined);
  if (login !== undefined && entry.passwordEnv === undefined) {
    throw new InventoryError(`${where}: ${login} next to uriEnv needs passwordEnv; the password in the string belongs to the user in the string`);
  }
  return { uriEnv, tlsNamed: entry.tls !== undefined };
}

// The texts to hide for the string of uriEnv under names that are no variable, for the secrets of the inner kind: its
// doctor check hides every value of its secrets.
export function hiddenEntries(uriEnv, texts) {
  return Object.fromEntries(texts.map((text, i) => [`${uriEnv} hidden ${i}`, text]));
}

// The opened entry with the filled target: the entry itself when the target is the same, else a copy of every own
// property of it, so that the tunnel, which start puts on the entry as a property that a spread does not copy, stays.
export function withTarget(opened, target) {
  if (target === opened.target) return opened;
  return Object.defineProperties({}, {
    ...Object.getOwnPropertyDescriptors(opened),
    target: {
      value: target, enumerable: true, writable: true, configurable: true,
    },
  });
}
