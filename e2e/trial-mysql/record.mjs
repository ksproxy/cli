// Records the packets of a login of the helper through a plain relay, as hex: S from the server, C from the client.
// It shows, for example, whether the server asks for the fast form (01 03) or the long form (01 04) of
// caching_sha2_password. The packets of a server without TLS can be read; those of a TLS server are encrypted after
// the request for TLS. Such a recording, with made-up values in place of the real ones, makes a test of the stand-in.
//   node record.mjs <server> <user> [password]
import { helper, listen, net, request } from './lib.mjs';

const [server, user, password] = process.argv.slice(2);
const log = [];
const req = request(server, { user, ...(password ? { password } : {}), statement: 'select 1' });
const relay = await listen((client) => {
  const up = net.connect({ host: req.host, port: 3306 });
  up.on('error', () => {});
  client.on('error', () => {});
  up.on('data', (c) => { log.push(`S ${c.toString('hex')}`); client.write(c); });
  client.on('data', (c) => { log.push(`C ${c.toString('hex')}`); up.write(c); });
  up.on('end', () => client.end());
  client.on('end', () => up.end());
});
const r = await helper({ ...req, host: '127.0.0.1', port: relay.address().port });
relay.close();
console.log(`exit ${r.exitCode}: ${r.stderr.trim()}`);
for (const line of log) console.log(line.slice(0, 260));
