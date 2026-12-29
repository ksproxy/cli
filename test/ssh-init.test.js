import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { main } from '../src/cli/cli.js';
import { InventoryError, validateInventory } from '../src/inventory/inventory.js';
import sshKind from '../src/kinds/ssh/index.js';
import {
  INIT_CHECK_MS, INIT_OK, MAX_INIT, NOT_AFTER_FIRST, initInput, parseInit, usableInit,
} from '../src/kinds/ssh/init.js';
import { fakeProcess } from './start-helpers.js';
import { tempDir } from './temp.js';

// The field init of an ssh target: its check (parseInit, usableInit), the inventory, the record, the decision, the
// command and what ksproxy check and AGENT.md say. Made-up values only.

const JUMP = 'ssh deploy@192.0.2.20';
const PREFIX = 'ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 deploy@192.0.2.20 --';
const SHAPE = 'init: must be a list of 1 to 10 commands, for example ["sudo su"]';
const NOT_COMMAND = (j) => `init[${j}]: must be a command, for example "sudo su"`;
const ZSH = (j) => `init[${j}]: a word must not start with "=" or contain "==" or ":="`;
const LATER = (j, name) => `init[${j}]: only the first entry may open a shell or change the user; ${name} is not accepted in a later entry`;
const LINE = '- Your command runs in a shell that the user set up for this server: it may run as another user or start in another folder.';

const SSH = { name: 'web1', host: 'deploy@bastion1.example.com', allow: ['grep ...', 'systemctl status *', 'uptime'] };
const withInit = (init, extra = {}) => ({ ssh: [{ ...SSH, init, ...extra }] });

function rejects(raw, message) {
  assert.throws(() => validateInventory(raw), (err) => {
    assert.ok(err instanceof InventoryError, String(err));
    assert.equal(err.message, message);
    return true;
  });
}

test('the limits and the answer of the check are fixed', () => {
  assert.equal(MAX_INIT, 10);
  assert.equal(INIT_OK, 'ksproxy-init-ok');
  assert.equal(INIT_CHECK_MS, 30000);
});

test('NOT_AFTER_FIRST is exactly this list, in this order', () => {
  assert.deepEqual(NOT_AFTER_FIRST, [
    'sudo', 'doas', 'su', 'pkexec', 'runuser', 'sg', 'newgrp', 'chroot', 'unshare', 'nsenter', 'setpriv', 'capsh', 'fakeroot',
    'sh', 'bash', 'rbash', 'dash', 'zsh', 'ksh', 'mksh', 'fish', 'csh', 'tcsh', 'ash', 'busybox',
    'ssh',
    'env', 'exec', 'command', 'builtin', 'eval', 'nohup', 'nice', 'time', 'timeout', 'setsid', 'script',
  ]);
});

test('parseInit keeps the words of each entry joined by single spaces, tabs too', () => {
  assert.deepEqual(parseInit(['  sudo   su ', 'cd\t/var/log', 'export \t LANG=C', 'umask 027']), [
    'sudo su', 'cd /var/log', 'export LANG=C', 'umask 027',
  ]);
  assert.deepEqual(parseInit(['sudo su']), ['sudo su']);
  assert.deepEqual(parseInit(['/usr/bin/sudo -i']), ['/usr/bin/sudo -i']);
});

test('ten entries are kept and eleven are refused', () => {
  const ten = ['sudo su', ...Array.from({ length: 9 }, (_, i) => `cd /srv/d${i}`)];
  assert.deepEqual(parseInit(ten), ten);
  assert.throws(() => parseInit([...ten, 'umask 027']), { message: SHAPE });
});

test('a value that is not a list of 1 to 10 is refused with the shape text', () => {
  for (const bad of [undefined, null, 'sudo su', {}, 7, [], true]) {
    assert.throws(() => parseInit(bad), { message: SHAPE }, JSON.stringify(bad));
  }
});

test('an entry that is not a command is refused with its place', () => {
  for (const bad of [7, null, {}, [], '', '   ', ' \t ']) {
    assert.throws(() => parseInit(['sudo su', bad]), { message: NOT_COMMAND(1) }, JSON.stringify(bad));
  }
  assert.throws(() => parseInit([null]), { message: NOT_COMMAND(0) });
});

test('an entry that the tokenizer refuses gives its message after the place', () => {
  const plain = 'this target only accepts plain commands made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax)';
  assert.throws(() => parseInit(['sudo su', 'cd /x | ls']), { message: `init[1]: character "|" is not allowed: ${plain}` });
  assert.throws(() => parseInit(['sudo "su"']), { message: `init[0]: character """ is not allowed: ${plain}` });
  assert.throws(() => parseInit(['cd ~']), { message: `init[0]: character "~" is not allowed: ${plain}` });
  assert.throws(() => parseInit(['sudo su', 'cd $HOME']), { message: `init[1]: character "$" is not allowed: ${plain}` });
  assert.throws(() => parseInit(['sudo su;ls']), { message: `init[0]: character ";" is not allowed: ${plain}` });
  assert.throws(() => parseInit(['sudo su', 'cd /a & ls']), { message: `init[1]: character "&" is not allowed: ${plain}` });
  assert.throws(() => parseInit(['-i sudo']), { message: 'init[0]: command may not start with "-"' });
  assert.throws(() => parseInit(['sudo su', `cd /${'a'.repeat(4096)}`]), { message: 'init[1]: command is longer than 4096 bytes' });
});

test('a word that zsh may rewrite is refused in any entry', () => {
  assert.throws(() => parseInit(['=sudo su']), { message: ZSH(0) });
  assert.throws(() => parseInit(['sudo su', 'export A==b']), { message: ZSH(1) });
  assert.throws(() => parseInit(['sudo su', 'cd /x', 'export a:=b']), { message: ZSH(2) });
});

test('a later entry may not start with a program of NOT_AFTER_FIRST, by its name after the last "/"', () => {
  for (const name of NOT_AFTER_FIRST) {
    assert.throws(() => parseInit(['sudo su', `${name} x`]), { message: LATER(1, name) }, name);
    assert.doesNotThrow(() => parseInit([`${name} x`]), name);
  }
  assert.throws(() => parseInit(['sudo su', '/usr/bin/sudo -i']), { message: LATER(1, '/usr/bin/sudo') });
  assert.throws(() => parseInit(['sudo su', 'cd /tmp', 'su - appuser']), { message: LATER(2, 'su') });
  assert.throws(() => parseInit(['sudo su', 'bin/bash']), { message: LATER(1, 'bin/bash') });
  // Only the first word counts, and only the exact name.
  assert.deepEqual(parseInit(['sudo su', 'cd /var/log', 'export LANG=C', 'umask 027', 'cd /sudo', 'sudoedit x', 'shx y']), [
    'sudo su', 'cd /var/log', 'export LANG=C', 'umask 027', 'cd /sudo', 'sudoedit x', 'shx y',
  ]);
});

test('usableInit gives undefined for undefined, else what parseInit gives, and throws for a value that is not usable', () => {
  assert.equal(usableInit(undefined), undefined);
  assert.deepEqual(usableInit(['sudo  su', 'cd /var/log']), ['sudo su', 'cd /var/log']);
  for (const bad of [null, 'sudo su', [], ['sudo su | ls'], ['sudo su', 'su - appuser']]) {
    assert.throws(() => usableInit(bad), JSON.stringify(bad));
  }
});

test('initInput joins the other entries and the command with " && " and ends with a newline', () => {
  assert.equal(initInput(['sudo su'], 'grep -c error app.log'), 'grep -c error app.log\n');
  assert.equal(initInput(['sudo su', 'cd /var/log'], 'grep -c error app.log'), 'cd /var/log && grep -c error app.log\n');
  assert.equal(initInput(['sudo su', 'cd /var/log', 'umask 027'], 'uptime'), 'cd /var/log && umask 027 && uptime\n');
});

// The inventory.

test('the inventory keeps the clean list right after jumps, and a target without init has no init key', () => {
  const [t] = validateInventory(withInit(['sudo   su', 'cd\t/var/log'], { jumps: [JUMP] })).ssh;
  assert.deepEqual(t.init, ['sudo su', 'cd /var/log']);
  const keys = Object.keys(t);
  assert.equal(keys.indexOf('init'), keys.indexOf('jumps') + 1);
  const [u] = validateInventory(withInit(['sudo su'])).ssh;
  assert.deepEqual(Object.keys(u), ['kind', 'name', 'host', 'init', 'description', 'allow', 'block']);
  const [plain] = validateInventory({ ssh: [SSH] }).ssh;
  assert.equal(Object.hasOwn(plain, 'init'), false);
});

test('the inventory refuses each bad value with the place of the target', () => {
  const at = 'ssh "web1": ';
  for (const bad of [null, 'sudo su', {}, [], Array.from({ length: 11 }, () => 'cd /x')]) rejects(withInit(bad), `${at}${SHAPE}`);
  rejects(withInit(['sudo su', '  ']), `${at}${NOT_COMMAND(1)}`);
  rejects(withInit(['sudo su', 'cd /x | ls']), `${at}init[1]: character "|" is not allowed: this target only accepts plain commands made of letters, digits and _ @ % + = : , . / - (no quotes, pipes, redirects or shell syntax)`);
  rejects(withInit(['=sudo su']), `${at}${ZSH(0)}`);
  rejects(withInit(['sudo su', '/usr/bin/sudo -i']), `${at}${LATER(1, '/usr/bin/sudo')}`);
  rejects(withInit(['sudo su', 'su - appuser']), `${at}${LATER(1, 'su')}`);
});

test('"any" is refused with init, after the shape and before the entries', () => {
  const any = 'ssh "web1": init: a target with init needs a list of rules, not "any"';
  rejects(withInit(['sudo su'], { allow: 'any' }), any);
  rejects(withInit(['sudo su', 'su - appuser'], { allow: 'any' }), any);
  rejects(withInit([], { allow: 'any' }), `ssh "web1": ${SHAPE}`);
});

test('a first entry that opens a shell is kept, and so are later entries that set the shell up', () => {
  for (const first of ['sudo su', '/usr/bin/sudo -i', 'sudo su - appuser']) {
    assert.deepEqual(validateInventory(withInit([first, 'cd /var/log', 'export LANG=C', 'umask 027'])).ssh[0].init, [
      first, 'cd /var/log', 'export LANG=C', 'umask 027',
    ]);
  }
});

test('init is an unknown key on a local target', () => {
  assert.throws(
    () => validateInventory({ local: [{ name: 'infra', cwd: '/srv/infra', allow: ['git status'], init: ['sudo su'] }] }),
    { message: 'local "infra": unknown field "init"' },
  );
});

// The record.

test('record keeps init after jumps, and has no init key without it', () => {
  const target = (extra) => ({
    kind: 'ssh', name: 'web1', host: 'web1.example.com', description: '', allow: ['uptime'], ...extra,
  });
  const rec = sshKind.record({ target: target({ jumps: [JUMP], init: ['sudo su', 'cd /var/log'] }), socket: '/s/ssh-web1' }, {});
  assert.deepEqual(rec.init, ['sudo su', 'cd /var/log']);
  const keys = Object.keys(rec);
  assert.equal(keys.indexOf('init'), keys.indexOf('jumps') + 1);
  const plain = sshKind.record({ target: target({}), socket: '/s/ssh-web1' }, {});
  assert.equal(Object.hasOwn(plain, 'init'), false);
  assert.deepEqual(sshKind.record({ target: target({ init: ['sudo su'] }), socket: '/s/x' }, { reviewed: true }), {
    kind: 'ssh', name: 'web1', description: '', allow: ['uptime'], host: 'web1.example.com', init: ['sudo su'], socket: '/s/x', state: 'up', review: true,
  });
});

// The decision.

const decide = sshKind.decide;
const ENV = {};

test('an allowed decision is exactly the one without init: it never carries init', () => {
  const t = { allow: ['grep ...', 'uptime'] };
  const init = ['sudo su', 'cd /var/log'];
  assert.deepEqual(decide({ ...t, init }, 'grep  -c error app.log'), decide(t, 'grep  -c error app.log'));
  assert.deepEqual(decide({ ...t, init }, 'grep -c error app.log'), { allowed: true, rule: 'grep ...', command: 'grep -c error app.log' });
  assert.deepEqual(decide({ ...t, init, jumps: [JUMP] }, 'uptime'), { allowed: true, rule: 'uptime', command: 'uptime', prefix: PREFIX });
  const unmatched = decide({ ...t, init }, 'df -h');
  assert.deepEqual(unmatched, decide(t, 'df -h'));
  assert.equal(Object.hasOwn(unmatched, 'init'), false);
});

test('a session target whose init is not usable is refused, and nothing else is looked at', () => {
  const why = "this target's init is not usable; ask the user to restart ksproxy start";
  for (const init of ['sudo su', null, {}, [], ['sudo su | ls'], ['sudo su', 'su - appuser'], Array.from({ length: 11 }, () => 'cd /x')]) {
    assert.deepEqual(decide({ allow: ['uptime'], init }, 'uptime', ENV), { allowed: false, reason: why, short: 'init not usable' }, JSON.stringify(init));
  }
  assert.deepEqual(decide({ allow: 'any', init: [] }, 'uptime', ENV).short, 'init not usable');
});

test('the order of the refusals: jumps not usable first, then init not usable, then the "any" of jumps, then the "any" of init', () => {
  assert.equal(decide({ allow: 'any', jumps: [], init: [] }, 'uptime', ENV).short, 'jumps not usable');
  assert.equal(decide({ allow: 'any', jumps: [JUMP], init: [] }, 'uptime', ENV).short, 'init not usable');
  assert.equal(decide({ allow: 'any', jumps: [JUMP], init: ['sudo su'] }, 'uptime', ENV).reason, 'a target with jumps needs a list of rules, not "any"');
  assert.deepEqual(decide({ allow: 'any', init: ['sudo su'] }, 'uptime', ENV), {
    allowed: false, reason: 'a target with init needs a list of rules, not "any"', short: 'allowlist is "any"',
  });
});

test('a word that zsh may rewrite is refused on a target with init, with the text of jumps when it has both', () => {
  const t = { allow: ['grep ...'], init: ['sudo su'] };
  for (const command of ['grep =ls', 'grep x==y', 'grep a=b:=c']) {
    assert.deepEqual(decide(t, command), {
      allowed: false, reason: 'a word may not start with "=" or contain "==" or ":=" on a target with init', short: 'unsafe "=" word',
    }, command);
    assert.deepEqual(decide({ ...t, jumps: [JUMP] }, command), {
      allowed: false, reason: 'a word may not start with "=" or contain "==" or ":=" on a target with jumps', short: 'unsafe "=" word',
    }, command);
  }
  // The tokenizer still comes before it.
  assert.equal(decide(t, 'grep x; ls').short, 'character ";" not allowed');
  // Without init the word reaches the rules as today.
  assert.equal(decide({ allow: ['grep ...'] }, 'grep =ls').allowed, true);
});

// The command.

const CTX = { dir: '/s/session', env: { PATH: '/usr/bin', HOME: '/home/deploy', SECRET_VALUE: 'x' } };
const CONFIG = '/s/session/ssh_config';

test('without init the command is exactly what it always was', () => {
  const t = { name: 'web1', allow: ['grep ...'] };
  const d = decide(t, 'grep -c error app.log');
  assert.deepEqual(sshKind.command(t, d, CTX), {
    program: 'ssh',
    args: ['-F', CONFIG, '-T', 'web1', '--', 'grep -c error app.log'],
    options: { env: { PATH: '/usr/bin', HOME: '/home/deploy' } },
  });
  const j = { ...t, jumps: [JUMP] };
  assert.deepEqual(sshKind.command(j, decide(j, 'grep x'), CTX).args, ['-F', CONFIG, '-T', 'web1', '--', `${PREFIX} grep x`]);
});

test('with one entry the first entry is on the command line and the command alone on standard input', () => {
  const t = { name: 'web1', allow: ['grep ...'], init: ['sudo su'] };
  assert.deepEqual(sshKind.command(t, decide(t, 'grep -c error app.log'), CTX), {
    program: 'ssh',
    args: ['-F', CONFIG, '-T', 'web1', '--', 'sudo su'],
    options: { env: { PATH: '/usr/bin', HOME: '/home/deploy' }, input: 'grep -c error app.log\n' },
  });
});

test('with three entries the other two come before the command on standard input', () => {
  const t = { name: 'web1', allow: ['grep ...'], init: ['sudo su', 'cd /var/log', 'umask 027'] };
  assert.deepEqual(sshKind.command(t, decide(t, 'grep -c error app.log'), CTX), {
    program: 'ssh',
    args: ['-F', CONFIG, '-T', 'web1', '--', 'sudo su'],
    options: { env: { PATH: '/usr/bin', HOME: '/home/deploy' }, input: 'cd /var/log && umask 027 && grep -c error app.log\n' },
  });
});

test('with jumps and init the prefix comes before the first entry', () => {
  const t = { name: 'web1', allow: ['grep ...'], jumps: [JUMP], init: ['sudo su', 'cd /var/log'] };
  assert.deepEqual(sshKind.command(t, decide(t, 'grep -c error app.log'), CTX), {
    program: 'ssh',
    args: ['-F', CONFIG, '-T', 'web1', '--', `${PREFIX} sudo su`],
    options: { env: { PATH: '/usr/bin', HOME: '/home/deploy' }, input: 'cd /var/log && grep -c error app.log\n' },
  });
});

test('the decision that reviewStep makes after a yes runs through init', () => {
  const t = { name: 'web1', allow: ['grep ...'], jumps: [JUMP], init: ['sudo su', 'cd /var/log'] };
  const reviewed = {
    allowed: true, rule: 'review', argv: ['df', '-h'], command: 'df -h', prefix: PREFIX,
  };
  assert.deepEqual(sshKind.command(t, reviewed, CTX), {
    program: 'ssh',
    args: ['-F', CONFIG, '-T', 'web1', '--', `${PREFIX} sudo su`],
    options: { env: { PATH: '/usr/bin', HOME: '/home/deploy' }, input: 'cd /var/log && df -h\n' },
  });
  const plain = { name: 'web1', allow: ['grep ...'], init: ['sudo su'] };
  assert.deepEqual(sshKind.command(plain, { allowed: true, rule: 'review', argv: ['df', '-h'], command: 'df -h' }, CTX).options.input, 'df -h\n');
});

test('a target whose init is not usable makes command throw', () => {
  const d = { allowed: true, rule: 'uptime', command: 'uptime' };
  for (const init of [[], null, ['sudo su', 'su - appuser']]) {
    assert.throws(() => sshKind.command({ name: 'web1', init }, d, CTX), JSON.stringify(init));
  }
});

// What ksproxy check and AGENT.md say.

test('checkExtra gives the two lines with init, and the old ones without; the line names the target, never its host', () => {
  const t = {
    name: 'web1', host: 'bastion1', allow: ['grep ...'], init: ['sudo su', 'cd /var/log'],
  };
  assert.deepEqual(sshKind.checkExtra(t, decide(t, 'grep -c error app.log')), [
    'sent to web1: sudo su',
    'on its standard input: cd /var/log && grep -c error app.log',
  ]);
  const one = { ...t, init: ['sudo su'] };
  assert.deepEqual(sshKind.checkExtra(one, decide(one, 'grep x')), ['sent to web1: sudo su', 'on its standard input: grep x']);
  const j = { ...t, jumps: [JUMP] };
  assert.deepEqual(sshKind.checkExtra(j, decide(j, 'grep x')), [
    `sent to web1: ${PREFIX} sudo su`,
    'on its standard input: cd /var/log && grep x',
  ]);
  const { init: dropped, ...plain } = t;
  assert.ok(dropped);
  assert.deepEqual(sshKind.checkExtra(plain, decide(plain, 'grep x')), []);
  assert.deepEqual(sshKind.checkExtra({ ...plain, jumps: [JUMP] }, decide({ ...plain, jumps: [JUMP] }, 'grep x')), [`sent to web1: ${PREFIX} grep x`]);
});

test('agentSection has the line with init, after the line of jumps and before the review line, and not without', () => {
  const t = { name: 'web1', description: '', allow: ['uptime'] };
  assert.equal(sshKind.agentSection(t).includes(LINE), false);
  const lines = sshKind.agentSection({ ...t, jumps: [JUMP], init: ['sudo su'], review: true }).split('\n');
  const at = lines.indexOf(LINE);
  assert.ok(at > 0);
  assert.match(lines[at - 1], /further ssh step/);
  assert.equal(lines[at + 1].startsWith('- '), true);
  assert.equal(at, lines.length - 2);
  const text = sshKind.agentSection({ ...t, init: ['sudo su', 'cd /var/log'] });
  assert.equal(text.split('\n').at(-1), LINE);
  for (const word of ['sudo', '/var/log']) assert.equal(text.includes(word), false, word);
});

// ksproxy check ssh NAME COMMAND.

const base = fs.realpathSync(tempDir('ks-ic-'));
after(() => fs.rmSync(base, { recursive: true, force: true }));

test('ksproxy check prints the rule and the two lines of init', async () => {
  const env = {
    ...process.env, KSPROXY_CONFIG_DIR: path.join(base, 'cfg'), KSPROXY_STATE_DIR: path.join(base, 'st'),
  };
  fs.mkdirSync(env.KSPROXY_CONFIG_DIR);
  fs.writeFileSync(path.join(env.KSPROXY_CONFIG_DIR, 'inventory.json'), JSON.stringify({
    ssh: [{
      name: 'web1', host: 'deploy@bastion1.example.com', jumps: [JUMP], init: ['sudo su', 'cd /var/log'], allow: ['grep ...', 'systemctl status *'],
    }],
  }));
  const proc = fakeProcess();
  const code = await main(['check', 'ssh', 'web1', 'grep', '-c', 'error', 'app.log'], env, { process: proc });
  assert.equal(code, 0);
  assert.equal(proc.stdout.text.trim(), [
    'ALLOWED by rule: grep ...',
    `sent to web1: ${PREFIX} sudo su`,
    'on its standard input: cd /var/log && grep -c error app.log',
  ].join('\n'));
  assert.ok(!proc.stdout.text.includes('bastion1.example.com'));
});
