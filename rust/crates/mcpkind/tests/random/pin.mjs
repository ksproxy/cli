// Random commands for `pinProblem` of src/kinds/mcp/pin.js, with the answers of the Node version.
//
//   node pin.mjs OUT.jsonl.gz SEED COUNT
//
// Each line is [argv, answer].
import fs from 'node:fs';
import zlib from 'node:zlib';
import { pinProblem } from '../../../../../src/kinds/mcp/pin.js';

const [out, seedText = 'seed', countText = '5000'] = process.argv.slice(2);
let state = [...seedText].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);
const random = () => {
  state = (state + 0x6d2b79f5) >>> 0;
  let t = state;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const chance = (p) => random() < p;
const pick = (list) => list[Math.floor(random() * list.length)];

// Pieces that versions, names, tags and module queries are made of, joined at random.
const PIECES = ['a', 'A', 'b', 'z', '1', '0', '12', '.', '.', '-', '_', '+', '@', '@', '==', '=', '/', ':', '[', ']', ',', '~', ' ', '\n', ' ', ' ', 'é', 'K', 'İ',
  'rc', 'post', 'dev', 'latest', 'sha256:', 'v', 'v1.2.3', '1.2.3', '@1.2.3', '==1.0', '.post1', '.dev2', 'rc1', 'a1', '.com', 'example.com/x', 'a'.repeat(64), 'f'.repeat(63), '0'.repeat(128), 'x'.repeat(127)];
const made = () => Array.from({ length: 1 + Math.floor(random() * 6) }, () => pick(PIECES)).join('');
const GOOD = ['pkg@1.2.3', '@s/p@1.2.3-a.1+b', 'pkg==1.0', 'pkg[x,y]@1.0rc1', 'img:1.2', `img@sha256:${'a'.repeat(64)}`, 'example.com/x@v1.2.3', 'host:5000/i:t'];
const OPTIONS = ['-p', '--package', '-y', '--yes', '--no', '-q', '--quiet', '-c', '--call', '--bun', '--silent', '--from', '--with', '--python', '--exclude-newer', '--isolated', '-n', '-v', '--verbose', '--offline', '--with-requirements', '--with-editable', '--spec', '--pip-args', '--no-cache', '--system-site-packages', '-e', '--env', '--name', '--mount', '-i', '--interactive', '--rm', '-t', '--tty', '-d', '--detach', '--init', '--privileged', '-it', '-W', '-X', '-m', '-mpipx', '-muv', '-', '--', '--unknown', '-mod=mod'];
const PROGRAMS = ['npx', 'bunx', 'uvx', 'pipx', 'docker', 'podman', 'nerdctl', 'finch', 'go', 'npm', 'pnpm', 'pnpx', 'yarn', 'bun', 'uv', 'deno', 'dnx', 'pixi', 'mise', 'corepack', 'python', 'python3', 'python3.12', 'python.3', 'python3.', 'pythonw', 'node', 'constructor', '__proto__', 'toString', 'NPX', 'Docker', '/usr/bin/npx', 'a/go/', './uvx', '/', '.', 'npx.cmd', 'DOCKER', 'KUBECTL'];

const word = () => {
  const roll = random();
  if (roll < 0.35) return pick(OPTIONS);
  if (roll < 0.4) return `${pick(OPTIONS)}=${chance(0.5) ? pick(GOOD) : made()}`;
  if (roll < 0.48) return pick(['run', 'exec', 'tool', 'uv', 'pipx', 'x']);
  if (roll < 0.62) return pick(GOOD);
  return made();
};

const lines = [];
for (let i = 0; i < Number(countText); i += 1) {
  const program = chance(0.95) ? pick(PROGRAMS) : made();
  const argv = [program];
  if (chance(0.6) && ['docker', 'podman', 'nerdctl', 'finch', 'pipx', 'go', 'Docker', 'DOCKER'].includes(program)) argv.push('run');
  if (chance(0.5) && /docker|podman|nerdctl|finch/i.test(program)) argv.push('-i', '--rm');
  for (let n = Math.floor(random() * 4); n > 0; n -= 1) argv.push(word());
  lines.push(JSON.stringify([argv, pinProblem(argv)]));
}
fs.writeFileSync(out, zlib.gzipSync(`${lines.join('\n')}\n`, { level: 9 }));
