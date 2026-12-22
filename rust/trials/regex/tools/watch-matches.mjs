// Writes each pair of pattern and text that src/allowlist.js runs while the tests run, those of the naming too, to
// REC_PAIRS. Loaded with --import, beside the recorder of plans/10-rust.md, appendix A.
import vm from 'node:vm';
import fs from 'node:fs';

const file = `${process.env.REC_PAIRS}/${process.pid}.jsonl`;
const seen = new Set();
let lines = [];
const flush = () => { if (lines.length > 0) fs.appendFileSync(file, lines.join('')); lines = []; };
const note = (kind, source, text) => {
  const line = `${JSON.stringify([kind, source, text])}\n`;
  if (seen.has(line)) return;
  seen.add(line);
  lines.push(line);
  if (lines.length > 1000) flush();
};
const real = vm.Script.prototype.runInContext;
vm.Script.prototype.runInContext = function run(context, options) {
  if (context?.re) note(context.re.flags === 'd' ? 'groups' : 'rule', context.re.source, context.text);
  for (const [source, text] of context?.jobs ?? []) note('naming', source, text);
  return real.call(this, context, options);
};
process.on('exit', flush);
