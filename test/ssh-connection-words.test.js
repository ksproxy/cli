import test from 'node:test';
import assert from 'node:assert/strict';
import { connectionMask, connectionNames } from '../src/kinds/ssh/connection-words.js';

const mask = connectionMask({
  host: 'deploy@Web1.Example.com',
  extra: ['-p', '2222', '-l', 'alice', '-J', 'jumper@bastion1.example.com:2200,hop2.example.com', '-L', '127.0.0.1:5000:db1.example.com:5432', '-Z', 'ignored'],
  options: ['ProxyJump=proxyuser@gate1.example.com', 'ProxyCommand ssh -W %h:%p bastion9', 'ServerAliveInterval=30', 'Port=2022', 'User=carol'],
});

test('connectionNames: the words of the host, the flags that name a connection and the settings that do', () => {
  const names = connectionNames({
    host: 'bob@web1', extra: ['-p', '22', '-x'], options: ['HostName=h1.example.com', 'StrictHostKeyChecking=no', 5],
  });
  assert.deepEqual(names, [['bob', 'user'], ['web1', 'host'], ['22', 'port'], ['h1.example.com', 'host']]);
  assert.deepEqual(connectionNames({ host: 'web1', extra: ['-p'] }), [['web1', 'host']]);
});

test('a line that names the host, user, port, a jump host and an address shows none of them', () => {
  const line = "Warning: Permanently added 'web1.example.com' (ED25519) to the list of known hosts. deploy@WEB1.example.com:2222 via bastion1.example.com port 2200, alice, jumper, gate1.example.com proxyuser carol bastion9 hop2.example.com db1.example.com 5432 2022 from 192.0.2.5 and 2001:db8::1 and ::ffff:192.0.2.9";
  const shown = mask(line);
  for (const word of ['web1', 'example.com', 'deploy', 'alice', 'jumper', 'proxyuser', 'carol', 'bastion', 'gate1', 'hop2', 'db1', '2222', '2200', '5432', '2022', '192.0.2', '2001', 'ffff']) {
    assert.ok(!shown.toLowerCase().includes(word), `${word} in ${shown}`);
  }
  assert.ok(shown.includes('[host]') && shown.includes('[user]') && shown.includes('[port]') && shown.includes('[address]'));
  assert.ok(shown.startsWith("Warning: Permanently added '[host]' (ED25519) to the list of known hosts."));
});

test('a line without them is unchanged, a port is only a whole number, and the longest name goes first', () => {
  assert.equal(mask('Timeout, server not responding'), 'Timeout, server not responding');
  assert.equal(mask('sent 12222 bytes, 2222x'), 'sent 12222 bytes, 2222x');
  const nested = connectionMask({ host: 'ab', extra: ['-J', 'ab.example.com'] });
  assert.equal(nested('ab.example.com and ab'), '[host] and [host]');
  assert.equal(nested(42), '42');
});
