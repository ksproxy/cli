import childProcess from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';

// A stand-in for src/web/main.js in the tests of src/web/process.js. The test copies it to CODE/src/web/main.js of a
// folder of its own, beside mode.txt, which says what it does. It runs with the real permission flags.
//   ready    writes its address, then answers lines: echo, exit, probe; ends when standard input ends
//   silent   never writes its address; ends when standard input ends
//   die      ends at once
//   deaf     writes its address and never reads standard input
//   garbage  writes lines that are no address first, then its address, then more lines
const mode = fs.readFileSync(new URL('./mode.txt', import.meta.url), 'utf8').trim();
const KEY = 'ab'.repeat(32);
const write = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
const ready = () => write({ ready: { port: 1234, key: KEY } });

function attempt(fn) {
  try {
    fn();
    return 'ok';
  } catch (err) {
    return err.code ?? 'error';
  }
}

async function probe(ask) {
  const read = {};
  for (const file of ask.read) read[file] = attempt(() => fs.readFileSync(file));
  const list = {};
  for (const dir of ask.list) list[dir] = attempt(() => fs.readdirSync(dir));
  const listen = await new Promise((resolve) => {
    const server = net.createServer();
    server.once('error', (err) => resolve(err.code));
    server.listen(0, '127.0.0.1', () => server.close(() => resolve('ok')));
  });
  return {
    read,
    list,
    write: attempt(() => fs.writeFileSync(ask.write, 'x')),
    spawn: attempt(() => childProcess.spawnSync('/bin/sh', ['-c', 'exit 0'])),
    signal: attempt(() => process.kill(process.ppid, 0)),
    listen,
    env: Object.keys(process.env).sort(),
  };
}

function answer() {
  let rest = '';
  process.stdin.setEncoding('utf8');
  process.stdin.on('data', async (chunk) => {
    const parts = (rest + chunk).split('\n');
    rest = parts.pop();
    for (const part of parts) {
      const line = JSON.parse(part);
      if (line.exit) process.exit(0);
      if (line.echo !== undefined) write({ echo: line.echo });
      if (line.probe) write({ probe: await probe(line.probe) });
    }
  });
  process.stdin.on('end', () => process.exit(0));
}

if (mode === 'ready') {
  ready();
  answer();
} else if (mode === 'silent') {
  answer();
} else if (mode === 'die') {
  process.exit(3);
} else if (mode === 'deaf') {
  ready();
  setInterval(() => {}, 1000);
} else if (mode === 'garbage') {
  process.stdout.write('not json\n[1]\nnull\n');
  process.stdout.write(`${'x'.repeat(70 * 1024)}\n`);
  write({ ready: { port: 0, key: KEY } });
  write({ ready: { port: 1234, key: 'short' } });
  write({ ready: 'no' });
  write({ other: 1 });
  ready();
  process.stdout.write('again not json\n');
  write({ hello: 1 });
  answer();
}
