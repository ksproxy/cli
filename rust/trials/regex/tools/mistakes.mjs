// The words of Node and of regress for each mistake of mistakes.txt. mistakes.mjs PROGRAM
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';

const file = new URL('mistakes.txt', import.meta.url).pathname;
const rust = new Map(spawnSync(process.argv[2], ['errors', file], { encoding: 'utf8' }).stdout.trimEnd().split('\n').map((l) => l.split('\t')));
for (const p of fs.readFileSync(file, 'utf8').trimEnd().split('\n')) {
  let node = '(compiles)';
  try { RegExp(p); } catch (e) { node = e.message; }
  console.log(`| \`${p.replaceAll('|', '\\|')}\` | ${node.replaceAll('|', '\\|')} | ${rust.get(p)} |`);
}
