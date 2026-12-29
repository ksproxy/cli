import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { main } from '../src/cli/cli.js';
import { cleanupAll, fakeProcess, makeWorld } from './start-helpers.js';

// start, doctor and portforward serve nothing to the network any more: ksproxy expose does.

after(cleanupAll);

const AT = '192.0.2.10:7443';
const TLS = ' --tls-cert FILE --tls-key FILE';
// What was given, the option that the line starts with, and what it says after HOST:PORT: every old option of the line.
const WAYS = [
  [['--listen', AT], '--listen', ''],
  [['--listen=192.0.2.10:7443'], '--listen', ''],
  [['--listen'], '--listen', ''],
  [['--new-token'], '--new-token', ' --new-token'],
  [['--tls-cert', 'cert.pem', '--tls-key', 'key.pem'], '--tls-cert', TLS],
  [['--tls-key=key.pem'], '--tls-key', TLS],
  [['--tls-cert', 'cert.pem'], '--tls-cert', TLS],
  [['--listen', AT, '--tls-cert', 'cert.pem', '--tls-key', 'key.pem'], '--listen', TLS],
  [['--new-token', '--listen', AT, '--tls-key=key.pem', '--tls-cert=cert.pem'], '--new-token', `${TLS} --new-token`],
  [['--listen', AT, '--listen', '127.0.0.1:7443', '--new-token'], '--listen', ' --new-token'],
];
// The projects of the line, and what ksproxy expose is told to serve: those and no other.
const PROJECTS = [
  [[], '--all'],
  [['--project', 'default'], '--all'],
  [['--project', 'shop'], '--project shop --all'],
  [['--project=shop,ops'], '--project shop,ops --all'],
  [['--project', 'default,shop'], '--project default,shop --all'],
  [['--all-projects'], '--all-projects --all'],
];
const line = (command, flag, which, rest) => `${command} has no ${flag} any more; beside ${command === 'start' ? 'it' : 'ksproxy start'}, run: ksproxy expose ${which} --listen HOST:PORT${rest}\n`;

async function answer(args) {
  const world = await makeWorld();
  const proc = fakeProcess();
  const code = await main(args, world.env, { process: proc });
  return { code, out: proc.stdout.text, err: proc.stderr.text };
}

for (const command of ['start', 'doctor']) {
  test(`${command} with options of the listener ends with exit code 1 and one line that serves the same projects with every one of them`, async () => {
    for (const [given, flag, rest] of WAYS) {
      assert.deepEqual(await answer([command, '--all', ...given]), { code: 1, out: '', err: line(command, flag, '--all', rest) }, given.join(' '));
    }
  });

  test(`${command}: the line names the projects of --project wherever it stands, and --all with --all-projects only`, async () => {
    for (const [projects, which] of PROJECTS) {
      for (const args of [[command, ...projects, '--all', '--listen', AT], [command, '--listen', AT, ...projects, '--all']]) {
        assert.deepEqual(await answer(args), { code: 1, out: '', err: line(command, '--listen', which, '') }, args.join(' '));
      }
    }
  });
}

test('a --project without a value or with a wrong name is the usage error as before', async () => {
  for (const args of [['start', '--listen', AT, '--project'], ['doctor', '--project', 'Shop', '--listen', AT]]) {
    const { code, err } = await answer(args);
    assert.equal(code, 2, args.join(' '));
    assert.match(err, /^--project/);
  }
});

test('portforward knows no option of the listener', async () => {
  for (const flag of ['--listen', '--new-token', '--tls-cert', '--tls-key']) {
    const { code, err } = await answer(['portforward', flag]);
    assert.equal(code, 2, flag);
    assert.equal(err.split('\n')[0], `unknown option for portforward: "${flag}"`);
  }
});

test('the usage names the listener for expose only', async () => {
  const { out } = await answer(['--help']);
  const lines = out.split('\n').filter((line) => /--listen|--new-token|--tls-/.test(line));
  assert.deepEqual(lines, [
    '  expose (--all | --ssh a,b ... | ENTRY[,ENTRY...]) --listen HOST:PORT',
    '        [--project a,b | --all-projects] [--new-token]',
    '        [--tls-cert FILE --tls-key FILE]',
  ]);
});
