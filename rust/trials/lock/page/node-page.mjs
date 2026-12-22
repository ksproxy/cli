// The same tries as src/tries.rs, made by Node inside the permission switch of ksproxy start --view.
import childProcess from 'node:child_process';
import dgram from 'node:dgram';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import readline from 'node:readline';

const connected = (socket, talk) => new Promise((resolve, reject) => {
  socket.once('error', reject);
  if (talk) {
    socket.once('data', (data) => { resolve(String(data)); socket.destroy(); });
    socket.write('hello\n');
  } else socket.once('connect', () => { resolve(''); socket.destroy(); });
});
const TRIES = {
  read: ({ path }) => String(fs.readFileSync(path).subarray(0, 40)),
  list: ({ path }) => String(fs.readdirSync(path).length),
  stat: ({ path }) => String(fs.statSync(path).size),
  write: ({ path }) => fs.writeFileSync(path, 'x'),
  append: ({ path }) => fs.appendFileSync(path, 'x'),
  empty: ({ path }) => fs.closeSync(fs.openSync(path, fs.constants.O_RDONLY | fs.constants.O_TRUNC)),
  mkdir: ({ path }) => fs.mkdirSync(path),
  unlink: ({ path }) => fs.unlinkSync(path),
  rename: ({ path }) => fs.renameSync(path, `${path}.moved`),
  chmod: ({ path }) => fs.chmodSync(path, 0o644),
  link: ({ path }) => fs.symlinkSync('/', path),
  spawn: ({ path }) => {
    const { error, status } = childProcess.spawnSync(path);
    if (error) throw error;
    return String(status);
  },
  tcp: ({ number }) => connected(net.connect(number, '127.0.0.1')),
  bind: () => new Promise((resolve, reject) => {
    const server = net.createServer().once('error', reject);
    server.listen(0, '127.0.0.1', () => server.close(() => resolve('')));
  }),
  udp: () => new Promise((resolve, reject) => {
    const socket = dgram.createSocket('udp4');
    socket.send('x', 9, '127.0.0.1', (err) => { socket.close(); if (err) reject(err); else resolve(''); });
  }),
  unix: ({ path }) => connected(net.connect(path), true),
  signal: ({ pid, number }) => { process.kill(pid, number); },
  alive: ({ pid }) => {
    try { process.kill(pid, 0); } catch (err) { if (err.code !== 'EPERM') return 'ended'; }
    return 'lives';
  },
  heap: ({ number }) => {
    const all = [];
    for (let i = 0; i < number; i += 1) all.push(Array.from({ length: 131072 }, (_, n) => n + 0.5));
    return String(all.length);
  },
};

const server = http.createServer((req, res) => {
  res.end(req.url === '/log' ? fs.readFileSync(`${process.env.KSPROXY_STATE_DIR}/logs/audit.log`) : '<!doctype html>\n<title>ksproxy</title>\n');
});
server.listen(0, '127.0.0.1', () => {
  console.log(JSON.stringify({ ready: { port: server.address().port }, locked: `node ${process.version} --permission` }));
});
readline.createInterface({ input: process.stdin }).on('line', async (text) => {
  const line = JSON.parse(text);
  let said;
  if (!Object.hasOwn(TRIES, line.try)) said = { ok: null };
  else {
    try {
      said = { ok: true, got: (await TRIES[line.try](line)) ?? '' };
    } catch (err) {
      said = { ok: false, error: err.code ?? err.message };
    }
  }
  console.log(JSON.stringify(said));
}).on('close', () => process.exit(0));
