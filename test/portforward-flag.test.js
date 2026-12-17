import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli.js';
import { CAN_CHANGE } from '../src/inventory-access.js';
import { fakeProcess, listenerTotal } from './start-helpers.js';
import { tempDir } from './temp.js';

// The flag --portforward of ksproxy start, as the command line reads it: written and read as the flags of the kinds,
// for one project only, and no option of doctor, which checks no port of the owner.

const dirs = [];
after(() => {
  for (const dir of dirs) fs.rmSync(dir, { recursive: true, force: true });
});

function world(inventory) {
  const base = fs.realpathSync(tempDir('ks-pff-'));
  dirs.push(base);
  const env = { KSPROXY_CONFIG_DIR: path.join(base, 'cfg'), KSPROXY_STATE_DIR: path.join(base, 'st') };
  if (inventory !== undefined) {
    fs.mkdirSync(env.KSPROXY_CONFIG_DIR);
    fs.writeFileSync(path.join(env.KSPROXY_CONFIG_DIR, 'inventory.json'), JSON.stringify(inventory));
  }
  return { base, env };
}

const INVENTORY = {
  portforwards: {
    ssh: [
      {
        name: 'admin-ui', to: 'db1.example.com:5433', host: 'bastion1', localPort: 15433,
      },
      { name: 'billing-pg', to: 'db1.example.com:5432', host: 'bastion1' },
    ],
  },
};

async function run(argv, env) {
  const proc = fakeProcess();
  const code = await main(argv, env, { process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text, proc };
}

test('--portforward without a value, with several projects, or on doctor is a usage error before anything is read', async () => {
  const { env, base } = world();
  const ofOne = '--portforward names targets of one project; use it with a single --project';
  const cases = [
    [['start', '--portforward'], '--portforward needs a comma-separated list of names'],
    [['start', '--ssh', 'web1', '--portforward'], '--portforward needs a comma-separated list of names'],
    [['start', '--project', 'shop,ops', '--portforward', 'admin-ui'], ofOne],
    [['start', '--project', 'shop,ops', '--all', '--portforward='], ofOne],
    [['start', '--all-projects', '--all', '--portforward=admin-ui'], ofOne],
    [['doctor', '--portforward', 'admin-ui'], 'unknown option for doctor: --portforward'],
    [['doctor', '--portforward=admin-ui'], 'unknown option for doctor: --portforward=admin-ui'],
    [['start', '--portforwards', 'admin-ui'], 'unknown option for start: --portforwards'],
  ];
  for (const [argv, message] of cases) {
    const r = await run(argv, env);
    assert.equal(r.code, 2, argv.join(' '));
    assert.ok(r.err.startsWith(`${message}\nUsage: ksproxy <command>`), r.err);
    assert.equal(r.out, '');
    assert.equal(listenerTotal(r.proc), 0);
  }
  assert.deepEqual(fs.readdirSync(base), [], 'nothing was read or written');
});

test('--portforward lists are joined, trimmed and checked against the section: a wrong name or one without localPort stops start', async () => {
  const { env } = world(INVENTORY);
  let r = await run(['start', '--portforward', 'admin-ui, nope', '--portforward=other'], env);
  assert.equal(r.code, 1);
  assert.equal(r.err, `WARN ${CAN_CHANGE}\nunknown portforward target "nope"; known portforward targets: admin-ui\n`);
  r = await run(['start', '--portforward=admin-ui', '--portforward', ' billing-pg '], env);
  assert.equal(r.code, 1);
  assert.equal(r.err, `WARN ${CAN_CHANGE}\nportforward "billing-pg" has no localPort, so it opens with the target that uses it\n`);
  assert.equal(listenerTotal(r.proc), 0);
  assert.equal(fs.existsSync(path.join(env.KSPROXY_STATE_DIR, 'session')), false, 'no session was made');
});

test('the usage names --portforward on the start lines', async () => {
  const r = await run(['--help'], {});
  const start = r.out.split('\n').filter((line) => line.startsWith('  start ') || line.startsWith('        ['));
  assert.ok(start.some((line) => line.includes('[--portforward a,b]')), r.out);
});
