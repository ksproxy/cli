import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { main } from '../src/cli/cli.js';
import { clipEntry } from '../src/log/audit.js';
import { entryAt, firstRead, placeText } from '../src/web/read.js';
import { cleanupAll, fakeProcess, makeWorld, waitFor } from './start-helpers.js';

after(cleanupAll);

// The whole sentence that the warning of a word rule on a target with jumps ends with.
const END = 'because each server on the way would read it';

test('a long WARN of start is kept whole in the log, and the record that the web page opens holds all of it', async () => {
  const w = await makeWorld({
    ssh: [{
      name: 'web1', host: 'web1.example.com', description: 'web box', jumps: ['ssh deploy@192.0.2.20'], allow: ['cat /var/log/a$b'],
    }],
  });
  const proc = fakeProcess();
  const run = main(['start', '--all'], w.env, { process: proc });
  await waitFor(() => /\bREADY\b|\bUP\b/.test(proc.stderr.text), 15000, 'the start');
  proc.emit('SIGINT');
  await run;
  const found = [];
  firstRead(w.auditLog, 0, (entry, place) => {
    if (entry.event === 'target_warn' && entry.message.includes(END)) found.push({ entry, place });
  });
  assert.equal(found.length, 1);
  const { entry, place } = found[0];
  assert.ok(entry.message.length > 120, `${entry.message.length} characters`);
  assert.ok(entry.message.startsWith('allow[0]: this rule never allows anything: a word with characters other than'));
  assert.ok(entry.message.endsWith(END));
  // The page opens the record of a line by its place: the message is whole there too.
  assert.equal(entryAt(w.auditLog, placeText(place)).message, entry.message);
  // The terminal line is still cut to the width of its stream (240 when it is no terminal).
  const shown = proc.stderr.text.split('\n').filter((line) => line.includes('allow[0]: this rule never allows anything'));
  assert.equal(shown.length, 1);
  assert.ok(shown[0].length <= 240 && !shown[0].includes(END), shown[0]);
});

test('message is kept up to 2000 characters, as command is, and short stays at 120', () => {
  const entry = clipEntry({ message: 'm'.repeat(5000), short: 's'.repeat(500) });
  assert.equal(entry.message.length, 2000);
  assert.equal(entry.short.length, 120);
});
