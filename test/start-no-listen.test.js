import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { main } from '../src/cli.js';
import { cleanupAll, fakeProcess, makeWorld } from './start-helpers.js';

// start, doctor and portforward serve nothing to the network any more: ksproxy expose does.

after(cleanupAll);

const AT = '192.0.2.10:7443';
const expose = (extra) => `run "ksproxy expose --all --listen HOST:PORT${extra}"`;
const WAYS = [
  [['--listen', AT], '--listen', expose('')],
  [['--listen=192.0.2.10:7443'], '--listen', expose('')],
  [['--listen'], '--listen', expose('')],
  [['--new-token'], '--new-token', expose(' --new-token')],
  [['--tls-cert', 'cert.pem', '--tls-key', 'key.pem'], '--tls-cert', expose(' --tls-cert FILE --tls-key FILE')],
  [['--tls-key=key.pem'], '--tls-key', expose(' --tls-cert FILE --tls-key FILE')],
];

async function answer(args) {
  const world = await makeWorld();
  const proc = fakeProcess();
  const code = await main(args, world.env, { process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

test('start with an option of the listener ends with exit code 1 and says how to do it with expose, before anything opens', async () => {
  for (const [given, flag, way] of WAYS) {
    for (const before of [['start', '--all'], ['start', '--project', 'shop,ops', '--all'], ['start', '--all-projects', '--all']]) {
      assert.deepEqual(await answer([...before, ...given]), {
        code: 1, out: '', err: `start has no ${flag} any more: ${way} beside it\n`,
      }, `${before.join(' ')} ${given.join(' ')}`);
    }
  }
});

test('doctor with an option of the listener says the same way, exit code 1, and checks nothing', async () => {
  for (const [given, flag, way] of WAYS) {
    assert.deepEqual(await answer(['doctor', ...given]), {
      code: 1, out: '', err: `doctor has no ${flag} any more: ${way} beside ksproxy start\n`,
    }, given.join(' '));
  }
});

test('portforward knows no option of the listener', async () => {
  for (const flag of ['--listen', '--new-token', '--tls-cert', '--tls-key']) {
    const { code, err } = await answer(['portforward', flag]);
    assert.equal(code, 2, flag);
    assert.equal(err.split('\n')[0], `unknown option for portforward: ${flag}`);
  }
});

test('the usage names the listener for expose only', async () => {
  const { out } = await answer(['--help']);
  const lines = out.split('\n').filter((line) => /--listen|--new-token|--tls-/.test(line));
  assert.deepEqual(lines, [
    '  expose (--all | ENTRY[,ENTRY...]) --listen HOST:PORT',
    '        [--new-token] [--tls-cert FILE --tls-key FILE]',
  ]);
});
