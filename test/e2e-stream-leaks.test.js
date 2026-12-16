import test from 'node:test';
import assert from 'node:assert/strict';
import { leaksIn } from '../e2e/driver/stream-leaks.js';
import { KAFKA_OWN_SERVER, KAFKA_OWN_SERVER_CELL } from '../e2e/driver/kafka.js';

const WORDS = ['es', 'kafka:9093', 'app1'];
const own = { t: 'log', kind: 'kfk', name: 'default/kafka-prod', status: 'DENIED', command: KAFKA_OWN_SERVER_CELL };
const lines = (...items) => items.map((item) => (typeof item === 'string' ? item : JSON.stringify(item))).join('\n');

test('the typed statement of the agent and the kind labels are left out, as a top-level line and in a nested picture', () => {
  assert.equal(KAFKA_OWN_SERVER_CELL, `${KAFKA_OWN_SERVER}  [set by ksproxy]`);
  const top = lines(own, { t: 'target', kind: 'es', name: 'es-prod' });
  assert.deepEqual(leaksIn(top, WORDS, KAFKA_OWN_SERVER_CELL), []);
  const nested = lines({ t: 'picture', parts: [{ lines: [own, { t: 'project', targets: [{ kind: 'es', name: 'es-prod' }] }] }] });
  assert.deepEqual(leaksIn(nested, WORDS, KAFKA_OWN_SERVER_CELL), []);
});

test('everything else is found, with the smallest object that holds it', () => {
  const stream = lines(own, { t: 'log', kind: 'kfk', command: `${KAFKA_OWN_SERVER_CELL} more` }, { t: 'target', name: 'x', description: 'through app1, read only', fields: [{ name: 'host', value: 'es' }] }, 'not json es');
  const found = leaksIn(stream, WORDS, KAFKA_OWN_SERVER_CELL);
  assert.deepEqual(found.map((hit) => hit.word), ['es', 'kafka:9093', 'app1']);
  assert.ok(found[1].objects[0].includes('more'));
  assert.deepEqual(found[2].objects, ['{"t":"target","name":"x","description":"through app1, read only","fields":[{"name":"host","value":"es"}]}']);
  assert.deepEqual(found[0].objects, ['{"name":"host","value":"es"}', 'not json es']);
});

test('the typed statement is left out only in a log item, and only whole', () => {
  const other = lines({ t: 'target', command: KAFKA_OWN_SERVER_CELL }, { t: 'log', command: KAFKA_OWN_SERVER });
  assert.equal(leaksIn(other, ['kafka:9093'], KAFKA_OWN_SERVER_CELL)[0].objects.length, 2);
});

test('a hit is clipped to 400 characters and at most 3 objects are kept; a number is a text', () => {
  const long = lines(...[1, 2, 3, 4].map((n) => ({ t: 'log', n, command: `x ${'y'.repeat(600)} app1` })));
  const [hit] = leaksIn(long, ['app1'], KAFKA_OWN_SERVER_CELL);
  assert.equal(hit.objects.length, 3);
  assert.ok(hit.objects.every((text) => text.length <= 403));
  assert.equal(leaksIn(lines({ t: 'counts', port: 9093 }), ['9093'], '').length, 1);
});
