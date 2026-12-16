import assert from 'node:assert/strict';
import { testCertificate } from './fixtures/self-signed.js';

// Helpers of the tests of the extra CA files: a certificate of a made-up CA, and a tls module of the test's own, so
// that the real list of CAs of the process is never touched.

export const UNTIL = new Date('2049-12-31T00:00:00Z');

// The PEM text of a CA with the common name given, valid from 2026-01-01 until UNTIL.
export const caOf = (name) => testCertificate({ subject: [['CN', name]], notBefore: new Date('2026-01-01T00:00:00Z'), notAfter: UNTIL }).cert;

// A tls module that records what is done: the default list given, every list set (sets), how often the default list
// was read (gets) and how often the system list was read (systemGets). The system list is the one given in options
// (a different one from the default list by default); with system null the module refuses a read of it. Once a list was
// set, the default list is that list (current), as Node gives it; with reverseAfterSet in the reverse order, as Node
// gives it in its own order: a bundle must then hold the CAs of before the set.
export function fakeTls(defaults = ['DEFAULT CA'], { system = ['SYSTEM CA'], reverseAfterSet = false } = {}) {
  const fake = { sets: [], gets: 0, systemGets: 0, current: defaults };
  fake.getCACertificates = (type) => {
    if (type === 'system' && system !== null) {
      fake.systemGets += 1;
      return system;
    }
    assert.equal(type, 'default');
    fake.gets += 1;
    return fake.current;
  };
  fake.setDefaultCACertificates = (list) => {
    fake.sets.push(list);
    fake.current = reverseAfterSet ? [...list].reverse() : list;
  };
  return fake;
}
