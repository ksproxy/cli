import test from 'node:test';
import assert from 'node:assert/strict';
import { hostValues } from '../e2e/driver/host-values.js';
import { inventory as wholeInventory } from '../e2e/driver/inventory.js';

// Group b of e2e/driver/main.js: the kinds of its servers, with the real entries (inventory.js builds them without the
// e2e environment).
const groupB = Object.fromEntries(Object.entries(wholeInventory).filter(([kind]) => ['elasticsearch', 'kafka', 'command'].includes(kind)));
const namesOf = (inventory) => Object.values(inventory).flat().map((target) => target.name);

test('hostValues of the real group b inventory: the exact list', () => {
  // es (host of the es targets, also their kind label), es:9200, web1 (route host), opsuser and app1 (jump of the
  // tunnel), kafka:9093 (the bare kafka is the name of a kind, which the page names). No bare port, no flag, no key path.
  assert.deepEqual(hostValues(groupB, namesOf(groupB)), ['es', 'es:9200', 'web1', 'opsuser', 'app1', 'kafka:9093']);
});

test('hostValues has no empty word, duplicate, flag, path, scheme or bare port, and leaves out names of targets and kinds', () => {
  for (const inventory of [groupB, wholeInventory]) {
    const words = hostValues(inventory, namesOf(inventory));
    assert.equal(new Set(words).size, words.length);
    for (const word of words) {
      assert.match(word, /^[^\s/:-][^\s/]*$/, word);
      assert.doesNotMatch(word, /^\d+$/);
      assert.doesNotMatch(word, /:\/\//);
    }
    for (const name of [...namesOf(inventory), ...Object.keys(inventory)]) assert.ok(!words.includes(name), name);
  }
});

test('hostValues reads every place of the whole inventory: ssh hosts, ProxyJump, jumps, users, urls, ports', () => {
  const words = hostValues(wholeInventory, namesOf(wholeInventory));
  for (const word of ['pwuser', 'jumper', 'opsuser', 'agent_ro', 'inner-db', 'db', 'cache:6380', 'mq:15671', 'mq', 'web1-fwd', 'web1-jmp', 'es:9200']) {
    assert.ok(words.includes(word), word);
  }
  for (const junk of ['ssh', 'ssh -i ', '-i', 'LogLevel=ERROR', '6380', '9200', '15671', '/secrets/known_hosts', 'SHOP_DB_USER']) {
    assert.ok(!words.includes(junk), junk);
  }
});

test('hostValues parses made-up strings: ssh command line, ProxyJump list, uri with user and port, port field', () => {
  const inventory = {
    ssh: [{
      name: 'x', host: 'u1@h1:2200', jumps: ['ssh -p 2222 -l bob -J j1@a1,b1:22 -oUser=carol -i /k/key h2', 'j2@h3'],
      options: ['ProxyJump=p1@q1:2022'], tunnel: { host: 'h4', port: 5432, user: 'tu' },
    }],
    postgres: [{ name: 'y', uri: 'postgres://dbuser:secret@dbhost:5432/shop?x=1', connectionString: 'mongodb://m1:27017,m2:27018/db' }],
  };
  assert.deepEqual(hostValues(inventory, ['x', 'y']), [
    'u1', 'h1', 'h1:2200', 'bob', 'j1', 'a1', 'b1', 'b1:22', 'carol', 'h2', 'h2:2222', 'j2', 'h3', 'p1', 'q1',
    'q1:2022', 'h4', 'tu', 'h4:5432', 'dbuser', 'dbhost', 'dbhost:5432', 'm1', 'm1:27017', 'm2', 'm2:27018',
  ]);
});

test('hostValues reads the baseUrl of an http target with its port', () => {
  const inventory = { http: [{ name: 'w', baseUrl: 'https://api-host.example.com:8443/v1' }] };
  assert.deepEqual(hostValues(inventory, ['w']), ['api-host.example.com', 'api-host.example.com:8443']);
});
