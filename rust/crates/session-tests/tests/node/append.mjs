// Writes the log as ksproxy of Node does, one step for each line of stdin: `append N`, or `rotate`.
//   node append.mjs LOG-FILE
import readline from 'node:readline';
import { appendAudit, rotateAudit } from '../../../../../src/log/audit.js';

const [file] = process.argv.slice(2);
let rotations = 0;
for await (const line of readline.createInterface({ input: process.stdin })) {
  const [step, n] = line.split(' ');
  if (step === 'append') {
    appendAudit(file, { ts: '2026-12-22T10:00:00.000Z', kind: 'echo', target: 'say', command: `say ${n} \u00e9 \u{1f600}` });
  } else {
    rotations += 1;
    rotateAudit(file, 10, new Date(rotations * 1000));
  }
  process.stdout.write('"done"\n');
}
