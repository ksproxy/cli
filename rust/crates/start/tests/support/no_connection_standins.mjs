// The services of tests/no_connection.rs on ports of this machine, made of the fixtures of the JavaScript tests: an HTTP
// service, a Redis server without and with TLS, and the line service that the made-up mongosh talks to. Their
// certificate is for the host given, signed by a root written to the folder. One line says the ports; the end of
// standard input ends it.
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const [fixtures, folder, host] = process.argv.slice(2);
const load = (name) => import(pathToFileURL(path.join(fixtures, name)).href);
const { respServer, simpleAnswer } = await load('resp-server.js');
const { caSigned } = await load('self-signed.js');

const signed = caSigned(host);
fs.writeFileSync(path.join(folder, 'extra-ca.pem'), signed.caCert);
fs.writeFileSync(path.join(folder, 'ca.pem'), signed.caCert);
const server = http.createServer((req, res) => {
  req.resume();
  res.writeHead(200, { 'content-type': 'application/json' });
  res.end('{"status":"green","name":"opsreader"}');
});
await new Promise((resolve) => { server.listen(0, '127.0.0.1', resolve); });
const redis = await respServer(simpleAnswer);
const redisTls = await respServer(simpleAnswer, { tlsOptions: { cert: signed.cert, key: signed.key } });
// Each line that comes is answered with a line; a ping with PONG.
const line = net.createServer((socket) => {
  socket.on('error', () => {});
  socket.on('data', (chunk) => socket.write(String(chunk).startsWith('PING') ? 'PONG\n' : `${chunk}`));
});
await new Promise((resolve) => { line.listen(0, '127.0.0.1', resolve); });
process.stdout.write(`${server.address().port} ${redis.port} ${redisTls.port} ${line.address().port}\n`);
process.stdin.on('end', () => process.exit(0));
process.stdin.resume();
