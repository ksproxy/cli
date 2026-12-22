// The same connection as `tls connect`, made as ksproxy makes it: the extra CA goes into the default list (src/trust.js),
// the host is no server name when it is an address. Usage: node-probe.mjs HOST:PORT NAME CA-FILE|-
import fs from 'node:fs';
import net from 'node:net';
import tls from 'node:tls';

const [address, name, ca] = process.argv.slice(2);
const [host, port] = address.split(':');
if (ca !== '-') tls.setDefaultCACertificates([...tls.getCACertificates('default'), ...fs.readFileSync(ca, 'utf8').match(/-----BEGIN[^]+?-----END CERTIFICATE-----/g)]);
const finish = (said) => { console.log(JSON.stringify(said)); process.exit(0); };
const socket = tls.connect({
  socket: net.connect(Number(port), host), host: name, servername: net.isIP(name) === 0 ? name : undefined, ALPNProtocols: ['http/1.1'],
});
let said = null;
let bytes = 0;
socket.setTimeout(4000, () => finish(said === null ? { ok: false, error: 'no answer in 4 s' } : { ...said, end: 'no end', bytes }));
socket.on('error', (err) => finish(said === null ? { ok: false, error: err.code ?? err.message } : { ...said, end: err.code, bytes }));
socket.on('secureConnect', () => {
  const info = socket.getEphemeralKeyInfo();
  said = { ok: true, version: socket.getProtocol(), cipher: socket.getCipher().standardName, group: info.name ?? info.type };
  socket.write('GET / HTTP/1.0\r\n\r\n');
});
socket.on('data', (data) => { bytes += data.length; });
socket.on('close', () => finish(said === null ? { ok: false, error: 'closed' } : { ...said, end: 'closed', bytes }));
