import { randomUUID } from 'node:crypto';
import { InventoryError, checkAllow, checkKeys, checkReview, checkSecretVariable } from '../../src/inventory/checks.js';
import { liveKind } from './kind-live.js';

const AGAIN_KEYS = ['name', 'tokenEnv', 'description', 'allow', 'needs', 'review'];
const WAIT_MS = 20000;

// What the tests steer and read back. It never holds a secret value: only names, nonces, lengths and flags.
//   opened, closed: { name, nonce } of each live object made and closed.
//   probes: { name, nonce } of each probe; probe is the answer of a probe (up), holdProbes makes a probe wait for letProbes().
//   calls: { name, nonce } of each call that began; holdCalls makes a call wait for letCalls() or its signal; cutCalls:
//   the names of the calls whose signal fired while they waited.
//   slow: a Set of target names whose NEXT open waits for letOpen() or its signal (it is taken out of the Set when that
//   open begins); aborted: the names of the opens that ended on their signal.
//   waitMs: the longest a hold waits (20000): a probe or a call that is held waits ONCE, until it is released, its signal
//   fires or waitMs passed, whatever the switch says, so that a test that forgets to release leaves nothing running.
//   good: the value of the token that a target with needs accepts; secretLengths: { name, length } of every token a
//   target got, at its open and at its calls.
const waiters = { open: new Set(), probes: new Set(), calls: new Set() };

export const againControl = {
  reset() {
    Object.assign(againControl, {
      opened: [],
      closed: [],
      probes: [],
      calls: [],
      cutCalls: [],
      aborted: [],
      secretLengths: [],
      slow: new Set(),
      good: 'good-value',
      probe: 'up',
      holdProbes: false,
      holdCalls: false,
      waitMs: WAIT_MS,
    });
    for (const set of Object.values(waiters)) {
      for (const release of [...set]) release();
    }
  },
  // Lets every open that waits go on; an open that has not begun to wait is not remembered.
  letOpen() {
    for (const release of [...waiters.open]) release();
  },
  letProbes() {
    againControl.holdProbes = false;
    for (const release of [...waiters.probes]) release();
  },
  letCalls() {
    againControl.holdCalls = false;
    for (const release of [...waiters.calls]) release();
  },
};
againControl.reset();

// Waits until release() is called through the set, the signal fires (when there is one, and one that is aborted already
// ends the wait at once), or againControl.waitMs passed. Gives true when the signal ended it.
function waitIn(set, signal) {
  return new Promise((resolve) => {
    if (signal?.aborted) {
      resolve(true);
      return;
    }
    const done = (stopped) => {
      clearTimeout(cap);
      set.delete(release);
      signal?.removeEventListener('abort', onAbort);
      resolve(stopped);
    };
    const release = () => done(false);
    const onAbort = () => done(true);
    const cap = setTimeout(release, againControl.waitMs);
    set.add(release);
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

// A brokered test kind named after key (at most 4 characters), for the tests of reconnect: a token variable that open
// may refuse, an open that can be made to wait, a probe and a call that can be made to wait, and a close. The live object
// of an opened entry is extras.again, { nonce }; the nonce is in the answer of a call, so a test sees which one answered.
export const againKind = (key) => ({
  ...liveKind(key),
  closeLimit: `${key}CloseMs`,
  closeMs: 5000,
  validate(entry, where, { reviewers }) {
    checkKeys(entry, AGAIN_KEYS, where);
    if (entry.tokenEnv !== undefined) checkSecretVariable(entry.tokenEnv, `${where}: tokenEnv`, 'the token');
    if (entry.needs !== undefined && entry.needs !== true) throw new InventoryError(`${where}: needs: must be true`);
    if (entry.needs === true && entry.tokenEnv === undefined) throw new InventoryError(`${where}: needs: must come with tokenEnv`);
    const allow = checkAllow(entry, where);
    return {
      kind: key,
      name: entry.name,
      ...(entry.tokenEnv === undefined ? {} : { tokenEnv: entry.tokenEnv }),
      description: entry.description ?? '',
      allow,
      ...(entry.needs === true ? { needs: true } : {}),
      ...checkReview(entry, where, reviewers, allow, { programs: false }),
    };
  },
  async open(target, { signal, secrets }) {
    if (againControl.slow.has(target.name)) {
      againControl.slow.delete(target.name);
      if (await waitIn(waiters.open, signal)) {
        againControl.aborted.push(target.name);
        return { ok: false, error: 'stopped' };
      }
    }
    if (target.tokenEnv !== undefined && typeof secrets[target.tokenEnv] === 'string') {
      againControl.secretLengths.push({ name: target.name, length: secrets[target.tokenEnv].length });
    }
    if (target.needs === true && secrets[target.tokenEnv] !== againControl.good) return { ok: false, error: 'the token was refused' };
    const again = { nonce: randomUUID() };
    againControl.opened.push({ name: target.name, nonce: again.nonce });
    return { ok: true, extras: { again } };
  },
  async close(opened) {
    againControl.closed.push({ name: opened.target.name, nonce: opened.again.nonce });
  },
  record(opened, { reviewed }) {
    return {
      kind: key,
      name: opened.target.name,
      description: opened.target.description,
      allow: opened.target.allow,
      state: 'up',
      ...(reviewed ? { review: true } : {}),
    };
  },
  downMessage(target, state) {
    return `${key} target is ${state}`;
  },
  async perform(target, decision, { opened, secrets, signal }) {
    againControl.calls.push({ name: target.name, nonce: opened.again.nonce });
    if (target.tokenEnv !== undefined && typeof secrets[target.tokenEnv] === 'string') {
      againControl.secretLengths.push({ name: target.name, length: secrets[target.tokenEnv].length });
    }
    if (againControl.holdCalls && await waitIn(waiters.calls, signal)) {
      againControl.cutCalls.push(target.name);
      return {
        exitCode: null, stdout: '', stderr: '', timedOut: true,
      };
    }
    return { exitCode: 0, stdout: `${target.name} reached ${opened.again.nonce}\n`, stderr: '' };
  },
  async probe(target, { opened }) {
    againControl.probes.push({ name: target.name, nonce: opened.again.nonce });
    if (againControl.holdProbes) await waitIn(waiters.probes);
    return againControl.probe;
  },
});

export default againKind;
