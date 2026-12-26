// Random targets and statements, run through open, perform and the doctor check of the Node version with the stand-in
// sqlcmd.mjs, and every byte that the stand-in got. From the root of the tree:
//   node rust/crates/sql/tests/mssql/runs.mjs | gzip -9n > rust/crates/sql/tests/mssql/runs.jsonl.gz
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import mssql from '../../../../../src/kinds/mssql/index.js';
import { validateInventory } from '../../../../../src/inventory/inventory.js';

let seed = 1433;
const next = (n) => {
  seed = (seed * 48271) % 2147483647;
  return seed % n;
};
const pick = (list) => list[next(list.length)];
const text = (signs, least, most) => Array.from({ length: least + next(most - least + 1) }, () => pick(signs)).join('');

const NAME = [...'abcXYZ019_'];
const HOST = [...'abc019'];
const SIGNS = [...'abc XYZ 019 \'"\\$`;,.*()[]{}<>&|!?%#=+-/~^:@', '\t', 'é', 'ß', '→', '𝄞', '\u001f', '\u007f', '\u00a0', '\u2028', '\ufeff'];
const STATEMENT = [...SIGNS, '\n', '\r', 'select ', 'GO', ' from t', "N'"];

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ksproxy-mssql-runs-'));
const program = path.join(dir, 'sqlcmd');
fs.copyFileSync(fileURLToPath(new URL('./sqlcmd.mjs', import.meta.url)), `${program}.mjs`);
fs.symlinkSync(`${program}.mjs`, program);
fs.chmodSync(`${program}.mjs`, 0o755);
fs.writeFileSync(path.join(dir, 'ca.pem'), '');
const env = {
  PATH: process.env.PATH, HOME: dir, LANG: 'C.UTF-8', TMPDIR: os.tmpdir(), KSPROXY_STATE_DIR: path.join(dir, 'state'), KSPROXY_SQLCMD: program,
  SQLCMDSERVER: 'other.example.com', SQLCMDPASSWORD: 'other', SSL_CERT_FILE: '/other', LD_PRELOAD: '',
};

// What the stand-in got since the last look, without what differs from run to run.
function runs() {
  const log = path.join(dir, 'log');
  const lines = fs.existsSync(log) ? fs.readFileSync(log, 'utf8').split('\n').filter((line) => line !== '') : [];
  fs.rmSync(log, { force: true });
  return lines.map((line) => {
    const run = JSON.parse(line);
    const fixed = line.replaceAll(JSON.stringify(run.cwd).slice(1, -1), '<cwd>').replaceAll(dir, '<dir>').replace(/ksproxy-end-[0-9a-f]{16}-[0-9a-f]{16}/g, '<marker>');
    const { cwd, env: child, ...rest } = JSON.parse(fixed);
    return { ...rest, env: Object.fromEntries(Object.entries({ ...child, PATH: '<path>', TMPDIR: child.TMPDIR === undefined ? undefined : '<tmp>' }).sort()) };
  });
}

for (let i = 0; i < 120; i += 1) {
  const tls = pick([undefined, 'require', 'verify']);
  const caFile = tls !== 'require' && next(3) === 0 ? '<dir>/ca.pem' : undefined;
  const userEnv = next(5) === 0;
  const entry = {
    name: `t${i}`,
    host: `${text(HOST, 1, 8)}${next(2) === 0 ? '.example.com' : ''}`,
    ...(next(2) === 0 ? {} : { port: 1 + next(65535) }),
    database: text(NAME, 1, 12),
    ...(userEnv ? { userEnv: 'THE_USER' } : { user: text(NAME, 1, 12) }),
    passwordEnv: 'THE_PASSWORD',
    ...(next(3) === 0 ? { readOnly: false } : {}),
    ...(tls === undefined ? {} : { tls }),
    ...(caFile === undefined ? {} : { caFile }),
    allow: ['...'],
  };
  const secrets = { THE_PASSWORD: text(SIGNS, 1, 24), ...(userEnv ? { THE_USER: text(NAME, 1, 12) } : {}) };
  const tunnel = next(3) === 0 ? { host: '127.0.0.1', port: 1024 + next(60000) } : undefined;
  const caBundle = next(3) === 0 ? '/tmp/bundle.pem' : null;
  const statement = text(STATEMENT, 1, 60);
  const target = validateInventory({ mssql: [{ ...entry, ...(caFile === undefined ? {} : { caFile: path.join(dir, 'ca.pem') }) }] }).mssql[0];
  const ctx = {
    env, secrets, signal: new AbortController().signal, say: () => {}, timeoutMs: 20000, maxBytes: 65536, tunnel, extraCaBundle: caBundle,
  };
  const opened = await mssql.open(target, ctx, 'linux');
  if (!opened.ok) throw new Error(opened.error);
  const open = runs();
  const extras = { ...opened.extras, ...(tunnel === undefined ? {} : { tunnel }) };
  const result = await mssql.perform({ ...target, program: opened.extras.program }, { allowed: true }, { ...ctx, input: statement, opened: extras });
  const perform = runs();
  const checked = await mssql.doctor({ target, ...extras }, ctx, 'linux');
  const doctor = runs();
  if (result.exitCode !== 0 || !checked.ok) throw new Error(`${result.stdout}${result.stderr}${checked.detail}`);
  process.stdout.write(`${JSON.stringify({
    entry, secrets, tunnel: tunnel?.port ?? null, caBundle, statement, stdout: result.stdout, open, perform, doctor,
  })}\n`);
}
fs.rmSync(dir, { recursive: true, force: true });
