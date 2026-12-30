// Reworded texts that no other test reads word for word: a change of their words fails here.
import test from 'node:test';
import assert from 'node:assert/strict';
import { sayText } from '../src/texts/say.js';

test('the reworded texts that no behaviour test reads keep their words', () => {
  assert.equal(sayText('kndCommandOpening', { program: '/usr/bin/tool', n: 1, env: 'no env' }), '/usr/bin/tool, 1 fixed argument, no env');
  assert.equal(sayText('kndCommandOpening', { program: '/usr/bin/tool', n: 2, env: 'no env' }), '/usr/bin/tool, 2 fixed arguments, no env');
  assert.equal(sayText('rsnNotWritten', { file: 'token', why: 'EACCES' }), 'could not write "token": EACCES');
  assert.equal(sayText('rsnRestLast'), '"..." must be the last word of the rule');
  assert.equal(sayText('rsnMcpArgument', { name: 'repo' }), 'the argument "repo"');
  assert.equal(sayText('rsnBytesOf', { shown: 1, total: 2 }), '1 byte of 2 bytes');
  assert.equal(sayText('svcActivityTimeout', { n: 1 }), 'timed out after 1 second');
  assert.equal(sayText('svcActivityTimeout', { n: 30 }), 'timed out after 30 seconds');
  assert.equal(sayText('svcToolTooLong', { full: 'web1__tool', max: 64 }), '"web1__tool" is longer than 64 characters');
});
