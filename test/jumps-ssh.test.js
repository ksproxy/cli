import test from 'node:test';
import assert from 'node:assert/strict';
import {
  JUMP_SETTINGS, MAX_JUMPS, jumpPrefix, jumpWords, parseJump, zshEqualsWord,
} from '../src/kinds/ssh/master.js';

test('jumpWords gives the fixed words around the options of the owner, and the server apart', () => {
  assert.deepEqual(jumpWords('ssh -i .ssh/app_key -o Port=2222 opsuser@192.0.2.10'), {
    words: ['ssh', '-T', '-e', 'none', '-o', 'BatchMode=yes', '-i', '.ssh/app_key', '-o', 'Port=2222', '-o', 'ConnectTimeout=10'],
    server: 'opsuser@192.0.2.10',
  });
  assert.deepEqual(jumpWords('ssh   h'), { words: ['ssh', '-T', '-e', 'none', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=10'], server: 'h' });
  assert.throws(() => jumpWords('ssh -A h'), /option -A is not supported/);
  assert.throws(() => jumpWords('ssh h;ls'), /character ";" is not allowed/);
});

// jumpPrefix is built on jumpWords: the text is the one it always gave, but for the added "-e none" (no escape
// character), which the tunnels need for a stream of bytes and which changes nothing for a command.
test('one jump gives the exact prefix', () => {
  assert.equal(
    jumpPrefix(['ssh -i .ssh/app_key opsuser@192.0.2.10']),
    'ssh -T -e none -o BatchMode=yes -i .ssh/app_key -o ConnectTimeout=10 opsuser@192.0.2.10 --',
  );
});

test('two jumps give the exact prefix, innermost last', () => {
  assert.equal(
    jumpPrefix(['ssh -i a u@b', 'ssh -p 2222 v@c']),
    'ssh -T -e none -o BatchMode=yes -i a -o ConnectTimeout=10 u@b -- ssh -T -e none -o BatchMode=yes -p 2222 -o ConnectTimeout=10 v@c --',
  );
});

test('a jump without options has no double space', () => {
  assert.equal(jumpPrefix(['ssh h']), 'ssh -T -e none -o BatchMode=yes -o ConnectTimeout=10 h --');
});

test('the connect timeout comes after the options of the user, so the first value wins', () => {
  assert.equal(
    jumpPrefix(['ssh -o ConnectTimeout=30 h']),
    'ssh -T -e none -o BatchMode=yes -o ConnectTimeout=30 -o ConnectTimeout=10 h --',
  );
});

test('no jumps give an empty prefix', () => {
  assert.equal(jumpPrefix(undefined), '');
});

test('the limit is five', () => {
  assert.equal(MAX_JUMPS, 5);
  assert.notEqual(jumpPrefix(Array.from({ length: 5 }, () => 'ssh h')), null);
});

test('a shape that cannot be used gives null', () => {
  const six = Array.from({ length: 6 }, () => 'ssh h');
  const bad = [
    'ssh h', null, {}, [], six, [7], ['ls x'], ['ssh -A u@h'], ['ssh h', 'ssh -i'], ['ssh h;ls'], ['ssh =h'],
    ['ssh x==h'], ['ssh -o ProxyCommand=x h'], ['ssh h ls'],
  ];
  for (const one of bad) assert.equal(jumpPrefix(one), null, JSON.stringify(one));
});

test('parseJump returns the options and the server', () => {
  assert.deepEqual(parseJump(['ssh', '-i', 'k', '-o', 'Port=22', 'u@h']), { options: ['-i', 'k', '-o', 'Port=22'], server: 'u@h' });
  assert.deepEqual(parseJump(['ssh', 'h']), { options: [], server: 'h' });
});

test('the supported settings are exactly the listed ones', () => {
  assert.deepEqual(JUMP_SETTINGS, [
    'Port', 'User', 'IdentityFile', 'IdentitiesOnly', 'StrictHostKeyChecking', 'UserKnownHostsFile', 'HostKeyAlias',
    'ConnectTimeout', 'AddressFamily', 'LogLevel', 'ServerAliveInterval', 'ServerAliveCountMax', 'ProxyJump', 'Compression',
    'HostKeyAlgorithms', 'PubkeyAcceptedAlgorithms', 'KexAlgorithms', 'Ciphers', 'MACs', 'PreferredAuthentications',
  ]);
  for (const key of JUMP_SETTINGS) assert.doesNotThrow(() => parseJump(['ssh', '-o', `${key}=x`, 'h']), key);
});

test('a key in another letter case is accepted as written', () => {
  assert.deepEqual(parseJump(['ssh', '-o', 'loglevel=ERROR', 'h']).options, ['-o', 'loglevel=ERROR']);
  assert.deepEqual(parseJump(['ssh', '-o', 'PORT=22', 'h']).options, ['-o', 'PORT=22']);
});

test('a setting that is not listed is refused with the list', () => {
  const keys = [
    'ProxyCommand', 'LocalCommand', 'PermitLocalCommand', 'RemoteForward', 'LocalForward', 'DynamicForward',
    'KnownHostsCommand', 'ForwardAgent',
  ];
  for (const key of keys) {
    assert.throws(
      () => parseJump(['ssh', '-o', `${key}=x`, 'h']),
      { message: `the setting "${key}" is not supported in a jump; supported: ${JUMP_SETTINGS.join(' ')}` },
      key,
    );
  }
});

test('WarnWeakCrypto is not a setting of a jump, though options of a target accepts it', () => {
  assert.throws(
    () => parseJump(['ssh', '-o', 'WarnWeakCrypto=no', 'h']),
    { message: `the setting "WarnWeakCrypto" is not supported in a jump; supported: ${JUMP_SETTINGS.join(' ')}` },
  );
});

test('-o needs Key=Value with a value', () => {
  for (const bad of ['Port', 'Port=', 'x']) {
    assert.throws(() => parseJump(['ssh', '-o', bad, 'h']), /the value of -o must have the form Key=Value/, bad);
  }
});

test('a word that zsh may rewrite is refused', () => {
  const message = 'a word must not start with "=" or contain "==" or ":="';
  for (const bad of ['=h', 'x==h', 'a=b:=c']) {
    assert.throws(() => parseJump(['ssh', bad]), { message }, bad);
  }
  assert.throws(() => parseJump(['ssh', '-o', 'HostKeyAlias=a==b', 'h']), { message });
});

test('a flag that is not supported points to -o Key=Value', () => {
  assert.throws(() => parseJump(['ssh', '-A', 'h']), /; for other ssh settings use -o Key=Value$/);
});

test('zshEqualsWord names the three shapes', () => {
  assert.equal(zshEqualsWord('=a'), true);
  assert.equal(zshEqualsWord('a==b'), true);
  assert.equal(zshEqualsWord('a:=b'), true);
  assert.equal(zshEqualsWord('a=b:c'), false);
});

test('a hop of -J or ProxyJump that starts with "-" is refused, with the key as written', () => {
  const refuse = (words, message) => assert.throws(() => parseJump(words), { message }, words.join(' '));
  refuse(['ssh', '-J', 'a,-oProxyCommand=x', 'b'], 'a hop of -J must not start with "-"');
  refuse(['ssh', '-J', 'bastion1,ssh://-x', 'web2'], 'a hop of -J must not start with "-"');
  refuse(['ssh', '-J', 'a@-x', 'web2'], 'a hop of -J must not start with "-"');
  refuse(['ssh', '-J', 'ssh://-user@bastion1', 'web2'], 'a hop of -J must not start with "-"');
  refuse(['ssh', '-J', 'a,-user@bastion1', 'web2'], 'a hop of -J must not start with "-"');
  refuse(['ssh', '-J', '-x', 'web2'], 'the value of -J must not start with "-"');
  refuse(['ssh', '-o', 'ProxyJump=a@-x', 'b'], 'a hop of "ProxyJump" must not start with "-"');
  refuse(['ssh', '-o', 'proxyjump=bastion1,-x', 'web2'], 'a hop of "proxyjump" must not start with "-"');
  refuse(['ssh', '-o', 'PROXYJUMP=a@-x', 'web2'], 'a hop of "PROXYJUMP" must not start with "-"');
  refuse(['ssh', '-o', 'ProxyJump=-x', 'b'], 'the value of "ProxyJump" must not start with "-"');
  refuse(['ssh', '-o', 'ProxyJump=ssh://-x', 'b'], 'a hop of "ProxyJump" must not start with "-"');
});

test('a hop with a "-" inside, and a "%", are still accepted with the same result', () => {
  assert.deepEqual(parseJump(['ssh', '-J', 'deploy@bastion1:2222,ssh://ops@bastion2:22', 'web2']), {
    options: ['-J', 'deploy@bastion1:2222,ssh://ops@bastion2:22'], server: 'web2',
  });
  assert.deepEqual(parseJump(['ssh', '-J', 'a-b@bastion-1', 'web2']), { options: ['-J', 'a-b@bastion-1'], server: 'web2' });
  assert.deepEqual(parseJump(['ssh', '-o', 'ProxyJump=bastion-1,bastion-2', 'web2']), {
    options: ['-o', 'ProxyJump=bastion-1,bastion-2'], server: 'web2',
  });
  assert.deepEqual(parseJump(['ssh', '-J', '%h', 'web2']), { options: ['-J', '%h'], server: 'web2' });
  assert.deepEqual(parseJump(['ssh', '-o', 'Port=-1', 'web2']).options, ['-o', 'Port=-1']);
});
