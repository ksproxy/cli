// How long heavy but finite patterns take on each side, without a limit. speed.mjs PROGRAM...
import { spawnSync } from 'node:child_process';

const words = (n) => Array.from({ length: n }, (_, i) => `-w${i + 1}`).join(' ');
const cases = [
  [`r ${'[^a]+ '.repeat(5)}-f`, `r ${words(40)}`], [`r ${'[^a]+ '.repeat(6)}-f`, `r ${words(30)}`],
  ['.*.*.*x', 'a'.repeat(400)], ['(\\S+ )*x', `${'ab '.repeat(300)}`], ['(a|b|ab)*c', 'ab'.repeat(12)], ['(a*)*b', 'a'.repeat(20)],
  ['(?:\\w+\\s?)+$', `${'a'.repeat(22)}!`], ['.*(\\w+) .*\\1 .*x', 'ab cd ef gh '.repeat(12)],
];
for (const [p, t] of cases) {
  const ms = [];
  const re = RegExp(`^(?:${p})$`);
  for (let i = 0; i < 5; i += 1) { const at = performance.now(); re.test(t); ms.push(performance.now() - at); }
  const row = [`Node ${ms.sort((a, b) => a - b)[2].toFixed(1)}`];
  for (const program of process.argv.slice(2)) row.push(`${program.split('/').at(-3)} ${spawnSync(program, ['lasts', p, t], { encoding: 'utf8' }).stdout.trim()}`);
  console.log(`${p.slice(0, 40)}  (${t.length} characters)  ms: ${row.join(', ')}`);
}
