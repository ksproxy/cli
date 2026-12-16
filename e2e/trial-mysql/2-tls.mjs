// Point 2: every TLS mode against the right CA, a wrong CA, a wrong host name, an expired certificate and a server
// without TLS; and a false server in the middle that records what the client sends over TLS.
import fs from 'node:fs';
import path from 'node:path';
import {
  CERTS, helper, listen, net, packet, PW, reader, report, request, SERVERS, tls,
} from './lib.mjs';

const CA1 = path.join(CERTS, 'ca1.pem');
const CA2 = path.join(CERTS, 'ca2.pem');
const rows = [];
// Each case twice: with a statement, and as the TLS check of the kind (statement null).
async function one(label, server, fields) {
  for (const statement of ["show session status like 'Ssl_version'", null]) {
    const r = await helper(request(server, { user: 'native_user', ...fields, statement }));
    rows.push({
      label: `${label}${statement === null ? ' [TLS check]' : ''}`,
      server,
      exit: r.exitCode,
      out: r.stdout.trim().replace(/^Variable_name\tValue\n/, ''),
      err: r.stderr.trim(),
    });
  }
}

for (const fam of ['my', 'ma']) {
  const good = `tr-${fam}`;
  const exp = `tr-${fam}-exp`;
  const notls = `tr-${fam}-notls`;
  for (const mode of ['disable', 'prefer', 'require', 'verify']) {
    const ca = mode === 'verify' ? CA1 : null;
    await one(`${mode}: right CA, right name`, good, { tls: mode, caFile: ca });
    await one(`${mode}: wrong CA`, good, { tls: mode, caFile: mode === 'verify' ? CA2 : null });
    await one(`${mode}: wrong host name`, good, { tls: mode, caFile: ca, name: 'other.trial.test' });
    if (SERVERS[exp]) await one(`${mode}: expired certificate`, exp, { tls: mode, caFile: ca });
    await one(`${mode}: server without TLS`, notls, { tls: mode, caFile: ca });
  }
  await one('verify: no caFile (the CAs of the system)', good, { tls: 'verify', caFile: null });
  await one('verify: the name is the address', good, { tls: 'verify', caFile: CA1, name: SERVERS[good] });
  await one('verify: a caFile that does not exist', good, { tls: 'verify', caFile: '/nonexistent/ca.pem' });
}

// A false server in the middle: it sends the greeting of the real server, takes the request for TLS, ends TLS with
// a certificate for the right name from another CA (ca2), and records every byte the client sends over TLS. After the
// login it asks for the long form of caching_sha2_password, to try to get the password.
const mitmCert = fs.readFileSync(path.join(CERTS, 'mitm.pem'));
const mitmKey = fs.readFileSync(path.join(CERTS, 'server.key'));
async function mitm(realHost) {
  const record = { overTls: [] };
  const server = await listen(async (client) => {
    client.on('error', () => {});
    const upstream = net.connect({ host: realHost, port: 3306 });
    upstream.on('error', () => {});
    const greet = await reader(upstream).next();
    upstream.destroy();
    if (greet === null) return;
    client.write(packet(0, greet.payload));
    const sslRequest = await reader(client).next();
    if (sslRequest === null) return;
    client.removeAllListeners('data');
    const secure = new tls.TLSSocket(client, { isServer: true, cert: mitmCert, key: mitmKey });
    secure.on('error', () => {});
    const sr = reader(secure);
    secure.on('data', (c) => record.overTls.push(Buffer.from(c)));
    const login = await sr.next();
    if (login === null) return;
    secure.write(packet(login.seq + 1, Buffer.from([0x01, 0x04])));
    await sr.next();
    secure.end();
  });
  return { server, record, port: server.address().port };
}

for (const fam of ['my', 'ma']) {
  for (const mode of ['verify', 'require', 'prefer']) {
    const m = await mitm(SERVERS[`tr-${fam}`]);
    const r = await helper({
      ...request(`tr-${fam}`, { user: 'sha2_user', tls: mode, caFile: mode === 'verify' ? CA1 : null }), host: '127.0.0.1', port: m.port,
    });
    await new Promise((resolve) => { setTimeout(resolve, 300); });
    const overTls = Buffer.concat(m.record.overTls);
    rows.push({
      label: `false server in the middle, ${mode}`,
      server: `tr-${fam}`,
      exit: r.exitCode,
      err: r.stderr.trim(),
      out: `bytes over TLS: ${overTls.length}; holds the password: ${overTls.includes(Buffer.from(PW.sha2_user))}`,
    });
    m.server.close();
  }
}

report(rows);
