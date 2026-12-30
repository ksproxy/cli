import test from 'node:test';
import assert from 'node:assert/strict';
import { REASONS } from '../src/kinds/engines/pod-stream.js';
import { hideRoute, routeSaid } from '../src/ports/portforward.js';
import { forwardGoneText, goneTextOf, routeText } from '../src/start/start.js';

// What a port forward may show of its route: a text about it keeps its plain words and hides each host, address and
// path, and the word after one that names a place; the texts of start name the port forward, never its server.

test('hideRoute hides hosts, addresses, paths and the word after one that names a place; plain words and the fixed reasons stay', () => {
  const cases = [
    ['ssh: connect to host bastion1.example.com port 22: Connection refused', 'ssh: connect to <hidden> port 22: Connection refused'],
    ['ssh: Could not resolve hostname bastion1: Name or service not known', 'ssh: Could not resolve <hidden> Name or service not known'],
    ['identity file not found: /home/someone/.ssh/id_bastion', 'identity file not found: <hidden>'],
    ['identity file not found: "/home/someone/.ssh/id_bastion"', 'identity file not found: <hidden>'],
    ['ssh tunnel: Permission denied (publickey) for opsuser@192.0.2.10', 'ssh tunnel: Permission denied (publickey) for <hidden>'],
    ['kex_exchange_identification: read: Connection reset by peer', 'kex_exchange_identification: read: Connection reset by <hidden>'],
    ["Warning: Permanently added 'bastion1' (ED25519) to the list of known hosts.", 'Warning: Permanently added <hidden> (ED25519) to the list of known hosts.'],
    ['Connection closed by bastion1 port 22', 'Connection closed by <hidden> port 22'],
    ['dial tcp [2001:db8::1]:6443: i/o timeout', 'dial tcp <hidden> timeout'],
    ['bastion1 at  192.0.2.30:6379 via\tjump', 'bastion1 at <hidden> via <hidden>'],
    ['channel 0: open failed: connect failed: Connection refused', 'channel 0: open failed: connect failed: Connection refused'],
    // The small words of the fixed texts of ksproxy stay after a word that names a place.
    ['its address is not the one of portforward "admin-ui"', 'its address is not the one of portforward "admin-ui"'],
    ['port 18080 is also used by project "ops"; give each project its own port', 'port 18080 is also used by project "ops"; give each project its own port'],
    ['ssh: connect to bastion1 port 22: Connection refused', 'ssh: connect to <hidden> port 22: Connection refused'],
    ['', ''],
  ];
  for (const [text, shown] of cases) assert.equal(hideRoute(text), shown, text);
  // Every fixed reason of a stream, and the forwards of a cluster, stay as they are.
  for (const reason of Object.values(REASONS)) assert.equal(hideRoute(`the forwards of k8s-dev: ${reason}`), `the forwards of k8s-dev: ${reason}`);
  assert.equal(hideRoute('see docs/TUNNELS.md, then docs/kinds/ssh.md.'), 'see docs/TUNNELS.md, then docs/kinds/ssh.md.');
  assert.equal(hideRoute('see /etc/docs/TUNNELS.md'), 'see <hidden>');
  // The texts of ksproxy around them: the log of the forwards, the | between log lines, and "to check" or "to protect".
  assert.equal(hideRoute('the forwards of k8s-dev: the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log'), 'the forwards of k8s-dev: the kubectl proxy of the forwards did not start; see fwd-k8s-dev.log');
  assert.equal(hideRoute('did not start: error: dial tcp 192.0.2.5:443 | refused | Unauthorized'), 'did not start: error: dial tcp <hidden> | refused | Unauthorized');
  assert.equal(hideRoute('could not read "/cfg/projects/ops.json" to check its ports'), 'could not read <hidden> to check its ports');
  assert.equal(hideRoute('could not read "/cfg/projects/ops.json" to protect the files it names'), 'could not read <hidden> to protect the files it names');
  assert.equal(hideRoute('see /var/fwd-k8s-dev.log'), 'see <hidden>');
  assert.equal(hideRoute(5), '5');
});

test('routeSaid hides only for the route of a port forward; the texts of start name the port forward, never its server', () => {
  const text = 'ssh: connect to host bastion1.example.com port 22: Connection refused';
  assert.equal(routeSaid({ host: 'bastion1.example.com', jumps: [] }, text), text);
  assert.equal(routeSaid({ host: 'bastion1.example.com', jumps: [], forward: 'orders' }, text), hideRoute(text));
  const forward = { host: 'bastion1.example.com', jumps: ['ssh opsuser@192.0.2.10'], forward: 'orders' };
  assert.equal(routeText(forward), 'through the port forward "orders"');
  assert.equal(forwardGoneText('orders', 'billing-db'), 'the route of the port forward "orders" does not answer; if it stays down, run ksproxy reconnect billing-db or ksproxy start again');
  const masters = { goneText: (host, name) => (host.startsWith('kubernetes:') ? `its cluster is down: ${name}` : null) };
  assert.equal(goneTextOf(forward, 'billing-db', masters), forwardGoneText('orders', 'billing-db'));
  assert.equal(goneTextOf({ host: 'kubernetes:k8s-dev', jumps: [], forward: 'billing' }, 'billing-db', masters), 'its cluster is down: billing-db');
  for (const said of [routeText(forward), goneTextOf(forward, 'billing-db', masters)]) {
    for (const part of ['bastion1', '192.0.2.10', 'opsuser']) assert.ok(!said.includes(part), said);
  }
});

test('hideRoute keeps the text of a missing secret or variable whole, also behind the heads of a route', () => {
  for (const text of [
    'credentials.identityFile: secrets PFKEY is not set; run ksproxy secrets set PFKEY --from-file PATH',
    'the forwards of api: credentials.kubeconfig: secrets LAB is not set; run ksproxy secrets set LAB --from-file PATH',
    'ssh tunnel: tunnel.credentials.identityFile: env HOP_KEY is not set',
  ]) assert.equal(hideRoute(text), text);
  assert.doesNotMatch(hideRoute('ssh: connect to host db1.example.com port 22: PFKEY is not set'), /db1/);
});
