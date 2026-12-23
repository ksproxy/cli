// Keeps a line for each recorded thing and writes them when the process ends: a line may change until then.
import fs from 'node:fs';
import path from 'node:path';

const kept = [];

process.on('exit', () => {
  if (kept.length === 0) return;
  const file = path.join(process.env.KSP_RAW ?? '/nonexistent', `${process.pid}.jsonl`);
  try {
    fs.writeFileSync(file, kept.map((line) => `${JSON.stringify(line)}\n`).join(''));
  } catch {
    // a program that a test started without the variable
  }
});

export function keep(line) {
  kept.push(line);
  return line;
}

// A value as it is now; a number that JSON does not hold becomes a text with "$" in front.
export const copy = (value) => (value === undefined ? undefined : JSON.parse(JSON.stringify(
  value,
  (_, v) => (typeof v === 'number' && !Number.isFinite(v) ? `$${v}` : v),
)));
