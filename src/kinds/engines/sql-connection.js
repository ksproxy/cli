import { InventoryError, checkSecretVariable } from '../../checks.js';
import { checkDbName } from './sql-service.js';

// The parts of a postgres or mysql connection that come from the secrets: the user name from userEnv. withConnection
// wraps the kind object that sqlServiceKind builds, so that every part of it that connects (open, perform, doctor) gets
// the filled target, and the target as the inventory and the session record hold it never has a value of a secret.

// A user name that passes checkDbName: the kind checks an entry with userEnv with it in place of user, and the target
// gets null there at once.
const STAND_IN_USER = 'user';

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

// The user from userEnv, checked as a written user: { parts } or { error }, whose text names the variable, never its value.
function userPart(target, secrets) {
  if (target.userEnv === undefined) return { parts: {} };
  try {
    return { parts: { user: checkDbName(secrets[target.userEnv], `${target.userEnv}: user`) } };
  } catch (err) {
    return { error: err.message };
  }
}

// The parts of a connection that come from the secrets, in this order; each sees what the ones before it filled.
const PARTS = [userPart];

// The target that a connection uses, with the parts filled from the secrets, and the password: { target, password },
// or { error }. A target with nothing from the secrets is the same object. Nothing of it is kept.
export function connectionOf(target, secrets) {
  let filled = target;
  for (const part of PARTS) {
    const got = part(filled, secrets);
    if (got.error !== undefined) return { error: got.error };
    if (Object.keys(got.parts).length > 0) filled = { ...filled, ...got.parts };
  }
  return { target: filled, password: secrets[filled.passwordEnv] };
}

// What the inner kind gets: the filled target, and the secrets with the password under the passwordEnv of that target;
// a target with nothing from the secrets gets its own target and secrets. { target, secrets } or { error }.
function innerOf(target, secrets) {
  const made = connectionOf(target, secrets);
  if (made.error !== undefined) return made;
  if (made.target === target) return { target, secrets };
  return { target: made.target, secrets: { ...secrets, [made.target.passwordEnv]: made.password } };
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

// The text of the address of a target whose user comes from a variable, which names the variable; null for any other.
export function namedAddress(target) {
  if (target.userEnv === undefined) return null;
  return `user from ${target.userEnv} at ${target.host}:${target.port}/${target.database}`;
}

// The kind with the parts from the secrets: validate takes userEnv, secrets names it (in users too), shownSecrets
// gives it, and open, perform and doctor get the filled target. Every other part of the kind is the same.
export function withConnection(kind) {
  return {
    ...kind,
    validate(entry, where, ctx) {
      const named = checkUserEnv(entry, where);
      if (named === null) return kind.validate(entry, where, ctx);
      const { userEnv, ...rest } = entry;
      return { ...kind.validate({ ...rest, user: STAND_IN_USER }, where, ctx), user: null, ...named };
    },
    secrets(target) {
      if (target.userEnv === undefined) return kind.secrets(target);
      const { env, files } = kind.secrets(target);
      return { env: [target.userEnv, ...env], files, users: [target.userEnv] };
    },
    // The variables whose values the core does not hide in the output of a call: the user name, which is in names
    // such as shop_orders. Only by name: a password equal to the user name stays hidden.
    shownSecrets(target) {
      return target.userEnv === undefined ? [] : [target.userEnv];
    },
    // The connection is made first, so that a target whose secrets do not make one is skipped and never remembered.
    async open(target, ctx) {
      const inner = innerOf(target, ctx.secrets);
      if (inner.error !== undefined) return { ok: false, error: inner.error };
      return kind.open(inner.target, { ...ctx, secrets: inner.secrets });
    },
    perform(target, decision, ctx) {
      const inner = innerOf(target, ctx.secrets);
      if (inner.error !== undefined) throw new Error(NO_CONNECTION);
      return kind.perform(inner.target, decision, { ...ctx, secrets: inner.secrets });
    },
    async doctor(opened, ctx) {
      const inner = innerOf(opened.target, ctx.secrets);
      if (inner.error !== undefined) return { ok: false, detail: inner.error };
      return kind.doctor(withTarget(opened, inner.target), { ...ctx, secrets: inner.secrets });
    },
  };
}
