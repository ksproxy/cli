import { createHmac, randomBytes, timingSafeEqual } from 'node:crypto';

// The line that the file of a call prints after the statement. sqlcmd ends with 0 also when it did not reach the end of
// its file, so a call passed only when this line is the last one. It is random, and signed with a key of this process,
// so that it can be known again without remembering it, and nothing that a statement prints passes for it.
const KEY = randomBytes(32);
const PREFIX = 'ksproxy-end-';
const LINE = /^ksproxy-end-([0-9a-f]{16})-([0-9a-f]{16})$/;
const sign = (random) => createHmac('sha256', KEY).update(random).digest('hex').slice(0, 16);

export function newMarker() {
  const random = randomBytes(8).toString('hex');
  return `${PREFIX}${random}-${sign(random)}`;
}

function isMarker(line) {
  const found = LINE.exec(line);
  return found !== null && timingSafeEqual(Buffer.from(sign(found[1])), Buffer.from(found[2]));
}

// The output as lines, without the empty ones at its end, and the line at its end.
function lastLine(stdout) {
  const lines = stdout.split('\n');
  while (lines.length > 0 && lines.at(-1) === '') lines.pop();
  return { before: lines.slice(0, -1), last: lines.at(-1) ?? '' };
}

export const passed = ({ exitCode, stdout }) => exitCode === 0 && isMarker(lastLine(stdout).last);

// The output without the marker line.
export function cleanStdout(stdout) {
  const { before, last } = lastLine(stdout);
  return isMarker(last) ? before.map((line) => `${line}\n`).join('') : stdout;
}
