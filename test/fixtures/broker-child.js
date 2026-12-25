#!/usr/bin/env node
// A child process for test/broker.test.js: it runs the call server with a long requestTimeoutMs, ends a connection in the
// way the scenario says, lets the handle settle LATER, closes the server, and then does nothing. The process must end by
// itself: a timer of the server that is left keeps it alive for the whole requestTimeoutMs.
//   node broker-child.js SOCKET SCENARIO   with SCENARIO close (the server closes first) or leave (the client leaves first)
import net from 'node:net';
import { startCallServer } from '../../src/server/broker.js';

const [socket, scenario] = process.argv.slice(2);
const until = async (ready) => {
  while (!ready()) await new Promise((resolve) => { setTimeout(resolve, 10); });
};
const pause = (ms) => new Promise((resolve) => { setTimeout(resolve, ms); });

let release;
const gate = new Promise((resolve) => { release = resolve; });
let reached = false;
let settled = false;
const server = await startCallServer({
  socket,
  requestTimeoutMs: 60000,
  handle: async () => {
    reached = true;
    await gate;
    settled = true;
    return { text: 'late', isError: false };
  },
});

const conn = net.connect(socket);
conn.on('error', () => {});
const closed = new Promise((resolve) => { conn.on('close', resolve); });
conn.on('connect', () => conn.write(`${JSON.stringify({
  kind: 'vault', name: 'v1', input: 'say hi', timeoutSeconds: 5,
})}\n`));
await until(() => reached);
if (scenario === 'close') {
  await server.close();
  await closed;
  // The connection has seen its close by the time the handle settles: a timer started then would never be cleared.
  await pause(100);
  release();
  await until(() => settled);
} else {
  conn.destroy();
  await closed;
  // The server sees the close a little later.
  await pause(100);
  release();
  await until(() => settled);
  await pause(100);
  await server.close();
}
process.stdout.write('done\n');
